//! Email Worker for the edge-mail gateway.
//!
//! Phase 1 spike (`SPIKE_MODE = "true"`): exercises each platform assumption on live mail
//! and logs the result, then rejects with a structured ECONFRI 402 reason so the bounce
//! (DSN) can be inspected. Mail to `len<N>@…` pads the reason to N characters to find where
//! senders truncate it. With `SPIKE_MODE` unset, every message is rejected as not enabled.
//! Pipeline design: `docs/design/concepts/filter-pipeline/README.md`.

use edge_mail_core::{auth, gate, identity, phishing, trust};
use mail_parser::MessageParser;
use serde::Serialize;
use worker::{
    Context, Date, Env, ForwardableEmailMessage, Result, ScheduleContext, ScheduledEvent, event,
};

const NOT_ENABLED: &str = "5.3.2 edge-mail filter is not enabled yet";
/// Score used to price the spike's 402 (just under the gate: cheapest tier).
const SPIKE_SCORE: f64 = 45.0;

#[event(email)]
async fn email(message: ForwardableEmailMessage, env: Env, _ctx: Context) -> Result<()> {
    let spike = env
        .var("SPIKE_MODE")
        .map(|v| v.to_string() == "true")
        .unwrap_or(false);
    if !spike {
        message.set_reject(NOT_ENABLED);
        return Ok(());
    }
    let local = message
        .to()
        .split('@')
        .next()
        .unwrap_or_default()
        .to_string();
    // tempfail@<domain>: does an exception (instead of setReject) reach the sender as a
    // temporary 4xx, so their MTA retries? If so, "deny for retry" is possible after all.
    if local == "tempfail" {
        worker::console_log!("spike tempfail: throwing for {}", message.from());
        return Err(worker::Error::RustError(
            "edge-mail spike: deliberate handler error".into(),
        ));
    }
    // fwd@<domain>: forward spike. The destination is a secret (not in the public repo)
    // and must be a verified Email Routing destination address.
    if local == "fwd" {
        let dest = env.secret("FORWARD_TEST_TO").map(|s| s.to_string());
        let result = match &dest {
            Ok(d) => {
                let headers = worker::Headers::new();
                headers.set("X-Edge-Mail-Spike", "forwarded")?;
                message
                    .forward_with_headers(d, &headers.0)
                    .await
                    .map(|_| "ok".to_string())
                    .unwrap_or_else(|e| format!("err {e:?}"))
            }
            Err(e) => format!("no FORWARD_TEST_TO secret: {e}"),
        };
        worker::console_log!("spike forward: {} -> {}", message.from(), result);
        // forward() does not retry a downstream 4xx. Throw rather than setReject, so a
        // transient downstream failure isn't turned into a permanent bounce (if Cloudflare
        // maps handler errors to 4xx; see tempfail@ above).
        if result != "ok" {
            return Err(worker::Error::RustError(format!(
                "edge-mail spike: forward failed: {result}"
            )));
        }
        return Ok(());
    }
    let reason = run_spike(&message, &env).await;
    message.set_reject(&reason);
    Ok(())
}

#[derive(Serialize)]
struct SpikeReport<'a> {
    from: String,
    to: String,
    raw_size: f64,
    parsed: bool,
    subject: Option<&'a str>,
    message_id: Option<&'a str>,
    auth_results_count: usize,
    auth_results_topmost: Option<&'a str>,
    trusted: Option<auth::AuthResults>,
    received_count: usize,
    r2_put: String,
    queue_send: String,
    rate_limit: String,
    spamhaus: Vec<String>,
    identity: identity::Identity,
    trust: trust::TrustScore,
    phishing: Vec<phishing::Finding>,
    /// What the gate would do with no stored history (spike: logged, not acted on).
    decision: gate::Decision,
    mta_domain: String,
    reason_len: usize,
}

