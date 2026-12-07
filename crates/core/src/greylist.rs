//! Greylisting at the edge: the first attempt from an unknown sender gets a temporary
//! failure, and a retry inside the window is let through.
//!
//! The filter turns [`Check::Defer`] into a thrown handler error, which Cloudflare sends
//! as `421 4.3.0`. Spam tools that don't retry never get through. Big senders retry from
//! a different IP, and one-time-code senders use a new return path per message, so for
//! DMARC-passing mail the key is the aligned domain and the recipient only. Design: `docs/design/concepts/filter-pipeline/README.md`.

use crate::identity::Identity;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::net::IpAddr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GreylistConfig {
    pub enabled: bool,
    /// A retry sooner than this is deferred again.
    pub min_delay_secs: u64,
    /// A retry later than this, counted from the first attempt, starts over.
    pub retry_window_secs: u64,
    /// How long a passed triplet is remembered (refreshed as mail keeps arriving).
    pub pass_ttl_days: u64,
}

impl Default for GreylistConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            min_delay_secs: 60,
            retry_window_secs: 24 * 3600,
            pass_ttl_days: 35,
        }
    }
}

/// What is stored per triplet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Entry {
    Pending { first_seen: u64 },
    Passed { at: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Check {
    /// Let it through.
    Pass,
    /// Temporary failure; the sender should retry.
    Defer,
}

/// The result of one attempt, and what to write back (with its TTL in seconds).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub check: Check,
    pub store: Option<(Entry, u64)>,
}

/// A passed triplet is rewritten at most this often, to keep KV writes down.
const PASS_REFRESH_SECS: u64 = 24 * 3600;

/// Advances the triplet's state for an attempt at `now` (unix seconds).
pub fn step(entry: Option<Entry>, now: u64, cfg: &GreylistConfig) -> Step {
    let pass_ttl = cfg.pass_ttl_days * 24 * 3600;
    let start_over = Step {
        check: Check::Defer,
        store: Some((Entry::Pending { first_seen: now }, cfg.retry_window_secs)),
    };
    match entry {
        None => start_over,
        Some(Entry::Pending { first_seen }) => {
            let waited = now.saturating_sub(first_seen);
            if waited < cfg.min_delay_secs {
                Step {
                    check: Check::Defer,
                    store: None,
                }
            } else if waited <= cfg.retry_window_secs {
                Step {
                    check: Check::Pass,
                    store: Some((Entry::Passed { at: now }, pass_ttl)),
                }
            } else {
                start_over
            }
        }
        Some(Entry::Passed { at }) => Step {
            check: Check::Pass,
            store: (now.saturating_sub(at) >= PASS_REFRESH_SECS)
                .then_some((Entry::Passed { at: now }, pass_ttl)),
        },
    }
}

/// The KV key for a sender and recipient, hashed.
///
/// When DMARC passed, the key is `(aligned domain, recipient)`. The envelope sender is
/// left out: services that send one-time codes use a new return path for every message,
/// so with it in the key a "send me a new code" resend would be greylisted again and
/// only the sender's own retry would get through. The domain is authenticated, so
/// dropping it costs little.
///
/// Otherwise the key is the classic triplet `(client network, envelope from, recipient)`,
/// with the /24 for IPv4 and the /64 for IPv6. `None` when neither is known.
pub fn key(id: &Identity, dmarc_pass: bool, remote_ip: Option<&str>, rcpt: &str) -> Option<String> {
    let rcpt = rcpt.trim().to_ascii_lowercase();
    let mut h = Sha256::new();
    match id.sender_domain.as_deref().filter(|_| dmarc_pass) {
        Some(domain) => {
            h.update(b"d|");
            h.update(domain.as_bytes());
        }
        None => {
            h.update(remote_ip.and_then(network)?.as_bytes());
            h.update(b"|");
            h.update(id.sender.as_bytes());
        }
    }
    h.update(b"|");
    h.update(rcpt.as_bytes());
    Some(format!("gl:v1:{}", hex::encode(h.finalize())))
}

