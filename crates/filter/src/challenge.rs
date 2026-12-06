//! The 402 challenge: the structured reject reason (option C), the reply carrying the pay
//! link (option D), and the held copy. Design: `docs/design/concepts/challenge-flow/`.

use edge_mail_core::gate::MicroUsd;
use std::collections::HashMap;
use worker::{Date, EmailMessage, Env, ForwardableEmailMessage, Result};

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

/// Strips CR and LF so a value can't start a new header.
fn header_safe(v: &str) -> String {
    v.chars().filter(|c| *c != '\r' && *c != '\n').collect()
}

/// The reply for option D. Sent once per token; the sender's server keeps retrying the
/// original, which goes through as soon as the token is paid.
#[allow(clippy::too_many_arguments)]
pub async fn send_reply(
    message: &ForwardableEmailMessage,
    from_rcpt: &str,
    to_sender: &str,
    original_id: &str,
    price: MicroUsd,
    token: &str,
    link: &str,
) -> Result<()> {
    let domain = from_rcpt.rsplit_once('@').map_or("", |(_, d)| d);
    let id = format!(
        "<econfri-{}-{}@{domain}>",
        &token[..token.len().min(16)],
        Date::now().as_millis()
    );
    let date = worker::js_sys::Date::new_0().to_utc_string();
    let price = price_str(price);
    let original_id = header_safe(original_id);
    let raw = format!(
        "From: <{from}>\r\n\
         To: <{to}>\r\n\
         Subject: Payment needed to deliver your message\r\n\
         Date: {date}\r\n\
         Message-ID: {id}\r\n\
         In-Reply-To: {original_id}\r\n\
         References: {original_id}\r\n\
         Auto-Submitted: auto-replied\r\n\
         X-ECONFRI: 402 price={price} USD token={token} pay={link}\r\n\
         MIME-Version: 1.0\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\
         Content-Transfer-Encoding: 8bit\r\n\
         \r\n\
         Your message to {from} has not been delivered yet.\r\n\
         \r\n\
         This mailbox asks new or low-reputation senders for a small payment before it\r\n\
         accepts their mail. The price for this message is {price} USD.\r\n\
         \r\n\
         Pay here: {link}\r\n\
         \r\n\
         Your mail server is holding the message and will keep retrying it. Once the\r\n\
         payment is made, the next retry is delivered; you don't need to send it again.\r\n\
         If you don't pay, your server will give up after its usual retry period.\r\n\
         \r\n\
         Payment doesn't buy reputation. Mail that recipients want raises your score,\r\n\
         and senders with a good score are never asked to pay.\r\n\
         \r\n\
         ECONFRI 402 price={price} USD token={token}\r\n",
        from = header_safe(from_rcpt),
        to = header_safe(to_sender),
        link = header_safe(link),
    );
    let reply = EmailMessage::new(from_rcpt, to_sender, &raw)
        .map_err(|e| worker::Error::RustError(format!("reply build: {e:?}")))?;
    message
        .reply(&reply)
        .await
        .map_err(|e| worker::Error::RustError(format!("reply send: {e:?}")))?;
    Ok(())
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
