# Deploying cloud-smtp

The two Workers' Wrangler configs aren't committed, because they hold one deployment's account resource IDs, payment domains and receiving address. Each crate commits a **template** instead, with `${KEY}` placeholders. A small script fills them in from your environment and writes the real `wrangler.toml`, which git ignores:

```
crates/filter/wrangler.toml.template   committed
crates/pay/wrangler.toml.template      committed
crates/*/wrangler.toml                 generated, gitignored
scripts/render-wrangler.ts             the renderer
```

The values come from the environment first, then from the repo's `.env` file. Locally you keep them in `.env`; in CI they are GitHub repository secrets with the same names. None of them is a credential: they identify resources and addresses. Real credentials (API tokens, the Spamhaus key) are Wrangler secrets, never in the config.

## The keys

| Key | Used by | What it is | Example |
|---|---|---|---|
| `REP_DB_ID` | filter, pay | D1 database ID of `edge-mail-rep` (reputation, receipts) | a UUID |
| `DIR_DB_ID` | filter | D1 database ID of `edge-mail-dir` (domains, addresses, aliases) | a UUID |
| `CONFIG_KV_ID` | filter, pay | KV namespace ID for `CONFIG` (operator config) | 32 hex characters |
| `CACHE_KV_ID` | filter | KV namespace ID for `CACHE` (Spamhaus answers) | 32 hex characters |
| `PAY_WALLET_ADDR` | pay | Address that receives payments. Use a testnet-only address while testing | `0x…` |
| `PAY_CUSTOM_DOMAIN` | pay | The canonical payment host, a Workers Custom Domain | `payments.example.com` |
| `PAY_ALIAS_DOMAINS` | pay | Comma-separated mail domains; each gets a `pay.<domain>` route, so a sender sees a payment link on the domain they wrote to | `example.com,example.org` |

`.env.example` lists them all.

## First deployment

You need a Cloudflare account with the mail domains on Cloudflare DNS, [bun](https://bun.sh), and a stable Rust toolchain with the `wasm32-unknown-unknown` target.

1. **Create the resources** and note their IDs:
   ```sh
   bunx wrangler d1 create edge-mail-rep
   bunx wrangler d1 create edge-mail-dir
   bunx wrangler kv namespace create CONFIG
   bunx wrangler kv namespace create CACHE
   bunx wrangler r2 bucket create edge-mail-messages
   bunx wrangler queues create edge-mail-deliver
   bunx wrangler queues create edge-mail-feedback
   bunx wrangler queues create edge-mail-feedback-dlq --message-retention-period-secs 1209600
   bunx wrangler queues create edge-mail-feedback-dead --message-retention-period-secs 1209600
   bunx wrangler queues create edge-mail-release
   ```
2. **Set lifecycle rules** on the bucket: held mail expires after 7 days at most, release markers after 30:
   ```sh
   bunx wrangler r2 bucket lifecycle add edge-mail-messages held-7d held/ --expire-days 7
   bunx wrangler r2 bucket lifecycle add edge-mail-messages released-30d released/ --expire-days 30
   ```
3. **Fill in `.env`** (copy `.env.example`) with the IDs, your receiving address and your domains.
4. **Render the configs:**
   ```sh
   bun scripts/render-wrangler.ts            # both Workers; or name one: filter | pay
   ```
   A key with no value stops it, and the message says which one.
5. **Create the tables:**
   ```sh
   cd crates/filter
   for f in ../../migrations/rep/*.sql; do bunx wrangler d1 execute edge-mail-rep --remote --file "$f"; done
   for f in ../../migrations/dir/*.sql; do bunx wrangler d1 execute edge-mail-dir --remote --file "$f"; done
   ```
   That loop is for **new databases only**. On a database that already exists, run only the files added since it was last migrated (for v0.3.0, `migrations/rep/0004_feedback_dedup_sender.sql` and `migrations/dir/0003_retired.sql`). Re-running older files is not safe: `rep/0002` drops and recreates `payment_receipts`.
6. **Set the secrets:** `bunx wrangler secret put SPAMHAUS_DQS_KEY` in `crates/filter`, if you use Spamhaus DQS.
7. **Deploy pay first** (it defines the `Token` Durable Object the filter binds), then the filter:
   ```sh
   (cd crates/pay && bunx wrangler deploy) && (cd crates/filter && bunx wrangler deploy)
   ```
8. **Route mail and payments** for each mail domain:
   - Turn on Email Routing (`bunx wrangler email routing enable <domain>`) and set its catch-all rule to the Worker `edge-mail-filter`. Forward destinations must be verified addresses.
   - Add a proxied CNAME `pay.<domain>` pointing to your `PAY_CUSTOM_DOMAIN`, and add the domain to `PAY_ALIAS_DOMAINS`, then re-render and redeploy pay.
   - Add the domain to `DIR_DB` (`domains` table). New domains start in shadow mode: everything is delivered, and the would-be verdict is only recorded.

## After that

Change a value in `.env`, run `bun scripts/render-wrangler.ts`, and deploy. Don't edit a generated `wrangler.toml`: the next render overwrites it.

## CI

The workflow renders the configs before its `wrangler deploy --dry-run` check, with the keys mapped from repository secrets. Set them once:

```sh
gh secret set REP_DB_ID --body "<id>"     # repeat for each key in the table
```

or, from a filled-in `.env`:

```sh
for k in REP_DB_ID DIR_DB_ID CONFIG_KV_ID CACHE_KV_ID PAY_WALLET_ADDR PAY_CUSTOM_DOMAIN PAY_ALIAS_DOMAINS; do
  gh secret set "$k" --body "$(grep "^$k=" .env | cut -d= -f2- | sed 's/[[:space:]]*#.*//')"
done
```

CI renders with `--placeholders`, so a key that isn't set (a fork's pull request gets no secrets) gets a dummy value of the right shape. That's enough for a dry run, never for a deploy.