async fn run_spike(message: &ForwardableEmailMessage, env: &Env) -> String {
    let from = message.from();
    let to = message.to();
    let raw = match message.raw_bytes().await {
        Ok(r) => r,
        Err(e) => {
            worker::console_error!("spike: raw read failed: {e}");
            return NOT_ENABLED.to_string();
        }
    };

    // mail-parser on wasm32: headers only, the body is never read here.
    let parsed = MessageParser::default().parse_headers(&raw);
    let ar_values: Vec<String> = parsed
        .as_ref()
        .map(|m| {
            m.headers()
                .all("Authentication-Results")
                .map(|h| String::from_utf8_lossy(h.raw_value()).into_owned())
                .collect()
        })
        .unwrap_or_default();
    let trusted = auth::parse_trusted(&ar_values);
    let received_count = parsed
        .as_ref()
        .map_or(0, |m| m.headers().all("Received").count());

    // Identity for the token: DKIM d=, else SPF mailfrom domain, else envelope domain.
    let mta_domain = trusted
        .as_ref()
        .and_then(|t| t.dkim_domain.clone())
        .or_else(|| {
            trusted.as_ref().and_then(|t| {
                t.spf_mailfrom
                    .as_deref()
                    .and_then(domain_of)
                    .map(str::to_string)
            })
        })
        .or_else(|| domain_of(&from).map(str::to_string))
        .unwrap_or_default();

    let token = gate::token_hash(&mta_domain, &from, &to).unwrap_or_default();
    let key = format!(
        "spike/{}-{}.eml",
        Date::now().as_millis(),
        &token[..token.len().min(12)]
    );

    let r2_put = match env.bucket("MESSAGES") {
        Ok(b) => match b.put(&key, raw.clone()).execute().await {
            Ok(_) => format!("ok {key}"),
            Err(e) => format!("err {e}"),
        },
        Err(e) => format!("no binding: {e}"),
    };

    let queue_send = match env.queue("DELIVER_QUEUE") {
        Ok(q) => {
            let body = serde_json::json!({
                "v": 1, "spike": true, "from": from, "to": to,
                "rawSize": message.raw_size(), "rawKey": key,
            });
            match q.send(body).await {
                Ok(()) => "ok".to_string(),
                Err(e) => format!("err {e}"),
            }
        }
        Err(e) => format!("no binding: {e}"),
    };

    let limiter_key = trusted
        .as_ref()
        .and_then(|t| t.remote_ip.clone())
        .unwrap_or_else(|| from.clone());
    let rate_limit = match env.rate_limiter("IP_LIMITER") {
        Ok(l) => match l.limit(limiter_key.clone()).await {
            Ok(o) => format!("key={limiter_key} success={}", o.success),
            Err(e) => format!("err {e}"),
        },
        Err(e) => format!("no binding: {e}"),
    };

    // Spamhaus DQS over HTTPS: the client IP and sender domain, plus two listed test points
    // as a control (127.0.0.2 in ZEN, dbltest.com in DBL).
    let mut spamhaus = Vec::new();
    let ident = identity::Identity::from_message(&from, trusted.as_ref());
    let mut ip_codes = Vec::new();
    let mut dbl_codes = Vec::new();
    if let Some(ip) = trusted.as_ref().and_then(|t| t.remote_ip.as_deref()) {
        let path = format!("ZEN/{ip}");
        let (line, codes) = spamhaus_lookup(env, &path).await;
        spamhaus.push(format!("{path} -> {line}"));
        ip_codes = codes;
    }
    if let Some(d) = ident.sender_domain.as_deref() {
        let path = format!("DBL/{d}");
        let (line, codes) = spamhaus_lookup(env, &path).await;
        spamhaus.push(format!("{path} -> {line}"));
        dbl_codes = codes;
    }

    // Phase 2 core on live mail, with no stored history (every reputation is neutral).
    let trust_score = trust::score(
        &trust::TrustInputs {
            ip_listing: trust::IpListing::from_codes(&ip_codes),
            domain_listing: trust::DomainListing::from_codes(&dbl_codes),
            auth: trusted.as_ref(),
            ..Default::default()
        },
        &trust::TrustConfig::default(),
    );
    let from_header = parsed
        .as_ref()
        .and_then(|m| m.from())
        .and_then(|a| a.first());
    let reply_to = parsed
        .as_ref()
        .and_then(|m| m.reply_to())
        .and_then(|a| a.first())
        .and_then(|a| a.address());
    let protected: Vec<&str> = domain_of(&to).into_iter().collect();
    let findings = phishing::check(
        &phishing::Message {
            from_display: from_header.and_then(|a| a.name()).unwrap_or_default(),
            from_address: from_header.and_then(|a| a.address()).unwrap_or(&from),
            reply_to,
            unknown_sender: true,
            dmarc: trusted.as_ref().and_then(|t| t.dmarc.as_deref()),
            dmarc_policy: trusted.as_ref().and_then(|t| t.dmarc_policy.as_deref()),
            ..Default::default()
        },
        &protected,
        &phishing::PhishingConfig::default(),
    );
    let decision = gate::decide(
        phishing::apply(trust_score.score, &findings),
        &gate::CostConfig::default(),
    );

    let reason = challenge_reason(env, &token, &to);
    let report = SpikeReport {
        from: from.clone(),
        to: to.clone(),
        raw_size: message.raw_size(),
        parsed: parsed.is_some(),
        subject: parsed.as_ref().and_then(|m| m.subject()),
        message_id: parsed.as_ref().and_then(|m| m.message_id()),
        auth_results_count: ar_values.len(),
        auth_results_topmost: ar_values.first().map(String::as_str),
        trusted,
        received_count,
        r2_put,
        queue_send,
        rate_limit,
        spamhaus,
        identity: ident,
        trust: trust_score,
        phishing: findings,
        decision,
        mta_domain,
        reason_len: reason.len(),
    };
    worker::console_log!(
        "spike report: {}",
        serde_json::to_string(&report).unwrap_or_default()
    );
    reason
}

