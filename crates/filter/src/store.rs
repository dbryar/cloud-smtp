//! D1 reads and writes: the recipient directory (`DIR_DB`) and reputation (`REP_DB`).

use edge_mail_core::feedback::{self, Event, Stored, base_address};
use edge_mail_core::identity::{Identity, Keys};
use edge_mail_core::lists;
use edge_mail_core::reputation::DynamicsConfig;
use edge_mail_core::rules::{Action, Rule};
use serde::Deserialize;
use worker::wasm_bindgen::JsValue;
use worker::{D1Database, D1PreparedStatement, Env, Result};

#[derive(Debug, Clone, Deserialize)]
pub struct Domain {
    pub name: String,
    /// `forward` or `api`.
    pub delivery_mode: String,
    /// forward: an address template (`{local}`, `{domain}`); api: a target name or URL.
    pub delivery_target: String,
    /// `shadow` (log the verdict, deliver everything) or `enforce`.
    pub filter_mode: String,
    pub catch_all: f64,
}

impl Domain {
    pub fn shadow(&self) -> bool {
        self.filter_mode != "enforce"
    }
}

/// Where a recipient lives and who they allow or block.
pub struct Directory {
    pub domain: Option<Domain>,
    /// The recipient exists (an address, an alias, or a catch-all domain).
    pub known: bool,
    /// The address mail is delivered for: the alias target, else the recipient.
    pub resolved: String,
    /// The recipient matched an alias, so `resolved` is a full destination address in its
    /// own right rather than a recipient for the domain's delivery template.
    pub via_alias: bool,
    pub lists: Vec<lists::Entry>,
}

fn s(v: &str) -> JsValue {
    JsValue::from_str(v)
}

fn n(v: f64) -> JsValue {
    JsValue::from_f64(v)
}

fn stmt(db: &D1Database, sql: &str, args: &[JsValue]) -> Result<D1PreparedStatement> {
    db.prepare(sql).bind(args)
}

pub async fn directory(env: &Env, rcpt: &str) -> Result<Directory> {
    let (local, domain) = rcpt.rsplit_once('@').unwrap_or((rcpt, ""));
    // Plus addressing: `bob+news@` is delivered to `bob@`.
    let base = local.split('+').next().unwrap_or(local);
    let db = env.d1("DIR_DB")?;
    let r = db
        .batch(vec![
            stmt(
                &db,
                "SELECT name, delivery_mode, delivery_target, filter_mode, catch_all \
                 FROM domains WHERE name = ?1 AND enabled = 1",
                &[s(domain)],
            )?,
            stmt(
                &db,
                "SELECT 1 AS hit FROM addresses WHERE domain = ?1 AND local_part = ?2",
                &[s(domain), s(base)],
            )?,
            stmt(
                &db,
                "SELECT local_part, target FROM aliases \
                 WHERE domain = ?1 AND local_part IN (?2, '*')",
                &[s(domain), s(base)],
            )?,
            stmt(
                &db,
                "SELECT owner, pattern, kind FROM sender_lists WHERE owner IN (?1, '*')",
                &[s(rcpt)],
            )?,
            stmt(
                &db,
                "SELECT 1 AS hit FROM retired WHERE domain = ?1 AND local_part = ?2",
                &[s(domain), s(base)],
            )?,
        ])
        .await?;
    #[derive(Deserialize)]
    struct Hit {
        #[allow(dead_code)]
        hit: f64,
    }
    #[derive(Deserialize)]
    struct Alias {
        local_part: String,
        target: String,
    }
    #[derive(Deserialize)]
    struct ListRow {
        owner: String,
        pattern: String,
        kind: String,
    }
    let domain_row = r[0].results::<Domain>()?.into_iter().next();
    let address = !r[1].results::<Hit>()?.is_empty();
    let aliases: Vec<(String, String)> = r[2]
        .results::<Alias>()?
        .into_iter()
        .map(|a| (a.local_part, a.target))
        .collect();
    let lists = r[3]
        .results::<ListRow>()?
        .into_iter()
        .map(|l| lists::Entry {
            owner: l.owner,
            pattern: l.pattern,
            block: l.kind == "block",
        })
        .collect();
    let retired = !r[4].results::<Hit>()?.is_empty();
    let r = resolve(
        domain_row.as_ref(),
        rcpt,
        address && !retired,
        retired,
        &aliases,
    );
    Ok(Directory {
        domain: domain_row,
        known: r.known,
        via_alias: r.via_alias,
        resolved: r.resolved,
        lists,
    })
}

