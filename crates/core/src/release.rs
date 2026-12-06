//! Rewrites a held message for release after payment.
//!
//! The filter can only forward a message while it is being received, so a paid, held copy
//! is sent again by the pay Worker from an address on the recipient's domain. The
//! original sender's DKIM signature can't survive that, so the From is rewritten the way
//! mailing lists do it for DMARC: the original sender moves to Reply-To and
//! `X-Original-From`. The body is kept byte for byte.
//!
//! Cloudflare's `send_email` accepts only an allowlist of header fields and refuses the
//! whole message otherwise ("invalid headers set"; see
//! developers.cloudflare.com/email-service/reference/headers/). Trace and authentication
//! fields (`Received`, `DKIM-Signature`, `ARC-*`, `Authentication-Results`) and the
//! sender's own extension fields are therefore dropped, not copied.

/// Header fields kept from the original: the message structure, addressing, threading
/// and display fields Cloudflare allows. Everything else is dropped.
const KEEP: &[&str] = &[
    "date",
    "message-id",
    "to",
    "cc",
    "subject",
    "reply-to",
    "mime-version",
    "content-type",
    "content-transfer-encoding",
    "content-language",
    "in-reply-to",
    "references",
    "thread-index",
    "thread-topic",
    "importance",
    "priority",
    "sensitivity",
    "keywords",
    "comments",
    "organization",
];

/// Splits raw RFC 5322 bytes into the header block (without its blank line), the body,
/// and the line ending the message uses (whichever separator comes first).
fn split(raw: &[u8]) -> (&[u8], &[u8], &'static [u8]) {
    let crlf = raw.windows(4).position(|w| w == b"\r\n\r\n");
    let lf = raw.windows(2).position(|w| w == b"\n\n");
    match (crlf, lf) {
        (Some(c), Some(l)) if l < c + 1 => (&raw[..l], &raw[l + 2..], b"\n"),
        (Some(c), _) => (&raw[..c], &raw[c + 4..], b"\r\n"),
        (None, Some(l)) => (&raw[..l], &raw[l + 2..], b"\n"),
        (None, None) => (raw, &[], b"\r\n"),
    }
}

/// Header fields, each with its continuation lines, as raw byte slices.
fn fields(block: &[u8]) -> Vec<&[u8]> {
    let mut out: Vec<&[u8]> = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < block.len() {
        if block[i] == b'\n' {
            let next = block.get(i + 1).copied();
            if !matches!(next, Some(b' ' | b'\t')) {
                out.push(&block[start..=i]);
                start = i + 1;
            }
        }
        i += 1;
    }
    if start < block.len() {
        out.push(&block[start..]);
    }
    out
}

fn name(field: &[u8]) -> String {
    let end = field.iter().position(|&b| b == b':').unwrap_or(0);
    String::from_utf8_lossy(&field[..end])
        .trim()
        .to_ascii_lowercase()
}

