//! Payment Worker for the edge-mail gateway: answers HTTP 402 (x402 v2) for held mail,
//! settles payments through an x402 facilitator, and releases what was paid for.
//! Design: `docs/design/concepts/pay-worker/README.md`.
//!
//! Routes:
//! - `GET /t/{token}`: 402 with `PAYMENT-REQUIRED`; a browser gets the payment page.
//!   With a `PAYMENT-SIGNATURE` header it pays, as x402 clients expect.
//! - `POST /t/{token}/pay`: pays (`PAYMENT-SIGNATURE` header).

mod page;
mod release;
mod token_do;

pub use token_do::Token;

use edge_mail_core::httpsig;
use edge_mail_core::payreq;
use edge_mail_core::token::{
    self, ChallengeReason, DIRECT_CAP_MUSD, Held, Payment, SettleError, State,
};
use edge_mail_core::x402::{self, Rail, Requirements};
use release::Job;
use worker::{
    Context, Env, Fetch, Headers, MessageBatch, MessageExt, Method, Request, RequestInit, Response,
    Result, RouteContext, Router, event, wasm_bindgen::JsValue,
};

fn now_secs() -> u64 {
    worker::Date::now().as_millis() / 1000
}

fn var(env: &Env, name: &str) -> String {
    env.var(name).map(|v| v.to_string()).unwrap_or_default()
}

fn rail(env: &Env) -> Rail {
    Rail {
        network: var(env, "X402_NETWORK"),
        asset: var(env, "X402_ASSET"),
        asset_name: var(env, "X402_ASSET_NAME"),
        asset_version: var(env, "X402_ASSET_VERSION"),
        pay_to: var(env, "WALLET_ADDR"),
        max_timeout_secs: 300,
    }
}

fn price_str(musd: u64) -> String {
    format!("{}.{:06}", musd / 1_000_000, musd % 1_000_000)
}

#[event(fetch)]
async fn fetch(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    Router::new()
        .get_async("/t/:token", |req, ctx| async move {
            gate(req, ctx, false).await
        })
        .post_async("/t/:token/pay", |req, ctx| async move {
            gate(req, ctx, true).await
        })
        .run(req, env)
        .await
}

#[event(queue)]
async fn queue(batch: MessageBatch<Job>, env: Env, _ctx: Context) -> Result<()> {
    for m in batch.messages()? {
        match release::run(&env, m.body()).await {
            Ok(done) => {
                worker::console_log!("release: {done}");
                m.ack();
            }
            Err(e) => {
                worker::console_error!(
                    "release {}/{} failed, retrying: {e}",
                    m.body().token,
                    m.body().id
                );
                m.retry();
            }
        }
    }
    Ok(())
}

// ---- Durable Object calls ----

async fn token_call(
    env: &Env,
    token: &str,
    method: Method,
    path: &str,
    body: Option<String>,
) -> Result<Response> {
    let stub = env
        .durable_object("TOKEN")?
        .id_from_name(token)?
        .get_stub()?;
    let mut init = RequestInit::new();
    init.with_method(method);
    if let Some(b) = body {
        init.with_body(Some(JsValue::from_str(&b)));
    }
    stub.fetch_with_request(Request::new_with_init(
        &format!("https://token{path}"),
        &init,
    )?)
    .await
}

async fn token_state(env: &Env, token: &str) -> Result<State> {
    token_call(env, token, Method::Get, "/state", None)
        .await?
        .json()
        .await
}

// ---- Responses ----

fn wants_html(req: &Request) -> bool {
    req.headers()
        .get("Accept")
        .ok()
        .flatten()
        .is_some_and(|a| a.contains("text/html"))
}

fn json_error(status: u16, error: &str, message: &str) -> Result<Response> {
    Ok(
        Response::from_json(&serde_json::json!({ "error": error, "message": message }))?
            .with_status(status),
    )
}