#[derive(Debug, PartialEq)]
struct Resolved {
    known: bool,
    via_alias: bool,
    resolved: String,
}

/// Where mail for `rcpt` goes, strongest match first: an alias for the local part, the
/// address itself, then the domain's catch-all. A catch-all is an alias with local part
/// `*` naming a collector, as in Modoboa, so in API mode mail only reaches the store for
/// an address nobody has when a collector is configured. The older `catch_all` flag
/// (every local part exists, delivered through the forward template) applies to forward
/// mode only. A retired local part is unknown whatever else matches, so its mail is
/// refused rather than falling through to the catch-all.
fn resolve(
    domain: Option<&Domain>,
    rcpt: &str,
    address: bool,
    retired: bool,
    aliases: &[(String, String)],
) -> Resolved {
    let alias = |exact: bool| {
        aliases
            .iter()
            .find(|(local, _)| (local == "*") != exact)
            .map(|(_, target)| target.to_ascii_lowercase())
    };
    let to_alias = |target: String| Resolved {
        known: true,
        via_alias: true,
        resolved: target,
    };
    let as_is = |known: bool| Resolved {
        known,
        via_alias: false,
        resolved: rcpt.to_string(),
    };
    let Some(d) = domain else {
        return as_is(false);
    };
    if retired {
        return as_is(false);
    }
    if let Some(t) = alias(true) {
        return to_alias(t);
    }
    if address {
        return as_is(true);
    }
    if let Some(t) = alias(false) {
        return to_alias(t);
    }
    as_is(d.catch_all != 0.0 && d.delivery_mode == "forward")
}

#[cfg(test)]
mod tests {

    use super::*;

    fn domain(mode: &str, catch_all: bool) -> Domain {
        Domain {
            name: "example.org".into(),
            delivery_mode: mode.into(),
            delivery_target: "storage".into(),
            filter_mode: "enforce".into(),
            catch_all: if catch_all { 1.0 } else { 0.0 },
        }
    }

    fn al(local: &str, target: &str) -> (String, String) {
        (local.into(), target.into())
    }

    #[test]
    fn exact_alias_then_address_then_collector() {
        let d = domain("api", false);
        let both = [
            al("*", "collector@example.org"),
            al("sales", "dan@example.org"),
        ];
        let r = resolve(Some(&d), "sales@example.org", false, false, &both);
        assert_eq!((r.known, r.resolved.as_str()), (true, "dan@example.org"));

        let star = [al("*", "collector@example.org")];
        let r = resolve(Some(&d), "dan+x@example.org", true, false, &star);
        assert_eq!(
            (r.known, r.via_alias, r.resolved.as_str()),
            (true, false, "dan+x@example.org"),
            "a real mailbox never goes to the collector"
        );

        let r = resolve(Some(&d), "nobody@example.org", false, false, &star);
        assert_eq!(
            (r.known, r.resolved.as_str()),
            (true, "collector@example.org")
        );
    }

    #[test]
    fn a_retired_address_never_reaches_the_catch_all() {
        let d = domain("api", false);
        let star = vec![("*".to_string(), "collector@example.org".to_string())];
        let r = resolve(Some(&d), "gone@example.org", false, true, &star);
        assert!(!r.known, "refused, not collected");
        assert_eq!(r.resolved, "gone@example.org");
    }

    #[test]
    fn api_mode_needs_a_collector_for_unknown_addresses() {
        let r = resolve(
            Some(&domain("api", true)),
            "nobody@example.org",
            false,
            false,
            &[],
        );
        assert!(!r.known, "the catch_all flag alone never reaches the store");
        let r = resolve(
            Some(&domain("forward", true)),
            "nobody@example.org",
            false,
            false,
            &[],
        );
        assert!(r.known, "forward mode keeps the flag");
        let r = resolve(None, "a@unhosted.example", true, false, &[]);
        assert!(!r.known);
    }
}

/// Stored reputation for every identity of one message, plus the recipient's rules.
#[derive(Default)]
pub struct Reputation {
    pub sender: Option<Stored>,
    pub domain: Option<Stored>,
    pub ip: Option<Stored>,
    /// Our own block list (`ip_scores.is_blacklisted`).
    pub ip_blocked: bool,
    pub composite: Option<Stored>,
    pub rules: Vec<Rule>,
}

#[derive(Deserialize)]
struct ScoreRow {
    score: f64,
    updated_at: f64,
    #[serde(default)]
    is_blacklisted: f64,
}

