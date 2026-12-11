//! Releases paid, held messages (consumer of `edge-mail-release`).
//!
//! The filter can only forward while it is receiving a message, so a released copy is
//! sent again: by `send_email` to the domain's verified destination (forward mode), or
//! staged for the storage API (API mode), as the filter would have done. The held copy's
//! R2 metadata, written by the filter, says which and where.

use edge_mail_core::handoff::{self, Delivery};
use edge_mail_core::identity::Identity;
use edge_mail_core::release;
use mail_parser::MessageParser;
use serde::{Deserialize, Serialize};
use worker::{Env, Result, web_sys};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Job {
    pub token: String,
    pub id: String,
}

pub fn held_key(token: &str, id: &str) -> String {
    format!("held/{token}/{id}.eml")
}

/// Marks a message as sent, so a repeated job knows the missing copy was released, not
/// lost. R2 lifecycle removes markers under `released/` after 30 days.
pub fn released_key(token: &str, id: &str) -> String {
    format!("released/{token}/{id}")
}

/// Delivers one held copy, marks it released, then deletes it. A missing copy is only
/// fine when the marker says an earlier attempt sent it; otherwise it's an error, so the
/// job is retried rather than a paid message silently dropped (Round 6, R6-02).
pub async fn run(env: &Env, job: &Job) -> Result<String> {
    let bucket = env.bucket("MESSAGES")?;
    let key = held_key(&job.token, &job.id);
    let marker = released_key(&job.token, &job.id);
    let Some(obj) = bucket.get(&key).execute().await? else {
        if bucket.head(&marker).await?.is_some() {
            return Ok(format!("{key} already released"));
        }
        return Err(worker::Error::RustError(format!(
            "{key} missing and not released: retrying"
        )));
    };
    let meta = obj.custom_metadata()?;
    let field = |k: &str| meta.get(k).cloned().unwrap_or_default();
    let raw = obj
        .body()
        .ok_or_else(|| worker::Error::RustError(format!("{key} has no body")))?
        .bytes()
        .await?;
    let rcpt_domain = field("rcpt_domain");
    let deliver_to = field("deliver_to");
    let done = match field("deliver_mode").as_str() {
        "forward" => {
            let released_from = format!("released@{rcpt_domain}");
            let out = release::rewrite(&raw, &released_from, &rcpt_domain, &job.token);
            send(env, &released_from, &deliver_to, out).await?;
            format!("released {key} to {deliver_to}")
        }
        "api" => {
            // The store gets the original message, not the copy rewritten for
            // `send_email`, so it keeps the sender's From, DKIM and authentication results.
            let parsed = MessageParser::default().parse_headers(&raw);
            let from = field("from");
            let rcpt = field("to");
            let id = Identity::from_message(&from, handoff::trusted_auth(parsed.as_ref()).as_ref());
            // A copy held before `deliver_to` named the mailbox in API mode holds the
            // store's name instead: deliver it to the recipient as received.
            let to = if deliver_to.contains('@') {
                deliver_to
            } else {
                rcpt.clone()
            };
            let staged = format!("stage/released-{}-{}.eml", &job.token[..16], job.id);
            bucket.put(&staged, raw.clone()).execute().await?;
            let body = Delivery {
                v: 1,
                message_id: handoff::message_id(parsed.as_ref(), &raw),
                from,
                to,
                rcpt,
                raw_size: raw.len() as u64,
                raw_key: staged.clone(),
                received_at: worker::Date::now().as_millis() / 1000,
                keys: id.keys(),
                released: true,
                score: None,
                verdict: serde_json::json!({ "action": "accept", "released": true, "token": job.token }),
            };
            env.queue("DELIVER_QUEUE")?.send(body).await?;
            format!("staged {staged}")
        }
        other => {
            return Err(worker::Error::RustError(format!(
                "{key}: unknown deliver_mode {other:?}"
            )));
        }
    };
    bucket.put(&marker, Vec::<u8>::new()).execute().await?;
    bucket.delete(&key).await?;
    Ok(done)
}

async fn send(env: &Env, from: &str, to: &str, mut raw: Vec<u8>) -> Result<()> {
    // EmailMessage takes a string or a stream; a stream keeps 8-bit bodies intact.
    let stream = web_sys::Response::new_with_opt_u8_array(Some(&mut raw))?
        .body()
        .ok_or_else(|| worker::Error::RustError("empty release body".into()))?;
    let msg = worker::EmailMessage::new_with_readable_stream(from, to, &stream)
        .map_err(|e| worker::Error::RustError(format!("EmailMessage: {e:?}")))?;
    env.send_email("RELEASE_MAIL")?
        .send(&msg)
        .await
        .map_err(|e| worker::Error::RustError(format!("send_email: {e:?}")))?;
    Ok(())
}
