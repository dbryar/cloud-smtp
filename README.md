# cloud-smtp

A reputation-aware inbound mail gateway with economic ingress control, running in Rust on Cloudflare Workers.

> **Status: rewrite in progress.** The original Go SMTP server is in [`legacy/go/`](legacy/go/) and is no longer built or maintained. The Rust rewrite is at phase 0 (scaffold). The design lives in [`docs/design/`](docs/design/STATUS.md).

## What it does

cloud-smtp is the gateway and the filter, nothing more. Cloudflare Email Routing hands each inbound message to the `filter` Worker, which decides:

- **Accept**: score 50 or more, or a paid token. Delivery is set per domain: forward to another SMTP server as an MTA, or call an API (e.g. a storage Worker).
- **Challenge (402)**: score 5 to under 50. The message is rejected with a machine-readable payment signal and a held copy is kept (at most 7 days). Paying releases the held copy. Prices are microtransactions; the barrier is the willingness to pay.
- **Reject**: score under 5, or unknown recipient, with the same generic text for both.

Mail storage (threading, de-duplicated objects, folders) is a separate project.

## Layout

```
crates/core      pure Rust: scoring, gate pricing, payment tokens (native tests)
crates/filter    Email Worker
crates/pay       402 payment Worker + Token Durable Object
migrations/rep   D1: reputation, rules, feedback, payment receipts
migrations/dir   D1: domains, addresses, aliases, allow/block lists
docs/design      CDS design workspace (STATUS.md is the entry point)
legacy/go        original Go implementation (dead, reference only)
```

## Develop

Needs a stable Rust toolchain with the `wasm32-unknown-unknown` target, and [bun](https://bun.sh) for Wrangler.

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cd crates/filter && bunx wrangler deploy --dry-run   # same for crates/pay
```

Resource IDs in the `wrangler.toml` files are placeholders until the resources are created.

## Documentation

- **[Design status](docs/design/STATUS.md)**: the current design, decisions and open questions
- **[Concept](docs/concept.md)**: economic ingress control (the problem, the design, how it works)
- **[Whitepaper](docs/whitepaper.md)**: formal analysis against Hashcash, Goodmail, Bonded Sender and other prior art
- **[IETF Internet-Draft](docs/draft-bryar-econfri-smtp-00.md)**: the ECONFRI SMTP extension. Not yet updated for the Email Routing profile (phase 8)

## License

Apache 2.0. See [LICENSE](LICENSE).