impl ScoreRow {
    fn stored(&self) -> Stored {
        Stored {
            score: self.score,
            updated_at: self.updated_at.max(0.0) as u64,
        }
    }
}

fn first_score(r: &worker::D1Result) -> Result<Option<ScoreRow>> {
    Ok(r.results::<ScoreRow>()?.into_iter().next())
}

/// Score reads keyed on the four identities. A missing key binds as `''`, which matches
/// nothing.
fn score_reads(db: &D1Database, k: &Keys) -> Result<Vec<D1PreparedStatement>> {
    let dom = k.domain.as_deref().unwrap_or_default();
    let (mta, cdom) = k
        .composite
        .as_ref()
        .map_or(("", ""), |(m, d)| (m.as_str(), d.as_str()));
    Ok(vec![
        stmt(
            db,
            "SELECT score, updated_at FROM sender_scores WHERE email_address = ?1",
            &[s(&k.sender)],
        )?,
        stmt(
            db,
            "SELECT score, updated_at FROM domain_scores WHERE domain = ?1",
            &[s(dom)],
        )?,
        stmt(
            db,
            "SELECT score, updated_at, is_blacklisted FROM ip_scores WHERE ip_address = ?1",
            &[s(k.ip.as_deref().unwrap_or_default())],
        )?,
        stmt(
            db,
            "SELECT score, updated_at FROM composite_scores \
             WHERE mta_domain = ?1 AND sender_domain = ?2",
            &[s(mta), s(cdom)],
        )?,
    ])
}

pub async fn reputation(env: &Env, id: &Identity, rcpt: &str) -> Result<Reputation> {
    let db = env.d1("REP_DB")?;
    let mut reads = score_reads(&db, &id.keys())?;
    reads.push(stmt(
        &db,
        "SELECT id, recipient, trigger_json, action, action_params, priority FROM rules \
         WHERE enabled = 1 AND (recipient IS NULL OR lower(recipient) = ?1)",
        &[s(rcpt)],
    )?);
    let r = db.batch(reads).await?;
    #[derive(Deserialize)]
    struct RuleRow {
        id: String,
        recipient: Option<String>,
        trigger_json: String,
        action: String,
        action_params: Option<String>,
        priority: f64,
    }
    let rules = r[4]
        .results::<RuleRow>()?
        .into_iter()
        .filter_map(|row| {
            let action: Action =
                serde_json::from_value(serde_json::Value::String(row.action.clone())).ok()?;
            Rule::from_row(
                &row.id,
                row.recipient.as_deref(),
                &row.trigger_json,
                action,
                row.action_params.as_deref(),
                row.priority as i64,
            )
            // A broken rule is skipped with a log line, never allowed to stop mail.
            .inspect_err(|e| worker::console_error!("rule {} skipped: {e}", row.id))
            .ok()
        })
        .collect();
    let ip = first_score(&r[2])?;
    Ok(Reputation {
        sender: first_score(&r[0])?.map(|x| x.stored()),
        domain: first_score(&r[1])?.map(|x| x.stored()),
        ip_blocked: ip.as_ref().is_some_and(|x| x.is_blacklisted != 0.0),
        ip: ip.map(|x| x.stored()),
        composite: first_score(&r[3])?.map(|x| x.stored()),
        rules,
    })
}

