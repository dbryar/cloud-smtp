//! x402 version 2 (`exact` scheme, EVM, EIP-3009) wire types for the pay Worker.
//!
//! Spec: x402-foundation/x402 `specs/x402-specification-v2.md`, `transports-v2/http.md`,
//! `schemes/exact/scheme_exact_evm.md`. The 402 carries a base64 JSON `PaymentRequired`
//! in the `PAYMENT-REQUIRED` header; the payer answers with a base64 JSON
//! `PaymentPayload` in `PAYMENT-SIGNATURE`; the facilitator's `/verify` and `/settle`
//! take `{x402Version, paymentPayload, paymentRequirements}`.
//!
//! USDC has 6 decimals, so one micro-USD is exactly one atomic unit.

use crate::gate::MicroUsd;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const VERSION: u32 = 2;
pub const HEADER_REQUIRED: &str = "PAYMENT-REQUIRED";
pub const HEADER_SIGNATURE: &str = "PAYMENT-SIGNATURE";
pub const HEADER_RESPONSE: &str = "PAYMENT-RESPONSE";

/// The rail: one network and asset, from the pay Worker's configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rail {
    /// CAIP-2, e.g. `eip155:84532` (Base Sepolia).
    pub network: String,
    /// Token contract address.
    pub asset: String,
    /// EIP-712 domain name and version of the token contract.
    pub asset_name: String,
    pub asset_version: String,
    pub pay_to: String,
    pub max_timeout_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Requirements {
    pub scheme: String,
    pub network: String,
    pub amount: String,
    pub asset: String,
    pub pay_to: String,
    pub max_timeout_seconds: u64,
    #[serde(default)]
    pub extra: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Resource {
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaymentRequired {
    pub x402_version: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub resource: Resource,
    pub accepts: Vec<Requirements>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaymentPayload {
    pub x402_version: u32,
    pub accepted: Requirements,
    pub payload: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource: Option<Value>,
}

/// The facilitator's `/verify` answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyResponse {
    pub is_valid: bool,
    #[serde(default)]
    pub invalid_reason: Option<String>,
    #[serde(default)]
    pub payer: Option<String>,
}

/// The facilitator's `/settle` answer; also returned to the payer in `PAYMENT-RESPONSE`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettleResponse {
    pub success: bool,
    #[serde(default)]
    pub transaction: String,
    #[serde(default)]
    pub network: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_reason: Option<String>,
}

pub fn requirements(rail: &Rail, amount: MicroUsd) -> Requirements {
    Requirements {
        scheme: "exact".into(),
        network: rail.network.clone(),
        amount: amount.to_string(),
        asset: rail.asset.clone(),
        pay_to: rail.pay_to.clone(),
        max_timeout_seconds: rail.max_timeout_secs,
        extra: serde_json::json!({ "name": rail.asset_name, "version": rail.asset_version }),
    }
}

pub fn payment_required(
    rail: &Rail,
    amount: MicroUsd,
    url: &str,
    error: Option<&str>,
) -> PaymentRequired {
    PaymentRequired {
        x402_version: VERSION,
        error: error.map(str::to_string),
        resource: Resource {
            url: url.to_string(),
            description: Some("ECONFRI: release of mail held for payment".into()),
            mime_type: Some("application/json".into()),
        },
        accepts: vec![requirements(rail, amount)],
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PayloadError {
    Encoding,
    Version,
    /// The payer accepted terms other than the ones on offer now.
    Terms,
}

/// Decodes a `PAYMENT-SIGNATURE` header and checks it accepts exactly `offered`.
/// `extra` is compared only on the fields we set, so a client adding
/// `assetTransferMethod: "eip3009"` (the default) is fine.
pub fn decode_payment(
    header: &str,
    offered: &Requirements,
) -> Result<PaymentPayload, PayloadError> {
    let bytes = b64_decode(header.trim()).ok_or(PayloadError::Encoding)?;
    let p: PaymentPayload = serde_json::from_slice(&bytes).map_err(|_| PayloadError::Encoding)?;
    if p.x402_version != VERSION {
        return Err(PayloadError::Version);
    }
    let a = &p.accepted;
    let same = a.scheme == offered.scheme
        && a.network == offered.network
        && a.amount == offered.amount
        && a.asset.eq_ignore_ascii_case(&offered.asset)
        && a.pay_to.eq_ignore_ascii_case(&offered.pay_to)
        && a.extra.get("name") == offered.extra.get("name")
        && a.extra.get("version") == offered.extra.get("version")
        && a.extra
            .get("assetTransferMethod")
            .is_none_or(|m| m == "eip3009");
    if !same {
        return Err(PayloadError::Terms);
    }
    Ok(p)
}

/// The body for the facilitator's `/verify` and `/settle`.
pub fn facilitator_body(p: &PaymentPayload, offered: &Requirements) -> Value {
    serde_json::json!({
        "x402Version": VERSION,
        "paymentPayload": p,
        "paymentRequirements": offered,
    })
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn b64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = u32::from(b[0]) << 16 | u32::from(b[1]) << 8 | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Standard or URL-safe base64, padded or not.
pub fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut acc = 0u32;
    let mut bits = 0;
    for c in s.bytes().filter(|&c| c != b'=') {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        acc = acc << 6 | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rail() -> Rail {
        Rail {
            network: "eip155:84532".into(),
            asset: "0x036CbD53842c5426634e7929541eC2318f3dCF7e".into(),
            asset_name: "USDC".into(),
            asset_version: "2".into(),
            pay_to: "0x1111111111111111111111111111111111111111".into(),
            max_timeout_secs: 300,
        }
    }

    fn header(accepted: &Requirements) -> String {
        let p = serde_json::json!({
            "x402Version": 2,
            "accepted": accepted,
            "payload": { "signature": "0x00", "authorization": {} },
        });
        b64_encode(p.to_string().as_bytes())
    }

    #[test]
    fn base64_round_trips() {
        for s in ["", "f", "fo", "foo", "foob", "fooba", "foobar"] {
            assert_eq!(b64_decode(&b64_encode(s.as_bytes())).unwrap(), s.as_bytes());
        }
        assert_eq!(b64_encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(b64_decode("Zm9vYg").unwrap(), b"foob");
        assert!(b64_decode("Zm9v!").is_none());
    }

    #[test]
    fn payment_required_shape() {
        let v = serde_json::to_value(payment_required(
            &rail(),
            252,
            "https://pay.example.org/t/x",
            None,
        ))
        .unwrap();
        assert_eq!(v["x402Version"], 2);
        let a = &v["accepts"][0];
        assert_eq!(a["amount"], "252");
        assert_eq!(a["payTo"], "0x1111111111111111111111111111111111111111");
        assert_eq!(a["maxTimeoutSeconds"], 300);
        assert_eq!(a["extra"]["name"], "USDC");
        assert!(v.get("error").is_none());
    }

    #[test]
    fn accepts_matching_terms_only() {
        let offered = requirements(&rail(), 252);
        assert!(decode_payment(&header(&offered), &offered).is_ok());

        let mut lower_case = offered.clone();
        lower_case.pay_to = lower_case.pay_to.to_lowercase();
        lower_case.asset = lower_case.asset.to_lowercase();
        lower_case.extra["assetTransferMethod"] = "eip3009".into();
        assert!(decode_payment(&header(&lower_case), &offered).is_ok());

        let mut cheaper = offered.clone();
        cheaper.amount = "100".into();
        assert_eq!(
            decode_payment(&header(&cheaper), &offered),
            Err(PayloadError::Terms)
        );

        let mut elsewhere = offered.clone();
        elsewhere.pay_to = "0x2222222222222222222222222222222222222222".into();
        assert_eq!(
            decode_payment(&header(&elsewhere), &offered),
            Err(PayloadError::Terms)
        );

        let mut permit2 = offered.clone();
        permit2.extra["assetTransferMethod"] = "permit2".into();
        assert_eq!(
            decode_payment(&header(&permit2), &offered),
            Err(PayloadError::Terms)
        );

        assert_eq!(
            decode_payment("not base64!", &offered),
            Err(PayloadError::Encoding)
        );
    }
}
