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
  "score": 72.5,
  "verdict": { "...": "the filter's analysis; not part of the contract" }
}
```

- **One message per recipient.** The consumer is idempotent on `rawKey`, which is unique per recipient: `stage/<ms>-<token prefix>-<hash>.eml`, where the hash covers the recipient and the message (v0.3.0), so two messages in the same millisecond, or one message to two of our recipients, never share a key.
- **`to`** is the mailbox: the alias target if the recipient was an alias, else the recipient as received with any plus tag kept, so the store can tag by it. It is never the domain's `delivery_target`, which only names the store.
- **`rcpt`** is the address as received. Feedback events and allow and block lists use it.
- **`messageId` and `keys`** are what a feedback event needs (`feedback::Event::with_keys`). `keys` are already checked: the sender's domain is only included when the mail was signed by it.
- **`score`** is the gate score (0 to 100) when the message was scored. It's absent for a paid release and when scoring failed. It is part of the contract, unlike `verdict`, so the store can decide how carefully to show a message without reading the filter's analysis. A paid release is paid for, not trusted.
- **Released mail** (paid after a 402) has `released: true` and the original message, not the copy rewritten for `send_email`, so it keeps its From, DKIM and authentication results.
- **Retired addresses** (v0.3.0, `retired` in DIR_DB): a local part the mail store retired after its holder was erased is refused at SMTP, before any alias or catch-all, so an erased person's mail never reaches a collector.
- **Catch-all** is an alias with local part `*` naming a collector (owner, 2026-12-07). In API mode an address nobody has is accepted only when that collector exists; an exact alias or address always wins over it.
- **Off-domain aliases** (an alias whose target is outside our domains) are a pre-storage route, not the store's job, and come in the next version.
- **Adding a field** keeps `v: 1`: new fields are optional with a default, so a store pinned to an older release still decodes them, and an older message still decodes in a newer store. A breaking change needs `v: 2`, and the store ships a decoder for both before any producer sends it.
- **The store owns** deleting `stage/` copies after ingest, an R2 lifecycle backstop on `stage/`, and the dead-letter queue, which Cloudflare configures on the consumer.

## Feedback from the store

The store sends `feedback::Event` to `edge-mail-feedback`, echoing `rcpt` (as `recipient`), `messageId` (as `message_id`) and `keys` exactly as received.

- **`source`** is `user` for a person and `agent` for an agent acting in a mailbox. An agent's report carries a quarter of the change and moves a score by 2 points at most (`agent_weight`, `agent_max_change` in the dynamics config).
- **`tenant`** names the store's tenant for the recipient. One tenant's reports can add at most 10 points a day to one sender domain (`tenant_daily_gain_cap`, v0.3.0; it counts score movement, not events: each feedback row records the sender domain's change), so one tenant's accounts can't launder a sender. A report about mail from the recipient's own domain never moves that domain's score.
- **`contacted`** is sent once per external recipient of mail a person sends or a person-approved agent answer (`Event::contacted`), the only mail that establishes an 18-month correspondence; never for `auto-replied` mail, DSNs, list or bulk mail. Mail an agent sends on its own, an automatic answer or first contact it starts, sends `answered` instead (below). The idempotency key is (`message_id`, `recipient`, `sender`, outcome), so every recipient of one message is recorded (v0.3.0; v0.2.0 recorded only the first). It never moves a score. It and `replied` record the pair in `correspondents`. The filter never challenges an authenticated sender (DMARC pass, or the envelope sender's own DKIM) whom the recipient has written to or replied to in the last 18 months (draft §4.6, established correspondence). Rejects still apply.
- **Recipient form:** correspondence, thread replies and `forgotten` are keyed on the base address (`feedback::base_address`: lowercased, plus tag removed, an alias kept as itself), so `dan+shop@` and `dan@` share one set of correspondents and one `forgotten` covers both, while `orders@` keeps its own. Feedback rows store the base address too, and the store sends the same form. The other party's address is reduced the same way in pairs and in the exemption lookups, so a reply from `ann@` matches mail sent to `ann+x@`.
- **`message_id` on `contacted` and `answered`** is our outbound Message-ID exactly as sent, with angle brackets (`<id@domain>`), because the thread-reply lookup compares it with the bracketed ids the filter reads from `In-Reply-To` and `References`.
- **`answered`** (v0.3.0, `Event::answered`) is sent for every external recipient of mail an agent sends on its own: an automatic answer to someone's mail, or first contact the agent starts. It records no correspondence. Instead, the filter never challenges an authenticated sender's mail whose `In-Reply-To` or `References` names a message we sent that sender (`contacted` or `answered`) in the last 35 days: a reply in a thread we started is never charged (draft §4.6), and an automatic answer can't give a sender 18 months unchallenged.
- **`forgotten`** (v0.3.0, `Event::forgotten`) is sent when the store erases a user or gives the address to someone else. cloud-smtp deletes that address's correspondent pairs (either side), removes the address from its feedback rows (the rows stay, so the tenant gain-cap ledger and complaint history still count), and records a watermark (`forgotten_recipients`): events about the address dated at or before the `forgotten` event's `at` are ignored, so a late retry or redrive can't hand the old holder's correspondents to the next one. Send `forgotten` only after the store's own outbox for that address has drained. Scores are kept, since they belong to senders.
- **Retention:** feedback rows are kept 35 days, complaints a year, and correspondent pairs 548 days (weekly cron).
- **Decoding and retries:** the consumer decodes each message on its own, so one that doesn't decode can't stop the batch. Failures retry after 60 seconds, five times, then go to `edge-mail-feedback-dlq`. The same handler drains that queue hourly for 48 hours, so events that failed through a short outage are applied once it recovers; every failure there logs an error to alert on. What still fails moves to `edge-mail-feedback-dead`, which has no consumer and keeps messages 14 days for a person to redrive. Nothing is dropped silently.
- **Pairs on repeats:** a `contacted` or `replied` event that is already recorded still refreshes the pair's `last_at` (the later date wins), so repeated import seeds keep a pair current.
- **Stage keys:** `stage/{ms}-{token16}-{hash8}.eml`, where the hash covers the recipient and the raw message, so one message to two of our recipients gets two staged copies, one per Delivery.
- **Store-stamped results:** `handoff::trusted_auth_from` takes a list of trusted authserv-ids, so a mail store can trust its own `Authentication-Results` on mail it delivered between its own accounts. `AuthResults.authserv_id` says which one matched. Only the topmost header is read, and only the `spf`, `dkim` and `dmarc` methods are parsed, so a store's stamp must use those (for example `dmarc=pass header.from=<domain>`), not `auth=`. The filter itself still trusts only Cloudflare's.
- **Versioning:** the same rules as Delivery. The consumer deploys before any producer sends a new field or outcome, and a new outcome is a contract change (it adds an enum variant), released as a new minor version. An event that doesn't decode goes to the dead-letter queue, never dropped.

## Test domain (Round 3)

**Test domain is `nexustech.com.au`** (Round 3, owner). It is already on Cloudflare DNS, so no zone move is needed. Its MX points at a proxied hostname, and Cloudflare publishes the origin as `_dc-mx.<id>.nexustech.com.au` → the legacy server's public address. Enabling Email Routing on the apex would take over that MX, so:

1. **Spikes (phase 1)** run on `opencall-api.com` instead (Round 3). Email Routing refuses to onboard a zone that still has non-Cloudflare MX records, so it can't run beside nexustech's live mail. opencall-api.com had no MX and no mail.
2. **Shadow mode (phase 3)** switches nexustech.com.au to Email Routing. A DNS backup was taken on 2026-12-04 (local `.local/`, not committed); take a fresh one before the switch. Use the API token in `CLOUDFLARE_DNS_API_TOKEN_FILE`, because wrangler's OAuth has no DNS scope.
   - Remove the apex MX (`nexustech.com.au` → the legacy server).
   - `send.nexustech.com.au` MX → Amazon SES is a leftover from the legacy setup. The mail store (cloud-mail, its decision D7) now plans to send through SES with a custom MAIL FROM, so check that design before removing these records.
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

