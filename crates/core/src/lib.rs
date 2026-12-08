//! Pure logic for the edge-mail gateway: scoring, gate pricing and payment tokens.
//!
//! This crate has no I/O and no Cloudflare Workers dependencies, so it is tested natively
//! and can sit behind any front end (Email Workers today, a raw SMTP listener later).
//! Design: `docs/design/concepts/scoring-core/README.md`.

pub use econfri_core::{gate, httpsig, payreq, token, x402};

pub mod auth;
pub mod config;
pub mod feedback;
pub mod greylist;
pub mod handoff;
pub mod identity;
pub mod lists;
pub mod phishing;
pub mod recovery;
pub mod release;
pub mod reputation;
pub mod rules;
pub mod trust;
pub mod verdict;