fn html(status: u16, body: String) -> Result<Response> {
    let mut r = Response::from_html(body)?.with_status(status);
    r.headers_mut().set("Cache-Control", "no-store")?;
    r.headers_mut().set(
        "Content-Security-Policy",
        "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
    )?;
    Ok(r)
}

/// 402 with the x402 `PAYMENT-REQUIRED` header (and the same JSON as the body).
fn payment_required(
    rail: &Rail,
    total: u64,
    url: &str,
    error: Option<&str>,
    body: Option<String>,
    offered: &Requirements,
) -> Result<Response> {
    let mut pr = x402::payment_required(rail, total, url, error);
    pr.accepts = vec![offered.clone()];
    let encoded = x402::b64_encode(serde_json::to_string(&pr)?.as_bytes());
    let mut r = match body {
        Some(page) => html(402, page)?,
        None => Response::from_json(&pr)?.with_status(402),
    };
    r.headers_mut().set(x402::HEADER_REQUIRED, &encoded)?;
    r.headers_mut().set("Cache-Control", "no-store")?;
    Ok(r)
}

// ---- The gate ----

async fn gate(req: Request, ctx: RouteContext<()>, pay_route: bool) -> Result<Response> {
    let env = &ctx.env;
    let token = ctx
        .param("token")
        .map(String::as_str)
        .unwrap_or_default()
        .to_string();
    let browser = wants_html(&req) && !pay_route;
    let gone = |status: u16, title: &str, text: &str, code: &str| {
        if browser {
            html(status, page::message(title, text))
        } else {
            json_error(status, code, text)
        }
    };
    if !token::valid_token(&token) {
        return gone(
            404,
            "Link not recognized",
            "This payment link isn't valid.",
            "not_found",
        );
    }
    let now = now_secs();
    let state = token_state(env, &token).await?;
    if state.mta_domain.is_empty() {
        return gone(
            404,
            "Nothing to pay",
            "There's no held message for this link. It may have expired.",
            "not_found",
        );
    }
    let total = state.total(now);
    if total == 0 {
        return if state.payments.is_empty() {
            gone(
                410,
                "Payment window closed",
                "The held message expired before it was paid for. Send it again if you still want it delivered.",
                "expired",
            )
        } else {
            gone(
                200,
                "Already paid",
                "This message was paid for and delivered. There's nothing more to pay.",
                "paid",
            )
        };
    }

    let rail = rail(env);
    // The published record says `t=y`: take test-network payment only. Refuse rather
    // than quote a main network the record says we don't accept.
    if var(env, "POLICY_TESTING") == "y" && !payreq::is_testnet(&rail.network) {
        worker::console_error!(
            "POLICY_TESTING=y but X402_NETWORK {} isn't a testnet",
            rail.network
        );
        return gone(
            503,
            "Payment unavailable",
            "Payment isn't available right now. Try again later.",
            "unavailable",
        );
    }
    let url = req.url()?;
    let url = format!(
        "{}://{}/t/{token}",
        url.scheme(),
        url.host_str().unwrap_or_default()
    );
    let mut offered = x402::requirements(&rail, total);
    let signed_request = sign_request(env, &token, &state, &rail, now);
    if let Some(jws) = &signed_request {
        // Draft "Signed Payment Request": in the requirements' `extra`. It isn't part of
        // the terms a payment is matched on (`x402::decode_payment`).
        offered.extra["econfriRequest"] = jws.clone().into();
    }
    let service_key = service_pays(&state.mta_domain).await;
    let signature = req.headers().get(x402::HEADER_SIGNATURE)?;

    if let Some(sig) = signature {
        if service_key {
            // Draft 6.2.1: only the sending service may pay, in a request it signs.
            match verify_service(&req, &state.mta_domain, now).await {
                Ok(keyid) => {
                    worker::console_log!("service payment signed by {keyid}");
                    return settle(env, &token, &state, &rail, &offered, &url, &sig, now).await;
                }
                Err(why) => {
                    worker::console_log!("service payment refused for {token}: {why}");
                    return json_error(
                        403,
                        "service_payment_required",
                        "The sender's mail service handles ECONFRI payments, so only a request it signs can pay for this message.",
                    );
                }
            }
        }
        if total > DIRECT_CAP_MUSD {
            return json_error(
                403,
                "over_direct_cap",
                "This amount is above the limit for direct payment.",
            );
        }
        return settle(env, &token, &state, &rail, &offered, &url, &sig, now).await;
    }
    if pay_route {
        return json_error(
            400,
            "missing_payment",
            "Send the payment in a PAYMENT-SIGNATURE header.",
        );
    }

    let page = browser.then(|| {
        let payable: Vec<&Held> = state.payable(now).collect();
        let view = page::View {
            mail_from: &state.mail_from,
            rcpt_to: &state.rcpt_to,
            count: payable.len(),
            first_received: payable.iter().map(|h| h.received_at).min().unwrap_or(now),
            expires: payable.iter().map(|h| h.expires_at).min().unwrap_or(now)
                - token::EXPIRY_MARGIN_SECS,
            price: &price_str(total),
            network_label: &network_label(&rail.network),
            requirements: &offered,
            // A reputation challenge if any message is one; the allowance only ever
            // charges the base price, so mixing the two words it as reputation.
            reason: if payable
                .iter()
                .all(|h| h.reason == ChallengeReason::FirstContactVolume)
            {
                ChallengeReason::FirstContactVolume
            } else {
                ChallengeReason::Reputation
            },
            signed_request: signed_request.as_deref(),
        };
        if service_key {
            page::service_only(&view)
        } else if total > DIRECT_CAP_MUSD {
            page::message(
                "Can't be paid here",
                "This amount is above the limit for direct payment.",
            )
        } else {
            page::pay(&view)
        }
    });
    payment_required(&rail, total, &url, None, page, &offered)
}

