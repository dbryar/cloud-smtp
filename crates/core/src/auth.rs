//! Reading Cloudflare Email Routing's `Authentication-Results` header.
//!
//! Email Routing prepends an `Authentication-Results` header with SPF, DKIM and DMARC
//! results and the connecting address (`smtp.remote-ip`). Only the first (topmost) header,
//! with authserv-id `mx.cloudflare.net`, can be trusted: anything below it came from the
//! sender. Design: `docs/design/concepts/filter-pipeline/README.md`.

use serde::Serialize;

/// The authserv-id Cloudflare uses; any other first header is not trusted.
pub const CLOUDFLARE_AUTHSERV_ID: &str = "mx.cloudflare.net";

/// Results taken from the trusted header. Missing methods stay `None`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct AuthResults {
    /// SPF for the envelope sender (`smtp.mailfrom`), the result that matters.
    pub spf: Option<String>,
    /// SPF for the HELO identity (`smtp.helo`), reported separately by Cloudflare.
    pub spf_helo: Option<String>,
    pub dkim: Option<String>,
    pub dmarc: Option<String>,
    /// `smtp.remote-ip`: the client that connected to Cloudflare.
    pub remote_ip: Option<String>,
    /// `smtp.mailfrom` from the SPF clause.
    pub spf_mailfrom: Option<String>,
    /// `header.d` from the first DKIM clause.
    pub dkim_domain: Option<String>,
    /// `header.from` from the DMARC clause.
    pub dmarc_from: Option<String>,
    /// The From domain's published DMARC policy (`policy.dmarc`: none, quarantine, reject).
    pub dmarc_policy: Option<String>,
    /// The authserv-id of the header these came from, lowercased.
    pub authserv_id: Option<String>,
}

/// Parses the trusted results from all `Authentication-Results` values, topmost first.
///
/// Returns `None` if there is no header, or the topmost one isn't Cloudflare's.
pub fn parse_trusted<S: AsRef<str>>(values_topmost_first: &[S]) -> Option<AuthResults> {
    parse_trusted_from(values_topmost_first, &[CLOUDFLARE_AUTHSERV_ID])
}

/// [`parse_trusted`] for a reader that trusts other authserv-ids too, such as a mail store
/// that stamps its own results on mail delivered between its accounts. Only the topmost
/// header is read, and its authserv-id must be one of `trusted` (case-insensitive). The
/// caller must strip any header carrying one of its own ids from mail it didn't stamp.
pub fn parse_trusted_from<S: AsRef<str>>(
    values_topmost_first: &[S],
    trusted: &[&str],
) -> Option<AuthResults> {
    let first = values_topmost_first.first()?.as_ref();
    let clean = strip_comments(&unfold(first));
    let mut clauses = clean.split(';').map(str::trim).filter(|c| !c.is_empty());

    let authserv = clauses.next()?.split_whitespace().next()?;
    if !trusted.iter().any(|t| authserv.eq_ignore_ascii_case(t)) {
        return None;
    }

    let mut out = AuthResults {
        authserv_id: Some(authserv.to_ascii_lowercase()),
        ..AuthResults::default()
    };
    for clause in clauses {
        let mut words = clause.split_whitespace();
        let Some((method, result)) = words.next().and_then(|w| w.split_once('=')) else {
            continue;
        };
        let result = result.to_ascii_lowercase();
        let props: Vec<(&str, &str)> = words.filter_map(|w| w.split_once('=')).collect();
        // Values may be quoted (Cloudflare quotes IPv6 addresses); RFC 7601 allows it.
        let prop = |key: &str| {
            props
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map(|(_, v)| unquote(v).to_string())
        };

        // smtp.remote-ip may sit on any clause (Cloudflare puts it on the last one).
        if out.remote_ip.is_none() {
            out.remote_ip = prop("smtp.remote-ip");
        }
        match method.to_ascii_lowercase().as_str() {
            // Cloudflare emits one SPF clause per identity: smtp.helo and smtp.mailfrom.
            // A clause without either is treated as the mail-from result.
            "spf" => {
                if prop("smtp.helo").is_some() && prop("smtp.mailfrom").is_none() {
                    out.spf_helo.get_or_insert(result);
                } else if out.spf.is_none() {
                    out.spf = Some(result);
                    out.spf_mailfrom = prop("smtp.mailfrom");
                }
            }
            "dkim" if out.dkim.is_none() => {
                out.dkim = Some(result);
                out.dkim_domain = prop("header.d");
            }
            "dmarc" if out.dmarc.is_none() => {
                out.dmarc = Some(result);
                out.dmarc_from = prop("header.from");
                out.dmarc_policy = prop("policy.dmarc").map(|p| p.to_ascii_lowercase());
            }
            _ => {}
        }
    }
    Some(out)
}

/// Strips one pair of surrounding double quotes.
fn unquote(v: &str) -> &str {
    v.strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(v)
}

