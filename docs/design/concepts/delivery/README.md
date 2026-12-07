# delivery

**Level**: 🛣️ Highway · **Complexity**: 🟧 Complex · **Status**: 🟠 Evolving (Round 2) · **Phases**: 1–3

> **Round 2 decision (owner, 2026-12-04): delivery mode is chosen per domain** (`DIR_DB.domains.delivery_mode`). **Strategic goal:** move SMTP and mail hosting for many domains entirely to the cloud and retire the self-hosted server (hardware failures, constant upkeep), without paying commercial per-domain hosting. So **API → storage Worker is the end state**. **Forward → the legacy server is a migration path only** (shadow mode and per-domain cutover), and is removed once the last domain moves. Design choices should favour many domains at near-zero marginal cost: one catch-all route per zone, no per-domain Workers, and per-domain config only as `DIR_DB` rows.
**Last Updated**: 2026-12-07

## TL;DR

Once mail is accepted, cloud-smtp either **forwards it as an MTA** to another SMTP server, or **accepts it and calls an API**. Storage is not cloud-smtp's job. The mode is set per domain in `DIR_DB.domains`. The API message follows Cloudflare's Email Workers message shape, not Go's `DeliveryEnvelope`.

## Modes

| | Forward (MTA) | API |
|---|---|---|
| Mechanism | `message.forward(rcpt, headers)` from the email handler | Raw message to R2 `stage/`, message on `DELIVER_QUEUE`, consumer POSTs to the target |
| Target today | Legacy server (`LEGACY_MAIL_PUBLIC_HOST` in `.env`; `nexustech.com.au` MX reaches it via Cloudflare's `_dc-mx` origin record) | Future storage Worker (service binding or HTTPS) |
| Constraint | Destinations must be **verified addresses** in Email Routing; the target needs a hostname whose MX is not Cloudflare | Raw size up to 25 MiB goes via R2, not the queue body (128 KB limit) |
| Adds | `X-Edge-Mail-Verdict` / `-Score` headers (forward allows adding `X-` headers) | Verdict and score in the message body |
| Retries | Cloudflare's | Queue retries, then a dead-letter queue |

### API message (as built: `edge_mail_core::handoff::Delivery`)

The mail store reads this type through its git dependency on `edge_mail_core`, so the two sides can't drift.

```json
{
  "v": 1,
  "from": "sender@example.net",
  "to": "dan+receipts@nexustech.com.au",
  "rcpt": "dan+receipts@nexustech.com.au",
  "messageId": "<abc@example.net>",
  "rawSize": 48213,
  "rawKey": "stage/1765100000000-3f9a1c0e2b7d4a51.eml",
  "receivedAt": 1765100000,
  "keys": { "sender": "sender@example.net", "domain": "example.net",
            "composite": ["mta.example", "example.net"], "ip": "203.0.113.7" },
  "released": false,
  "verdict": { "...": "the filter's analysis; not part of the contract" }
}
```

- **One message per recipient.** The consumer is idempotent on `rawKey`.
- **`to`** is the mailbox: the alias target if the recipient was an alias, else the recipient as received with any plus tag kept, so the store can tag by it. It is never the domain's `delivery_target`, which only names the store.
- **`rcpt`** is the address as received. Feedback events and allow and block lists use it.
- **`messageId` and `keys`** are what a feedback event needs (`feedback::Event::with_keys`). `keys` are already checked: the sender's domain is only included when the mail was signed by it.
- **Released mail** (paid after a 402) has `released: true` and the original message, not the copy rewritten for `send_email`, so it keeps its From, DKIM and authentication results.
- **Catch-all** is an alias with local part `*` naming a collector (owner, 2026-12-07). In API mode an address nobody has is accepted only when that collector exists; an exact alias or address always wins over it.
- **Off-domain aliases** (an alias whose target is outside our domains) are a pre-storage route, not the store's job, and come in the next version.
- **The store owns** deleting `stage/` copies after ingest, an R2 lifecycle backstop on `stage/`, and the dead-letter queue, which Cloudflare configures on the consumer.

## Test domain (Round 3)

**Test domain is `nexustech.com.au`** (Round 3, owner). It is already on Cloudflare DNS, so no zone move is needed. Its MX points at a proxied hostname, and Cloudflare publishes the origin as `_dc-mx.<id>.nexustech.com.au` → the legacy server's public address. Enabling Email Routing on the apex would take over that MX, so:

1. **Spikes (phase 1)** run on `opencall-api.com` instead (Round 3). Email Routing refuses to onboard a zone that still has non-Cloudflare MX records, so it can't run beside nexustech's live mail. opencall-api.com had no MX and no mail.
2. **Shadow mode (phase 3)** switches nexustech.com.au to Email Routing. A DNS backup was taken on 2026-12-04 (local `.local/`, not committed); take a fresh one before the switch. Use the API token in `CLOUDFLARE_DNS_API_TOKEN_FILE`, because wrangler's OAuth has no DNS scope.
   - Remove the apex MX (`nexustech.com.au` → the legacy server).
   - `send.nexustech.com.au` MX → Amazon SES is a leftover; SES is no longer used, so it can be removed too, along with its SES TXT records.
   - Traffic is low (a handful of inbound messages), which makes nexustech a low-risk first real domain. Forward mode needs a verified destination whose MX is still the legacy server, e.g. a catch-all address on a sub-domain with its own MX → `LEGACY_MAIL_PUBLIC_HOST` (DNS only, not proxied).

## Shadow mode (phase 3)

Forward everything to the current server whatever the verdict, adding headers that record what the verdict *would* have been. This needs forward mode working first.

## Open Questions
- ✅ Downstream is chosen per domain (Round 2).
- ⏸️ How do we verify forward destinations at scale? Verification is per address, so a catch-all on a sub-domain or separate domain may be needed. Spike.
- ⏸️ Does the forward path keep DKIM valid? Cloudflare adds ARC; the downstream must trust it.

## Round 6–7 resolutions

From the Round 6 scenario validation (six perspectives, all concepts together; issue ids R6-nn in STATUS). **Built** = fixed in code in Round 7; the rest is design, built in the phase named.

- **R6-15.** A held or paid message is released to the destination resolved at release time, not the one stored at hold time; a domain's delivery change or offboarding drains held and paid mail first.
- **R6-26.** An API-mode release is staged like any accepted message (resolved recipient, the filter's message shape), with no From rewrite. **Built** (2026-12-07): before this, a held message in API mode recorded the domain's `delivery_target` (the store's name) as its destination, and the release sent the rewritten copy.

