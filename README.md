# cloud-smtp

**Make spam unprofitable, not just unwelcome.**

cloud-smtp is an inbound mail gateway that puts a price on unwanted mail. Senders in good standing pay nothing, ever. Senders with a bad reputation can still reach you, but only by paying, and the price climbs steeply as their reputation falls. Payment never buys reputation back. It is the reference implementation of **ECONFRI** (economic friction), a proposed SMTP extension for payment-to-receive, and it runs today in Rust on Cloudflare's Email Routing.

> **Status:** live on two test domains. Scoring, challenges, the x402 payment rail (USDC on the Base Sepolia test network) and signed payment requests are built and tested on real mail from Gmail, Microsoft 365 and Postfix. Mainnet payment is not yet enabled. See [`docs/design/STATUS.md`](docs/design/STATUS.md).

## Why spam still wins

Spam survives because sending it costs almost nothing, and the cost of dealing with it falls on the receiver. Thirty years of countermeasures have fought the symptoms, never the economics:

| Approach | What it does | Why it doesn't end spam |
|---|---|---|
| **Filtering and blocklists** | Guess which mail is bad | Cat and mouse. Spammers rotate IPs, domains and wording faster than lists update, and every false positive loses real mail |
| **Authentication** (SPF, DKIM, DMARC) | Proves who sent it | A spammer can authenticate their own throwaway domain perfectly well. Identity isn't intent |
| **Proof of work** (Hashcash, Penny Black) | Makes every sender burn CPU | A waste. It charges a newsletter as much as a botnet, GPUs and ASICs make it cheap for attackers, and botnets burn their victims' electricity, not their own |
| **Paid certification** (Goodmail, Bonded Sender) | Sells a bypass lane | Payments cost too much to process, a central gatekeeper took the money, and the receiver, who bears the cost of spam, got nothing |
| **Earlier postage drafts** (Kruithof, 2005) | Deposit money to send | The micropayment infrastructure didn't exist. Card fees make a sub-cent payment impossible |

The [whitepaper](docs/whitepaper.md) covers each of these in depth.

## What's different now

Two things changed.

