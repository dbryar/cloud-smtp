# repo-scaffold

**Level**: 🔧 Plumbing · **Complexity**: 🟦 Simple · **Status**: 🟡 Stable (Round 1) · **Phase**: 0
**Last Updated**: 2026-12-04

## TL;DR

The repo becomes a Cargo workspace for the gateway, and all Go code moves to `legacy/go/`. CI runs `cargo test` natively and builds the Worker crates for `wasm32-unknown-unknown`. Phase 0 is done when `wrangler deploy --dry-run` passes for every Worker.

## Problem

The repo is a Go library with no entry point. The Go code predates Cloudflare's email connector and is now dead. The Rust rewrite needs a layout where pure logic is tested natively and Worker crates compile to Wasm.

## Design

```
cloud-smtp/
  Cargo.toml                 workspace, shared lints and profile (opt-level "z", lto)
  rust-toolchain.toml        stable + wasm32-unknown-unknown
  crates/
    core/                    pure Rust, no Workers deps: reputation, trust, rules, phish, gate cost/token
    filter/                  Email Worker  (cdylib) + wrangler.toml.template
    pay/                     fetch Worker  (cdylib) + wrangler.toml.template, owns TOKEN Durable Object
  migrations/
    rep/0001_init.sql        D1 REP
    dir/0001_init.sql        D1 DIR
  legacy/go/                 everything Go: internal/, db/, config/, go.mod, go.sum (read-only)
  docs/                      concept, whitepaper, ECONFRI draft, design/ (CDS)
  .github/workflows/ci.yml
```

- `smtp-front` (a raw SMTP listener on a VPS) is not scaffolded. It is optional and later.
- No storage crates (ingest, mail-api, imap-bridge, import). They belong to the storage project.
- `config/smtp.json` moves to legacy. Its replacement is a KV `config:v1` key plus Wrangler vars and secrets (see [worker-topology](../worker-topology/README.md)).

### CI (`ci.yml`)

| Job | Steps |
|---|---|
| test | `cargo fmt --check`, `cargo clippy --workspace -- -D warnings`, `cargo test --workspace` |
| wasm | `cargo build -p filter -p pay --target wasm32-unknown-unknown --release` |
| dry-run | `worker-build --release` per Worker, then `npx wrangler deploy --dry-run` per Worker |

No Go job. Cloudflare credentials are not needed for a dry run.

## Key Decisions
- ✅ Go moves wholesale to `legacy/go/` and is treated as dead (owner, 2026-12-04)
- ✅ `legacy/go/` deleted (owner, 2026-12-06). It's in git history; the last commit with it is `52a8260`
- ✅ Only gateway crates in this repo (owner, 2026-12-04)
- ✅ Wrangler config as `wrangler.toml`. workers-rs templates use toml, and Cloudflare now recommends `wrangler.jsonc` for new JS projects. Either works for a dry run.

**Config (2026-12-07, owner):** each Worker commits `wrangler.toml.template` with `${KEY}` placeholders. `scripts/render-wrangler.ts` writes the gitignored `wrangler.toml` from the environment (GitHub secrets in CI, `.env` locally), so account IDs, payment domains and the receiving address stay out of the repo. See [DEPLOY.md](../../../../DEPLOY.md).

## Relationships
- Depends on: [worker-topology](../worker-topology/README.md) (crate and Worker list), [d1-schema](../d1-schema/README.md)

## Open Questions
- ⏸️ Do we keep `wrangler.toml`, or use `wrangler.jsonc` to match Cloudflare's current default? Default: toml.
