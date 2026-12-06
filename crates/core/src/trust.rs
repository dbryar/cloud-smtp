//! The trust score: one number from 0 to 100 that drives the 402 gate.
//!
//! Five weighted signals: the client IP's reputation, the sender domain's reputation,
//! authentication (SPF, DKIM, DMARC), the sender address's history, and the recipient's own
//! override. A recipient's block or allow short-circuits everything else. Spamhaus listings
//! zero the matching signal and cap the total below the gate, so a listed sender always pays
//! or is refused. With no history at all, a fully authenticated sender scores 62.5 and passes
//! free. Design: `docs/design/concepts/scoring-core/README.md`.

use crate::auth::AuthResults;
use crate::reputation::NEUTRAL;
use serde::{Deserialize, Serialize};

/// Signal weights and listing caps, read from the `config:v1` KV entry.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrustConfig {
    pub w_ip: f64,
    pub w_domain: f64,
    pub w_auth: f64,
    pub w_sender: f64,
    pub w_user: f64,
    /// Highest total for a sender whose IP or domain Spamhaus lists (below the gate).
    pub listed_cap: f64,
    /// Highest IP signal for an address on the Policy Block List (dynamic or end-user ranges).
    pub policy_ip_cap: f64,
}

impl Default for TrustConfig {
    fn default() -> Self {
        Self {
            w_ip: 0.20,
            w_domain: 0.25,
            w_auth: 0.25,
            w_sender: 0.20,
            w_user: 0.10,
            listed_cap: 45.0,
            policy_ip_cap: 30.0,
        }
    }
}

/// The recipient's own decision about this sender.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UserOverride {
    Allowed,
    Blocked,
}

/// What Spamhaus says about the client IP (ZEN).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IpListing {
    #[default]
    Clean,
    /// Policy Block List or AuthBL: not evidence of spam by itself.
    Policy,
    /// SBL, SBL-CSS or XBL: a spam source or compromised host.
    Listed,
    /// DROP: a hijacked or criminal netblock. Refused outright.
    Drop,
}

impl IpListing {
    /// From the Spamhaus HTTPS API return codes (`[1002, 1010, 1004]`; empty when `404`).
    pub fn from_codes(codes: &[u16]) -> Self {
        codes.iter().fold(Self::Clean, |worst, code| {
            let this = match code {
                1009 => Self::Drop,
                1002..=1004 => Self::Listed,
                1010 | 1011 | 1020 => Self::Policy,
                _ => Self::Clean,
            };
            worst.max(this)
        })
    }

    fn rank(self) -> u8 {
        self as u8
    }

    fn max(self, other: Self) -> Self {
        if other.rank() > self.rank() {
            other
        } else {
            self
        }
    }
}

/// What Spamhaus says about the sender domain (DBL).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DomainListing {
    #[default]
    Clean,
    /// A legitimate domain that has been abused (DBL 127.0.1.102–199).
    Abused,
    /// Low or bad reputation (DBL 127.0.1.2–99).
    Listed,
}

impl DomainListing {
    /// From the Spamhaus HTTPS API return codes (`[2002]`; empty when `404`).
    pub fn from_codes(codes: &[u16]) -> Self {
        if codes.iter().any(|c| (2002..=2099).contains(c)) {
            Self::Listed
        } else if codes.iter().any(|c| (2102..=2199).contains(c)) {
            Self::Abused
        } else {
            Self::Clean
        }
    }
}

/// Everything the scorer needs, already looked up and decayed by the caller.
#[derive(Debug, Clone, Default)]
pub struct TrustInputs<'a> {
    pub user_override: Option<UserOverride>,
    /// `ip_scores` for the client network; `None` when unseen.
    pub ip_score: Option<f64>,
    pub ip_listing: IpListing,
    /// `composite_scores` for (sending system, sender domain), the better identity.
    pub composite_score: Option<f64>,
    /// `domain_scores` for the sender domain, used when there is no composite score.
    pub domain_score: Option<f64>,
    pub domain_listing: DomainListing,
    /// `sender_scores` for the envelope sender.
    pub sender_score: Option<f64>,
    pub auth: Option<&'a AuthResults>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Blocked,
    Suspicious,
    Neutral,
    Trusted,
    Verified,
}

