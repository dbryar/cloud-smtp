//! The signed payment request (draft "Signed Payment Request") and the receiver policy
//! record (draft "Receiver Policy Record").
//!
//! The receiver puts a code challenge `c=` in its SMTP reply and keeps the code verifier.
//! Its 402 response carries a JWS (EdDSA) over the quote, including the verifier. A payer
//! checks the JWS against the key in the recipient's DNS, the verifier against the `c=` it
//! saw, the token and Message-IDs against mail it sent, and the payee and amount against
//! the policy record, before it pays. Design: `docs/design/concepts/receiver-policy/`.

use crate::gate::MicroUsd;
use crate::x402::{b64_decode, b64_encode};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Base64url without padding (RFC 7515, RFC 7636).
pub fn b64url(data: &[u8]) -> String {
    b64_encode(data)
        .trim_end_matches('=')
        .replace('+', "-")
        .replace('/', "_")
}

/// A code verifier from 32 random octets: their base64url form (43 characters).
pub fn verifier(random: &[u8; 32]) -> String {
    b64url(random)
}

/// The code challenge for a verifier, as PKCE S256 (RFC 7636 section 4.2): the base64url
/// SHA-256 of the verifier's ASCII form.
pub fn code_challenge(verifier: &str) -> String {
    b64url(&Sha256::digest(verifier.as_bytes()))
}

/// The `mid` of a message: lowercase hex SHA-256 of its Message-ID field value, trimmed.
pub fn mid(message_id: &str) -> String {
    hex::encode(Sha256::digest(message_id.trim().as_bytes()))
}

/// One message in the quote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub mid: String,
    pub price: String,
}

/// The claims of a signed payment request. The subject of a message is never included.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claims {
    /// The recipient domain.
    pub iss: String,
    pub rcpt: String,
    pub from: String,
    pub tok: String,
    /// The code verifier.
    pub cv: String,
    pub items: Vec<Item>,
    /// The quote's total, as in the challenge text.
    pub amt: String,
    pub cur: String,
    /// CAIP-2 network.
    pub net: String,
    #[serde(rename = "payTo")]
    pub pay_to: String,
    pub iat: u64,
    pub exp: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    pub alg: String,
    pub kid: String,
}