/// One Spamhaus DQS HTTPS lookup: `200` with return codes means listed, `404` means not.
async fn spamhaus_lookup(env: &Env, path: &str) -> (String, Vec<u16>) {
    let Ok(key) = env.secret("SPAMHAUS_DQS_KEY").map(|k| k.to_string()) else {
        return ("no SPAMHAUS_DQS_KEY secret".into(), Vec::new());
    };
    let start = Date::now().as_millis();
    let headers = worker::Headers::new();
    if let Err(e) = headers.set("Authorization", &format!("Bearer {key}")) {
        return (format!("err {e}"), Vec::new());
    }
    let mut init = worker::RequestInit::new();
    init.with_headers(headers);
    let url = format!("https://apibl.spamhaus.net/lookup/v1/{path}");
    let req = match worker::Request::new_with_init(&url, &init) {
        Ok(r) => r,
        Err(e) => return (format!("err {e}"), Vec::new()),
    };
    match worker::Fetch::Request(req).send().await {
        Ok(mut resp) => {
            let status = resp.status_code();
            let body = resp.text().await.unwrap_or_default();
            let ms = Date::now().as_millis() - start;
            let codes = serde_json::from_str::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| v.get("resp").cloned())
                .and_then(|r| serde_json::from_value::<Vec<u16>>(r).ok())
                .unwrap_or_default();
            (format!("{status} {} ({ms} ms)", body.trim()), codes)
        }
        Err(e) => (format!("err {e}"), Vec::new()),
    }
}

/// The structured 402 the design proposes, optionally padded to `len<N>` characters.
fn challenge_reason(env: &Env, token: &str, to: &str) -> String {
    // Each mail domain has its own pay.<domain> alias for the shared payment Worker.
    let base = env
        .var("PAY_LINK_TEMPLATE")
        .map(|v| v.to_string())
        .unwrap_or_default()
        .replace("{domain}", domain_of(to).unwrap_or_default());
    let price = gate::price(SPIKE_SCORE, &gate::CostConfig::default()).unwrap_or(1);
    let mut reason = format!(
        // Cloudflare prefixes its own "555 5.7.1", so no status code here.
        "ECONFRI 402 price={}.{:06} USD token={token} pay={base}/t/{token}",
        price / 1_000_000,
        price % 1_000_000
    );
    let target = to
        .split('@')
        .next()
        .and_then(|local| local.strip_prefix("len"))
        .and_then(|n| n.parse::<usize>().ok())
        .map(|n| n.min(4096));
    if let Some(n) = target.filter(|&n| reason.len() + 5 < n) {
        reason.push_str(" pad=");
        // Numbered padding (each mark is its own offset) shows exactly where a bounce cuts
        // the text off. Every mark adds 5 bytes, so the loop ends.
        while reason.len() < n {
            reason.push_str(&format!("{:04}.", reason.len()));
        }
        reason.truncate(n);
    }
    reason
}

fn domain_of(address: &str) -> Option<&str> {
    address
        .rsplit_once('@')
        .map(|(_, d)| d.trim_end_matches('>'))
        .filter(|d| !d.is_empty())
}

/// Cron: weekly score compaction, and expiry of held mail and tokens (phase 3+).
#[event(scheduled)]
async fn scheduled(event: ScheduledEvent, _env: Env, _ctx: ScheduleContext) {
    worker::console_log!("filter: cron {} not implemented", event.cron());
}
