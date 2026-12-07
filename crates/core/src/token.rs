//! Token state held by the `Token` Durable Object, one per token (draft section 7).
//!
//! A token names a (MTA domain, sender, recipient) tuple, not a message, so several
//! challenged messages can wait under one token. One payment covers them all: the price
//! is the sum of their prices, and paying releases every one. A released message is
//! remembered by its Message-ID hash, so a resend of it is accepted and dropped rather
//! than held or delivered twice.
//!
//! Pure logic: the Durable Object stores [`State`] and applies these transitions.

use crate::gate::MicroUsd;
use serde::{Deserialize, Serialize};

/// A held message is offered for payment only while at least this long remains before
/// its expiry, so the 15-minute expiry cron can't delete a copy someone just paid for.
pub const EXPIRY_MARGIN_SECS: u64 = 15 * 60;
/// A settlement not finished within this time is presumed failed, and the token reopens.
pub const SETTLE_TIMEOUT_SECS: u64 = 120;
/// Released Message-ID hashes remembered for deduplication.
pub const MAX_RELEASED: usize = 200;
/// Payments remembered per token.
pub const MAX_PAYMENTS: usize = 20;
/// The direct (person-paid) path refuses totals above this (draft 6.2.2): 1 USD.
pub const DIRECT_CAP_MUSD: MicroUsd = 1_000_000;

/// One challenged message waiting for payment. `id` is the hash of its Message-ID and
/// names the held copy, `held/<token>/<id>.eml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    pub id: String,
    pub price_musd: MicroUsd,
    pub received_at: u64,
    pub expires_at: u64,
    /// Full lowercase hex SHA-256 of the Message-ID, the `mid` of a signed payment
    /// request. Empty for holds made before it was recorded.
    #[serde(default)]
    pub mid: String,
    /// Why the message was challenged; the payment page words itself from it.
    #[serde(default)]
    pub reason: ChallengeReason,
}

/// Why a message was challenged rather than delivered.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChallengeReason {
    /// The sender's reputation is below the gate threshold. Unknown senders start at the
    /// threshold, so this is history (or weak authentication), never newness.
    #[default]
    Reputation,
    /// An unknown sender past the first-contact allowance (draft "First-Contact
    /// Allowance"), charged the base price. Not issued until the allowance is built.
    FirstContactVolume,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Payment {
    pub amount_musd: MicroUsd,
    pub tx: String,
    pub payer: String,
    pub network: String,
    pub at: u64,
    pub released: Vec<String>,
}

/// What the filter tells the Durable Object when it holds a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HoldRequest {
    pub mta_domain: String,
    pub mail_from: String,
    pub rcpt_to: String,
    pub held: Held,
    /// A fresh code verifier, used if the token doesn't have one yet. Empty when the
    /// receiver doesn't sign its payment requests.
    #[serde(default)]
    pub verifier: String,
    /// The published `max`: a hold that would take the quote above it is refused.
    #[serde(default)]
    pub max_musd: Option<MicroUsd>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum HoldResult {
    /// Already released once (a resend): accept it and drop it.
    Duplicate,
    /// Held. The 402 asks for `total_musd`, which covers all `count` waiting messages.
    /// `challenge` is the code challenge for the reply's `c=`, when the receiver signs.
    Held {
        total_musd: MicroUsd,
        count: usize,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        challenge: Option<String>,
    },
    /// Not held: the quote would exceed the published `max`. Reject without a challenge.
    OverMax,
}

/// A settlement in progress: when it started and exactly which messages it pays for.
/// The set is fixed when the payer is quoted, so a message held during settlement waits
/// for the next quote, and a paid message is released even if it nears expiry meanwhile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settling {
    pub since: u64,
    pub ids: Vec<String>,
}

/// Stored by the `Token` Durable Object. Every field has a default, so state written by
/// an older version still loads after a field is added.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub mta_domain: String,
    pub mail_from: String,
    pub rcpt_to: String,
    pub held: Vec<Held>,
    pub released: Vec<String>,
    pub payments: Vec<Payment>,
    /// Set while a payment is being settled, so a second payment can't start.
    pub settling: Option<Settling>,
    /// The code verifier for this token's challenges. Every reply for the token carries
    /// the same `c=`, and the signed request carries this. Empty when not signing.
    pub verifier: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum SettleError {
    NothingPending,
    /// Another payment is being settled.
    Busy,
    /// The price changed (another message was held) since the payer was quoted.
    AmountChanged {
        total_musd: MicroUsd,
    },
}