impl Level {
    pub fn of(score: f64) -> Self {
        match score {
            s if s >= 80.0 => Self::Verified,
            s if s >= 60.0 => Self::Trusted,
            s if s >= 40.0 => Self::Neutral,
            s if s >= 20.0 => Self::Suspicious,
            _ => Self::Blocked,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Signal {
    pub name: &'static str,
    pub weight: f64,
    pub value: f64,
}

/// The score with the signals behind it, for logs and the feedback trail.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TrustScore {
    pub score: f64,
    pub level: Level,
    pub signals: Vec<Signal>,
    /// Why the total was capped or forced, if it was.
    pub note: Option<&'static str>,
}

impl TrustScore {
    fn forced(score: f64, note: &'static str) -> Self {
        Self {
            score,
            level: Level::of(score),
            signals: Vec::new(),
            note: Some(note),
        }
    }
}

pub fn score(inputs: &TrustInputs<'_>, cfg: &TrustConfig) -> TrustScore {
    match inputs.user_override {
        Some(UserOverride::Blocked) => return TrustScore::forced(0.0, "blocked by recipient"),
        Some(UserOverride::Allowed) => return TrustScore::forced(100.0, "allowed by recipient"),
        None => {}
    }
    if inputs.ip_listing == IpListing::Drop {
        return TrustScore::forced(0.0, "client network on Spamhaus DROP");
    }

    let known = |s: Option<f64>| crate::reputation::clamp(s.unwrap_or(NEUTRAL));
    let ip = match inputs.ip_listing {
        IpListing::Listed => 0.0,
        IpListing::Policy => known(inputs.ip_score).min(cfg.policy_ip_cap),
        _ => known(inputs.ip_score),
    };
    let domain = match inputs.domain_listing {
        DomainListing::Listed => 0.0,
        DomainListing::Abused => known(inputs.composite_score.or(inputs.domain_score)).min(30.0),
        DomainListing::Clean => known(inputs.composite_score.or(inputs.domain_score)),
    };
    let signals = vec![
        Signal {
            name: "ip",
            weight: cfg.w_ip,
            value: ip,
        },
        Signal {
            name: "domain",
            weight: cfg.w_domain,
            value: domain,
        },
        Signal {
            name: "auth",
            weight: cfg.w_auth,
            value: auth_value(inputs.auth),
        },
        Signal {
            name: "sender",
            weight: cfg.w_sender,
            value: known(inputs.sender_score),
        },
        Signal {
            name: "user",
            weight: cfg.w_user,
            value: NEUTRAL,
        },
    ];
    let mut total: f64 = signals.iter().map(|s| s.weight * s.value).sum();
    let mut note = None;
    let listed =
        inputs.ip_listing == IpListing::Listed || inputs.domain_listing == DomainListing::Listed;
    if listed && total > cfg.listed_cap {
        total = cfg.listed_cap;
        note = Some("capped: listed by Spamhaus");
    }
    let total = crate::reputation::clamp(total);
    TrustScore {
        score: total,
        level: Level::of(total),
        signals,
        note,
    }
}

/// SPF 33 + DKIM 33 + DMARC 34 for each that passed.
fn auth_value(auth: Option<&AuthResults>) -> f64 {
    let Some(a) = auth else { return 0.0 };
    let pass = |r: &Option<String>| r.as_deref() == Some("pass");
    [
        (pass(&a.spf), 33.0),
        (pass(&a.dkim), 33.0),
        (pass(&a.dmarc), 34.0),
    ]
    .iter()
    .filter(|(p, _)| *p)
    .map(|(_, v)| v)
    .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auth(spf: &str, dkim: &str, dmarc: &str) -> AuthResults {
        AuthResults {
            spf: Some(spf.into()),
            dkim: Some(dkim.into()),
            dmarc: Some(dmarc.into()),
            ..Default::default()
        }
    }

    fn new_sender(a: &AuthResults) -> f64 {
        score(
            &TrustInputs {
                auth: Some(a),
                ..Default::default()
            },
            &TrustConfig::default(),
        )
        .score
    }

    #[test]
    fn first_contact_depends_on_authentication() {
        assert!((new_sender(&auth("pass", "pass", "pass")) - 62.5).abs() < 1e-9);
        assert!((new_sender(&auth("pass", "pass", "fail")) - 54.0).abs() < 1e-9);
        assert!((new_sender(&auth("pass", "none", "none")) - 45.75).abs() < 1e-9);
        assert!((new_sender(&auth("none", "pass", "fail")) - 45.75).abs() < 1e-9);
    }

    #[test]
    fn overrides_win() {
        let a = auth("fail", "fail", "fail");
        let cfg = TrustConfig::default();
        let blocked = TrustInputs {
            user_override: Some(UserOverride::Blocked),
            sender_score: Some(100.0),
            ..Default::default()
        };
        assert_eq!(score(&blocked, &cfg).score, 0.0);
        let allowed = TrustInputs {
            user_override: Some(UserOverride::Allowed),
            ip_listing: IpListing::Drop,
            auth: Some(&a),
            ..Default::default()
        };
        assert_eq!(score(&allowed, &cfg).score, 100.0);
    }

    #[test]
    fn listings_cap_the_total_below_the_gate() {
        let a = auth("pass", "pass", "pass");
        let cfg = TrustConfig::default();
        let good_history = TrustInputs {
            ip_score: Some(100.0),
            composite_score: Some(100.0),
            sender_score: Some(100.0),
            auth: Some(&a),
            ..Default::default()
        };
        assert!(score(&good_history, &cfg).score > 90.0);
        let listed = TrustInputs {
            ip_listing: IpListing::Listed,
            ..good_history.clone()
        };
        let s = score(&listed, &cfg);
        assert_eq!(s.score, 45.0);
        assert!(s.note.is_some());
        let dbl = TrustInputs {
            domain_listing: DomainListing::Listed,
            ..good_history.clone()
        };
        assert_eq!(score(&dbl, &cfg).score, 45.0);
        let drop = TrustInputs {
            ip_listing: IpListing::Drop,
            ..good_history
        };
        assert_eq!(score(&drop, &cfg).score, 0.0);
    }

    #[test]
    fn policy_listing_is_only_a_signal() {
        let a = auth("pass", "pass", "pass");
        let pbl = TrustInputs {
            ip_listing: IpListing::Policy,
            auth: Some(&a),
            ..Default::default()
        };
        let s = score(&pbl, &TrustConfig::default());
        assert!((s.score - 58.5).abs() < 1e-9, "{}", s.score);
        assert_eq!(s.note, None);
    }

    #[test]
    fn composite_reputation_beats_domain_reputation() {
        let a = auth("pass", "pass", "pass");
        let i = TrustInputs {
            composite_score: Some(10.0),
            domain_score: Some(90.0),
            auth: Some(&a),
            ..Default::default()
        };
        let s = score(&i, &TrustConfig::default());
        assert_eq!(s.signals[1].value, 10.0);
    }

    #[test]
    fn spamhaus_codes_map_to_the_worst_listing() {
        assert_eq!(IpListing::from_codes(&[]), IpListing::Clean);
        assert_eq!(IpListing::from_codes(&[1010]), IpListing::Policy);
        assert_eq!(
            IpListing::from_codes(&[1002, 1010, 1004]),
            IpListing::Listed
        );
        assert_eq!(IpListing::from_codes(&[1010, 1009]), IpListing::Drop);
        assert_eq!(DomainListing::from_codes(&[2002]), DomainListing::Listed);
        assert_eq!(DomainListing::from_codes(&[2102]), DomainListing::Abused);
        assert_eq!(DomainListing::from_codes(&[2255]), DomainListing::Clean);
    }

    #[test]
    fn levels() {
        assert_eq!(Level::of(85.0), Level::Verified);
        assert_eq!(Level::of(62.5), Level::Trusted);
        assert_eq!(Level::of(45.0), Level::Neutral);
        assert_eq!(Level::of(25.0), Level::Suspicious);
        assert_eq!(Level::of(0.0), Level::Blocked);
    }
}
