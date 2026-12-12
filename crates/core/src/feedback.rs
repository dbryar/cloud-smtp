//! Feedback events: what happened to a message, sent to `FEEDBACK_QUEUE` and applied to
//! every reputation the sender touches (sender, sender domain, sending system with sender
//! domain, and client network).
//!
//! The filter produces pipeline outcomes. Recipient outcomes (read, replied, spam
//! reports, blocks) come later from the storage side with the same shape.

use crate::identity::Identity;
use crate::reputation::{self, DynamicsConfig, NEUTRAL, Outcome};
use serde::{Deserialize, Serialize};

/// The `source` values an event can carry.
pub mod source {
    /// The filter's own verdict.
    pub const PIPELINE: &str = "pipeline";
    /// The verdict a domain in shadow mode would have got.
    pub const SHADOW: &str = "shadow";
    /// A person, through their mail store.
    pub const USER: &str = "user";
    /// An agent acting in a mailbox. Weighted and capped ([`super::next_for`]).
    pub const AGENT: &str = "agent";
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub v: u8,
    /// RFC 5322 Message-ID (or a stand-in when the message has none).
    pub message_id: String,
    pub recipient: String,
    pub outcome: Outcome,
    /// One of the [`source`] values: `pipeline`, `shadow` (the would-be verdict while a
    /// domain is in shadow mode), `user` or `agent`.
    pub source: String,
    pub sender: String,
    pub sender_domain: Option<String>,
    pub mta_domain: Option<String>,
    pub ip_key: Option<String>,
    /// Unix seconds.
    pub at: u64,
    /// The mail store's tenant for the recipient, when a store sent the event. Positive
    /// reports are capped per tenant and sender domain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant: Option<String>,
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
            tenant: None,
        }
    }

    /// The same event, attributed to a mail store tenant.
    pub fn for_tenant(mut self, tenant: &str) -> Self {
        self.tenant = Some(tenant.to_string());
        self
    }

    /// The store's report that `recipient` (its user) wrote to `correspondent` in the
    /// message `message_id`. It establishes a correspondence and never moves a score.
    pub fn contacted(
        message_id: &str,
        recipient: &str,
        correspondent: &str,
        source: &str,
        at: u64,
    ) -> Self {
        let correspondent = correspondent.trim().to_ascii_lowercase();
        Self {
            v: 1,
            message_id: message_id.to_string(),
            recipient: recipient.trim().to_ascii_lowercase(),
            outcome: Outcome::Contacted,
            source: source.to_string(),
            sender_domain: None,
            sender: correspondent,
            mta_domain: None,
            ip_key: None,
            at,
            tenant: None,
        }
    }

    /// The store's report that `recipient` answered `correspondent` in `message_id`
    /// automatically (an agent's answer to their mail). The correspondent may reply in that
    /// thread unchallenged, but no correspondence is established.
    pub fn answered(
        message_id: &str,
        recipient: &str,
        correspondent: &str,
        source: &str,
        at: u64,
    ) -> Self {
        Self {
            outcome: Outcome::Answered,
            ..Self::contacted(message_id, recipient, correspondent, source, at)
        }
    }

    /// The store's report that `recipient` was erased or given to someone else: cloud-smtp
    /// forgets the recipient's correspondents and feedback. `message_id` is a stand-in,
    /// `forget:<recipient>`, and `sender` is empty.
    pub fn forgotten(recipient: &str, source: &str, at: u64) -> Self {
        let recipient = recipient.trim().to_ascii_lowercase();
        Self {
            v: 1,
            message_id: format!("forget:{recipient}"),
            recipient,
            outcome: Outcome::Forgotten,
            source: source.to_string(),
            sender: String::new(),
            sender_domain: None,
            mta_domain: None,
            ip_key: None,
            at,
            tenant: None,
        }
    }

    /// Whether the sender is in the recipient's own domain: a store's report about its own
    /// users' mail never moves that domain's reputation.
    pub fn is_own_domain(&self) -> bool {
        let rcpt_domain = self.recipient.rsplit_once('@').map(|(_, d)| d);
        matches!((rcpt_domain, self.sender_domain.as_deref()), (Some(r), Some(s)) if r == s)
    }
}

