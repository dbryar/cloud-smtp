//! The 402 challenge: the structured reject reason and the held copy (option C).
//!
//! The challenge travels only in the SMTP reply to the sending server. The filter never
//! sends a payment request by email: a genuine ECONFRI request never arrives as a
//! message, so one that does is fraudulent. Design: `docs/design/concepts/challenge-flow/`.

use edge_mail_core::gate::MicroUsd;
use std::collections::HashMap;
use worker::{Env, Result};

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
pub fn reason(price: MicroUsd, token: &str, link: &str) -> String {
    format!(
        "ECONFRI 402 price={} USD token={token} pay={link}",
        price_str(price)
    )
}

/// Stores the held copy for option C. The cron deletes it after the hold TTL; an R2
/// lifecycle rule on `held/` is the 7-day backstop.
pub async fn hold(
    env: &Env,
    raw: &[u8],
    token: &str,
    from: &str,
    to: &str,
    price: MicroUsd,
    expires_at: u64,
) -> Result<String> {
    let key = format!("held/{token}.eml");
    let meta = HashMap::from([
        ("from".to_string(), from.to_string()),
        ("to".to_string(), to.to_string()),
        ("price_musd".to_string(), price.to_string()),
        ("expires_at".to_string(), expires_at.to_string()),
    ]);
    env.bucket("MESSAGES")?
        .put(&key, raw.to_vec())
        .custom_metadata(meta)
        .execute()
        .await?;
    Ok(key)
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
