//! The hand-off to the mail store: what the filter (and the pay Worker, for a paid
//! message) puts on the `edge-mail-deliver` queue for a domain in API mode, and the
//! message facts both work out the same way.
//!
//! The raw message is in R2 at `raw_key`. The store parses it itself, sends feedback under
//! `keys`, `message_id` and `rcpt`, and deletes the staged copy once it's ingested.
//! Design: `docs/design/concepts/delivery/README.md`.

use crate::auth::{self, AuthResults};
use crate::identity::Keys;
use mail_parser::Message;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// One queue message per accepted recipient.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Delivery {
    /// Always 1.
    pub v: u8,
    /// The envelope sender.
    pub from: String,
    /// The mailbox to deliver to: the alias target if the recipient was an alias, else
    /// the recipient as received, plus tag included (`dan+receipts@`).
    pub to: String,
    /// The recipient as received in `RCPT TO`, lowercased. Feedback events and the
    /// recipient's allow and block lists are keyed on this, not on `to`.
    pub rcpt: String,
    /// The Message-ID with its angle brackets, or `noid:<sha256 of the raw message>`.
    /// Feedback events must carry exactly this value.
    pub message_id: String,
    pub raw_size: u64,
    /// The staged raw message in the filter's bucket, under `stage/`.
    pub raw_key: String,
    /// Unix seconds.
    pub received_at: u64,
    /// The reputation keys to send feedback under. Already checked: the sender's domain
    /// is only included when the mail was signed by it.
    pub keys: Keys,
    /// Delivered after a paid 402 challenge rather than straight away.
    #[serde(default)]
    pub released: bool,
    /// The filter's gate score for this message (0 to 100), when it was scored. Absent for
    /// a paid release and when scoring failed. A store can use it to decide how carefully
    /// to show the message; a paid release is paid for, not trusted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    /// The filter's analysis, for display and debugging. Its shape isn't part of the
    /// contract; use the fields above.
    pub verdict: serde_json::Value,
}

/// The message's ID as the filter records it in reputation and feedback.
pub fn message_id(parsed: Option<&Message<'_>>, raw: &[u8]) -> String {
    parsed
        .and_then(|m| m.message_id())
        .map(|id| format!("<{id}>"))
        .unwrap_or_else(|| format!("noid:{}", hex::encode(Sha256::digest(raw))))
}

/// Most Message-IDs [`reply_ids`] returns.
const MAX_REPLY_IDS: usize = 50;

/// The Message-IDs a message replies to (In-Reply-To, then References, nearest first),
/// with angle brackets as [`message_id`] writes them, without repeats, at most 50.
/// Stops at the limit, so a message with a huge References header costs no more.
pub fn reply_ids(parsed: Option<&Message<'_>>) -> Vec<String> {
    let Some(m) = parsed else { return Vec::new() };
    let mut out: Vec<String> = Vec::new();
    let lists = [m.in_reply_to(), m.references()];
    for list in lists.into_iter().flatten() {
        for id in list.iter().rev() {
            if out.len() == MAX_REPLY_IDS {
                return out;
            }
            let id = format!("<{}>", id.trim_matches(['<', '>', ' ']));
            if id.len() > 2 && !out.contains(&id) {
                out.push(id);
            }
        }
    }
    out
}

/// The trusted authentication results: Cloudflare's own `Authentication-Results`, which
/// must be the topmost one.
pub fn trusted_auth(parsed: Option<&Message<'_>>) -> Option<AuthResults> {
    trusted_auth_from(parsed, &[auth::CLOUDFLARE_AUTHSERV_ID])
}

/// [`trusted_auth`] trusting the authserv-ids in `trusted`: a mail store passes its own id
/// for mail it delivered between its own accounts, and Cloudflare's for mail from the
/// filter. Only the topmost header is read, and only its `spf`, `dkim` and `dmarc` results.
pub fn trusted_auth_from(parsed: Option<&Message<'_>>, trusted: &[&str]) -> Option<AuthResults> {
    let values: Vec<String> = parsed
        .map(|m| {
            m.headers()
                .all("Authentication-Results")
                .map(|h| String::from_utf8_lossy(h.raw_value()).into_owned())
                .collect()
        })
        .unwrap_or_default();
    auth::parse_trusted_from(&values, trusted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mail_parser::MessageParser;

    #[test]
    fn reply_ids_come_nearest_first_without_repeats() {
        let raw = b"In-Reply-To: <b@x.org>\r\nReferences: <a@x.org> <b@x.org>\r\nSubject: re\r\n\r\nhi\r\n";
        let m = MessageParser::default().parse_headers(raw);
        assert_eq!(reply_ids(m.as_ref()), vec!["<b@x.org>", "<a@x.org>"]);
        let raw = b"Subject: new\r\n\r\nhi\r\n";
        let m = MessageParser::default().parse_headers(raw);
        assert!(reply_ids(m.as_ref()).is_empty());
    }

    #[test]
    fn message_id_has_brackets_or_falls_back_to_a_hash() {
        let raw = b"Message-ID: <abc@example.net>\r\nSubject: hi\r\n\r\nbody\r\n";
        let m = MessageParser::default().parse_headers(raw);
        assert_eq!(message_id(m.as_ref(), raw), "<abc@example.net>");

        let raw = b"Subject: hi\r\n\r\nbody\r\n";
        let m = MessageParser::default().parse_headers(raw);
        let id = message_id(m.as_ref(), raw);
        assert!(id.starts_with("noid:") && id.len() == 5 + 64, "{id}");
        assert_eq!(id, message_id(None, raw), "same with or without a parse");
    }

    #[test]
    fn delivery_uses_the_documented_field_names() {
        let d = Delivery {
            v: 1,
            from: "a@example.net".into(),
            to: "dan@example.org".into(),
            rcpt: "daniel@example.org".into(),
            message_id: "<abc@example.net>".into(),
            raw_size: 10,
            raw_key: "stage/1-x.eml".into(),
            received_at: 1,
            keys: Keys {
                sender: "a@example.net".into(),
                domain: Some("example.net".into()),
                composite: Some(("mta.example".into(), "example.net".into())),
                ip: Some("192.0.2.1".into()),
            },
            released: false,
            score: Some(72.5),
            verdict: serde_json::json!({}),
        };
        let v = serde_json::to_value(&d).unwrap();
        for k in [
            "v",
            "from",
            "to",
            "rcpt",
            "messageId",
            "rawSize",
            "rawKey",
            "receivedAt",
            "keys",
            "released",
            "verdict",
        ] {
            assert!(v.get(k).is_some(), "missing {k}");
        }
        assert_eq!(v["score"], 72.5);
        let back: Delivery = serde_json::from_value(v).unwrap();
        assert_eq!(back, d);
    }

    #[test]
    fn a_delivery_without_the_newer_fields_still_decodes() {
        let v = serde_json::json!({
            "v": 1, "from": "a@example.net", "to": "dan@example.org", "rcpt": "dan@example.org",
            "messageId": "<m@x>", "rawSize": 1, "rawKey": "stage/1-x.eml", "receivedAt": 1,
            "keys": {"sender": "a@example.net", "domain": null, "composite": null, "ip": null},
            "verdict": {}
        });
        let d: Delivery = serde_json::from_value(v).unwrap();
        assert_eq!((d.released, d.score), (false, None));
    }
}
