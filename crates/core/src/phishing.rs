//! Phishing and scam checks. Each finding lowers the trust score; none blocks on its own.
//!
//! The checks look at what a person sees (display name, From domain, link text) against
//! what is really there (the address, the link target), plus a few structural tells.
//! `protected` is the list of domains worth impersonating: the recipient's own domains and
//! any brands the operator adds. Design: `docs/design/concepts/scoring-core/README.md`.

use crate::identity::org_domain;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// The display name names a protected brand or another address, but the From domain differs.
    DisplayNameSpoof,
    /// The From domain is one or two edits away from a protected domain.
    Lookalike,
    /// The From domain mixes scripts (e.g. Latin with Cyrillic) or is punycode.
    ConfusableDomain,
    /// Replies go to a different organization than the From address, from an unknown sender.
    ReplyToMismatch,
    /// Link text shows one domain and the link goes to another.
    LinkMismatch,
    /// DMARC failed for a domain that asks for quarantine or reject.
    DmarcFailEnforced,
    /// An attachment type that runs code or is commonly used to deliver malware.
    RiskyAttachment,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Finding {
    pub kind: Kind,
    pub penalty: f64,
    pub detail: String,
}

/// Penalties in trust points, read from the `config:v1` KV entry.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PhishingConfig {
    pub display_name_spoof: f64,
    pub lookalike: f64,
    pub confusable_domain: f64,
    pub reply_to_mismatch: f64,
    pub link_mismatch: f64,
    pub dmarc_fail_enforced: f64,
    pub risky_attachment: f64,
}

impl Default for PhishingConfig {
    fn default() -> Self {
        Self {
            display_name_spoof: 15.0,
            lookalike: 25.0,
            confusable_domain: 15.0,
            reply_to_mismatch: 10.0,
            link_mismatch: 15.0,
            dmarc_fail_enforced: 25.0,
            risky_attachment: 15.0,
        }
    }
}

/// What the checks see of a message.
#[derive(Debug, Clone, Default)]
pub struct Message<'a> {
    pub from_display: &'a str,
    pub from_address: &'a str,
    pub reply_to: Option<&'a str>,
    /// No reputation history for this sender yet.
    pub unknown_sender: bool,
    /// DMARC result and the From domain's published policy.
    pub dmarc: Option<&'a str>,
    pub dmarc_policy: Option<&'a str>,
    /// (visible text, href) for each link.
    pub links: &'a [(String, String)],
    pub attachment_names: &'a [String],
}

const RISKY_EXTENSIONS: &[&str] = &[
    "exe", "scr", "com", "pif", "bat", "cmd", "js", "jse", "vbs", "vbe", "wsf", "wsh", "hta",
    "ps1", "msi", "msix", "jar", "lnk", "iso", "img", "vhd", "vhdx", "docm", "xlsm", "pptm",
    "html", "htm", "svg", "one",
];

pub fn check(msg: &Message<'_>, protected: &[&str], cfg: &PhishingConfig) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut add = |kind, penalty, detail: String| {
        out.push(Finding {
            kind,
            penalty,
            detail,
        })
    };
    let from_host = domain_part(msg.from_address)
        .unwrap_or_default()
        .to_ascii_lowercase();
    let from_org = org_domain(&from_host).unwrap_or_default();
    let protected: Vec<String> = protected.iter().filter_map(|d| org_domain(d)).collect();
    let is_protected = protected.contains(&from_org);

    if let Some(reason) = display_name_spoof(msg.from_display, &from_org, &protected) {
        add(Kind::DisplayNameSpoof, cfg.display_name_spoof, reason);
    }
    if !is_protected && let Some(target) = protected.iter().find(|p| is_lookalike(&from_org, p)) {
        add(
            Kind::Lookalike,
            cfg.lookalike,
            format!("{from_org} resembles {target}"),
        );
    }
    if let Some(reason) = confusable(&from_host) {
        add(Kind::ConfusableDomain, cfg.confusable_domain, reason);
    }
    if msg.unknown_sender {
        let reply_org = msg.reply_to.and_then(domain_part).and_then(org_domain);
        if let Some(r) = reply_org.filter(|r| *r != from_org) {
            add(
                Kind::ReplyToMismatch,
                cfg.reply_to_mismatch,
                format!("replies go to {r}"),
            );
        }
    }
    if let Some((text, href)) = msg.links.iter().find_map(|(t, h)| link_mismatch(t, h)) {
        add(
            Kind::LinkMismatch,
            cfg.link_mismatch,
            format!("shows {text}, goes to {href}"),
        );
    }
    let enforced = matches!(msg.dmarc_policy, Some("quarantine" | "reject"));
    if enforced && msg.dmarc.is_some_and(|r| r != "pass") {
        add(
            Kind::DmarcFailEnforced,
            cfg.dmarc_fail_enforced,
            format!("p={}", msg.dmarc_policy.unwrap_or_default()),
        );
    }
    if let Some(name) = msg.attachment_names.iter().find(|n| is_risky(n)) {
        add(Kind::RiskyAttachment, cfg.risky_attachment, name.clone());
    }
    out
}