/// A field's value, unfolded onto one line.
fn value(field: &[u8]) -> String {
    let start = field.iter().position(|&b| b == b':').map_or(0, |i| i + 1);
    String::from_utf8_lossy(&field[start..])
        .split(['\r', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The display name for the rewritten From: the original's name, else its address.
/// Encoded words and quotes can't go inside a quoted string, so those fall back to the
/// address.
fn display(from: &str) -> String {
    let (name, addr) = match from.rsplit_once('<') {
        Some((n, a)) => (
            n.trim().trim_matches('"').trim(),
            a.trim_end_matches('>').trim(),
        ),
        None => ("", from.trim()),
    };
    let ok = |s: &str| !s.is_empty() && !s.contains("=?") && !s.contains(['"', '\\']);
    let pick = if ok(name) { name } else { addr };
    pick.chars().filter(|c| !c.is_control()).collect()
}

/// The released copy: From is `"<name> via <rcpt_domain>" <released_from>`, the original
/// From becomes Reply-To (unless one exists) and `X-Original-From`, the original
/// Message-ID is kept in `X-Original-Message-ID` (Cloudflare sets its own), an
/// `X-ECONFRI-Released` field records the token, and only [`KEEP`] fields are copied.
/// The body is unchanged.
pub fn rewrite(raw: &[u8], released_from: &str, rcpt_domain: &str, token: &str) -> Vec<u8> {
    let (block, body, eol) = split(raw);
    let all = fields(block);
    let original_from = all
        .iter()
        .find(|f| name(f) == "from")
        .map(|f| value(f))
        .unwrap_or_default();
    let has_reply_to = all.iter().any(|f| name(f) == "reply-to");
    // Cloudflare replaces Message-ID on send, so the original travels in an X- field.
    let original_id = all
        .iter()
        .find(|f| name(f) == "message-id")
        .map(|f| value(f));

    let mut out = Vec::with_capacity(raw.len() + 256);
    let mut line = |s: String| {
        out.extend_from_slice(s.as_bytes());
        out.extend_from_slice(eol);
    };
    line(format!(
        "From: \"{} via {rcpt_domain}\" <{released_from}>",
        display(&original_from)
    ));
    if !original_from.is_empty() {
        line(format!("X-Original-From: {original_from}"));
        if !has_reply_to {
            line(format!("Reply-To: {original_from}"));
        }
    }
    if let Some(id) = original_id.filter(|id| !id.is_empty()) {
        line(format!("X-Original-Message-ID: {id}"));
    }
    line(format!("X-ECONFRI-Released: token={token}; paid"));
    for f in all {
        if !KEEP.contains(&name(f).as_str()) {
            continue;
        }
        out.extend_from_slice(f);
        if !f.ends_with(b"\n") {
            out.extend_from_slice(eol);
        }
    }
    out.extend_from_slice(eol);
    out.extend_from_slice(body);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const RAW: &[u8] = b"Received: by mx.example.net; Sun, 6 Dec 2026\r\n\
DKIM-Signature: v=1; a=rsa-sha256; d=example.net;\r\n\tb=abc\r\n\
From: Alice Smith <alice@example.net>\r\n\
To: bob@example.org\r\n\
Subject: Hello\r\n\
Message-ID: <m1@example.net>\r\n\
Content-Type: text/plain\r\n\
\r\n\
Body line 1\r\n\r\nBody line 3\r\n";

    fn text(raw: &[u8]) -> String {
        String::from_utf8(rewrite(raw, "released@example.org", "example.org", "t0k")).unwrap()
    }

    #[test]
    fn rewrites_from_and_keeps_the_rest() {
        let out = text(RAW);
        assert!(out.starts_with(
            "From: \"Alice Smith via example.org\" <released@example.org>\r\n\
             X-Original-From: Alice Smith <alice@example.net>\r\n\
             Reply-To: Alice Smith <alice@example.net>\r\n\
             X-Original-Message-ID: <m1@example.net>\r\n\
             X-ECONFRI-Released: token=t0k; paid\r\n"
        ));
        assert!(!out.contains("DKIM-Signature"));
        assert!(
            !out.contains("\tb=abc"),
            "folded continuation dropped with its field"
        );
        assert!(
            !out.contains("Received:"),
            "trace fields can't be sent again"
        );
        assert!(out.contains("Subject: Hello\r\nMessage-ID: <m1@example.net>\r\n"));
        assert!(out.ends_with("\r\n\r\nBody line 1\r\n\r\nBody line 3\r\n"));
        assert_eq!(
            out.matches("From:").count(),
            2,
            "new From and X-Original-From only"
        );
    }

    #[test]
    fn keeps_an_existing_reply_to() {
        let raw = b"From: a@example.net\r\nReply-To: list@example.net\r\n\r\nx";
        let out = text(raw);
        assert!(out.contains("Reply-To: list@example.net"));
        assert_eq!(out.matches("Reply-To:").count(), 1);
        assert!(out.starts_with("From: \"a@example.net via example.org\""));
    }

    #[test]
    fn encoded_names_fall_back_to_the_address() {
        let raw = b"From: =?utf-8?q?J=C3=B6rg?= <j@example.net>\n\nbody";
        let out = text(raw);
        assert!(out.starts_with("From: \"j@example.net via example.org\""));
        assert!(out.contains("\n\nbody"), "LF-only messages keep LF");
    }

    #[test]
    fn body_bytes_survive_untouched() {
        let mut raw = b"From: a@example.net\r\n\r\n".to_vec();
        raw.extend_from_slice(&[0xff, 0x00, 0x80, b'\r', b'\n']);
        let out = rewrite(&raw, "r@example.org", "example.org", "t");
        assert!(out.ends_with(&[b'\r', b'\n', b'\r', b'\n', 0xff, 0x00, 0x80, b'\r', b'\n']));
    }
}
