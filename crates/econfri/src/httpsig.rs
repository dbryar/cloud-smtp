//! Signed payment by a sending service (draft 6.2.1): RFC 9421 HTTP Message Signatures
//! with Ed25519, keyed from DNS.
//!
//! A sending service that pays for its own mail publishes:
//! - a policy record, TXT at `_econfri.<mta-domain>`: `v=ECONFRI1`. Its presence means
//!   the service pays, so the receiver refuses direct payment for that MTA domain.
//! - one or more keys, TXT at `<selector>._econfri.<mta-domain>`:
//!   `v=ECONFRI1; k=ed25519; p=<base64 of the 32-byte public key>`.
//!
//! Its `POST /t/{token}/pay` carries `Signature-Input` and `Signature` (RFC 9421) over
//! at least `"@method" "@target-uri" "payment-signature"`, with `created`, `alg="ed25519"`
//! and `keyid="<selector>._econfri.<mta-domain>"`. The key id must sit under the token's
//! own MTA domain, so one service can't pay for another's mail.

use crate::x402::b64_decode;
use ed25519_dalek::{Signature, VerifyingKey};

/// Components every payment signature must cover.
pub const REQUIRED: &[&str] = &["@method", "@target-uri", "payment-signature"];
/// How far `created` may be from the receiver's clock, either way.
pub const MAX_SKEW_SECS: u64 = 300;