1. **Payments became nearly free to process.** Dollar stablecoins on fast networks settle in seconds, and [x402](https://www.x402.org/) gives HTTP's long-reserved `402 Payment Required` a real, open protocol. A machine can pay a hundredth of a cent without a card network, an account or a person in the loop. Postage was the right idea in 2004. It just couldn't be paid for.
2. **The price follows reputation, not volume.** Flat postage taxes everyone. ECONFRI charges nothing at or above a reputation threshold, and below it the price rises exponentially:

| Sender score (0 to 100) | Price per message |
|---|---|
| 50 and above (new, fully authenticated senders start at 62.5) | **free** |
| 45 | $0.00025 |
| 40 | $0.00063 |
| 20 | $0.025 |
| 10 | $0.16 |
| 0 | $1.00 |

`price = max(1 µUSD, 100 µUSD × e^(9.21 × (1 − score/50)))`, with every parameter tunable per deployment ([gate-economics](docs/design/concepts/gate-economics/README.md)).

The amount at the top of the curve barely matters. A person whose score has slipped pays a fraction of a cent once and moves on. What matters is the **willingness to cross the 402 barrier**: a legitimate sender clears it with a trivial payment, while a bulk spammer's business model, built on near-zero marginal cost, can't survive it.

## The economic bin

A spammer can't dig their way out:

- **Paying doesn't restore reputation.** A payment buys one delivery attempt. The score moves only on what recipients do with the message, so spam that gets complaints drives the price *up* for the next one.
- **The price is per recipient.** A million recipients at score 10 is $160,000. At score 0, it's $1,000,000.
- **New identities aren't free.** A fresh domain starts at the threshold, but it has to authenticate (SPF, DKIM, DMARC), survive greylisting, and earn its first good signals. Each burned identity buys a handful of messages, not a campaign.
- **Nothing to amortise.** The cost is money, not computation. A GPU farm can't mine dollars, and a botnet can't sign a payment from someone else's wallet.
- **The receiver gets paid.** The payment goes to the recipient's domain operator, so blocking spam funds itself instead of costing money.

Everyone else never notices. Transactional mail, newsletters people opted into, and real correspondence keep their scores above the threshold and never see the gate.

## How it works

```mermaid
flowchart TD
    A[Sender's MTA] -->|SMTP| B[Cloudflare Email Routing<br/>SPF · DKIM · DMARC · RBL]
    B --> C{filter Worker}
    C -->|unknown sender| G[Greylist:<br/>temporary 421, sender retries]
    C -->|score ≥ 50 or paid token| D[Deliver per domain:<br/>forward to an MTA or call an API]
    C -->|score 5 to 49<br/>DMARC pass| E[Temporary 421 + one reply<br/>with the 402 link]
    C -->|score 5 to 49<br/>DMARC fail| F[Permanent 555 with the 402 link<br/>+ held copy, up to 7 days]
    C -->|score under 5| R[Reject]
    E -->|sender pays, MTA retries| D
    F -->|sender pays| D
```

Authenticated senders get the gentler path: their own server holds the message and retries, and the next retry after payment is accepted. Senders that fail authentication get a permanent rejection carrying the price and a payment link, and a copy is held so paying releases it without a resend.

### What a sender actually sees

These are real responses from the phase 1 spikes on live mail.

The 402 challenge, as returned to Gmail:

```
555 5.7.1 ECONFRI 402 price=0.000252 USD token=e6018b77eb4206d21f195bbce26d1d91f1835df8d5d0f67a9c508dd97cf84d08 pay=https://pay.opencall-api.com/t/e6018b77eb4206d21f195bbce26d1d91f1835df8d5d0f67a9c508dd97cf84d08
```

The price, token and payment URL are machine-readable, so an ECONFRI-aware MTA can pay and retry without a person. Gmail kept a 4,000-character reason intact in the bounce, and Postfix kept the first 2,048.

The temporary failure that drives greylisting and the gentler 402 path, as reported back by Gmail:

```
421 4.3.0 Upstream error, please check https://developers.cloudflare.com/email-routing/postmaster
```

Gmail retried the message after 6 minutes and keeps retrying for about 2 days, which is the window a sender has to pay.

The payment endpoint (`/t/{token}`) answers `402 Payment Required` in the x402 style. The first rail is USDC on Base: a dollar stablecoin, so $0.0001 stays $0.0001, with a facilitator paying the network fee.

## Why this can become a standard

- **It works on today's mail.** Nothing changes for senders who don't know about ECONFRI: they get an ordinary bounce or retry with a link a person can click. Aware senders can automate it.
- **No central gatekeeper.** Each domain runs its own gate, sets its own threshold and keeps its own revenue. There is no toll booth to capture.
- **Adoption pays off immediately.** One domain behind the gate is better protected on day one. Every domain that joins shrinks the pool of free targets, so the incentive grows with adoption.
- **It builds on existing standards**: SMTP reply codes, Authentication-Results (RFC 8601), DMARC, and HTTP 402 with x402.

If enough domains sit behind an economic gate, spam stops being a business. That is the goal: not a better filter, but a world where bulk unsolicited mail no longer pays.

The proposal is written up as an [IETF Internet-Draft](docs/draft-bryar-econfri-smtp-00.txt), to be updated with the Email Routing profile proven here (phase 8).

## What this repo contains

cloud-smtp is the gateway and the filter, nothing more. Delivery is set per domain: forward to another SMTP server as an MTA, or call an API such as a storage Worker. Mail storage is a separate project.

```
crates/core      pure Rust: scoring, gate pricing, payment tokens, auth parsing (native tests)
crates/filter    Email Worker: greylist, score, gate, deliver
crates/pay       402 payment Worker + Token Durable Object
migrations/rep   D1: reputation, rules, feedback, payment receipts
migrations/dir   D1: domains, addresses, aliases, allow/block lists
docs/design      CDS design workspace (STATUS.md is the entry point)
```

## Develop

Needs a stable Rust toolchain with the `wasm32-unknown-unknown` target, and [bun](https://bun.sh) for Wrangler.

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
bun scripts/render-wrangler.ts --placeholders        # writes the gitignored wrangler.toml files
cd crates/filter && bunx wrangler deploy --dry-run   # same for crates/pay
```

The Wrangler configs are generated from committed templates, so each deployment keeps its own resource IDs and domains out of the repo. [DEPLOY.md](DEPLOY.md) explains how to set up and deploy your own copy.

## Documentation

- **[Whitepaper](docs/whitepaper.md)**: the full argument, prior art and game theory
- **[Concept](docs/concept.md)**: economic ingress control (the problem, the design, how it works)
- **[IETF Internet-Draft](docs/draft-bryar-econfri-smtp-00.txt)**: the ECONFRI SMTP extension. Source: [kramdown-rfc](docs/draft-bryar-econfri-smtp.md), built by `scripts/build-draft.sh`
- **[Design status](docs/design/STATUS.md)**: the current design, decisions, spike results and open questions

An earlier Go implementation (a standalone SMTP server) was removed after the Rust rewrite. It's in the git history: `git show 52a8260:legacy/go/README.md`.

## Contributing

Contributions are welcome: bug reports, reviews of the Internet-Draft, and code. See [CONTRIBUTING.md](CONTRIBUTING.md). Report security problems privately, as [SECURITY.md](SECURITY.md) describes, not in a public issue.

## License

Apache 2.0. See [LICENSE](LICENSE).
