//! Who sent a message, as reputation keys.
//!
//! Email Routing gives no HELO or reverse DNS, so the sending system is identified by the
//! domain that authenticated it: the DKIM `d=` domain when DKIM passed, otherwise the SPF
//! mail-from domain when SPF passed. Domains are reduced to their registrable
//! (organizational) domain with the Public Suffix List, so `mail-ed1-x532.google.com` and
//! `google.com` share one reputation. Design: `docs/design/concepts/scoring-core/README.md`.

use crate::auth::AuthResults;
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

/// Reputation keys for one message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Identity {
    /// Lowercased envelope sender (`sender_scores`).
    pub sender: String,
    /// Organizational domain of the From header, else of the envelope sender (`domain_scores`).
    pub sender_domain: Option<String>,
    /// Organizational domain that authenticated the sending system, if any.
    pub mta_domain: Option<String>,
    /// Network of the connecting client (`ip_scores`): the address for IPv4, the /64 for IPv6.
    pub ip_key: Option<String>,
    /// DKIM passed for a domain in the sender domain's organization. Without it the mail
    /// proves nothing about the domain: SPF can pass for anyone on shared infrastructure
    /// the domain's SPF record allows (BreakSPF, NDSS 2024). See [`Identity::keys`].
    pub domain_signed: bool,
    /// DKIM passed for a domain in the envelope sender's organization, so the return path
    /// is genuinely the sender's. A 402 is only issued when this and SPF both pass.
    pub return_path_signed: bool,
}

/// The keys reputation is read from and written to for one message. Deserializable so
/// the mail store can read them back from a delivery and send feedback under them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keys {
    /// `sender_scores`.
    pub sender: String,
    /// `domain_scores`.
    pub domain: Option<String>,
    /// `composite_scores`: (sending system, sender domain).
    pub composite: Option<(String, String)>,
    /// `ip_scores`.
    pub ip: Option<String>,
}

impl Identity {
    /// Builds the keys from the envelope sender and the trusted authentication results.
    pub fn from_message(envelope_from: &str, auth: Option<&AuthResults>) -> Self {
        let sender = envelope_from.trim().to_ascii_lowercase();
        let sender_domain = auth
            .and_then(|a| a.dmarc_from.as_deref())
            .or_else(|| domain_part(&sender))
            .and_then(org_domain);
        let mta_domain = auth.and_then(|a| {
            let dkim = (a.dkim.as_deref() == Some("pass"))
                .then_some(a.dkim_domain.as_deref())
                .flatten();
            let spf = (a.spf.as_deref() == Some("pass"))
                .then_some(a.spf_mailfrom.as_deref())
                .flatten()
                .and_then(domain_part);
            dkim.or(spf).and_then(org_domain)
        });
        let ip_key = auth.and_then(|a| a.remote_ip.as_deref()).and_then(ip_key);
        let dkim_org = auth
            .filter(|a| a.dkim.as_deref() == Some("pass"))
            .and_then(|a| a.dkim_domain.as_deref())
            .and_then(org_domain);
        let signed_for = |d: Option<&str>| dkim_org.is_some() && d.and_then(org_domain) == dkim_org;
        let domain_signed = signed_for(sender_domain.as_deref());
        let return_path_signed = signed_for(domain_part(&sender));
        Self {
            sender,
            sender_domain,
            mta_domain,
            ip_key,
            domain_signed,
            return_path_signed,
        }
    }

    /// Reputation keys. Mail signed by the sender's domain is credited (and charged) to
    /// the domain and the address. Unsigned mail is charged to the address *as seen from
    /// its network* (`addr#net`) and to the network, never to the domain: otherwise anyone
    /// who can pass the domain's SPF could spoof it into the bin, and its real users'
    /// mail would be challenged (abuse model, scenario E).
    pub fn keys(&self) -> Keys {
        if self.domain_signed {
            Keys {
                sender: self.sender.clone(),
                domain: self.sender_domain.clone(),
                composite: self
                    .composite()
                    .map(|(m, d)| (m.to_string(), d.to_string())),
                ip: self.ip_key.clone(),
            }
        } else {
            Keys {
                sender: format!("{}#{}", self.sender, self.ip_key.as_deref().unwrap_or("?")),
                domain: None,
                composite: None,
                ip: self.ip_key.clone(),
            }
        }
    }

    /// Key for `composite_scores`: (sending system, sender domain), when both are known.
    pub fn composite(&self) -> Option<(&str, &str)> {
        Some((self.mta_domain.as_deref()?, self.sender_domain.as_deref()?))
    }
}

/// The registrable domain of `host` (`a.b.example.co.uk` → `example.co.uk`), lowercased.
///
/// Returns the host itself when it is already a registrable domain or the list doesn't
/// know it, and `None` for an empty or IP-literal host.
pub fn org_domain(host: &str) -> Option<String> {
    let host = host
        .trim()
        .trim_end_matches('.')
        .trim_matches(['[', ']'])
        .to_ascii_lowercase();
    if host.is_empty() || host.parse::<IpAddr>().is_ok() {
        return None;
    }
    Some(psl::domain_str(&host).unwrap_or(&host).to_string())
}

