//! Operator configuration: the JSON stored under `config:v1` in the `CONFIG` KV namespace.
//!
//! Every field has a default, so an empty object (or a missing key) is a working config.
//! Unknown fields are an error, so a typo doesn't silently fall back to a default.

use crate::gate::CostConfig;
use crate::greylist::GreylistConfig;
use crate::phishing::PhishingConfig;
use crate::reputation::DynamicsConfig;
use crate::trust::TrustConfig;
use serde::{Deserialize, Serialize};

/// The KV key the filter reads.
pub const KEY: &str = "config:v1";

/// Held copies never outlive this, whatever the config says (challenge-flow, Round 2).
pub const MAX_HOLD_TTL_HOURS: u32 = 168;

/// How a sender scoring between the reject floor and the gate is challenged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChallengeStyle {
    /// DMARC pass: temporary failure plus one reply with the pay link (option D).
    /// Anything else: permanent reject with the 402 reason plus a held copy (option C).
    #[default]
    Hybrid,
    /// Option C for everyone. The fallback if Cloudflare stops turning a thrown
    /// handler error into a 4xx.
    Reject,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub greylist: GreylistConfig,
    pub challenge: ChallengeStyle,
    /// How long a held copy is kept for payment. Clamped to [`MAX_HOLD_TTL_HOURS`].
    pub hold_ttl_hours: u32,
    /// Brands protected from lookalikes and display-name spoofs, on top of the
    /// recipient's own domain.
    pub protected_brands: Vec<String>,
    /// Look up the client IP and sender domain in Spamhaus DQS.
    pub spamhaus: bool,
    /// How long a Spamhaus answer is cached in `CACHE` (KV's minimum TTL is 60 s).
    pub spamhaus_cache_secs: u64,
    pub cost: CostConfig,
    pub trust: TrustConfig,
    pub phishing: PhishingConfig,
    pub dynamics: DynamicsConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            greylist: GreylistConfig::default(),
            challenge: ChallengeStyle::default(),
            hold_ttl_hours: 72,
            protected_brands: Vec::new(),
            spamhaus: true,
            spamhaus_cache_secs: 3600,
            cost: CostConfig::default(),
            trust: TrustConfig::default(),
            phishing: PhishingConfig::default(),
            dynamics: DynamicsConfig::default(),
        }
    }
}

impl Config {
    /// Parses `config:v1`. `None` (no key) gives the defaults.
    pub fn from_json(json: Option<&str>) -> Result<Self, serde_json::Error> {
        match json {
            Some(j) if !j.trim().is_empty() => serde_json::from_str(j),
            _ => Ok(Self::default()),
        }
    }

    /// The hold TTL in seconds, never more than seven days.
    pub fn hold_ttl_secs(&self) -> u64 {
        u64::from(self.hold_ttl_hours.min(MAX_HOLD_TTL_HOURS)) * 3600
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_empty_is_the_default() {
        assert_eq!(Config::from_json(None).unwrap(), Config::default());
        assert_eq!(Config::from_json(Some("{}")).unwrap(), Config::default());
    }

    #[test]
    fn partial_config_keeps_other_defaults() {
        let c = Config::from_json(Some(
            r#"{"challenge":"reject","greylist":{"enabled":false},"protected_brands":["examplebank.com"]}"#,
        ))
        .unwrap();
        assert_eq!(c.challenge, ChallengeStyle::Reject);
        assert!(!c.greylist.enabled);
        assert_eq!(c.greylist.min_delay_secs, 60);
        assert_eq!(c.protected_brands, ["examplebank.com"]);
        assert_eq!(c.hold_ttl_hours, 72);
    }

    #[test]
    fn typos_are_errors() {
        assert!(Config::from_json(Some(r#"{"chalenge":"reject"}"#)).is_err());
    }

    #[test]
    fn hold_ttl_is_capped_at_seven_days() {
        let c = Config::from_json(Some(r#"{"hold_ttl_hours":1000}"#)).unwrap();
        assert_eq!(c.hold_ttl_secs(), 168 * 3600);
        assert_eq!(Config::default().hold_ttl_secs(), 72 * 3600);
    }
}
