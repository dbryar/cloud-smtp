//! Releases paid, held messages (consumer of `edge-mail-release`).
//!
//! The filter can only forward while it is receiving a message, so a released copy is
//! sent again: by `send_email` to the domain's verified destination (forward mode), or
//! staged for the storage API (API mode), as the filter would have done. The held copy's
//! R2 metadata, written by the filter, says which and where.

use edge_mail_core::release;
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

/// Delivers one held copy and deletes it. A copy that's already gone (released by an
/// earlier attempt, or expired) is not an error.
pub async fn run(env: &Env, job: &Job) -> Result<String> {
    let bucket = env.bucket("MESSAGES")?;
    let key = held_key(&job.token, &job.id);
    let Some(obj) = bucket.get(&key).execute().await? else {
        return Ok(format!("{key} already gone"));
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
    let released_from = format!("released@{rcpt_domain}");
    let out = release::rewrite(&raw, &released_from, &rcpt_domain, &job.token);

    let done = match field("deliver_mode").as_str() {
        "forward" => {
            send(env, &released_from, &deliver_to, out).await?;
            format!("released {key} to {deliver_to}")
        }
        "api" => {
            let staged = format!("stage/released-{}-{}.eml", &job.token[..16], job.id);
            bucket.put(&staged, out).execute().await?;
            let body = serde_json::json!({
                "v": 1,
                "from": field("from"),
                "to": deliver_to,
                "rawKey": staged,
                "receivedAt": worker::Date::now().as_millis() / 1000,
                "verdict": { "action": "accept", "released": true, "token": job.token },
            });
            env.queue("DELIVER_QUEUE")?.send(body).await?;
            format!("staged {staged}")
        }
        other => {
            return Err(worker::Error::RustError(format!(
                "{key}: unknown deliver_mode {other:?}"
            )));
        }
    };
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