/// The IP reputation key: an IPv4 address as is, an IPv6 address as its /64.
///
/// One IPv6 host can rotate through 2^64 addresses, so scoring single addresses is useless.
pub fn ip_key(ip: &str) -> Option<String> {
    match ip.trim().trim_matches('"').parse::<IpAddr>().ok()? {
        IpAddr::V4(v4) => Some(v4.to_string()),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return Some(v4.to_string());
            }
            let net = u128::from(v6) & !((1u128 << 64) - 1);
            Some(format!("{}/64", std::net::Ipv6Addr::from(net)))
        }
    }
}

fn domain_part(address: &str) -> Option<&str> {
    address
        .rsplit_once('@')
        .map(|(_, d)| d.trim_end_matches('>'))
        .filter(|d| !d.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn org_domain_uses_the_public_suffix_list() {
        assert_eq!(
            org_domain("mail-ed1-x532.google.com").as_deref(),
            Some("google.com")
        );
        assert_eq!(
            org_domain("a.b.example.co.uk").as_deref(),
            Some("example.co.uk")
        );
        assert_eq!(
            org_domain("mx.nexustech.com.au").as_deref(),
            Some("nexustech.com.au")
        );
        assert_eq!(org_domain("Example.COM.").as_deref(), Some("example.com"));
        // Private suffixes: each user's subdomain is its own organization.
        assert_eq!(
            org_domain("evil.github.io").as_deref(),
            Some("evil.github.io")
        );
        assert_eq!(org_domain("[192.0.2.1]"), None);
        assert_eq!(org_domain(""), None);
    }

    #[test]
    fn ipv6_is_keyed_by_its_64() {
        assert_eq!(
            ip_key("\"2001:db8:1:2:3:4:5:6\"").as_deref(),
            Some("2001:db8:1:2::/64")
        );
        assert_eq!(
            ip_key("2001:db8:1:2::9").as_deref(),
            Some("2001:db8:1:2::/64")
        );
        assert_eq!(ip_key("203.0.113.7").as_deref(), Some("203.0.113.7"));
        assert_eq!(ip_key("::ffff:203.0.113.7").as_deref(), Some("203.0.113.7"));
        assert_eq!(ip_key("not an ip"), None);
    }

    fn auth(dkim: &str, spf: &str) -> AuthResults {
        AuthResults {
            spf: Some(spf.into()),
            dkim: Some(dkim.into()),
            dmarc: Some("pass".into()),
            remote_ip: Some("2001:db8::535".into()),
            spf_mailfrom: Some("bounce@mail.bulk.example.net".into()),
            dkim_domain: Some("s1.example.com".into()),
            dmarc_from: Some("news.example.com".into()),
            ..Default::default()
        }
    }

    #[test]
    fn dkim_identifies_the_sending_system_first() {
        let id = Identity::from_message("A@News.Example.com", Some(&auth("pass", "pass")));
        assert_eq!(id.sender, "a@news.example.com");
        assert_eq!(id.sender_domain.as_deref(), Some("example.com"));
        assert_eq!(id.mta_domain.as_deref(), Some("example.com"));
        assert_eq!(id.ip_key.as_deref(), Some("2001:db8::/64"));
        assert_eq!(id.composite(), Some(("example.com", "example.com")));
    }

    #[test]
    fn spf_is_the_fallback_and_failures_identify_nothing() {
        let id = Identity::from_message("a@example.com", Some(&auth("fail", "pass")));
        assert_eq!(id.mta_domain.as_deref(), Some("example.net"));
        let id = Identity::from_message("a@example.com", Some(&auth("fail", "softfail")));
        assert_eq!(id.mta_domain, None);
        assert_eq!(id.composite(), None);
    }

    #[test]
    fn signed_mail_keys_on_the_domain_and_unsigned_mail_does_not() {
        let id = Identity::from_message("a@news.example.com", Some(&auth("pass", "pass")));
        assert!(id.domain_signed && id.return_path_signed);
        let k = id.keys();
        assert_eq!(k.sender, "a@news.example.com");
        assert_eq!(k.domain.as_deref(), Some("example.com"));
        assert!(k.composite.is_some());

        // A spoof through shared infrastructure: SPF passes, DKIM doesn't.
        let id = Identity::from_message("a@example.com", Some(&auth("fail", "pass")));
        assert!(!id.domain_signed && !id.return_path_signed);
        let k = id.keys();
        assert_eq!(k.sender, "a@example.com#2001:db8::/64");
        assert_eq!((k.domain, k.composite), (None, None));
        assert_eq!(k.ip.as_deref(), Some("2001:db8::/64"));
    }

    #[test]
    fn return_path_must_be_signed_by_its_own_organization() {
        // Signed by example.com, but the return path is an ESP's bounce domain.
        let id = Identity::from_message("b@bounce.esp.example.net", Some(&auth("pass", "pass")));
        assert!(id.domain_signed);
        assert!(!id.return_path_signed);
    }

    #[test]
    fn without_auth_results_only_the_envelope_is_known() {
        let id = Identity::from_message("a@sub.example.org", None);
        assert_eq!(id.sender_domain.as_deref(), Some("example.org"));
        assert_eq!(id.mta_domain, None);
        assert_eq!(id.ip_key, None);
    }
}