/// The signed payment request for the token's current quote, when this receiver signs
/// (`REQUEST_SIGNING_SELECTOR` and the secret `REQUEST_SIGNING_KEY`, the base64 32-byte
/// Ed25519 seed) and the token was challenged with a `c=`.
fn sign_request(env: &Env, token: &str, state: &State, rail: &Rail, now: u64) -> Option<String> {
    let kid = var(env, "REQUEST_SIGNING_SELECTOR");
    if kid.trim().is_empty() {
        return None;
    }
    let seed: [u8; 32] = env
        .secret("REQUEST_SIGNING_KEY")
        .ok()
        .and_then(|k| x402::b64_decode(k.to_string().trim()))
        .and_then(|b| b.try_into().ok())?;
    let claims = payreq::claims_for(token, state, &rail.network, &rail.pay_to, now)?;
    Some(payreq::sign(
        &claims,
        kid.trim(),
        &ed25519_dalek::SigningKey::from_bytes(&seed),
    ))
}

fn network_label(network: &str) -> String {
    match network {
        "eip155:84532" => "Base Sepolia (testnet)".into(),
        "eip155:8453" => "Base".into(),
        other => other.into(),
    }
}

#[allow(clippy::too_many_arguments)]
async fn settle(
    env: &Env,
    token: &str,
    state: &State,
    rail: &Rail,
    offered: &Requirements,
    url: &str,
    sig: &str,
    now: u64,
) -> Result<Response> {
    let total: u64 = offered.amount.parse().unwrap_or_default();
    let payload = match x402::decode_payment(sig, offered) {
        Ok(p) => p,
        Err(x402::PayloadError::Terms) => {
            return payment_required(rail, total, url, Some("amount_changed"), None, offered)
                .map(|r| r.with_status(402));
        }
        Err(e) => {
            return json_error(
                400,
                "invalid_payment",
                &format!("Payment couldn't be read ({e:?})."),
            );
        }
    };

    let begin = token_call(
        env,
        token,
        Method::Post,
        "/begin",
        Some(serde_json::json!({ "amount": total }).to_string()),
    )
    .await?;
    if begin.status_code() == 409 {
        let mut begin = begin;
        return match begin.json::<SettleError>().await? {
            SettleError::Busy => json_error(
                409,
                "busy",
                "Another payment for this message is being processed. Wait a moment and reload.",
            ),
            SettleError::AmountChanged { .. } => json_error(
                402,
                "amount_changed",
                "Another message was held since this page loaded, so the price changed. Reloading…",
            ),
            SettleError::NothingPending => {
                json_error(410, "expired", "There's nothing left to pay for.")
            }
        };
    }

    let body = x402::facilitator_body(&payload, offered);
    let end = |payment: Option<Payment>| async move {
        token_call(
            env,
            token,
            Method::Post,
            "/end",
            Some(serde_json::json!({ "payment": payment }).to_string()),
        )
        .await
    };

    // FACILITATOR_URL may list several facilitators; settlement moves on to the next
    // when one fails (an empty gas wallet, an outage). That is safe: the EIP-3009 nonce
    // can be spent once on-chain, so at most one of them can settle this authorization.
    let bases: Vec<String> = var(env, "FACILITATOR_URL")
        .split(',')
        .map(|s| s.trim().trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let mut verified_payer = None;
    let mut settled = None;
    let mut failures = Vec::new();
    let mut settle_tried = false;
    let authorization = &payload.payload["authorization"];
    let auth_from = authorization["from"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let auth_nonce = authorization["nonce"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    for base in &bases {
        match facilitator::<x402::VerifyResponse>(base, "verify", &body).await {
            Ok(v) if v.is_valid => verified_payer = v.payer,
            Ok(v) if settle_tried => {
                // After an earlier settle attempt, "invalid" may just mean the nonce was
                // spent by that attempt: stop here and let the chain decide below.
                failures.push(format!(
                    "{base} verify: {}",
                    v.invalid_reason.unwrap_or_else(|| "invalid".into())
                ));
                break;
            }
            Ok(v) => {
                // The payment itself is wrong; another facilitator would say the same.
                end(None).await?;
                let why = v.invalid_reason.unwrap_or_else(|| "invalid".into());
                return json_error(
                    402,
                    &why,
                    &format!("The payment was refused ({why}). Nothing was charged."),
                );
            }
            Err(e) => {
                failures.push(format!("{base} verify: {e}"));
                continue;
            }
        }
        settle_tried = true;
        match facilitator::<x402::SettleResponse>(base, "settle", &body).await {
            Ok(s) if s.success => {
                settled = Some(s);
                break;
            }
            Ok(s) => failures.push(format!(
                "{base} settle: {}",
                s.error_reason.unwrap_or_else(|| "settle_failed".into())
            )),
            Err(e) => failures.push(format!("{base} settle: {e}")),
        }
    }
    // A facilitator that timed out may still have broadcast the transfer, and one that
    // failed after another's attempt may have found the nonce spent. Before telling the
    // payer nothing was charged, ask the USDC contract (Round 6, R6-05).
    let settled = match settled {
        Some(s) => s,
        None if settle_tried => match authorization_used(env, &auth_from, &auth_nonce).await {
            Some(true) => {
                worker::console_log!("settled (found on-chain) after: {}", failures.join("; "));
                x402::SettleResponse {
                    success: true,
                    transaction: String::new(),
                    network: offered.network.clone(),
                    payer: Some(auth_from.clone()),
                    error_reason: None,
                }
            }
            Some(false) => {
                end(None).await?;
                worker::console_error!("settlement failed for {token}: {}", failures.join("; "));
                return json_error(
                    502,
                    "settlement_failed",
                    "The payment network couldn't settle this payment right now. Nothing was charged; try again shortly.",
                );
            }
            None => {
                // Can't tell. Keep the token locked (it reopens after the settlement
                // timeout) rather than invite a second payment.
                worker::console_error!(
                    "settlement outcome unknown for {token}: {}",
                    failures.join("; ")
                );
                return json_error(
                    502,
                    "settlement_pending",
                    "The payment network hasn't confirmed this payment yet. Don't pay again; check this page in a few minutes.",
                );
            }
        },
        None => {
            end(None).await?;
            worker::console_error!("settlement failed for {token}: {}", failures.join("; "));
            return json_error(
                502,
                "settlement_failed",
                "The payment network couldn't settle this payment right now. Nothing was charged; try again shortly.",
            );
        }
    };
    if !failures.is_empty() {
        worker::console_log!("settled after failover: {}", failures.join("; "));
    }

    let payer = settled.payer.clone().or(verified_payer).unwrap_or_default();
    let payment = Payment {
        amount_musd: total,
        tx: settled.transaction.clone(),
        payer: payer.clone(),
        network: settled.network.clone(),
        at: now,
        released: Vec::new(),
    };
    let mut ended = end(Some(payment)).await?;
    let released: Vec<Held> = ended.json().await?;
    let queue = env.queue("RELEASE_QUEUE")?;
    for h in &released {
        queue
            .send(Job {
                token: token.to_string(),
                id: h.id.clone(),
            })
            .await?;
    }
    worker::console_log!(
        "paid: {}",
        serde_json::json!({ "token": token, "amount_musd": total, "tx": settled.transaction, "released": released.len() })
    );
    if let Err(e) = receipt(env, token, state, total, released.len(), &settled, &payer).await {
        worker::console_error!("receipt write failed for {token}: {e}");
    }

    let mut r = Response::from_json(&serde_json::json!({
        "paid": true,
        "released": released.len(),
        "transaction": settled.transaction,
        "network": settled.network,
    }))?;
    r.headers_mut().set(
        x402::HEADER_RESPONSE,
        &x402::b64_encode(serde_json::to_string(&settled)?.as_bytes()),
    )?;
    Ok(r)
}

async fn facilitator<T: serde::de::DeserializeOwned>(
    base: &str,
    op: &str,
    body: &serde_json::Value,
) -> Result<T> {
    let headers = Headers::new();
    headers.set("Content-Type", "application/json")?;
    let mut init = RequestInit::new();
    init.with_method(Method::Post)
        .with_headers(headers)
        .with_body(Some(JsValue::from_str(&body.to_string())));
    let mut r = Fetch::Request(Request::new_with_init(
        &format!("{}/{op}", base.trim_end_matches('/')),
        &init,
    )?)
    .send()
    .await?;
    let text = r.text().await?;
    serde_json::from_str(&text).map_err(|e| {
        worker::Error::RustError(format!(
            "facilitator {op} HTTP {}: {e}: {}",
            r.status_code(),
            &text[..text.len().min(300)]
        ))
    })
}

async fn receipt(
    env: &Env,
    token: &str,
    state: &State,
    total: u64,
    messages: usize,
    s: &x402::SettleResponse,
    payer: &str,
) -> Result<()> {
    let db = env.d1("REP_DB")?;
    db.prepare(
        "INSERT INTO payment_receipts (token_hash, mta_domain, mail_from, rcpt_to, price_musd, messages, \
         adapter, network, payer, tx_ref) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'x402-exact', ?7, ?8, ?9) \
         ON CONFLICT (tx_ref) DO NOTHING",
    )
    .bind(&[
        token.into(),
        state.mta_domain.as_str().into(),
        state.mail_from.as_str().into(),
        state.rcpt_to.as_str().into(),
        JsValue::from_f64(total as f64),
        JsValue::from_f64(messages as f64),
        s.network.as_str().into(),
        payer.into(),
        s.transaction.as_str().into(),
    ])?
    .run()
    .await?;
    Ok(())
}

/// Whether an EIP-3009 authorization was spent: `authorizationState(from, nonce)` on the
/// asset contract, read through `CHAIN_RPC_URL`. `None` when the chain can't be asked.
async fn authorization_used(env: &Env, from: &str, nonce: &str) -> Option<bool> {
    let from = from.trim_start_matches("0x");
    let nonce = nonce.trim_start_matches("0x");
    if from.len() != 40
        || nonce.len() != 64
        || !(from.chars().chain(nonce.chars())).all(|c| c.is_ascii_hexdigit())
    {
        return None;
    }
    let data = format!("0xe94a0102{:0>64}{nonce}", from.to_ascii_lowercase());
    let call = serde_json::json!({
        "jsonrpc": "2.0", "id": 1, "method": "eth_call",
        "params": [{ "to": var(env, "X402_ASSET"), "data": data }, "latest"],
    });
    let headers = Headers::new();
    headers.set("Content-Type", "application/json").ok()?;
    let mut init = RequestInit::new();
    init.with_method(Method::Post)
        .with_headers(headers)
        .with_body(Some(JsValue::from_str(&call.to_string())));
    let req = Request::new_with_init(&var(env, "CHAIN_RPC_URL"), &init).ok()?;
    let mut r = Fetch::Request(req).send().await.ok()?;
    let v: serde_json::Value = r.json().await.ok()?;
    let word = v["result"].as_str()?.trim_start_matches("0x");
    Some(word.chars().any(|c| c != '0'))
}

/// TXT records at `name` through DNS over HTTPS. A record split into several strings is
/// joined. A lookup failure gives no records.
async fn txt(name: &str) -> Vec<String> {
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b'_')
    {
        return Vec::new();
    }
    let url = format!("https://cloudflare-dns.com/dns-query?name={name}&type=TXT");
    let headers = Headers::new();
    let _ = headers.set("Accept", "application/dns-json");
    let mut init = RequestInit::new();
    init.with_headers(headers);
    let Ok(req) = Request::new_with_init(&url, &init) else {
        return Vec::new();
    };
    let Ok(mut r) = Fetch::Request(req).send().await else {
        return Vec::new();
    };
    let Ok(v) = r.json::<serde_json::Value>().await else {
        return Vec::new();
    };
    v["Answer"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|rr| rr["type"] == 16)
                .filter_map(|rr| rr["data"].as_str())
                .map(|d| {
                    // `"part one" "part two"` → `part onepart two`
                    d.split('"').skip(1).step_by(2).collect::<String>()
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Whether the MTA domain's service pays for its own mail: a policy record at
/// `_econfri.<mta-domain>` (draft 6.2.1). A lookup failure counts as no: the direct path
/// then stays open, as it is for every sender today.
async fn service_pays(mta_domain: &str) -> bool {
    txt(&format!("_econfri.{mta_domain}"))
        .await
        .iter()
        .any(|r| httpsig::is_policy(r))
}

/// Verifies the sending service's RFC 9421 signature on a payment request.
async fn verify_service(
    req: &Request,
    mta_domain: &str,
    now: u64,
) -> std::result::Result<String, String> {
    let header = |n: &str| req.headers().get(n).ok().flatten();
    let input = header("Signature-Input").ok_or("no Signature-Input")?;
    let signature = header("Signature").ok_or("no Signature")?;
    let input = httpsig::parse_input(&input).map_err(|e| format!("{e:?}"))?;
    let keyid = httpsig::check_input(&input, mta_domain, now).map_err(|e| format!("{e:?}"))?;
    let sig = httpsig::parse_signature(&signature, &input.label).map_err(|e| format!("{e:?}"))?;
    let method = req.method().to_string();
    let uri = req.url().map_err(|e| e.to_string())?.to_string();
    let base = httpsig::signature_base(&input, |c| match c {
        "@method" => Some(method.clone()),
        "@target-uri" => Some(uri.clone()),
        c if !c.starts_with('@') => header(c),
        _ => None,
    })
    .map_err(|e| format!("{e:?}"))?;
    let keys: Vec<[u8; 32]> = txt(&keyid)
        .await
        .iter()
        .filter_map(|r| httpsig::key_from_record(r))
        .collect();
    if keys.is_empty() {
        return Err(format!("no key at {keyid}"));
    }
    keys.iter()
        .find(|k| httpsig::verify(&base, &sig, k).is_ok())
        .map(|_| keyid.clone())
        .ok_or_else(|| "BadSignature".to_string())
}