/// One signature from the `Signature-Input` field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureInput {
    pub label: String,
    pub components: Vec<String>,
    pub created: Option<u64>,
    pub keyid: Option<String>,
    pub alg: Option<String>,
    /// The serialized inner list with its parameters, exactly as received: the
    /// `@signature-params` line of the signature base.
    pub params: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SigError {
    Malformed(&'static str),
    MissingComponent(String),
    Stale,
    WrongAlgorithm,
    /// The key id isn't under the token's MTA domain.
    WrongKey,
    BadKey,
    BadSignature,
}

/// Parses the first signature in a `Signature-Input` field value, e.g.
/// `sig1=("@method" "@target-uri" "payment-signature");created=1;keyid="a._econfri.x";alg="ed25519"`.
pub fn parse_input(field: &str) -> Result<SignatureInput, SigError> {
    let field = field.trim();
    let eq = field.find('=').ok_or(SigError::Malformed("no label"))?;
    let label = field[..eq].trim().to_string();
    if label.is_empty()
        || !label
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    {
        return Err(SigError::Malformed("label"));
    }
    let rest = field[eq + 1..].trim();
    let rest = rest
        .strip_prefix('(')
        .ok_or(SigError::Malformed("no inner list"))?;
    let close = rest.find(')').ok_or(SigError::Malformed("unclosed list"))?;
    let components = rest[..close]
        .split_whitespace()
        .map(|c| {
            c.strip_prefix('"')
                .and_then(|c| c.strip_suffix('"'))
                .map(str::to_string)
                .ok_or(SigError::Malformed("component"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    // The parameters run to the end of this member (a following member starts at ", ").
    let after = &rest[close + 1..];
    let end = after.find(", ").unwrap_or(after.len());
    let param_str = &after[..end];
    let mut input = SignatureInput {
        label,
        components,
        created: None,
        keyid: None,
        alg: None,
        params: format!("({}){param_str}", &rest[..close]),
    };
    for p in param_str.split(';').filter(|p| !p.trim().is_empty()) {
        let (k, v) = p.split_once('=').ok_or(SigError::Malformed("parameter"))?;
        let unq = || v.trim().trim_matches('"').to_string();
        match k.trim() {
            "created" => {
                input.created = Some(
                    v.trim()
                        .parse()
                        .map_err(|_| SigError::Malformed("created"))?,
                )
            }
            "keyid" => input.keyid = Some(unq()),
            "alg" => input.alg = Some(unq()),
            _ => {}
        }
    }
    Ok(input)
}

/// The signature bytes labelled `label` in a `Signature` field value (`sig1=:<base64>:`).
pub fn parse_signature(field: &str, label: &str) -> Result<Vec<u8>, SigError> {
    for member in field.split(',') {
        let Some((l, v)) = member.split_once('=') else {
            continue;
        };
        if l.trim() != label {
            continue;
        }
        let v = v.trim();
        let b64 = v
            .strip_prefix(':')
            .and_then(|v| v.strip_suffix(':'))
            .ok_or(SigError::Malformed("signature"))?;
        return b64_decode(b64).ok_or(SigError::Malformed("signature base64"));
    }
    Err(SigError::Malformed("no signature for label"))
}

/// The RFC 9421 signature base. `component` returns the value of each covered
/// component (`@method`, `@target-uri`, or a lowercased header name).
pub fn signature_base(
    input: &SignatureInput,
    component: impl Fn(&str) -> Option<String>,
) -> Result<String, SigError> {
    let mut lines = Vec::with_capacity(input.components.len() + 1);
    for c in &input.components {
        let v = component(c).ok_or_else(|| SigError::MissingComponent(c.clone()))?;
        lines.push(format!("\"{c}\": {}", v.trim()));
    }
    lines.push(format!("\"@signature-params\": {}", input.params));
    Ok(lines.join("\n"))
}

/// The Ed25519 public key in a key record (`v=ECONFRI1; k=ed25519; p=<base64>`).
pub fn key_from_record(txt: &str) -> Option<[u8; 32]> {
    let mut v = None;
    let mut k = None;
    let mut p = None;
    for tag in txt.split(';') {
        let Some((name, value)) = tag.split_once('=') else {
            continue;
        };
        let value: String = value.split_whitespace().collect();
        match name.trim() {
            "v" => v = Some(value),
            "k" => k = Some(value),
            "p" => p = Some(value),
            _ => {}
        }
    }
    if v.as_deref() != Some("ECONFRI1") || k.as_deref().unwrap_or("ed25519") != "ed25519" {
        return None;
    }
    b64_decode(&p?)?.try_into().ok()
}

/// Whether a policy record says the domain's service pays (`v=ECONFRI1`, first tag).
pub fn is_policy(txt: &str) -> bool {
    txt.split(';')
        .next()
        .is_some_and(|t| t.split_whitespace().collect::<String>() == "v=ECONFRI1")
}

/// Checks a parsed signature's parameters before its key is fetched: the required
/// components are covered, it is fresh, Ed25519, and keyed under `mta_domain`.
/// Returns the key's DNS name.
pub fn check_input(input: &SignatureInput, mta_domain: &str, now: u64) -> Result<String, SigError> {
    for r in REQUIRED {
        if !input.components.iter().any(|c| c == r) {
            return Err(SigError::MissingComponent((*r).to_string()));
        }
    }
    let created = input.created.ok_or(SigError::Malformed("no created"))?;
    if created.abs_diff(now) > MAX_SKEW_SECS {
        return Err(SigError::Stale);
    }
    if input.alg.as_deref() != Some("ed25519") {
        return Err(SigError::WrongAlgorithm);
    }
    let keyid = input
        .keyid
        .clone()
        .ok_or(SigError::WrongKey)?
        .to_ascii_lowercase();
    let suffix = format!("._econfri.{}", mta_domain.to_ascii_lowercase());
    let selector = keyid.strip_suffix(&suffix).ok_or(SigError::WrongKey)?;
    if selector.is_empty()
        || !selector
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(SigError::WrongKey);
    }
    Ok(keyid)
}

pub fn verify(base: &str, signature: &[u8], key: &[u8; 32]) -> Result<(), SigError> {
    let key = VerifyingKey::from_bytes(key).map_err(|_| SigError::BadKey)?;
    let sig = Signature::from_slice(signature).map_err(|_| SigError::BadSignature)?;
    key.verify_strict(base.as_bytes(), &sig)
        .map_err(|_| SigError::BadSignature)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::x402::b64_encode;
    use ed25519_dalek::{Signer, SigningKey};

    const NOW: u64 = 1_800_000_000;

    fn key() -> SigningKey {
        SigningKey::from_bytes(&[7u8; 32])
    }

    fn input(keyid: &str, created: u64) -> String {
        format!(
            "sig1=(\"@method\" \"@target-uri\" \"payment-signature\");created={created};keyid=\"{keyid}\";alg=\"ed25519\""
        )
    }

    fn component(c: &str) -> Option<String> {
        match c {
            "@method" => Some("POST".into()),
            "@target-uri" => Some("https://pay.example.org/t/abc/pay".into()),
            "payment-signature" => Some("eyJ4NDAyVmVyc2lvbiI6Mn0=".into()),
            _ => None,
        }
    }

    fn signed(keyid: &str, created: u64) -> (SignatureInput, Vec<u8>) {
        let inp = parse_input(&input(keyid, created)).unwrap();
        let base = signature_base(&inp, component).unwrap();
        let sig = key().sign(base.as_bytes()).to_bytes().to_vec();
        (inp, sig)
    }

    #[test]
    fn parses_input_and_builds_the_base() {
        let inp = parse_input(&input("s1._econfri.example.net", NOW)).unwrap();
        assert_eq!(inp.label, "sig1");
        assert_eq!(
            inp.components,
            vec!["@method", "@target-uri", "payment-signature"]
        );
        assert_eq!(inp.created, Some(NOW));
        assert_eq!(inp.alg.as_deref(), Some("ed25519"));
        let base = signature_base(&inp, component).unwrap();
        assert_eq!(
            base,
            "\"@method\": POST\n\
             \"@target-uri\": https://pay.example.org/t/abc/pay\n\
             \"payment-signature\": eyJ4NDAyVmVyc2lvbiI6Mn0=\n\
             \"@signature-params\": (\"@method\" \"@target-uri\" \"payment-signature\");created=1800000000;keyid=\"s1._econfri.example.net\";alg=\"ed25519\""
        );
    }

    #[test]
    fn verifies_a_good_signature_only() {
        let (inp, sig) = signed("s1._econfri.example.net", NOW);
        let pk = key().verifying_key().to_bytes();
        let base = signature_base(&inp, component).unwrap();
        assert_eq!(verify(&base, &sig, &pk), Ok(()));
        let tampered = base.replace("abc", "abd");
        assert_eq!(verify(&tampered, &sig, &pk), Err(SigError::BadSignature));
        let field = format!("sig1=:{}:", b64_encode(&sig));
        assert_eq!(parse_signature(&field, "sig1").unwrap(), sig);
    }

    #[test]
    fn key_must_belong_to_the_token_domain() {
        let (inp, _) = signed("s1._econfri.example.net", NOW);
        assert_eq!(
            check_input(&inp, "example.net", NOW).unwrap(),
            "s1._econfri.example.net"
        );
        assert_eq!(check_input(&inp, "other.net", NOW), Err(SigError::WrongKey));
        let (inp, _) = signed("s1._econfri.example.net.evil.com", NOW);
        assert_eq!(
            check_input(&inp, "example.net", NOW),
            Err(SigError::WrongKey)
        );
        let (inp, _) = signed("._econfri.example.net", NOW);
        assert_eq!(
            check_input(&inp, "example.net", NOW),
            Err(SigError::WrongKey)
        );
    }

    #[test]
    fn stale_or_incomplete_signatures_fail() {
        let (inp, _) = signed("s1._econfri.example.net", NOW - MAX_SKEW_SECS - 1);
        assert_eq!(check_input(&inp, "example.net", NOW), Err(SigError::Stale));
        let partial = parse_input("sig1=(\"@method\" \"@target-uri\");created=1800000000;keyid=\"s1._econfri.example.net\";alg=\"ed25519\"").unwrap();
        assert_eq!(
            check_input(&partial, "example.net", NOW),
            Err(SigError::MissingComponent("payment-signature".into()))
        );
        let rsa = parse_input("sig1=(\"@method\" \"@target-uri\" \"payment-signature\");created=1800000000;keyid=\"s1._econfri.example.net\";alg=\"rsa-pss-sha512\"").unwrap();
        assert_eq!(
            check_input(&rsa, "example.net", NOW),
            Err(SigError::WrongAlgorithm)
        );
    }

    #[test]
    fn records() {
        let pk = key().verifying_key().to_bytes();
        let rec = format!("v=ECONFRI1; k=ed25519; p={}", b64_encode(&pk));
        assert_eq!(key_from_record(&rec), Some(pk));
        assert_eq!(
            key_from_record(&format!("v=ECONFRI1; p={}", b64_encode(&pk))),
            Some(pk)
        );
        assert_eq!(
            key_from_record(&format!("v=ECONFRI1; k=rsa; p={}", b64_encode(&pk))),
            None
        );
        assert_eq!(key_from_record("v=DKIM1; p=abc"), None);
        assert!(is_policy("v=ECONFRI1"));
        assert!(is_policy("v=ECONFRI1; rua=mailto:x@y"));
        assert!(!is_policy("v=spf1 -all"));
    }

    #[test]
    fn only_the_first_member_is_used() {
        let two = format!(
            "{}, sig2=(\"@method\");created=1",
            input("s1._econfri.example.net", NOW)
        );
        let inp = parse_input(&two).unwrap();
        assert!(!inp.params.contains("sig2"));
        assert!(inp.params.ends_with("alg=\"ed25519\""));
    }
}