/// Joins folded header lines (CRLF or LF followed by whitespace) into one line.
fn unfold(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Removes RFC 5322 comments `( ... )`, including nested ones.
fn strip_comments(value: &str) -> String {
    let mut depth = 0u32;
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '(' => depth += 1,
            ')' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_store_can_trust_its_own_authserv_id() {
        let own = ["mail.store.example; dmarc=pass header.from=example.org"];
        assert!(
            super::parse_trusted(&own).is_none(),
            "Cloudflare-only by default"
        );
        let r =
            super::parse_trusted_from(&own, &[super::CLOUDFLARE_AUTHSERV_ID, "Mail.Store.Example"])
                .unwrap();
        assert_eq!(r.dmarc.as_deref(), Some("pass"));
        assert_eq!(r.authserv_id.as_deref(), Some("mail.store.example"));
        let cf = ["mx.cloudflare.net; dmarc=pass header.from=example.org"];
        let r = super::parse_trusted_from(&cf, &["mail.store.example"]);
        assert!(r.is_none(), "only the ids given");
    }

    use super::*;

    const CF: &str = "mx.cloudflare.net;\r\n\tdkim=pass header.d=example.com header.s=s1 header.b=AbC;\r\n\tdmarc=pass header.from=example.com policy.dir=none;\r\n\tspf=pass (mx.cloudflare.net: domain of a@example.com designates 203.0.113.7 as permitted sender) smtp.mailfrom=a@example.com;\r\n\tarc=none smtp.remote-ip=203.0.113.7";

    #[test]
    fn reads_cloudflare_header() {
        let r = parse_trusted(&[CF]).unwrap();
        assert_eq!(r.spf.as_deref(), Some("pass"));
        assert_eq!(r.dkim.as_deref(), Some("pass"));
        assert_eq!(r.dmarc.as_deref(), Some("pass"));
        assert_eq!(r.remote_ip.as_deref(), Some("203.0.113.7"));
        assert_eq!(r.spf_mailfrom.as_deref(), Some("a@example.com"));
        assert_eq!(r.dkim_domain.as_deref(), Some("example.com"));
        assert_eq!(r.dmarc_from.as_deref(), Some("example.com"));
    }

    /// Shape observed from live Gmail mail on 2026-12-04 (example values substituted):
    /// a HELO SPF clause comes first, the mail-from clause second, IPv6 quoted.
    const CF_LIVE: &str = "mx.cloudflare.net;\r\n\tdkim=pass header.d=example.com header.s=20260707 header.b=uPHIRRE6;\r\n\tdmarc=pass header.from=example.com policy.dmarc=none;\r\n\tspf=none (mx.cloudflare.net: no SPF records found for postmaster@mail.example.com) smtp.helo=mail.example.com;\r\n\tspf=pass (mx.cloudflare.net: domain of a@example.com designates 2001:db8::535 as permitted sender) smtp.mailfrom=a@example.com;\r\n\tarc=none smtp.remote-ip=\"2001:db8::535\"";

    #[test]
    fn mailfrom_spf_wins_over_helo_spf() {
        let r = parse_trusted(&[CF_LIVE]).unwrap();
        assert_eq!(r.spf.as_deref(), Some("pass"));
        assert_eq!(r.spf_helo.as_deref(), Some("none"));
        assert_eq!(r.spf_mailfrom.as_deref(), Some("a@example.com"));
        assert_eq!(r.dmarc_policy.as_deref(), Some("none"));
    }

    #[test]
    fn quoted_ipv6_is_unquoted() {
        let r = parse_trusted(&[CF_LIVE]).unwrap();
        assert_eq!(r.remote_ip.as_deref(), Some("2001:db8::535"));
    }

    #[test]
    fn only_the_topmost_header_counts() {
        let forged = "mx.cloudflare.net; spf=pass smtp.remote-ip=198.51.100.1";
        // A forged Cloudflare-looking header below the real one is ignored.
        let r = parse_trusted(&[CF, forged]).unwrap();
        assert_eq!(r.remote_ip.as_deref(), Some("203.0.113.7"));
    }

    #[test]
    fn untrusted_topmost_header_is_rejected() {
        assert_eq!(
            parse_trusted(&["evil.example; spf=pass smtp.remote-ip=1.2.3.4", CF]),
            None
        );
        assert_eq!(parse_trusted::<&str>(&[]), None);
    }

    #[test]
    fn comments_cannot_inject_properties() {
        let v = "mx.cloudflare.net; spf=fail (smtp.remote-ip=1.1.1.1) smtp.mailfrom=x@y";
        let r = parse_trusted(&[v]).unwrap();
        assert_eq!(r.spf.as_deref(), Some("fail"));
        assert_eq!(r.remote_ip, None);
    }

    #[test]
    fn missing_methods_stay_none() {
        let r = parse_trusted(&["mx.cloudflare.net; spf=softfail smtp.mailfrom=a@b"]).unwrap();
        assert_eq!(r.spf.as_deref(), Some("softfail"));
        assert_eq!(r.dkim, None);
        assert_eq!(r.dmarc, None);
    }
}
