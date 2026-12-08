//! ECONFRI (economic friction): the protocol pieces of a reputation-gated
//! payment to receive mail, as specified in the Internet-Draft
//! `draft-bryar-econfri-smtp` (in this repository under `docs/`).
//!
//! - [`token`]: the payment token bound to a held message, and its lifecycle.
//! - [`gate`]: pricing from a sender's reputation score.
//! - [`payreq`]: signed payment requests (PKCE code challenge, JWS), the receiver
//!   policy record `_econfri-pay`, and the payer's checks.
//! - [`x402`]: x402 v2 payment requirements and payloads.
//! - [`httpsig`]: RFC 9421 HTTP Message Signatures for payment by the sending service.
//!
//! Pure logic: no I/O, no async runtime, no platform dependencies.

pub mod gate;
pub mod httpsig;
pub mod payreq;
pub mod token;
pub mod x402;
