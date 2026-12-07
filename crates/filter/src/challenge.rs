//! The 402 challenge: the structured reject reason and the held copy (option C).
//!
//! The challenge travels only in the SMTP reply to the sending server. The filter never
//! sends a payment request by email: a genuine ECONFRI request never arrives as a
//! message, so one that does is fraudulent. Design: `docs/design/concepts/challenge-flow/`.

use edge_mail_core::gate::MicroUsd;
use edge_mail_core::token::{self, ChallengeReason, Held, HoldRequest, HoldResult};
use std::collections::HashMap;
use worker::js_sys::{Function, Reflect, Uint8Array};
use worker::wasm_bindgen::{JsCast, JsValue};
use worker::{Env, Method, Request, RequestInit, Result};

pub fn price_str(price: MicroUsd) -> String {
    format!("{}.{:06}", price / 1_000_000, price % 1_000_000)
}

/// The pay link for `token`. Each mail domain has its own `pay.<domain>` alias for the
/// shared payment Worker.
pub fn pay_link(env: &Env, rcpt_domain: &str, token: &str) -> String {
    let base = env
        .var("PAY_LINK_TEMPLATE")
        .map(|v| v.to_string())
        .unwrap_or_default()
        .replace("{domain}", rcpt_domain);
    format!("{base}/t/{token}")
}

/// The reject reason. Cloudflare prefixes its own `555 5.7.1`, so no status code here,
/// and the essentials come first and stay short (RFC 5321: 512 octets per reply line).
/// `challenge` is the PKCE code challenge, sent as `c=` when the receiver signs its
/// payment requests (draft "Challenge Text").
pub fn reason(price: MicroUsd, token: &str, link: &str, challenge: Option<&str>) -> String {
    let c = challenge.map(|c| format!(" c={c}")).unwrap_or_default();
    format!(
        "ECONFRI 402 price={} USD token={token} pay={link}{c}",
        price_str(price)
    )
}

/// A fresh code verifier from the runtime's CSPRNG, or `None` if it isn't available.
pub fn new_verifier() -> Option<String> {
    let crypto = Reflect::get(&worker::js_sys::global(), &"crypto".into()).ok()?;
    let get: Function = Reflect::get(&crypto, &"getRandomValues".into())
        .ok()?
        .dyn_into()
        .ok()?;
    let buf = Uint8Array::new_with_length(32);
    get.call1(&crypto, &buf).ok()?;
    let mut out = [0u8; 32];
    buf.copy_to(&mut out);
    Some(edge_mail_core::payreq::verifier(&out))
}

/// A challenged message to hold.
pub struct Hold<'a> {
    pub token: &'a str,
    pub message_id: &'a str,
    pub mta_domain: &'a str,
    pub from: &'a str,
    pub to: &'a str,
    /// How the pay Worker delivers it once paid: the domain's mode and destination.
    pub deliver_mode: &'a str,
    pub deliver_to: &'a str,
    pub price: MicroUsd,
    pub received_at: u64,
    pub expires_at: u64,
    pub reason: ChallengeReason,
    /// A fresh code verifier when the receiver signs its payment requests, else empty.
    pub verifier: String,
    /// The published `max`, if any.
    pub max_musd: Option<MicroUsd>,
}

/// Registers a challenged message with the token's Durable Object, which prices every
/// message waiting under the token together, then stores its copy under
/// `held/<token>/<message key>.eml`. A duplicate is never written. The cron deletes held copies after the hold TTL; an R2 lifecycle rule
/// on `held/` is the 7-day backstop.
pub async fn hold(env: &Env, raw: &[u8], h: &Hold<'_>) -> Result<(HoldResult, String)> {
    let id = token::message_key(h.message_id);
    let key = format!("held/{}/{id}.eml", h.token);
    let rcpt_domain = h.to.rsplit_once('@').map_or("", |(_, d)| d);
    let meta = HashMap::from([
        ("from".to_string(), h.from.to_string()),
        ("to".to_string(), h.to.to_string()),
        ("rcpt_domain".to_string(), rcpt_domain.to_string()),
        ("deliver_mode".to_string(), h.deliver_mode.to_string()),
        ("deliver_to".to_string(), h.deliver_to.to_string()),
        ("price_musd".to_string(), h.price.to_string()),
        ("expires_at".to_string(), h.expires_at.to_string()),
    ]);
    // Ask the token first. A duplicate (a resend of a message already paid for and
    // released, or being released) must never touch R2: its copy may be the one the
    // release job is about to send (Round 6, R6-02; observed in H6).
    let req = HoldRequest {
        mta_domain: h.mta_domain.to_string(),
        mail_from: h.from.to_string(),
        rcpt_to: h.to.to_string(),
        held: Held {
            id: id.clone(),
            price_musd: h.price,
            received_at: h.received_at,
            expires_at: h.expires_at,
            mid: edge_mail_core::payreq::mid(h.message_id),
            reason: h.reason,
        },
        verifier: h.verifier.clone(),
        max_musd: h.max_musd,
    };
    let out: HoldResult = token_call(env, h.token, "/hold", &serde_json::to_string(&req)?).await?;
    // A duplicate, or a hold refused over `max`: nothing to store.
    if !matches!(out, HoldResult::Held { .. }) {
        return Ok((out, key));
    }
    let put = env
        .bucket("MESSAGES")?
        .put(&key, raw.to_vec())
        .custom_metadata(meta)
        .execute()
        .await;
    if let Err(e) = put {
        // Withdraw the hold so the 402 never quotes a message with no copy.
        let body = serde_json::json!({ "id": id }).to_string();
        if let Err(u) = token_call::<serde_json::Value>(env, h.token, "/unhold", &body).await {
            worker::console_error!("unhold failed for {}: {u}", h.token);
        }
        return Err(e);
    }
    Ok((out, key))
}

async fn token_call<T: serde::de::DeserializeOwned>(
    env: &Env,
    token: &str,
    path: &str,
    body: &str,
) -> Result<T> {
    let stub = env
        .durable_object("TOKEN")?
        .id_from_name(token)?
        .get_stub()?;
    let mut init = RequestInit::new();
    init.with_method(Method::Post)
        .with_body(Some(JsValue::from_str(body)));
    let mut r = stub
        .fetch_with_request(Request::new_with_init(
            &format!("https://token{path}"),
            &init,
        )?)
        .await?;
    if r.status_code() != 200 {
        return Err(worker::Error::RustError(format!(
            "token {path} failed: HTTP {}",
            r.status_code()
        )));
    }
    r.json().await
}

/// Deletes held copies past their `expires_at`. Returns how many were deleted.
pub async fn expire_held(env: &Env, now: u64) -> Result<usize> {
    let bucket = env.bucket("MESSAGES")?;
    let mut cursor = None;
    let mut deleted = 0;
    loop {
        let mut list = bucket.list().prefix("held/").limit(500);
        if let Some(c) = cursor.take() {
            list = list.cursor(c);
        }
        let page = list
            .include(vec![worker::Include::CustomMetadata])
            .execute()
            .await?;
        let expired: Vec<String> = page
            .objects()
            .into_iter()
            .filter(|o| {
                o.custom_metadata()
                    .ok()
                    .and_then(|m| m.get("expires_at").and_then(|v| v.parse::<u64>().ok()))
                    .is_some_and(|t| t <= now)
            })
            .map(|o| o.key())
            .collect();
        deleted += expired.len();
        if !expired.is_empty() {
            bucket.delete_multiple(expired).await?;
        }
        if !page.truncated() {
            break;
        }
        cursor = page.cursor();
    }
    Ok(deleted)
}
