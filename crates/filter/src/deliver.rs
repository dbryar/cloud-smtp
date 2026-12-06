//! Delivery once a message is accepted: forward as an MTA, or stage it for an API.
//! Design: `docs/design/concepts/delivery/README.md`.

use crate::store::{Directory, Domain};
use worker::{Date, Env, ForwardableEmailMessage, Headers, Result};

/// `X-` headers recording the verdict, added on the forward path.
pub type VerdictHeaders = Vec<(&'static str, String)>;

pub async fn deliver(
    message: &ForwardableEmailMessage,
    env: &Env,
    domain: &Domain,
    dir: &Directory,
    raw: &[u8],
    headers: &VerdictHeaders,
    verdict: &serde_json::Value,
) -> Result<String> {
    match domain.delivery_mode.as_str() {
        "forward" => forward(message, domain, &dir.resolved, dir.via_alias, headers).await,
        "api" => stage(message, env, &dir.resolved, raw, verdict).await,
        other => Err(worker::Error::RustError(format!(
            "domain {} has unknown delivery mode {other}",
            domain.name
        ))),
    }
}

/// Where forward mode sends mail for `resolved`. An alias names its destination outright;
/// anything else goes through the domain's template (`{local}`, `{domain}`), which may
/// also be a fixed catch-all address.
pub fn destination(domain: &Domain, resolved: &str, via_alias: bool) -> String {
    if via_alias {
        return resolved.to_string();
    }
    let (local, dom) = resolved.rsplit_once('@').unwrap_or((resolved, ""));
    domain
        .delivery_target
        .replace("{local}", local)
        .replace("{domain}", dom)
}

/// Forwards to the domain's verified destination. `forward()` doesn't retry a downstream
/// 4xx, so a failure is returned as an error and the caller throws (the sender retries).
async fn forward(
    message: &ForwardableEmailMessage,
    domain: &Domain,
    resolved: &str,
    via_alias: bool,
    headers: &VerdictHeaders,
) -> Result<String> {
    let dest = destination(domain, resolved, via_alias);
    let h = Headers::new();
    for (name, value) in headers {
        let clean: String = value.chars().filter(|c| !c.is_control()).collect();
        h.set(name, &clean)?;
    }
    message
        .forward_with_headers(&dest, &h.0)
        .await
        .map_err(|e| worker::Error::RustError(format!("forward failed: {e:?}")))?;
    Ok(format!("forwarded to {dest}"))
}

/// Writes the raw message to R2 `stage/` and queues the API message. The consumer that
/// calls the storage API belongs to the storage project.
async fn stage(
    message: &ForwardableEmailMessage,
    env: &Env,
    resolved: &str,
    raw: &[u8],
    verdict: &serde_json::Value,
) -> Result<String> {
    let now = Date::now().as_millis();
    let key = format!(
        "stage/{now}-{}.eml",
        verdict["token"]
            .as_str()
            .map_or("x", |t| &t[..t.len().min(16)])
    );
    env.bucket("MESSAGES")?
        .put(&key, raw.to_vec())
        .execute()
        .await?;
    let body = serde_json::json!({
        "v": 1,
        "from": message.from(),
        "to": resolved,
        "rawSize": message.raw_size(),
        "rawKey": key,
        "receivedAt": now / 1000,
        "verdict": verdict,
    });
    env.queue("DELIVER_QUEUE")?.send(body).await?;
    Ok(format!("staged {key}"))
}
