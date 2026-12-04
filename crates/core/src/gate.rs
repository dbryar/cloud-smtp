//! The 402 gate: price for a sender below the threshold, and the payment token.
//!
//! Design: `docs/design/concepts/gate-economics/README.md`.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Prices are whole micro-USD (1 USD = 1_000_000). Never rounded to cents.
pub type MicroUsd = u64;

/// Gate pricing parameters, read from the `config:v1` KV entry.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CostConfig {
    /// Score at or above which mail passes free (first contact is free).
    pub threshold: f64,
    /// Price just below the threshold, in micro-USD.
    pub base_musd: f64,
    /// Curve steepness. `ln(10_000)` makes the price at score 0 equal 10 000 × base.
    pub exponent: f64,
}

impl Default for CostConfig {
    fn default() -> Self {
        Self {
            threshold: 50.0,
            base_musd: 100.0, // 0.0001 USD
            exponent: 9.21,
        }
    }
}

/// Price to pass the gate at `score`, or `None` when the score passes free.
///
/// `price(s) = max(1, ceil(base · e^(k · (1 − s/T))))` µUSD for `0 ≤ s < T`.
/// Scores below 0 are priced as 0. A non-finite score is treated as 0 (most expensive).
pub fn price(score: f64, cfg: &CostConfig) -> Option<MicroUsd> {
    let score = if score.is_finite() {
        score.max(0.0)
    } else {
        0.0
    };
    if score >= cfg.threshold {
        return None;
    }
    let raw = cfg.base_musd * (cfg.exponent * (1.0 - score / cfg.threshold)).exp();
    // Saturating float-to-int cast; at least 1 µUSD so the gate is never free.
    Some((raw.ceil() as MicroUsd).max(1))
}

/// Payment token for a (sending MTA, envelope sender, recipient) triple.
///
/// `hex(sha256(lower(mta_domain) | "|" | lower(mail_from) | "|" | lower(rcpt_to)))`.
/// A single `|` separates the fields (not `||`, which reads as OR).
///
/// A plain separator is only unambiguous if the fields can't shift across it. A local part
/// may legally contain `|` (RFC 5321 atext), so `mail_from` is allowed to; `mta_domain` (a
/// domain) and `rcpt_to` (one of our own validated addresses) must not. The first and last
/// `|` are then always the field boundaries, so distinct triples never share a preimage.
/// Returns `None` when `mta_domain` or `rcpt_to` contains `|`.
pub fn token_hash(mta_domain: &str, mail_from: &str, rcpt_to: &str) -> Option<String> {
    let mta_domain = mta_domain.trim().to_ascii_lowercase();
    let rcpt_to = rcpt_to.trim().to_ascii_lowercase();
    if mta_domain.contains('|') || rcpt_to.contains('|') {
        return None;
    }
    let mut h = Sha256::new();
    h.update(mta_domain);
    h.update(b"|");
    h.update(mail_from.trim().to_ascii_lowercase());
    h.update(b"|");
    h.update(rcpt_to);
    Some(hex::encode(h.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const USD: f64 = 1_000_000.0;

    #[test]
    fn at_or_above_threshold_is_free() {
        let cfg = CostConfig::default();
        assert_eq!(price(50.0, &cfg), None);
        assert_eq!(price(99.0, &cfg), None);
    }

    #[test]
    fn just_below_threshold_is_never_free() {
        // Go rounded to cents and charged $0.00 for 45..50; this must not regress.
        let cfg = CostConfig::default();
        for s in [45.0, 49.0, 49.999] {
            assert!(price(s, &cfg).unwrap() >= 100, "score {s}");
        }
    }

    #[test]
    fn price_rises_strictly_as_score_falls() {
        let cfg = CostConfig::default();
        let mut last = 0;
        for s in (0..50).rev() {
            let p = price(f64::from(s), &cfg).unwrap();
            assert!(p > last, "score {s}: {p} <= {last}");
            last = p;
        }
    }

    #[test]
    fn default_curve_is_microtransaction_scale() {
        let cfg = CostConfig::default();
        let usd = |s: f64| price(s, &cfg).unwrap() as f64 / USD;
        assert!((0.0001..0.0002).contains(&usd(49.0)));
        assert!((0.3..0.5).contains(&usd(5.0)));
        assert!((0.99..1.01).contains(&usd(0.0)));
    }

    #[test]
    fn negative_and_nan_scores_price_as_zero() {
        let cfg = CostConfig::default();
        assert_eq!(price(-10.0, &cfg), price(0.0, &cfg));
        assert_eq!(price(f64::NAN, &cfg), price(0.0, &cfg));
    }

    #[test]
    fn token_uses_single_pipe_and_ignores_case() {
        let expected = hex::encode(Sha256::digest(b"mta.example|a@example.net|b@example.org"));
        assert_eq!(
            token_hash("mta.example", "a@example.net", "b@example.org").as_deref(),
            Some(expected.as_str())
        );
        assert_eq!(
            token_hash(" MTA.Example ", "A@Example.net", "B@EXAMPLE.org").as_deref(),
            Some(expected.as_str())
        );
    }

    #[test]
    fn pipe_allowed_only_in_mail_from() {
        assert!(token_hash("mta.example", "odd|local@example.net", "b@example.org").is_some());
        assert_eq!(token_hash("a|b", "c@x", "d@y"), None);
        assert_eq!(token_hash("a", "c@x", "d|e@y"), None);
    }

    #[test]
    fn fields_cannot_shift_across_the_separator() {
        // With pipes barred from the outer fields, moving a boundary changes some outer
        // field, so either the input is rejected or the hash differs.
        let base = token_hash("m", "x|y@s", "r@d");
        assert_ne!(base, token_hash("m", "x", "y@s|r@d")); // rcpt_to with '|' -> None
        assert_ne!(base, token_hash("m|x", "y@s", "r@d")); // mta_domain with '|' -> None
        assert_ne!(base, token_hash("m", "x|y@s|r", "d"));
    }
}