/// The client network: `a.b.c.0/24` for IPv4, the /64 for IPv6.
pub fn network(ip: &str) -> Option<String> {
    match ip.trim().trim_matches('"').parse::<IpAddr>().ok()? {
        IpAddr::V4(v4) => {
            let [a, b, c, _] = v4.octets();
            Some(format!("{a}.{b}.{c}.0/24"))
        }
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => network(&v4.to_string()),
            None => crate::identity::ip_key(&v6.to_string()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CFG: GreylistConfig = GreylistConfig {
        enabled: true,
        min_delay_secs: 60,
        retry_window_secs: 86_400,
        pass_ttl_days: 35,
    };

    #[test]
    fn first_attempt_is_deferred_and_remembered() {
        let s = step(None, 1000, &CFG);
        assert_eq!(s.check, Check::Defer);
        assert_eq!(s.store, Some((Entry::Pending { first_seen: 1000 }, 86_400)));
    }

    #[test]
    fn too_soon_is_deferred_without_resetting_the_clock() {
        let s = step(Some(Entry::Pending { first_seen: 1000 }), 1059, &CFG);
        assert_eq!(s.check, Check::Defer);
        assert_eq!(s.store, None);
    }

    #[test]
    fn retry_in_the_window_passes() {
        let s = step(Some(Entry::Pending { first_seen: 1000 }), 1360, &CFG);
        assert_eq!(s.check, Check::Pass);
        assert_eq!(s.store, Some((Entry::Passed { at: 1360 }, 35 * 86_400)));
    }

    #[test]
    fn retry_after_the_window_starts_over() {
        let s = step(
            Some(Entry::Pending { first_seen: 1000 }),
            1000 + 86_401,
            &CFG,
        );
        assert_eq!(s.check, Check::Defer);
        assert_eq!(
            s.store,
            Some((Entry::Pending { first_seen: 87_401 }, 86_400))
        );
    }

    #[test]
    fn passed_is_refreshed_at_most_daily() {
        let s = step(Some(Entry::Passed { at: 1000 }), 2000, &CFG);
        assert_eq!((s.check, s.store), (Check::Pass, None));
        let s = step(Some(Entry::Passed { at: 1000 }), 1000 + 86_400, &CFG);
        assert!(s.store.is_some());
    }

    #[test]
    fn entries_round_trip_as_json() {
        let e = Entry::Pending { first_seen: 5 };
        let j = serde_json::to_string(&e).unwrap();
        assert_eq!(j, r#"{"state":"pending","first_seen":5}"#);
        assert_eq!(serde_json::from_str::<Entry>(&j).unwrap(), e);
    }

    fn id() -> Identity {
        Identity {
            sender: "a@example.com".into(),
            sender_domain: Some("example.com".into()),
            mta_domain: Some("example.com".into()),
            ip_key: None,
            domain_signed: true,
            return_path_signed: true,
        }
    }

    #[test]
    fn dmarc_pass_keys_on_the_domain_so_a_new_ip_still_passes() {
        let a = key(&id(), true, Some("192.0.2.1"), "r@example.org");
        let b = key(&id(), true, Some("198.51.100.9"), "R@Example.org");
        assert_eq!(a, b);
        assert!(a.unwrap().starts_with("gl:v1:"));
    }

    #[test]
    fn dmarc_pass_ignores_the_return_path_so_a_resent_code_matches() {
        let mut first = id();
        first.sender = "bounces+111-aaaa-r=example.org@em.example.com".into();
        let mut resend = id();
        resend.sender = "bounces+222-bbbb-r=example.org@em.example.com".into();
        let a = key(&first, true, Some("192.0.2.1"), "r@example.org");
        assert_eq!(a, key(&resend, true, Some("203.0.113.5"), "r@example.org"));
        assert_ne!(a, key(&first, true, Some("192.0.2.1"), "s@example.org"));
        // Without DMARC the envelope sender still counts.
        assert_ne!(
            key(&first, false, Some("192.0.2.1"), "r@example.org"),
            key(&resend, false, Some("192.0.2.1"), "r@example.org")
        );
    }

    #[test]
    fn without_dmarc_the_key_is_the_client_network() {
        let a = key(&id(), false, Some("192.0.2.1"), "r@example.org");
        let b = key(&id(), false, Some("192.0.2.200"), "r@example.org");
        let c = key(&id(), false, Some("192.0.3.1"), "r@example.org");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(key(&id(), false, None, "r@example.org"), None);
    }

    #[test]
    fn networks() {
        assert_eq!(network("192.0.2.77").as_deref(), Some("192.0.2.0/24"));
        assert_eq!(
            network("\"2001:db8:1:2::5\"").as_deref(),
            Some("2001:db8:1:2::/64")
        );
        assert_eq!(network("::ffff:192.0.2.7").as_deref(), Some("192.0.2.0/24"));
    }
}
