//! Pure logic for the edge-mail gateway: scoring, gate pricing and payment tokens.
//!
//! This crate has no I/O and no Cloudflare Workers dependencies, so it is tested natively
//! and can sit behind any front end (Email Workers today, a raw SMTP listener later).
//! Reputation, trust, rules and phishing rules arrive in phase 2 (see `docs/design/`).

pub mod auth;
pub mod gate;