/// The mailbox an address delivers to, as correspondence is keyed: lowercased, with any
/// plus tag removed (`Dan+Shop@Example.org` is `dan@example.org`).
pub fn base_address(addr: &str) -> String {
    let addr = addr.trim().to_ascii_lowercase();
    match addr.rsplit_once('@') {
        Some((local, domain)) => {
            let base = local.split('+').next().unwrap_or(local);
            format!("{base}@{domain}")
        }
        None => addr,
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

/// [`next`] for an event from `source`: an agent's report carries `agent_weight` of the
/// change, capped at `agent_max_change` either way, and a positive change is limited to
/// `gain_room`, what is left of the tenant's daily gain cap for this sender domain (`None`
/// when no cap applies).
pub fn next_for(
    stored: Option<Stored>,
    now: u64,
    outcome: Outcome,
    repeat_complaint: bool,
    source: &str,
    gain_room: Option<f64>,
    cfg: &DynamicsConfig,
) -> (f64, f64) {
    let current = stored.map_or(NEUTRAL, |s| effective(s, now, cfg));
    let (_, mut d) = next(stored, now, outcome, repeat_complaint, cfg);
    if source == source::AGENT {
        let cap = cfg.agent_max_change.abs();
        d = (d * cfg.agent_weight).clamp(-cap, cap);
    }
    if let Some(room) = gain_room
        && d > 0.0
    {
        d = d.min(room.max(0.0));
    }
    let new = reputation::clamp(current + d);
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
    fn agent_reports_are_weighted_and_capped() {
        let cfg = DynamicsConfig::default();
        let (_, person) = next_for(None, 0, Outcome::UserSpam, false, source::USER, None, &cfg);
        let (_, agent) = next_for(None, 0, Outcome::UserSpam, false, source::AGENT, None, &cfg);
        assert_eq!(person, -25.0);
        assert_eq!(agent, -2.0, "a quarter of -25 is capped at -2");
        let (_, agent) = next_for(None, 0, Outcome::Replied, false, source::AGENT, None, &cfg);
        assert_eq!(agent, 0.75);
    }

    #[test]
    fn tenant_cap_limits_only_positive_changes() {
        let cfg = DynamicsConfig::default();
        let (_, d) = next_for(
            None,
            0,
            Outcome::Replied,
            false,
            source::USER,
            Some(0.0),
            &cfg,
        );
        assert_eq!(d, 0.0);
        let (_, d) = next_for(
            None,
            0,
            Outcome::Replied,
            false,
            source::USER,
            Some(1.5),
            &cfg,
        );
        assert_eq!(d, 1.5, "a reply's gain is cut to what is left of the cap");
        let (_, d) = next_for(
            None,
            0,
            Outcome::UserSpam,
            false,
            source::USER,
            Some(0.0),
            &cfg,
        );
        assert_eq!(d, -25.0);
    }

    #[test]
    fn answered_lets_a_thread_reply_through_without_a_correspondence() {
        let e = Event::answered(
            "<ans@example.org>",
            "Bot@Example.org",
            "Ann@Example.net",
            source::AGENT,
            9,
        );
        assert_eq!(e.outcome, Outcome::Answered);
        assert_eq!(
            (e.recipient.as_str(), e.sender.as_str()),
            ("bot@example.org", "ann@example.net")
        );
        assert!(!e.outcome.establishes_correspondence());
        assert!(!e.outcome.moves_score());
        assert_eq!(serde_json::to_value(&e).unwrap()["outcome"], "answered");
    }

    #[test]
    fn base_address_drops_the_plus_tag() {
        assert_eq!(base_address(" Dan+Shop@Example.org "), "dan@example.org");
        assert_eq!(base_address("dan@example.org"), "dan@example.org");
        assert_eq!(base_address("no-at-sign"), "no-at-sign");
    }

    #[test]
    fn forgotten_names_only_the_recipient() {
        let e = Event::forgotten(" Dan@Example.org ", source::USER, 9);
        assert_eq!(e.recipient, "dan@example.org");
        assert_eq!(e.message_id, "forget:dan@example.org");
        assert!(e.sender.is_empty());
        assert!(!e.outcome.moves_score());
        assert!(!e.outcome.establishes_correspondence());
        assert_eq!(serde_json::to_value(&e).unwrap()["outcome"], "forgotten");
        let (s, d) = next(
            None,
            0,
            Outcome::Forgotten,
            false,
            &DynamicsConfig::default(),
        );
        assert_eq!((s, d), (50.0, 0.0));
    }

    #[test]
    fn contacted_never_moves_a_score() {
        let cfg = DynamicsConfig::default();
        let (s, d) = next(None, 0, Outcome::Contacted, false, &cfg);
        assert_eq!((s, d), (50.0, 0.0));
        let e = Event::contacted(
            "<out@example.org>",
            "Dan@Example.org",
            "Ann@Example.net",
            "user",
            9,
        );
        assert_eq!(
            (e.recipient.as_str(), e.sender.as_str()),
            ("dan@example.org", "ann@example.net")
        );
        assert!(e.outcome.establishes_correspondence());
        let j = serde_json::to_value(&e).unwrap();
        assert_eq!(j["outcome"], "contacted");
        assert!(j.get("tenant").is_none(), "absent until set");
        let e = e.for_tenant("t1");
        assert_eq!(serde_json::to_value(&e).unwrap()["tenant"], "t1");
    }

    #[test]
    fn old_events_without_tenant_still_decode() {
        let j = serde_json::json!({
            "v": 1, "message_id": "<m@x>", "recipient": "b@example.org", "outcome": "replied",
            "source": "user", "sender": "a@example.net", "sender_domain": "example.net",
            "mta_domain": null, "ip_key": null, "at": 1
        });
        let e: Event = serde_json::from_value(j).unwrap();
        assert_eq!(e.tenant, None);
        assert!(!e.is_own_domain());
    }

    #[test]
    fn own_domain_is_detected() {
        let id = Identity {
            sender: "a@example.org".into(),
            sender_domain: Some("example.org".into()),
            mta_domain: None,
            ip_key: None,
            domain_signed: true,
            return_path_signed: true,
        };
        assert!(
            Event::new("<m>", "b@example.org", Outcome::Replied, "user", &id, 1).is_own_domain()
        );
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
