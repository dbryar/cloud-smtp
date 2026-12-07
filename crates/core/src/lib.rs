//! Pure logic for the edge-mail gateway: scoring, gate pricing and payment tokens.
//!
//! This crate has no I/O and no Cloudflare Workers dependencies, so it is tested natively
//! and can sit behind any front end (Email Workers today, a raw SMTP listener later).
//! Design: `docs/design/concepts/scoring-core/README.md`.

pub mod auth;
pub mod config;
pub mod feedback;
pub mod gate;
pub mod greylist;
pub mod handoff;
pub mod httpsig;
pub mod identity;
pub mod lists;
pub mod payreq;
pub mod phishing;
pub mod recovery;
pub mod release;
pub mod reputation;
pub mod rules;
pub mod token;
pub mod trust;
pub mod verdict;
pub mod x402;