impl State {
    /// Messages that can still be paid for.
    pub fn payable(&self, now: u64) -> impl Iterator<Item = &Held> {
        self.held
            .iter()
            .filter(move |h| h.expires_at > now + EXPIRY_MARGIN_SECS)
    }

    pub fn total(&self, now: u64) -> MicroUsd {
        self.payable(now).map(|h| h.price_musd).sum()
    }

    pub fn holds(&self, now: u64) -> HoldResult {
        HoldResult::Held {
            total_musd: self.total(now),
            count: self.payable(now).count(),
            challenge: (!self.verifier.is_empty())
                .then(|| crate::payreq::code_challenge(&self.verifier)),
        }
    }

    pub fn hold(&mut self, req: HoldRequest, now: u64) -> HoldResult {
        if self.released.contains(&req.held.id) {
            return HoldResult::Duplicate;
        }
        if self.mta_domain.is_empty() {
            self.mta_domain = req.mta_domain;
            self.mail_from = req.mail_from;
            self.rcpt_to = req.rcpt_to;
        }
        // Drop copies that expired (the cron has deleted or will delete them).
        self.held.retain(|h| h.expires_at > now);
        // A redelivery of a message still waiting keeps its first hold.
        if !self.held.iter().any(|h| h.id == req.held.id) {
            if req
                .max_musd
                .is_some_and(|max| self.total(now) + req.held.price_musd > max)
            {
                return HoldResult::OverMax;
            }
            self.held.push(req.held);
        }
        if self.verifier.is_empty() {
            self.verifier = req.verifier;
        }
        self.holds(now)
    }

    fn settling(&self, now: u64) -> bool {
        self.settling
            .as_ref()
            .is_some_and(|s| now < s.since + SETTLE_TIMEOUT_SECS)
    }

    /// Withdraws a hold whose copy couldn't be stored. A message in a settlement in
    /// progress stays (its payer was quoted for it).
    pub fn unhold(&mut self, id: &str) {
        let quoted = self
            .settling
            .as_ref()
            .is_some_and(|s| s.ids.iter().any(|i| i == id));
        if !quoted {
            self.held.retain(|h| h.id != id);
        }
    }

    /// Starts a settlement for `amount`, which must equal the current total.
    pub fn begin_settle(&mut self, amount: MicroUsd, now: u64) -> Result<(), SettleError> {
        if self.settling(now) {
            return Err(SettleError::Busy);
        }
        let total = self.total(now);
        if total == 0 {
            return Err(SettleError::NothingPending);
        }
        if amount != total {
            return Err(SettleError::AmountChanged { total_musd: total });
        }
        self.settling = Some(Settling {
            since: now,
            ids: self.payable(now).map(|h| h.id.clone()).collect(),
        });
        Ok(())
    }

    /// Ends a settlement. On success exactly the messages quoted at `begin_settle` are
    /// moved to `released` and returned, for the caller to deliver; on failure the token
    /// reopens.
    pub fn end_settle(&mut self, paid: Option<Payment>, _now: u64) -> Vec<Held> {
        let quoted = self.settling.take().map(|s| s.ids).unwrap_or_default();
        let Some(mut payment) = paid else {
            return Vec::new();
        };
        let (go, stay): (Vec<Held>, Vec<Held>) =
            self.held.drain(..).partition(|h| quoted.contains(&h.id));
        self.held = stay;
        payment.released = go.iter().map(|h| h.id.clone()).collect();
        self.released.extend(payment.released.iter().cloned());
        let excess = self.released.len().saturating_sub(MAX_RELEASED);
        self.released.drain(..excess);
        self.payments.push(payment);
        let excess = self.payments.len().saturating_sub(MAX_PAYMENTS);
        self.payments.drain(..excess);
        go
    }

    /// When the Durable Object's storage can be deleted: a week after the last hold
    /// expires, which keeps deduplication alive while senders may still resend.
    pub fn cleanup_at(&self, now: u64) -> u64 {
        let last = self.held.iter().map(|h| h.expires_at).max().unwrap_or(now);
        last.max(now) + 7 * 86_400
    }
}