/// Whether `rcpt` has written to or replied to any of `senders` since `since` (unix
/// seconds): an established correspondence (draft section 4.6).
pub async fn correspondent(env: &Env, rcpt: &str, senders: &[String], since: u64) -> Result<bool> {
    let db = env.d1("REP_DB")?;
    for sender in senders {
        let hit = stmt(
            &db,
            "SELECT 1 AS hit FROM correspondents              WHERE recipient = ?1 AND correspondent = ?2 AND last_at >= ?3 LIMIT 1",
            &[s(&base_address(rcpt)), s(sender), n(since as f64)],
        )?
        .first::<serde_json::Value>(None)
        .await?;
        if hit.is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether a message from one of `senders` to `rcpt` replies to one of `reply_ids`, a
/// message our user sent that sender (`contacted` or `answered`) since `since`. A reply in
/// a thread we started is never challenged (draft section 4.6), even without an
/// established correspondence. Feedback rows are kept 35 days, which bounds the window.
pub async fn replies_to_ours(
    env: &Env,
    rcpt: &str,
    senders: &[String],
    reply_ids: &[String],
    since: u64,
) -> Result<bool> {
    if reply_ids.is_empty() {
        return Ok(false);
    }
    let db = env.d1("REP_DB")?;
    let ids = serde_json::to_string(reply_ids)?;
    for sender in senders {
        let hit = stmt(
            &db,
            "SELECT 1 AS hit FROM feedback_events, json_each(?3) AS j \
             WHERE feedback_events.message_id = j.value AND recipient = ?1 \
             AND sender_address = ?2 AND outcome_type IN ('contacted', 'answered') \
             AND created_at >= ?4 LIMIT 1",
            &[s(&base_address(rcpt)), s(sender), s(&ids), n(since as f64)],
        )?
        .first::<serde_json::Value>(None)
        .await?;
        if hit.is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Applies one feedback event to every identity it names. Idempotent: an event already
/// recorded (same message, recipient, sender and outcome) changes nothing. The sender is
/// part of the key because one sent message yields a `contacted` event per external
/// recipient, all with the same Message-ID and our user as `recipient`. The event row and the
/// score writes go in one batch (a D1 transaction), so a failure leaves neither behind and
/// the queue's retry starts clean. The consumer runs with `max_concurrency = 1`, so the
/// read-then-write below can't race another batch.
pub async fn apply_feedback(env: &Env, ev: &Event, cfg: &DynamicsConfig) -> Result<()> {
    let db = env.d1("REP_DB")?;
    let outcome = serde_json::to_value(ev.outcome)?
        .as_str()
        .unwrap_or_default()
        .to_string();
    // An event's time is never later than now: a future date (an import seed's forged
    // Date, say) would otherwise outlive pruning and beat the `forgotten` watermark.
    let now = (worker::Date::now().as_millis() / 1000) as f64;
    let at = (ev.at as f64).min(now);

    if ev.outcome == edge_mail_core::reputation::Outcome::Forgotten {
        return forget(&db, &base_address(&ev.recipient), at).await;
    }
    // An event about a recipient that was forgotten at or after the event's time belongs
    // to the address's previous holder: it arrived late (a retry or a redrive) and is
    // ignored, so the next holder never inherits the old holder's correspondents.
    let watermark = db
        .prepare("SELECT at FROM forgotten_recipients WHERE recipient = ?1")
        .bind(&[s(&base_address(&ev.recipient))])?
        .first::<f64>(Some("at"))
        .await?;
    if watermark.is_some_and(|w| at <= w) {
        return Ok(());
    }

    let mut reads = score_reads(&db, &ev_keys(ev))?;
    reads.push(stmt(
        &db,
        "SELECT 1 AS hit FROM feedback_events WHERE sender_address = ?1 AND recipient = ?2 \
         AND outcome_type IN ('user_spam', 'user_blocked') LIMIT 1",
        &[s(&ev.sender), s(&base_address(&ev.recipient))],
    )?);
    reads.push(stmt(
        &db,
        "SELECT 1 AS hit FROM feedback_events WHERE message_id = ?1 AND recipient = ?2 \
         AND sender_address = ?3 AND outcome_type = ?4",
        &[
            s(&ev.message_id),
            s(&base_address(&ev.recipient)),
            s(&ev.sender),
            s(&outcome),
        ],
    )?);
    // Score this tenant's reports have already added to this sender domain today. Only
    // read when the cap can apply: a tenant, a sender domain, and an outcome that can
    // raise a score.
    let tenant_capped = match (ev.tenant.as_deref(), ev.sender_domain.as_deref()) {
        (Some(t), Some(d)) if ev.outcome.moves_score() && !ev.is_own_domain() => {
            reads.push(stmt(
                &db,
                "SELECT coalesce(sum(score_delta), 0) AS n FROM feedback_events \
                 WHERE tenant = ?1 AND sender_domain = ?2 AND score_delta > 0 \
                 AND created_at >= ?3",
                &[s(t), s(d), n(at - 86_400.0)],
            )?);
            true
        }
        _ => false,
    };
    let r = db.batch(reads).await?;
    // A correspondence pair is refreshed even when the event row exists, so a repeated
    // report with a later `at` (an import seed, say) moves `last_at` forward.
    let pair = ev.outcome.establishes_correspondence().then(|| {
        stmt(
            &db,
            "INSERT INTO correspondents (recipient, correspondent, last_at) VALUES (?1, ?2, ?3) \
             ON CONFLICT (recipient, correspondent) DO UPDATE SET \
             last_at = max(last_at, excluded.last_at)",
            &[
                s(&base_address(&ev.recipient)),
                s(&base_address(&ev.sender)),
                n(at),
            ],
        )
    });
    if !r[5].results::<serde_json::Value>()?.is_empty() {
        if let Some(p) = pair {
            p?.run().await?;
        }
        return Ok(()); // already applied
    }
    let repeat = ev.outcome.is_complaint() && !r[4].results::<serde_json::Value>()?.is_empty();
    #[derive(Deserialize)]
    struct Count {
        n: f64,
    }
    let gain_room = if tenant_capped {
        let gained = r[6].results::<Count>()?.first().map_or(0.0, |c| c.n);
        Some(cfg.tenant_daily_gain_cap - gained)
    } else {
        None
    };
    let step = |row: Option<ScoreRow>| {
        feedback::next_for(
            row.map(|x| x.stored()),
            ev.at,
            ev.outcome,
            repeat,
            &ev.source,
            gain_room,
            cfg,
        )
    };
    // `contacted` never moves a score, and nor does a store's report about mail from its
    // own domain: only the event row (for idempotency) and the pair are written.
    if !ev.outcome.moves_score() || ev.is_own_domain() {
        let mut writes = vec![event_row(&db, ev, &outcome, 0.0, at)?];
        if let Some(p) = pair {
            writes.push(p?);
        }
        db.batch(writes).await?;
        return Ok(());
    }
    // A pipeline outcome is one more message; a recipient's later report is not.
    let counted = matches!(
        ev.outcome,
        edge_mail_core::reputation::Outcome::Delivered
            | edge_mail_core::reputation::Outcome::Filtered
            | edge_mail_core::reputation::Outcome::RuleBlocked
    );
    let msg = n(f64::from(u8::from(counted)));

    let mut writes = Vec::new();
    let (sender_score, sender_delta) = step(first_score(&r[0])?);
    // The row's `score_delta` is what the tenant gain cap sums per sender domain, so it
    // records the domain's change when there is a domain, else the sender's.
    let mut ledger_delta = sender_delta;
    let bad = |d: f64| n(f64::from(u8::from(d < 0.0)));
    writes.push(stmt(
        &db,
        "INSERT INTO sender_scores (email_address, domain, score, message_count, spam_count, \
         last_seen, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6) \
         ON CONFLICT (email_address) DO UPDATE SET score = excluded.score, \
         message_count = message_count + excluded.message_count, \
         spam_count = spam_count + excluded.spam_count, last_seen = excluded.last_seen, \
         updated_at = excluded.updated_at",
        &[
            s(&ev.sender),
            s(ev.sender_domain.as_deref().unwrap_or_default()),
            n(sender_score),
            msg.clone(),
            bad(sender_delta),
            n(at),
        ],
    )?);
    if let Some(d) = ev.sender_domain.as_deref() {
        let (score, delta) = step(first_score(&r[1])?);
        ledger_delta = delta;
        writes.push(stmt(
            &db,
            "INSERT INTO domain_scores (domain, score, first_seen, last_seen, message_count, \
             spam_count, updated_at) VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?3) \
             ON CONFLICT (domain) DO UPDATE SET score = excluded.score, \
             last_seen = excluded.last_seen, \
             message_count = message_count + excluded.message_count, \
             spam_count = spam_count + excluded.spam_count, updated_at = excluded.updated_at",
            &[s(d), n(score), n(at), msg.clone(), bad(delta)],
        )?);
    }
    if let Some(ip) = ev.ip_key.as_deref() {
        let (score, delta) = step(first_score(&r[2])?);
        writes.push(stmt(
            &db,
            "INSERT INTO ip_scores (ip_address, score, last_seen, connection_count, \
             reject_count, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?3) \
             ON CONFLICT (ip_address) DO UPDATE SET score = excluded.score, \
             last_seen = excluded.last_seen, \
             connection_count = connection_count + excluded.connection_count, \
             reject_count = reject_count + excluded.reject_count, \
             updated_at = excluded.updated_at",
            &[s(ip), n(score), n(at), msg.clone(), bad(delta)],
        )?);
    }
    if let (Some(mta), Some(dom)) = (ev.mta_domain.as_deref(), ev.sender_domain.as_deref()) {
        let (score, delta) = step(first_score(&r[3])?);
        writes.push(stmt(
            &db,
            "INSERT INTO composite_scores (mta_domain, sender_domain, score, last_seen, \
             message_count, spam_count, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?4, ?4) \
             ON CONFLICT (mta_domain, sender_domain) DO UPDATE SET score = excluded.score, \
             last_seen = excluded.last_seen, \
             message_count = message_count + excluded.message_count, \
             spam_count = spam_count + excluded.spam_count, updated_at = excluded.updated_at",
            &[s(mta), s(dom), n(score), n(at), msg, bad(delta)],
        )?);
    }
    writes.push(event_row(&db, ev, &outcome, ledger_delta, at)?);
    if let Some(p) = pair {
        writes.push(p?);
    }
    db.batch(writes).await?;
    Ok(())
}

/// The `feedback_events` row that makes an event idempotent.
/// Forgets a recipient the store has erased or reassigned: its correspondent pairs (either
/// side), and the address on its feedback rows (stored as the base address, so plus-tagged
/// forms are covered), all as of `at`: anything newer belongs to
/// the address's next holder and stays, so a late `forgotten` can't wipe it. Also records
/// a watermark so late events from before `at`
/// are ignored. Scores are kept; they belong to senders, not to the recipient. Idempotent.
async fn forget(db: &D1Database, recipient: &str, at: f64) -> Result<()> {
    db.batch(vec![
        stmt(
            db,
            "INSERT INTO forgotten_recipients (recipient, at) VALUES (?1, ?2) \
             ON CONFLICT (recipient) DO UPDATE SET at = max(at, excluded.at)",
            &[s(recipient), n(at)],
        )?,
        stmt(
            db,
            "DELETE FROM correspondents WHERE (recipient = ?1 OR correspondent = ?1) \
             AND last_at <= ?2",
            &[s(recipient), n(at)],
        )?,
        // The rows stay, without the address, so the tenant gain-cap ledger and complaint
        // history still count; the watermark stops replays of the old events.
        stmt(
            db,
            "UPDATE feedback_events SET recipient = 'forgotten:' || id \
             WHERE recipient = ?1 AND created_at <= ?2",
            &[s(recipient), n(at)],
        )?,
    ])
    .await?;
    Ok(())
}

/// Feedback rows are kept 35 days and complaints a year (R6-01, which keeps complaints in
/// `feedback_events` so repeat complaints are still recognised), and correspondent pairs
/// for the correspondence window, so REP_DB stays bounded. Returns the rows deleted.
pub async fn prune(env: &Env, now: u64) -> Result<u64> {
    let db = env.d1("REP_DB")?;
    let now = now as f64;
    let r = db
        .batch(vec![
            stmt(
                &db,
                "DELETE FROM feedback_events WHERE created_at < ?1 \
                 AND outcome_type NOT IN ('user_spam', 'user_blocked')",
                &[n(now - FEEDBACK_KEEP_SECS)],
            )?,
            stmt(
                &db,
                "DELETE FROM feedback_events WHERE created_at < ?1",
                &[n(now - COMPLAINT_KEEP_SECS)],
            )?,
            stmt(
                &db,
                "DELETE FROM correspondents WHERE last_at < ?1",
                &[n(now - crate::pipeline::CORRESPONDENCE_SECS as f64)],
            )?,
        ])
        .await?;
    let mut total = 0;
    for x in r {
        total += x.meta()?.and_then(|m| m.changes).unwrap_or(0) as u64;
    }
    Ok(total)
}

/// How long feedback rows are kept.
const FEEDBACK_KEEP_SECS: f64 = 35.0 * 86_400.0;
/// How long complaints are kept, for repeat-complaint checks.
const COMPLAINT_KEEP_SECS: f64 = 365.0 * 86_400.0;

fn event_row(
    db: &D1Database,
    ev: &Event,
    outcome: &str,
    delta: f64,
    at: f64,
) -> Result<D1PreparedStatement> {
    stmt(
        db,
        "INSERT INTO feedback_events (message_id, outcome_type, sender_address, sender_domain, \
         recipient, score_delta, source, tenant, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) ON CONFLICT DO NOTHING",
        &[
            s(&ev.message_id),
            s(outcome),
            s(&ev.sender),
            s(ev.sender_domain.as_deref().unwrap_or_default()),
            s(&base_address(&ev.recipient)),
            n(delta),
            s(&ev.source),
            ev.tenant.as_deref().map_or(JsValue::NULL, s),
            n(at),
        ],
    )
}

fn ev_keys(ev: &Event) -> Keys {
    Keys {
        sender: ev.sender.clone(),
        domain: ev.sender_domain.clone(),
        composite: ev.mta_domain.clone().zip(ev.sender_domain.clone()),
        ip: ev.ip_key.clone(),
    }
}