/// `(visible text, href)` for each `<a href>` in an HTML body, at most `limit` links.
///
/// A tolerant scan, not an HTML parser: enough to compare link text with its target.
pub fn links_from_html(html: &str, limit: usize) -> Vec<(String, String)> {
    let lower = html.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut pos = 0;
    while out.len() < limit {
        let Some(start) = lower[pos..].find("<a").map(|i| pos + i) else {
            break;
        };
        let after = start + 2;
        // `<abbr>`, `<area>` and the like aren't links.
        if !lower[after..].starts_with(|c: char| c.is_ascii_whitespace()) {
            pos = after;
            continue;
        }
        let Some(tag_end) = lower[after..].find('>').map(|i| after + i) else {
            break;
        };
        let close = lower[tag_end..]
            .find("</a")
            .map_or(lower.len(), |i| tag_end + i);
        if let Some(href) = attr(&html[after..tag_end], &lower[after..tag_end], "href") {
            let text = strip_tags(&html[tag_end + 1..close]);
            out.push((text, href));
        }
        pos = close.max(tag_end + 1);
    }
    out
}

fn attr(tag: &str, lower: &str, name: &str) -> Option<String> {
    let mut from = 0;
    loop {
        let i = lower[from..].find(name).map(|i| from + i)?;
        let rest = lower[i + name.len()..].trim_start();
        let preceded = i == 0 || lower.as_bytes()[i - 1].is_ascii_whitespace();
        if preceded && rest.starts_with('=') {
            let off = tag.len() - rest.len() + 1;
            let v = tag[off..].trim_start();
            let value = match v.chars().next() {
                Some(q @ ('"' | '\'')) => v[1..].split(q).next().unwrap_or_default(),
                _ => v
                    .split(|c: char| c.is_ascii_whitespace())
                    .next()
                    .unwrap_or_default(),
            };
            return Some(decode_entities(value.trim()));
        }
        from = i + name.len();
    }
}

fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    decode_entities(&out.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn decode_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
}

/// The trust score after the findings. Never below 0.
pub fn apply(score: f64, findings: &[Finding]) -> f64 {
    crate::reputation::clamp(score - findings.iter().map(|f| f.penalty).sum::<f64>())
}

fn display_name_spoof(display: &str, from_org: &str, protected: &[String]) -> Option<String> {
    let lower = display.to_lowercase();
    // An address in the display name that isn't the sender's own organization.
    for word in lower.split(|c: char| c.is_whitespace() || "<>()\"'".contains(c)) {
        if let Some(org) = domain_part(word).and_then(org_domain)
            && org != from_org
        {
            return Some(format!("display name shows an address at {org}"));
        }
    }
    // A protected brand by name ("PayPal" for paypal.com) from someone else's domain.
    let squashed: String = lower.chars().filter(|c| c.is_alphanumeric()).collect();
    protected
        .iter()
        .filter(|p| p.as_str() != from_org)
        .find(|p| {
            let brand = p.split('.').next().unwrap_or_default();
            brand.len() >= 4 && squashed.contains(brand)
        })
        .map(|p| format!("display name names {p}"))
}

