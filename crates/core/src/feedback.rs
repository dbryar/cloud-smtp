//! Feedback events: what happened to a message, sent to `FEEDBACK_QUEUE` and applied to
//! every reputation the sender touches (sender, sender domain, sending system with sender
//! domain, and client network).
//!
//! The filter produces pipeline outcomes. Recipient outcomes (read, replied, spam
//! reports, blocks) come later from the storage side with the same shape.

use crate::identity::Identity;
use crate::reputation::{self, DynamicsConfig, NEUTRAL, Outcome};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub v: u8,
    /// RFC 5322 Message-ID (or a stand-in when the message has none).
    pub message_id: String,
    pub recipient: String,
    pub outcome: Outcome,
    /// `pipeline`, `shadow` (the would-be verdict while a domain is in shadow mode), or
    /// `user`.
    pub source: String,
    pub sender: String,
    pub sender_domain: Option<String>,
    pub mta_domain: Option<String>,
    pub ip_key: Option<String>,
    /// Unix seconds.
    pub at: u64,
}

impl Event {
    pub fn new(
        message_id: &str,
        recipient: &str,
        outcome: Outcome,
        source: &str,
        id: &Identity,
        at: u64,
    ) -> Self {
        Self::with_keys(message_id, recipient, outcome, source, id.keys(), at)
    }

    /// An event for reputation keys already worked out, such as those a mail store reads
    /// from a [`crate::handoff::Delivery`].
    pub fn with_keys(
        message_id: &str,
        recipient: &str,
        outcome: Outcome,
        source: &str,
        keys: crate::identity::Keys,
        at: u64,
    ) -> Self {
        Self {
            v: 1,
            message_id: message_id.to_string(),
            recipient: recipient.trim().to_ascii_lowercase(),
            outcome,
            source: source.to_string(),
            sender: keys.sender,
            sender_domain: keys.domain,
            mta_domain: keys.composite.map(|(m, _)| m),
            ip_key: keys.ip,
            at,
        }
    }
}

/// A stored score and when it was last written (unix seconds).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stored {
    pub score: f64,
    pub updated_at: u64,
}

/// The score as of `now`, after drifting toward neutral since it was written.
pub fn effective(stored: Stored, now: u64, cfg: &DynamicsConfig) -> f64 {
    let days = now.saturating_sub(stored.updated_at) as f64 / 86_400.0;
    reputation::decay(stored.score, days, cfg)
}

/// The score to write after `outcome` at `now`, and the change it made.
/// An identity with no row starts at neutral.
pub fn next(
    stored: Option<Stored>,
    now: u64,
    outcome: Outcome,
    repeat_complaint: bool,
    cfg: &DynamicsConfig,
) -> (f64, f64) {
    let current = stored.map_or(NEUTRAL, |s| effective(s, now, cfg));
    let new = reputation::apply(current, outcome, repeat_complaint, cfg);
    (new, new - current)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 86_400;

    #[test]
    fn new_identity_starts_neutral() {
        let (s, d) = next(
            None,
            0,
            Outcome::Delivered,
            false,
            &DynamicsConfig::default(),
        );
        assert_eq!((s, d), (51.0, 1.0));
    }

    #[test]
    fn decay_applies_before_the_outcome() {
        let cfg = DynamicsConfig::default();
        let stored = Stored {
            score: 90.0,
            updated_at: 0,
        };
        assert!((effective(stored, 90 * DAY, &cfg) - 70.0).abs() < 1e-9);
        let (s, d) = next(Some(stored), 90 * DAY, Outcome::Delivered, false, &cfg);
        assert!((s - 71.0).abs() < 1e-9);
        assert!((d - 1.0).abs() < 1e-9);
    }

    #[test]
    fn bad_actors_do_not_drift_up() {
        let cfg = DynamicsConfig::default();
        let stored = Stored {
            score: 10.0,
            updated_at: 0,
        };
        assert_eq!(effective(stored, 365 * DAY, &cfg), 10.0);
    }

    #[test]
    fn repeat_complaint_changes_nothing() {
        let cfg = DynamicsConfig::default();
        let (s, d) = next(None, 0, Outcome::UserSpam, true, &cfg);
        assert_eq!((s, d), (50.0, 0.0));
        let (s, _) = next(None, 0, Outcome::UserSpam, false, &cfg);
        assert_eq!(s, 25.0);
    }

    #[test]
    fn event_shape() {
        let id = Identity {
            sender: "a@example.com".into(),
            sender_domain: Some("example.com".into()),
            mta_domain: None,
            ip_key: Some("192.0.2.1".into()),
            domain_signed: true,
            return_path_signed: true,
        };
        let e = Event::new(
            "<m@x>",
            "Bob@Example.org",
            Outcome::Filtered,
            "shadow",
            &id,
            7,
        );
        let j = serde_json::to_value(&e).unwrap();
        assert_eq!(j["recipient"], "bob@example.org");
        assert_eq!(j["outcome"], "filtered");
        assert_eq!(serde_json::from_value::<Event>(j).unwrap(), e);
    }
}