## Running your own fork

Everything deployment-specific lives in your `.env` (and your fork's secrets), so a fork needs no code changes: create your own resources, fill in your own values, render, deploy. Keep `PAY_WALLET_ADDR` on a test network until you've run the validation plan ([proposal-validation](docs/design/concepts/proposal-validation/README.md)).

## Upgrading to v0.3.0

In this order, so the consumer can read everything before anything new is sent:

1. **Queues:** `bunx wrangler queues create edge-mail-feedback-dead --message-retention-period-secs 1209600`, and give the existing DLQ the same retention: `bunx wrangler queues update edge-mail-feedback-dlq --message-retention-period-secs 1209600`.
2. **Migrations:** `bunx wrangler d1 execute edge-mail-rep --remote --file ../../migrations/rep/0004_feedback_dedup_sender.sql` and `bunx wrangler d1 execute edge-mail-dir --remote --file ../../migrations/dir/0003_retired.sql` (from `crates/filter`). It rebuilds `feedback_events`; run it in a quiet moment, since the feedback consumer may be writing to the old table while it runs, and re-send anything that lands in the DLQ meanwhile.
3. **Render and deploy:** `bun scripts/render-wrangler.ts`, then pay, then the filter (the filter's config now has the DLQ consumer and `retry_delay`).
4. **Only then** may a mail store send `forgotten` and `answered` events (cloud-mail gates new outcomes behind a runtime flag).

To roll back to v0.2.0, the mail store first stops sending `forgotten` and `answered`: v0.2.0 can't decode them, so those events would go to the DLQ and then the dead queue. The thread-reply exemption also goes with the rollback. After the store turns the flags off, wait out its flag cache (a few minutes), then wait for `edge-mail-feedback` to empty. If `edge-mail-feedback-dlq` still holds events (v0.2.0 has no consumer for it, and if v0.3.0's consumer is the fault they won't drain), move them to `edge-mail-feedback-dead`, which keeps them 14 days, and redrive them after re-upgrading. Then deploy v0.2.0; when the flags come back on after a re-upgrade, the store re-sends any `forgotten` it held back.