/// One or two edits away from a protected domain (but not the same), ignoring short names.
fn is_lookalike(from_org: &str, target: &str) -> bool {
    if from_org.is_empty() || from_org == target || target.len() < 6 {
        return false;
    }
    // Compare the part before the suffix too, so `paypal.co` vs `paypal.com` and
    // `paypa1.com` vs `paypal.com` both count.
    let name = |d: &str| d.split('.').next().unwrap_or_default().to_string();
    edit_distance(from_org, target) <= 2
        || (name(from_org) == name(target) && name(target).len() >= 4)
}

fn confusable(host: &str) -> Option<String> {
    if !host.split('.').any(|l| l.starts_with("xn--")) {
        return None;
    }
    let (unicode, result) = idna::domain_to_unicode(host);
    if result.is_err() {
        return Some(format!("invalid punycode in {host}"));
    }
    let mixed = unicode.split('.').any(|label| {
        let scripts: Vec<Script> = label.chars().filter_map(script).collect();
        scripts.windows(2).any(|w| w[0] != w[1])
    });
    Some(if mixed {
        format!("{unicode} mixes scripts")
    } else {
        format!("{unicode} is an internationalized domain")
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Script {
    Latin,
    Greek,
    Cyrillic,
    Other,
}

fn script(c: char) -> Option<Script> {
    match c {
        '0'..='9' | '-' => None,
        'a'..='z' | 'A'..='Z' | '\u{00C0}'..='\u{024F}' => Some(Script::Latin),
        '\u{0370}'..='\u{03FF}' => Some(Script::Greek),
        '\u{0400}'..='\u{04FF}' => Some(Script::Cyrillic),
        _ => Some(Script::Other),
    }
}

/// Link text that names a domain different from the link target's organization.
fn link_mismatch(text: &str, href: &str) -> Option<(String, String)> {
    let shown = url_host(text.trim())?;
    let shown_org = org_domain(&shown)?;
    let target_org = org_domain(&url_host(href.trim())?)?;
    (shown_org != target_org).then_some((shown_org, target_org))
}

/// The host of `s` if it looks like a URL or a bare domain (`https://x.y/…`, `www.x.y`, `x.y`).
fn url_host(s: &str) -> Option<String> {
    let rest = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
        .unwrap_or(s);
    let host = rest
        .split(['/', '?', '#', ' '])
        .next()?
        .split('@')
        .next_back()?;
    let host = host
        .split(':')
        .next()?
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let looks_like_domain = host.contains('.')
        && !host.starts_with('.')
        && host
            .chars()
            .all(|c| c.is_alphanumeric() || c == '.' || c == '-');
    looks_like_domain.then_some(host)
}

fn is_risky(name: &str) -> bool {
    let lower = name.trim().trim_end_matches('.').to_ascii_lowercase();
    lower
        .rsplit_once('.')
        .is_some_and(|(_, ext)| RISKY_EXTENSIONS.contains(&ext))
}

fn domain_part(address: &str) -> Option<&str> {
    address
        .rsplit_once('@')
        .map(|(_, d)| d.trim_end_matches(['>', '.']))
        .filter(|d| d.contains('.'))
}

fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            let sub = prev[j] + usize::from(ca != cb);
            cur[j + 1] = sub.min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        prev = cur;
    }
    prev[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROTECTED: &[&str] = &["paypal.com", "nexustech.com.au"];

    #[test]
    fn links_are_pulled_from_html() {
        let html = r#"<p>Hi <A HREF="https://evil.example/login?a=1&amp;b=2" class=x>
            <b>www.paypal.com</b></a> and <a class='y' href='https://paypal.com/'>PayPal</a>
            <abbr title="x">no</abbr> <a name="anchor">no href</a> <a href=http://bare.example>bare</a>"#;
        let links = links_from_html(html, 10);
        assert_eq!(
            links,
            vec![
                (
                    "www.paypal.com".to_string(),
                    "https://evil.example/login?a=1&b=2".to_string()
                ),
                ("PayPal".to_string(), "https://paypal.com/".to_string()),
                ("bare".to_string(), "http://bare.example".to_string()),
            ]
        );
        assert_eq!(links_from_html(html, 1).len(), 1);
        assert!(links_from_html("<a href", 5).is_empty());
    }

    fn kinds(msg: &Message<'_>) -> Vec<Kind> {
        check(msg, PROTECTED, &PhishingConfig::default())
            .into_iter()
            .map(|f| f.kind)
            .collect()
    }

    fn from(display: &'static str, address: &'static str) -> Message<'static> {
        Message {
            from_display: display,
            from_address: address,
            ..Default::default()
        }
    }

    #[test]
    fn genuine_mail_has_no_findings() {
        assert!(kinds(&from("PayPal", "service@mail.paypal.com")).is_empty());
        assert!(kinds(&from("Alice Example", "alice@example.org")).is_empty());
    }

    #[test]
    fn display_name_spoofs() {
        assert_eq!(
            kinds(&from("PayPal Support", "help@secure-mail.example")),
            vec![Kind::DisplayNameSpoof]
        );
        assert_eq!(
            kinds(&from("service@paypal.com", "x@example.net")),
            vec![Kind::DisplayNameSpoof]
        );
        // A short brand name can't trigger on ordinary words.
        assert!(
            check(
                &from("Ann", "a@example.net"),
                &["ann.com"],
                &PhishingConfig::default()
            )
            .is_empty()
        );
    }

    #[test]
    fn lookalikes() {
        assert!(kinds(&from("", "a@paypa1.com")).contains(&Kind::Lookalike));
        assert!(kinds(&from("", "a@paypal.co")).contains(&Kind::Lookalike));
        assert!(kinds(&from("", "a@nexustek.com.au")).contains(&Kind::Lookalike));
        assert!(!kinds(&from("", "a@example.com")).contains(&Kind::Lookalike));
    }

    #[test]
    fn confusable_domains() {
        // "раypal.com" with a Cyrillic "р" and "а".
        let k = kinds(&from("", "a@xn--ypal-43d9g.com"));
        assert!(k.contains(&Kind::ConfusableDomain), "{k:?}");
        let f = check(
            &from("", "a@xn--ypal-43d9g.com"),
            PROTECTED,
            &PhishingConfig::default(),
        );
        assert!(
            f.iter().any(|f| f.detail.contains("mixes scripts")),
            "{f:?}"
        );
    }

    #[test]
    fn reply_to_counts_only_for_unknown_senders() {
        let mut m = from("Alice", "alice@example.org");
        m.reply_to = Some("collect@other.example");
        assert!(kinds(&m).is_empty());
        m.unknown_sender = true;
        assert_eq!(kinds(&m), vec![Kind::ReplyToMismatch]);
        m.reply_to = Some("alice@mail.example.org");
        assert!(kinds(&m).is_empty());
    }

    #[test]
    fn link_text_vs_target() {
        let links = vec![
            (
                "Click here".to_string(),
                "https://evil.example/x".to_string(),
            ),
            (
                "https://www.paypal.com/login".to_string(),
                "https://paypal.com.evil.example/".to_string(),
            ),
        ];
        let mut m = from("", "a@example.org");
        m.links = &links;
        assert_eq!(kinds(&m), vec![Kind::LinkMismatch]);
        let ok = vec![(
            "www.paypal.com".to_string(),
            "https://paypal.com/a".to_string(),
        )];
        m.links = &ok;
        assert!(kinds(&m).is_empty());
    }

    #[test]
    fn dmarc_fail_matters_only_when_enforced() {
        let mut m = from("", "a@example.org");
        m.dmarc = Some("fail");
        m.dmarc_policy = Some("none");
        assert!(kinds(&m).is_empty());
        m.dmarc_policy = Some("quarantine");
        assert_eq!(kinds(&m), vec![Kind::DmarcFailEnforced]);
    }

    #[test]
    fn risky_attachments() {
        let names = vec!["invoice.pdf".to_string(), "Invoice.PDF.exe".to_string()];
        let mut m = from("", "a@example.org");
        m.attachment_names = &names;
        assert_eq!(kinds(&m), vec![Kind::RiskyAttachment]);
        let fine = vec!["report.pdf".to_string(), "photo.jpg".to_string()];
        m.attachment_names = &fine;
        assert!(kinds(&m).is_empty());
    }

    #[test]
    fn findings_lower_the_score_and_stack() {
        let f = check(
            &from("PayPal", "a@paypa1.com"),
            PROTECTED,
            &PhishingConfig::default(),
        );
        assert_eq!(f.len(), 2);
        assert_eq!(apply(62.5, &f), 22.5);
        assert_eq!(apply(10.0, &f), 0.0);
    }
}