/// Signs `claims` as a compact JWS with `alg` EdDSA and `kid` the selector.
pub fn sign(claims: &Claims, kid: &str, key: &SigningKey) -> String {
    let header = Header {
        alg: "EdDSA".into(),
        kid: kid.into(),
    };
    let h = b64url(
        serde_json::to_string(&header)
            .unwrap_or_default()
            .as_bytes(),
    );
    let c = b64url(serde_json::to_string(claims).unwrap_or_default().as_bytes());
    let input = format!("{h}.{c}");
    let sig = key.sign(input.as_bytes());
    format!("{input}.{}", b64url(&sig.to_bytes()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JwsError {
    Malformed,
    /// Not EdDSA.
    Algorithm,
    BadSignature,
}

/// The header and claims of a JWS, without checking the signature: the payer needs `kid`
/// and `iss` to find the key first.
pub fn peek(jws: &str) -> Result<(Header, Claims), JwsError> {
    let mut parts = jws.split('.');
    let (Some(h), Some(c), Some(_), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(JwsError::Malformed);
    };
    let header: Header = b64_decode(h)
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or(JwsError::Malformed)?;
    if header.alg != "EdDSA" {
        return Err(JwsError::Algorithm);
    }
    let claims: Claims = b64_decode(c)
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or(JwsError::Malformed)?;
    Ok((header, claims))
}

/// Check (1)'s signature half: the JWS verifies with `key`. Returns its claims.
pub fn verify(jws: &str, key: &[u8; 32]) -> Result<Claims, JwsError> {
    let (_, claims) = peek(jws)?;
    let (input, sig) = jws.rsplit_once('.').ok_or(JwsError::Malformed)?;
    let sig: [u8; 64] = b64_decode(sig)
        .and_then(|b| b.try_into().ok())
        .ok_or(JwsError::Malformed)?;
    let key = VerifyingKey::from_bytes(key).map_err(|_| JwsError::BadSignature)?;
    key.verify(input.as_bytes(), &Signature::from_bytes(&sig))
        .map_err(|_| JwsError::BadSignature)?;
    Ok(claims)
}

/// The receiver policy record at `_econfri-pay.<domain>`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Policy {
    /// (CAIP-2 network, address) pairs.
    pub pay: Vec<(String, String)>,
    pub cur: String,
    pub basis: String,
    pub base_musd: Option<MicroUsd>,
    /// Binding, and never above [`MAX_PRICE_MUSD`].
    pub max_musd: MicroUsd,
    pub fc: Option<String>,
    pub selectors: Vec<String>,
    /// `t=y`: the receiver takes test-network payment only ([`is_testnet`]).
    pub testing: bool,
}

/// CAIP-2 networks known to be test networks, whose coins have no value. A network not
/// listed here is treated as a main network, so a `t=y` receiver can't be paid on it.
pub const TESTNETS: &[&str] = &[
    "eip155:84532",                            // Base Sepolia
    "eip155:11155111",                         // Ethereum Sepolia
    "eip155:421614",                           // Arbitrum Sepolia
    "eip155:11155420",                         // OP Sepolia
    "eip155:80002",                            // Polygon Amoy
    "eip155:43113",                            // Avalanche Fuji
    "solana:EtWTRABZaYq6iMfeYKouRu166VU2xqa1", // Solana devnet
    "solana:4uhcVJyU9pJkvQyS88uRDiswHXSammHg", // Solana testnet
];

/// Whether `net` is a known test network.
pub fn is_testnet(net: &str) -> bool {
    TESTNETS.contains(&net)
}

/// ECONFRI-MAX-PRICE: 1 USD.
pub const MAX_PRICE_MUSD: MicroUsd = 1_000_000;

/// A decimal USD amount ("0.05") as micro-USD, rounding down.
pub fn parse_musd(s: &str) -> Option<MicroUsd> {
    let s = s.trim();
    let (whole, frac) = s.split_once('.').unwrap_or((s, ""));
    if whole.is_empty() && frac.is_empty() {
        return None;
    }
    let whole: u64 = if whole.is_empty() {
        0
    } else {
        whole.parse().ok()?
    };
    let frac: String = frac.chars().chain(std::iter::repeat('0')).take(6).collect();
    if !frac.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    whole
        .checked_mul(1_000_000)?
        .checked_add(frac.parse().ok()?)
}

/// Parses a policy record. `None` unless its first tag is `v=ECONFRI1`.
pub fn parse_policy(txt: &str) -> Option<Policy> {
    let mut tags = txt
        .split(';')
        .filter_map(|t| t.split_once('='))
        .map(|(k, v)| (k.trim(), v.split_whitespace().collect::<String>()));
    if tags.next()? != ("v", "ECONFRI1".to_string()) {
        return None;
    }
    let mut p = Policy {
        cur: "USD".into(),
        basis: "rep".into(),
        max_musd: MAX_PRICE_MUSD,
        ..Policy::default()
    };
    for (k, v) in tags {
        match k {
            "pay" => {
                p.pay = v
                    .split(',')
                    .filter_map(|e| e.rsplit_once(':'))
                    .map(|(net, addr)| (net.to_string(), addr.to_string()))
                    .collect();
            }
            "cur" => p.cur = v,
            "basis" => p.basis = v,
            "base" => p.base_musd = parse_musd(&v),
            "max" => p.max_musd = parse_musd(&v)?.min(MAX_PRICE_MUSD),
            "fc" => p.fc = Some(v),
            "s" => p.selectors = v.split(',').map(str::to_string).collect(),
            "t" => p.testing = v == "y",
            _ => {}
        }
    }
    Some(p)
}

/// What the payer is asked to authorize.
pub struct Transfer<'a> {
    pub net: &'a str,
    pub pay_to: &'a str,
    pub amount_musd: MicroUsd,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckError {
    /// (1) `iss` isn't the domain of `rcpt`.
    Issuer,
    /// (2) SHA-256 of `cv` doesn't match the `c=` the payer saw.
    Verifier,
    /// (3) The token or a Message-ID isn't mail the payer sent.
    NotOurMail,
    /// (4) The transfer's payee or network isn't the signed one, or isn't in the record.
    Payee,
    /// (4) The amount is above `amt` or the record's `max`.
    Amount,
    /// (5) Expired.
    Expired,
    /// The record has `t=y` and the transfer isn't on a known test network. Unlike the
    /// five checks, a payer refuses this even while the receiver is testing.
    MainnetWhileTesting,
}

/// Checks (1) to (5), on claims whose signature has already verified against the key
/// named by `kid` under `iss`. `sent(tok, mid)` says whether the payer sent that message
/// under that token.
pub fn check(
    claims: &Claims,
    policy: &Policy,
    reply_challenge: &str,
    sent: impl Fn(&str, &str) -> bool,
    transfer: &Transfer<'_>,
    now: u64,
) -> Result<(), CheckError> {
    if policy.testing && !is_testnet(transfer.net) {
        return Err(CheckError::MainnetWhileTesting);
    }
    let rcpt_domain = claims.rcpt.rsplit_once('@').map(|(_, d)| d);
    if rcpt_domain.map(str::to_ascii_lowercase) != Some(claims.iss.to_ascii_lowercase()) {
        return Err(CheckError::Issuer);
    }
    if code_challenge(&claims.cv) != reply_challenge.trim() {
        return Err(CheckError::Verifier);
    }
    if claims.items.is_empty() || !claims.items.iter().all(|i| sent(&claims.tok, &i.mid)) {
        return Err(CheckError::NotOurMail);
    }
    let in_record = policy
        .pay
        .iter()
        .any(|(n, a)| n == transfer.net && a.eq_ignore_ascii_case(transfer.pay_to));
    if transfer.net != claims.net
        || !transfer.pay_to.eq_ignore_ascii_case(&claims.pay_to)
        || !in_record
    {
        return Err(CheckError::Payee);
    }
    let amt = parse_musd(&claims.amt).ok_or(CheckError::Amount)?;
    if transfer.amount_musd > amt || amt > policy.max_musd {
        return Err(CheckError::Amount);
    }
    if claims.exp <= now {
        return Err(CheckError::Expired);
    }
    Ok(())
}

/// A micro-USD amount as the challenge text writes it ("0.000631").
pub fn usd(musd: MicroUsd) -> String {
    format!("{}.{:06}", musd / 1_000_000, musd % 1_000_000)
}

/// The claims for a token's current quote, or `None` when the token has no verifier
/// (the receiver wasn't signing when it was challenged) or nothing is payable.
pub fn claims_for(
    token: &str,
    state: &crate::token::State,
    net: &str,
    pay_to: &str,
    now: u64,
) -> Option<Claims> {
    if state.verifier.is_empty() {
        return None;
    }
    let payable: Vec<_> = state.payable(now).collect();
    let exp = payable.iter().map(|h| h.expires_at).min()? - crate::token::EXPIRY_MARGIN_SECS;
    Some(Claims {
        iss: state
            .rcpt_to
            .rsplit_once('@')
            .map(|(_, d)| d.to_ascii_lowercase())?,
        rcpt: state.rcpt_to.clone(),
        from: state.mail_from.clone(),
        tok: token.to_string(),
        cv: state.verifier.clone(),
        items: payable
            .iter()
            .map(|h| Item {
                mid: h.mid.clone(),
                price: usd(h.price_musd),
            })
            .collect(),
        amt: usd(state.total(now)),
        cur: "USD".into(),
        net: net.to_string(),
        pay_to: pay_to.to_string(),
        iat: now,
        exp,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_challenge_matches_rfc7636_appendix_b() {
        assert_eq!(
            code_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        assert_eq!(verifier(&[7u8; 32]).len(), 43);
    }

    fn key() -> SigningKey {
        SigningKey::from_bytes(&[9u8; 32])
    }

    fn claims() -> Claims {
        Claims {
            iss: "example.com".into(),
            rcpt: "alice@example.com".into(),
            from: "sales@sender.example".into(),
            tok: "ab".repeat(32),
            cv: "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".into(),
            items: vec![Item {
                mid: mid("<m1@sender.example>"),
                price: "0.000631".into(),
            }],
            amt: "0.000631".into(),
            cur: "USD".into(),
            net: "eip155:8453".into(),
            pay_to: "0xAbC".into(),
            iat: 100,
            exp: 1000,
        }
    }

    fn policy() -> Policy {
        parse_policy("v=ECONFRI1; pay=eip155:8453:0xabc; basis=rep; base=0.0001; max=0.05; s=mx1")
            .unwrap()
    }

    const C: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";

    fn transfer(pay_to: &str, amount: MicroUsd) -> Transfer<'_> {
        Transfer {
            net: "eip155:8453",
            pay_to,
            amount_musd: amount,
        }
    }

    fn ours(tok: &str, m: &str) -> bool {
        tok == "ab".repeat(32) && m == mid("<m1@sender.example>")
    }

    #[test]
    fn sign_verify_and_all_checks_pass() {
        let jws = sign(&claims(), "mx1", &key());
        let (h, _) = peek(&jws).unwrap();
        assert_eq!(h.kid, "mx1");
        let c = verify(&jws, &key().verifying_key().to_bytes()).unwrap();
        assert_eq!(c, claims());
        assert_eq!(
            check(&c, &policy(), C, ours, &transfer("0xabc", 631), 500),
            Ok(())
        );
    }

    #[test]
    fn a_changed_claim_or_another_key_fails_the_signature() {
        let jws = sign(&claims(), "mx1", &key());
        let other = SigningKey::from_bytes(&[1u8; 32])
            .verifying_key()
            .to_bytes();
        assert_eq!(verify(&jws, &other), Err(JwsError::BadSignature));
        let mut parts: Vec<String> = jws.split('.').map(str::to_string).collect();
        let mut c = claims();
        c.pay_to = "0xevil".into();
        parts[1] = b64url(serde_json::to_string(&c).unwrap().as_bytes());
        let tampered = parts.join(".");
        assert_eq!(
            verify(&tampered, &key().verifying_key().to_bytes()),
            Err(JwsError::BadSignature)
        );
    }

    #[test]
    fn each_check_refuses() {
        let p = policy();
        let ok = transfer("0xabc", 631);
        let mut c = claims();
        c.iss = "other.example".into();
        assert_eq!(check(&c, &p, C, ours, &ok, 500), Err(CheckError::Issuer));

        c = claims();
        c.cv = "x".repeat(43);
        assert_eq!(check(&c, &p, C, ours, &ok, 500), Err(CheckError::Verifier));

        c = claims();
        c.items[0].mid = mid("<not-ours@x>");
        assert_eq!(
            check(&c, &p, C, ours, &ok, 500),
            Err(CheckError::NotOurMail)
        );

        // A proxied page swapping the payee.
        assert_eq!(
            check(&claims(), &p, C, ours, &transfer("0xevil", 631), 500),
            Err(CheckError::Payee)
        );
        // Signed payee not in the record.
        c = claims();
        c.pay_to = "0xdef".into();
        assert_eq!(
            check(&c, &p, C, ours, &transfer("0xdef", 631), 500),
            Err(CheckError::Payee)
        );
        // More than signed, and a quote above the record's max.
        assert_eq!(
            check(&claims(), &p, C, ours, &transfer("0xabc", 632), 500),
            Err(CheckError::Amount)
        );
        c = claims();
        c.amt = "0.06".into();
        assert_eq!(check(&c, &p, C, ours, &ok, 500), Err(CheckError::Amount));

        assert_eq!(
            check(&claims(), &p, C, ours, &ok, 1000),
            Err(CheckError::Expired)
        );
    }

    #[test]
    fn claims_for_a_token_sign_and_pass_the_checks() {
        use crate::token::{ChallengeReason, Held, HoldRequest, State};
        let mut s = State::default();
        let none = claims_for("t", &s, "eip155:8453", "0xabc", 0);
        assert!(none.is_none(), "no verifier, nothing signed");
        s.hold(
            HoldRequest {
                mta_domain: "sender.example".into(),
                mail_from: "sales@sender.example".into(),
                rcpt_to: "alice@example.com".into(),
                held: Held {
                    id: "x".into(),
                    price_musd: 631,
                    received_at: 0,
                    expires_at: 100_000,
                    mid: mid("<m1@sender.example>"),
                    reason: ChallengeReason::Reputation,
                },
                verifier: "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".into(),
                max_musd: None,
            },
            0,
        );
        let tok = "ab".repeat(32);
        let c = claims_for(&tok, &s, "eip155:8453", "0xabc", 10).unwrap();
        assert_eq!(
            (c.iss.as_str(), c.amt.as_str()),
            ("example.com", "0.000631")
        );
        let jws = sign(&c, "mx1", &key());
        let back = verify(&jws, &key().verifying_key().to_bytes()).unwrap();
        assert_eq!(
            check(&back, &policy(), C, ours, &transfer("0xabc", 631), 10),
            Ok(())
        );
    }

    #[test]
    fn policy_record() {
        let p = policy();
        assert_eq!(p.pay, vec![("eip155:8453".into(), "0xabc".into())]);
        assert_eq!((p.base_musd, p.max_musd), (Some(100), 50_000));
        assert_eq!(p.selectors, vec!["mx1".to_string()]);
        assert!(!p.testing);
        let p = parse_policy("v=ECONFRI1; max=5; t=y").unwrap();
        assert_eq!(p.max_musd, MAX_PRICE_MUSD, "capped at ECONFRI-MAX-PRICE");
        assert!(p.testing);
        assert_eq!(parse_policy("pay=x; v=ECONFRI1"), None, "v must be first");
        assert_eq!(parse_musd("0.000631"), Some(631));
        assert_eq!(parse_musd("1"), Some(1_000_000));
        assert_eq!(parse_musd("abc"), None);
    }

    #[test]
    fn a_testing_receiver_takes_testnet_payment_only() {
        let c = claims();
        let mainnet = Policy {
            testing: true,
            ..policy()
        };
        assert_eq!(
            check(&c, &mainnet, C, ours, &transfer("0xabc", 631), 10),
            Err(CheckError::MainnetWhileTesting)
        );
        assert!(is_testnet("eip155:84532"));
        assert!(!is_testnet("eip155:8453"));
        assert!(!is_testnet("eip155:999999"), "unknown means mainnet");
    }
}
