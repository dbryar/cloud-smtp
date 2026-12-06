//! D1 reads and writes: the recipient directory (`DIR_DB`) and reputation (`REP_DB`).

use edge_mail_core::feedback::{self, Event, Stored};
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
                "SELECT target FROM aliases WHERE domain = ?1 AND local_part = ?2",
                &[s(domain), s(base)],
            )?,
            stmt(
                &db,
                "SELECT owner, pattern, kind FROM sender_lists WHERE owner IN (?1, '*')",
                &[s(rcpt)],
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
    let alias = r[2].results::<Alias>()?.into_iter().next();
    let lists = r[3]
        .results::<ListRow>()?
        .into_iter()
        .map(|l| lists::Entry {
            owner: l.owner,
            pattern: l.pattern,
            block: l.kind == "block",
        })
        .collect();
    let known = domain_row
        .as_ref()
        .is_some_and(|d| d.catch_all != 0.0 || address || alias.is_some());
    Ok(Directory {
        domain: domain_row,
        known,
        via_alias: alias.is_some(),
        resolved: alias
            .map(|a| a.target.to_ascii_lowercase())
            .unwrap_or_else(|| rcpt.to_string()),
        lists,
    })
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

/// Applies one feedback event to every identity it names. Idempotent: an event already
/// recorded (same message, recipient and outcome) changes nothing. The event row and the
/// score writes go in one batch (a D1 transaction), so a failure leaves neither behind and
/// the queue's retry starts clean. The consumer runs with `max_concurrency = 1`, so the
/// read-then-write below can't race another batch.
pub async fn apply_feedback(env: &Env, ev: &Event, cfg: &DynamicsConfig) -> Result<()> {
    let db = env.d1("REP_DB")?;
    let outcome = serde_json::to_value(ev.outcome)?
        .as_str()
        .unwrap_or_default()
        .to_string();
    let at = ev.at as f64;

    let mut reads = score_reads(&db, &ev_keys(ev))?;
    reads.push(stmt(
        &db,
        "SELECT 1 AS hit FROM feedback_events WHERE sender_address = ?1 AND recipient = ?2 \
         AND outcome_type IN ('user_spam', 'user_blocked') LIMIT 1",
        &[s(&ev.sender), s(&ev.recipient)],
    )?);
    reads.push(stmt(
        &db,
        "SELECT 1 AS hit FROM feedback_events \
         WHERE message_id = ?1 AND recipient = ?2 AND outcome_type = ?3",
        &[s(&ev.message_id), s(&ev.recipient), s(&outcome)],
    )?);
    let r = db.batch(reads).await?;
    if !r[5].results::<serde_json::Value>()?.is_empty() {
        return Ok(()); // already applied
    }
    let repeat = ev.outcome.is_complaint() && !r[4].results::<serde_json::Value>()?.is_empty();
    let step = |row: Option<ScoreRow>| {
        feedback::next(row.map(|x| x.stored()), ev.at, ev.outcome, repeat, cfg)
    };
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
    writes.push(stmt(
        &db,
        "INSERT INTO feedback_events (message_id, outcome_type, sender_address, sender_domain, \
         recipient, score_delta, source, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) \
         ON CONFLICT DO NOTHING",
        &[
            s(&ev.message_id),
            s(&outcome),
            s(&ev.sender),
            s(ev.sender_domain.as_deref().unwrap_or_default()),
            s(&ev.recipient),
            n(sender_delta),
            s(&ev.source),
            n(at),
        ],
    )?);
    db.batch(writes).await?;
    Ok(())
}

fn ev_keys(ev: &Event) -> Keys {
    Keys {
        sender: ev.sender.clone(),
        domain: ev.sender_domain.clone(),
        composite: ev.mta_domain.clone().zip(ev.sender_domain.clone()),
        ip: ev.ip_key.clone(),
    }
}

/// One `verdict_log` row: what the filter decided for a message, for labelling.
pub struct VerdictRow<'a> {
    pub message_id: &'a str,
    pub recipient: &'a str,
    pub mode: &'a str,
    pub sender: &'a str,
    pub header_from: Option<&'a str>,
    pub subject: Option<&'a str>,
    pub remote_ip: Option<&'a str>,
    pub spf: Option<&'a str>,
    pub dkim: Option<&'a str>,
    pub dmarc: Option<&'a str>,
    pub verdict: &'a str,
    pub score: Option<f64>,
    pub detail: &'a str,
    pub at: u64,
}

/// Records a verdict. A retry of the same message (after a greylist defer, say) replaces
/// the verdict and keeps the first-seen time and any label.
pub async fn log_verdict(env: &Env, r: &VerdictRow<'_>) -> Result<()> {
    let db = env.d1("REP_DB")?;
    let opt = |v: Option<&str>| v.map_or(JsValue::NULL, s);
    stmt(
        &db,
        "INSERT INTO verdict_log (message_id, recipient, mode, sender, header_from, subject, \
         remote_ip, spf, dkim, dmarc, verdict, score, detail, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14) \
         ON CONFLICT (message_id, recipient) DO UPDATE SET mode = excluded.mode, \
         verdict = excluded.verdict, score = excluded.score, detail = excluded.detail",
        &[
            s(r.message_id),
            s(r.recipient),
            s(r.mode),
            s(r.sender),
            opt(r.header_from),
            opt(r.subject),
            opt(r.remote_ip),
            opt(r.spf),
            opt(r.dkim),
            opt(r.dmarc),
            s(r.verdict),
            r.score.map_or(JsValue::NULL, n),
            s(r.detail),
            n(r.at as f64),
        ],
    )?
    .run()
    .await?;
    Ok(())
}