/// The id a held message is stored under: the first 32 hex digits of SHA-256(Message-ID).
pub fn message_key(message_id: &str) -> String {
    use sha2::{Digest, Sha256};
    let h = Sha256::digest(message_id.trim().as_bytes());
    hex::encode(&h[..16])
}

/// A token as it appears in a URL: 64 lowercase hex digits.
pub fn valid_token(t: &str) -> bool {
    t.len() == 64
        && t.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_000_000;

    fn req(id: &str, price: MicroUsd) -> HoldRequest {
        HoldRequest {
            mta_domain: "example.net".into(),
            mail_from: "a@example.net".into(),
            rcpt_to: "b@example.org".into(),
            held: Held {
                id: id.into(),
                price_musd: price,
                received_at: NOW,
                expires_at: NOW + 72 * 3600,
                mid: String::new(),
                reason: ChallengeReason::Reputation,
            },
            verifier: String::new(),
            max_musd: None,
        }
    }

    #[test]
    fn a_hold_past_max_is_refused_and_the_quote_stays() {
        let mut s = State::default();
        let mut r = req("m1", 600);
        r.max_musd = Some(1000);
        assert!(matches!(
            s.hold(r, NOW),
            HoldResult::Held {
                total_musd: 600,
                ..
            }
        ));
        let mut r = req("m2", 500);
        r.max_musd = Some(1000);
        assert_eq!(s.hold(r, NOW), HoldResult::OverMax);
        assert_eq!(s.total(NOW), 600);
    }

    #[test]
    fn the_first_verifier_is_kept_and_every_reply_gets_its_challenge() {
        let mut s = State::default();
        let mut r = req("m1", 100);
        r.verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".into();
        s.hold(r, NOW);
        let mut r = req("m2", 100);
        r.verifier = "another".into();
        let out = s.hold(r, NOW);
        assert_eq!(s.verifier, "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk");
        assert_eq!(
            out,
            HoldResult::Held {
                total_musd: 200,
                count: 2,
                challenge: Some("E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM".into()),
            }
        );
    }

    fn payment() -> Payment {
        Payment {
            amount_musd: 0,
            tx: "0xabc".into(),
            payer: "0x1".into(),
            network: "eip155:84532".into(),
            at: NOW,
            released: vec![],
        }
    }

    #[test]
    fn several_messages_share_one_payment() {
        let mut s = State::default();
        assert_eq!(
            s.hold(req("m1", 250), NOW),
            HoldResult::Held {
                total_musd: 250,
                count: 1,
                challenge: None,
            }
        );
        assert_eq!(
            s.hold(req("m2", 300), NOW),
            HoldResult::Held {
                total_musd: 550,
                count: 2,
                challenge: None,
            }
        );
        // A redelivery of m1 doesn't add to the price.
        assert_eq!(
            s.hold(req("m1", 250), NOW),
            HoldResult::Held {
                total_musd: 550,
                count: 2,
                challenge: None,
            }
        );
        assert_eq!(s.begin_settle(550, NOW), Ok(()));
        let go = s.end_settle(Some(payment()), NOW);
        assert_eq!(go.len(), 2);
        assert!(s.held.is_empty());
        assert_eq!(s.payments[0].released, vec!["m1", "m2"]);
    }

    #[test]
    fn released_message_is_a_duplicate() {
        let mut s = State::default();
        s.hold(req("m1", 250), NOW);
        s.begin_settle(250, NOW).unwrap();
        s.end_settle(Some(payment()), NOW);
        assert_eq!(s.hold(req("m1", 250), NOW), HoldResult::Duplicate);
        // A new message from the same sender starts a new payment.
        assert_eq!(
            s.hold(req("m2", 250), NOW),
            HoldResult::Held {
                total_musd: 250,
                count: 1,
                challenge: None,
            }
        );
    }

    #[test]
    fn amount_must_match_current_total() {
        let mut s = State::default();
        s.hold(req("m1", 250), NOW);
        s.hold(req("m2", 300), NOW);
        assert_eq!(
            s.begin_settle(250, NOW),
            Err(SettleError::AmountChanged { total_musd: 550 })
        );
        assert_eq!(
            State::default().begin_settle(1, NOW),
            Err(SettleError::NothingPending)
        );
    }

    #[test]
    fn one_settlement_at_a_time_until_timeout() {
        let mut s = State::default();
        s.hold(req("m1", 250), NOW);
        s.begin_settle(250, NOW).unwrap();
        assert_eq!(s.begin_settle(250, NOW + 1), Err(SettleError::Busy));
        // A crashed settlement doesn't lock the token forever.
        assert_eq!(s.begin_settle(250, NOW + SETTLE_TIMEOUT_SECS), Ok(()));
    }

    #[test]
    fn failed_settlement_reopens() {
        let mut s = State::default();
        s.hold(req("m1", 250), NOW);
        s.begin_settle(250, NOW).unwrap();
        assert!(s.end_settle(None, NOW).is_empty());
        assert_eq!(s.held.len(), 1);
        assert_eq!(s.begin_settle(250, NOW), Ok(()));
    }

    #[test]
    fn only_the_quoted_set_is_released() {
        let mut s = State::default();
        s.hold(req("m1", 250), NOW);
        s.begin_settle(250, NOW).unwrap();
        // Held while the payment settles: not paid for, so it waits for the next quote.
        assert_eq!(
            s.hold(req("m2", 300), NOW + 1),
            HoldResult::Held {
                total_musd: 550,
                count: 2,
                challenge: None,
            }
        );
        let go = s.end_settle(Some(payment()), NOW + 2);
        assert_eq!(
            go.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(),
            vec!["m1"]
        );
        assert_eq!(s.total(NOW + 2), 300);
    }

    #[test]
    fn a_quoted_message_is_released_even_if_it_nears_expiry() {
        let mut s = State::default();
        let mut r = req("m1", 250);
        r.held.expires_at = NOW + EXPIRY_MARGIN_SECS + 60;
        s.hold(r, NOW);
        s.begin_settle(250, NOW).unwrap();
        let go = s.end_settle(Some(payment()), NOW + 120);
        assert_eq!(go.len(), 1);
    }

    #[test]
    fn unhold_keeps_a_quoted_message() {
        let mut s = State::default();
        s.hold(req("m1", 250), NOW);
        s.hold(req("m2", 250), NOW);
        s.unhold("m2");
        assert_eq!(s.held.len(), 1);
        s.begin_settle(250, NOW).unwrap();
        s.unhold("m1");
        assert_eq!(s.held.len(), 1, "quoted for an ongoing payment");
    }

    #[test]
    fn old_state_without_new_fields_loads() {
        let old = r#"{"mta_domain":"x","mail_from":"a","rcpt_to":"b","held":[],"released":["m1"],"payments":[],"settling_since":null}"#;
        let s: State = serde_json::from_str(old).unwrap();
        assert_eq!(s.released, vec!["m1"]);
        assert!(s.settling.is_none());
    }

    #[test]
    fn nearly_expired_messages_are_not_payable() {
        let mut s = State::default();
        let mut r = req("m1", 250);
        r.held.expires_at = NOW + EXPIRY_MARGIN_SECS;
        s.hold(r, NOW);
        assert_eq!(s.total(NOW), 0);
        assert_eq!(s.begin_settle(250, NOW), Err(SettleError::NothingPending));
    }

    #[test]
    fn released_list_is_bounded() {
        let mut s = State::default();
        for i in 0..(MAX_RELEASED + 5) {
            s.hold(req(&format!("m{i}"), 1), NOW);
            s.begin_settle(1, NOW).unwrap();
            s.end_settle(Some(payment()), NOW);
        }
        assert_eq!(s.released.len(), MAX_RELEASED);
        assert_eq!(s.payments.len(), MAX_PAYMENTS);
        assert_eq!(
            s.hold(req("m0", 1), NOW),
            HoldResult::Held {
                total_musd: 1,
                count: 1,
                challenge: None,
            }
        );
    }

    #[test]
    fn tokens_and_keys() {
        assert!(valid_token(&"a1".repeat(32)));
        assert!(!valid_token(&"A1".repeat(32)));
        assert!(!valid_token("abc"));
        assert_eq!(message_key("<x@y>").len(), 32);
        assert_eq!(message_key(" <x@y> "), message_key("<x@y>"));
    }
}
