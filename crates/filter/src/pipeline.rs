//! The filter pipeline for one message: look up, decide, then act (or, for a domain in
//! shadow mode, deliver anyway and record what would have happened).
//! Design: `docs/design/concepts/filter-pipeline/README.md`.

use crate::deliver::{self, VerdictHeaders};
use crate::store::{self, Directory};
use crate::{challenge, spamhaus};
use edge_mail_core::auth::AuthResults;
use edge_mail_core::config::{self, Config};
use edge_mail_core::feedback::{self, Event};
use edge_mail_core::gate::MicroUsd;
use edge_mail_core::greylist::{self, Check};
use edge_mail_core::identity::Identity;
use edge_mail_core::phishing::{self, Finding};
use edge_mail_core::rules::{self, Action};
use edge_mail_core::token::{ChallengeReason, HoldResult};
use edge_mail_core::trust::{self, TrustScore, UserOverride};
use edge_mail_core::verdict::{self, RuleHit, Verdict};
use edge_mail_core::{gate, handoff, lists};
use mail_parser::MessageParser;
use serde::Serialize;
use worker::{Date, Env, ForwardableEmailMessage, Result};

/// How long a correspondence lasts after the recipient last wrote to or replied to the
/// sender: 18 months (the draft recommends at least 12).
pub(crate) const CORRESPONDENCE_SECS: u64 = 548 * 86_400;
/// How long a reply to a message we sent that sender is let through, whatever the
/// correspondence: the feedback rows that record our sends are kept this long.
const REPLY_WINDOW_SECS: u64 = 35 * 86_400;

/// The one reject text, for unknown recipients, rule blocks and low scores alike, so a
/// reject reveals neither which mailboxes exist nor how a sender scored.
const GENERIC_REJECT: &str = "message refused by recipient policy";
/// Bodies larger than this are scored on headers only, to stay inside the CPU limit.
const MAX_BODY_PARSE: usize = 1 << 20;
/// Links checked per message.
const MAX_LINKS: usize = 50;

pub async fn load_config(env: &Env) -> Config {
    let json = match env.kv("CONFIG") {
        Ok(kv) => kv.get(config::KEY).text().await.unwrap_or_else(|e| {
            worker::console_error!("config read failed, using defaults: {e}");
            None
        }),
        Err(e) => {
            worker::console_error!("no CONFIG binding, using defaults: {e}");
            None
        }
    };
    Config::from_json(json.as_deref()).unwrap_or_else(|e| {
        worker::console_error!("{} is invalid, using defaults: {e}", config::KEY);
        Config::default()
    })
}

fn now_secs() -> u64 {
    Date::now().as_millis() / 1000
}

#[derive(Serialize)]
struct Analysis {
    verdict: Verdict,
    identity: Identity,
    auth: Option<AuthResults>,
    dmarc_pass: bool,
    message_id: String,
    token: String,
    /// The MTA domain the token is bound to.
    token_mta: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    user_override: Option<UserOverride>,
    known: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    greylist: Option<Check>,
    rate_limited: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    spamhaus: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    trust: Option<TrustScore>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    phishing: Vec<Finding>,
    /// The gate score: trust after phishing penalties.
    #[serde(skip_serializing_if = "Option::is_none")]
    score: Option<f64>,
    /// The recipient has written to or replied to this sender, so it isn't challenged
    /// (draft section 4.6).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    correspondent: bool,
}

impl Analysis {
    /// The hand-off facts for delivering to `rcpt`.
    fn facts<'a>(&'a self, rcpt: &'a str, summary: &'a serde_json::Value) -> deliver::Facts<'a> {
        deliver::Facts {
            rcpt,
            message_id: &self.message_id,
            keys: self.identity.keys(),
            score: self.score,
            verdict: summary,
        }
    }
}

pub async fn handle(message: &ForwardableEmailMessage, env: &Env) -> Result<()> {
    let now = now_secs();
    let cfg = load_config(env).await;
    let from = message.from().trim().to_ascii_lowercase();
    let to = message.to().trim().to_ascii_lowercase();
    let dir = store::directory(env, &to).await?;
    let Some(domain) = dir.domain.clone() else {
        log(
            "unknown_domain",
            &serde_json::json!({ "from": from, "to": to }),
        );
        message.set_reject(GENERIC_REJECT);
        return Ok(());
    };
    let shadow = domain.shadow();
    if shadow && !dir.known {
        // Shadow mode delivers everything else, but there's no mailbox to deliver this
        // to. Enforce mode greylists it first, like a real mailbox (see `verdict::early`).
        log(
            "unknown_recipient",
            &serde_json::json!({ "from": from, "to": to, "mode": "shadow" }),
        );
        message.set_reject(GENERIC_REJECT);
        return Ok(());
    }
    let raw = message.raw_bytes().await?;

    let a = match analyse(env, &cfg, &dir, &from, &to, &raw, now, shadow).await {
        Ok(a) => a,
        Err(e) if shadow => {
            // Shadow mode must never lose mail: deliver unscored.
            worker::console_error!("shadow: analysis failed for {to}, delivering: {e}");
            let headers = vec![("X-Edge-Mail-Shadow", format!("error; {e}"))];
            let parsed = MessageParser::default().parse_headers(&raw);
            let id = Identity::from_message(&from, handoff::trusted_auth(parsed.as_ref()).as_ref());
            let facts = deliver::Facts {
                rcpt: &to,
                message_id: &handoff::message_id(parsed.as_ref(), &raw),
                keys: id.keys(),
                score: None,
                verdict: &serde_json::json!({ "error": e.to_string() }),
            };
            deliver::deliver(message, env, &domain, &dir, &raw, &headers, facts).await?;
            return Ok(());
        }
        Err(e) => return Err(e),
    };

    let summary = serde_json::to_value(&a)?;
    let outcome = if shadow {
        let mut headers = verdict_headers(&a);
        headers.push(("X-Edge-Mail-Shadow", shadow_label(&a)));
        let done = deliver::deliver(
            message,
            env,
            &domain,
            &dir,
            &raw,
            &headers,
            a.facts(&to, &summary),
        )
        .await?;
        log(
            "shadow",
            &serde_json::json!({ "from": from, "to": to, "analysis": summary, "done": done }),
        );
        a.verdict.outcome()
    } else {
        let done = act(
            message, env, &cfg, &domain, &dir, &a, &from, &to, &raw, now, &summary,
        )
        .await;
        log(
            "enforce",
            &serde_json::json!({
                "from": from, "to": to, "analysis": summary,
                "done": done.as_ref().map_or_else(|e| format!("error: {e}"), Clone::clone),
            }),
        );
        done?;
        a.verdict.outcome()
    };

    if let Some(outcome) = outcome {
        let source = if shadow { "shadow" } else { "pipeline" };
        let ev = Event::new(&a.message_id, &to, outcome, source, &a.identity, now);
        if let Err(e) = send_feedback(env, &ev).await {
            worker::console_error!("feedback send failed: {e}");
        }
    }
    Ok(())
}

async fn send_feedback(env: &Env, ev: &Event) -> Result<()> {
    env.queue("FEEDBACK_QUEUE")?.send(ev).await
}

/// Carries out an enforced verdict. `Err` means throw: the sender gets a 4xx and retries.
#[allow(clippy::too_many_arguments)]
async fn act(
    message: &ForwardableEmailMessage,
    env: &Env,
    cfg: &Config,
    domain: &store::Domain,
    dir: &Directory,
    a: &Analysis,
    from: &str,
    to: &str,
    raw: &[u8],
    now: u64,
    summary: &serde_json::Value,
) -> Result<String> {
    let tempfail = |why: &str| Err(worker::Error::RustError(format!("edge-mail: {why}")));
    match &a.verdict {
        Verdict::Reject { .. } => {
            message.set_reject(GENERIC_REJECT);
            Ok("rejected".into())
        }
        Verdict::Defer { why } => tempfail(&format!("deferred ({})", name(why))),
        Verdict::Challenge { .. } if a.token.is_empty() => {
            message.set_reject(GENERIC_REJECT);
            Ok("rejected (no token)".into())
        }
        Verdict::Challenge { price_musd } => {
            let rcpt_domain = to.rsplit_once('@').map_or("", |(_, d)| d);
            let link = challenge::pay_link(env, rcpt_domain, &a.token);
            let h = challenge::Hold {
                token: &a.token,
                message_id: &a.message_id,
                mta_domain: &a.token_mta,
                from,
                to,
                deliver_mode: &domain.delivery_mode,
                deliver_to: &deliver::destination(domain, &dir.resolved, dir.via_alias),
                price: *price_musd,
                received_at: now,
                expires_at: now + cfg.hold_ttl_secs(),
                // Unknown senders start at the gate threshold and aren't challenged, so
                // every challenge today is about reputation. The first-contact
                // allowance will add `FirstContactVolume`.
                reason: ChallengeReason::Reputation,
                verifier: signing(env)
                    .then(challenge::new_verifier)
                    .flatten()
                    .unwrap_or_default(),
                max_musd: policy_max(env),
            };
            // Without the token's state the sender couldn't pay: defer, and they retry.
            let (held, key) = match challenge::hold(env, raw, &h).await {
                Ok(x) => x,
                Err(e) => return tempfail(&format!("deferred (hold failed: {e})")),
            };
            match held {
                // Paid and released already: a resend. Accept it and drop it.
                HoldResult::Duplicate => Ok("duplicate of a released message, dropped".into()),
                HoldResult::Held {
                    total_musd,
                    count,
                    challenge: c,
                } => {
                    message.set_reject(&challenge::reason(
                        total_musd,
                        &a.token,
                        &link,
                        c.as_deref(),
                    ));
                    Ok(format!("402 rejected, held {key} ({count} waiting)"))
                }
                // The quote would pass the published `max`: reject without a challenge.
                HoldResult::OverMax => {
                    message.set_reject(GENERIC_REJECT);
                    Ok("rejected (quote over the published max)".into())
                }
            }
        }
        Verdict::Deliver { .. } => {
            let headers = verdict_headers(a);
            deliver::deliver(
                message,
                env,
                domain,
                dir,
                raw,
                &headers,
                a.facts(to, summary),
            )
            .await
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn analyse(
    env: &Env,
    cfg: &Config,
    dir: &Directory,
    from: &str,
    to: &str,
    raw: &[u8],
    now: u64,
    shadow: bool,
) -> Result<Analysis> {
    let parser = MessageParser::default();
    let parsed = if raw.len() <= MAX_BODY_PARSE {
        parser.parse(raw)
    } else {
        parser.parse_headers(raw)
    };
    let auth = handoff::trusted_auth(parsed.as_ref());
    let identity = Identity::from_message(from, auth.as_ref());
    let dmarc_pass = auth.as_ref().and_then(|a| a.dmarc.as_deref()) == Some("pass");
    let remote_ip = auth.as_ref().and_then(|a| a.remote_ip.clone());
    let message_id = handoff::message_id(parsed.as_ref(), raw);
    let token_mta = identity
        .mta_domain
        .clone()
        .or_else(|| identity.sender_domain.clone())
        .unwrap_or_default();
    let token = gate::token_hash(&token_mta, from, to).unwrap_or_default();

    let rate_limited = limited(
        env,
        "IP_LIMITER",
        remote_ip.as_deref().and_then(greylist::network),
    )
    .await
        || limited(env, "SENDER_LIMITER", Some(from.to_string())).await;

    let rep = store::reputation(env, &identity, to).await?;
    let user_override = lists::override_for(&dir.lists, to, from);
    let known = rep.sender.is_some()
        || rep.domain.is_some()
        || rep.composite.is_some()
        || user_override == Some(UserOverride::Allowed);
    // Greylisted whether or not the recipient exists, so a defer never tells a sender
    // which mailboxes are real.
    let greylist = if cfg.greylist.enabled && !known {
        greylist_step(
            env,
            cfg,
            &identity,
            dmarc_pass,
            remote_ip.as_deref(),
            to,
            now,
        )
        .await
    } else {
        None
    };
    let mut a = Analysis {
        verdict: Verdict::Deliver { rule: None },
        identity,
        auth,
        dmarc_pass,
        message_id,
        token,
        token_mta,
        user_override,
        known,
        greylist,
        rate_limited,
        spamhaus: Vec::new(),
        trust: None,
        phishing: Vec::new(),
        score: None,
        correspondent: false,
    };
    // In shadow mode nobody retries a defer, so a would-be defer is only noted (in the
    // analysis and the shadow header) and the message is scored anyway; otherwise
    // first contacts would never be scored in the shadow period (Round 6, R6-03).
    let early = if shadow {
        verdict::early(dir.known, false, None)
    } else {
        verdict::early(dir.known, rate_limited, greylist)
    };
    if let Some(v) = early {
        a.verdict = v;
        return Ok(a);
    }

    let mut ip_codes = Vec::new();
    let mut dbl_codes = Vec::new();
    if cfg.spamhaus {
        if let Some(ip) = remote_ip.as_deref() {
            let q = format!("ZEN/{}", ip.trim_matches('"'));
            let (codes, note) = spamhaus::lookup(env, &q, cfg.spamhaus_cache_secs).await;
            a.spamhaus.push(format!("{q} {codes:?} {note}"));
            ip_codes = codes;
        }
        if let Some(d) = a.identity.sender_domain.as_deref() {
            let q = format!("DBL/{d}");
            let (codes, note) = spamhaus::lookup(env, &q, cfg.spamhaus_cache_secs).await;
            a.spamhaus.push(format!("{q} {codes:?} {note}"));
            dbl_codes = codes;
        }
    }

    let eff = |s: Option<feedback::Stored>| s.map(|s| feedback::effective(s, now, &cfg.dynamics));
    let trust_score = trust::score(
        &trust::TrustInputs {
            user_override,
            ip_score: eff(rep.ip),
            ip_listing: if rep.ip_blocked {
                trust::IpListing::Drop
            } else {
                trust::IpListing::from_codes(&ip_codes)
            },
            composite_score: eff(rep.composite),
            domain_score: eff(rep.domain),
            domain_listing: trust::DomainListing::from_codes(&dbl_codes),
            sender_score: eff(rep.sender),
            auth: a.auth.as_ref(),
        },
        &cfg.trust,
    );

    let from_header = parsed
        .as_ref()
        .and_then(|m| m.from())
        .and_then(|l| l.first());
    let from_address = from_header.and_then(|f| f.address()).unwrap_or(from);
    // Exactly one From header naming exactly one mailbox. With more, the parser's choice
    // and DMARC's may differ, so no exemption is given on the header From.
    let single_from = parsed.as_ref().is_some_and(|m| {
        m.headers().all("From").count() == 1 && m.from().is_some_and(|l| l.mailboxes().count() == 1)
    });
    let reply_to = parsed
        .as_ref()
        .and_then(|m| m.reply_to())
        .and_then(|l| l.first())
        .and_then(|r| r.address());
    let links = parsed
        .as_ref()
        .and_then(|m| m.body_html(0))
        .map(|h| phishing::links_from_html(&h, MAX_LINKS))
        .unwrap_or_default();
    let attachment_names: Vec<String> = parsed
        .as_ref()
        .map(|m| {
            m.attachments()
                .filter_map(|p| p.attachment_name().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let rcpt_domain = to.rsplit_once('@').map_or("", |(_, d)| d);
    let protected: Vec<&str> = std::iter::once(rcpt_domain)
        .chain(cfg.protected_brands.iter().map(String::as_str))
        .collect();
    let findings = phishing::check(
        &phishing::Message {
            from_display: from_header.and_then(|f| f.name()).unwrap_or_default(),
            from_address,
            reply_to,
            unknown_sender: rep.sender.is_none() && rep.composite.is_none(),
            // With more than one From, DMARC judged an address other than the one shown,
            // so its pass doesn't vouch for what the reader sees.
            dmarc: a.auth.as_ref().and_then(|x| x.dmarc.as_deref()).map(|d| {
                if single_from || d != "pass" {
                    d
                } else {
                    "none"
                }
            }),
            dmarc_policy: a.auth.as_ref().and_then(|x| x.dmarc_policy.as_deref()),
            links: &links,
            attachment_names: &attachment_names,
        },
        &protected,
        &cfg.phishing,
    );
    let score = phishing::apply(trust_score.score, &findings);

    let headers: Vec<(String, String)> = parsed
        .as_ref()
        .map(|m| {
            m.headers()
                .iter()
                .map(|h| {
                    let v = String::from_utf8_lossy(h.raw_value());
                    (
                        h.raw_name().to_string(),
                        v.split_whitespace().collect::<Vec<_>>().join(" "),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let from_domain = from_address.rsplit_once('@').map_or("", |(_, d)| d);
    let rule = rules::evaluate(
        &rep.rules,
        to,
        &rules::Message {
            from_address,
            from_domain,
            subject: parsed
                .as_ref()
                .and_then(|m| m.subject())
                .unwrap_or_default(),
            headers: &headers,
            trust_score: score,
        },
    );
    a.verdict = verdict::decide(&verdict::Inputs {
        score,
        rule,
        paid: false, // the Token Durable Object answers this in phase 5
        // SPF alone can pass for anyone on shared infrastructure the domain allows, so a
        // 402 also needs the return path's own DKIM signature (abuse model, scenario D).
        sender_authenticated: a.identity.return_path_signed
            && a.auth.as_ref().and_then(|x| x.spf.as_deref()) == Some("pass"),
        cost: &cfg.cost,
    });
    // Only a challenge can be lifted, and only for an authenticated sender: DMARC for the
    // From address, or the envelope sender's own DKIM signature. The lookup runs only then.
    if matches!(a.verdict, Verdict::Challenge { .. }) {
        let dmarc_from = a.auth.as_ref().and_then(|x| x.dmarc_from.as_deref());
        let addrs = exemption_addresses(
            a.dmarc_pass && single_from,
            dmarc_from,
            from_address,
            a.identity.return_path_signed,
            from,
        );
        if !addrs.is_empty() {
            let since = now_secs().saturating_sub(CORRESPONDENCE_SECS);
            let mut exempt = match store::correspondent(env, to, &addrs, since).await {
                Ok(hit) => hit,
                // A failed lookup leaves the challenge: the sender can still pay.
                Err(e) => {
                    worker::console_error!("correspondent lookup failed: {e}");
                    false
                }
            };
            // A reply in a thread we started is never charged, correspondence or not.
            if !exempt {
                let ids = handoff::reply_ids(parsed.as_ref());
                let since = now_secs().saturating_sub(REPLY_WINDOW_SECS);
                exempt = store::replies_to_ours(env, to, &addrs, &ids, since)
                    .await
                    .unwrap_or_else(|e| {
                        worker::console_error!("reply lookup failed: {e}");
                        false
                    });
            }
            if exempt {
                a.correspondent = true;
                a.verdict = verdict::exempt_correspondent(a.verdict.clone(), true);
            }
        }
    }
    a.trust = Some(trust_score);
    a.phishing = findings;
    a.score = Some(score);
    Ok(a)
}

/// The sender addresses a challenge may be lifted for (established correspondence, or a
/// reply in a thread we started): the header From when DMARC passed for that very address
/// (its domain is the one DMARC judged, `header.from`, and the message has one From), and
/// the envelope sender only when DKIM passed for the envelope sender's own domain. DKIM
/// for the header From's domain says nothing about the envelope, so it never vouches for it.
fn exemption_addresses(
    dmarc_pass_single_from: bool,
    dmarc_from: Option<&str>,
    header_from: &str,
    return_path_signed: bool,
    envelope_from: &str,
) -> Vec<String> {
    let mut addrs = Vec::new();
    let header_from = edge_mail_core::feedback::base_address(header_from);
    let judged = dmarc_from.is_some_and(|d| {
        header_from
            .rsplit_once('@')
            .is_some_and(|(_, dom)| dom.eq_ignore_ascii_case(d.trim()))
    });
    if dmarc_pass_single_from && judged {
        addrs.push(header_from);
    }
    if return_path_signed {
        let env = edge_mail_core::feedback::base_address(envelope_from);
        if !addrs.contains(&env) {
            addrs.push(env);
        }
    }
    addrs
}

/// Whether a rate limiter refuses `key`. A missing key or a limiter error lets mail
/// through.
async fn limited(env: &Env, binding: &str, key: Option<String>) -> bool {
    let Some(key) = key else { return false };
    match env.rate_limiter(binding) {
        Ok(l) => l.limit(key).await.map(|o| !o.success).unwrap_or(false),
        Err(_) => false,
    }
}

/// One greylist attempt. A KV failure skips the greylist rather than holding mail up.
async fn greylist_step(
    env: &Env,
    cfg: &Config,
    id: &Identity,
    dmarc_pass: bool,
    remote_ip: Option<&str>,
    rcpt: &str,
    now: u64,
) -> Option<Check> {
    let key = greylist::key(id, dmarc_pass, remote_ip, rcpt)?;
    let kv = env.kv("CACHE").ok()?;
    let entry = match kv.get(&key).json::<greylist::Entry>().await {
        Ok(e) => e,
        Err(e) => {
            worker::console_error!("greylist read failed, skipping: {e}");
            return None;
        }
    };
    let step = greylist::step(entry, now, &cfg.greylist);
    if let Some((entry, ttl)) = step.store {
        let put = async {
            kv.put(&key, entry)?
                .expiration_ttl(ttl.max(60))
                .execute()
                .await
        };
        if let Err(e) = put.await {
            worker::console_error!("greylist write failed: {e}");
        }
    }
    Some(step.check)
}

fn verdict_headers(a: &Analysis) -> VerdictHeaders {
    let mut h = vec![("X-Edge-Mail-Verdict", label(&a.verdict))];
    if let Some(score) = a.score {
        h.push(("X-Edge-Mail-Score", format!("{score:.1}")));
    }
    if let Verdict::Deliver {
        rule: Some(RuleHit { id, action, params }),
    } = &a.verdict
    {
        h.push(("X-Edge-Mail-Rule", format!("{}; id={id}", name(action))));
        if let Some(tag) = params.as_ref().and_then(|p| p["tag"].as_str()) {
            h.push(("X-Edge-Mail-Tag", tag.to_string()));
        }
        if *action == Action::Quarantine {
            h.push(("X-Edge-Mail-Quarantine", "yes".into()));
        }
    }
    h
}

/// The serde (`snake_case`) name of a unit enum value.
fn name<T: Serialize>(x: &T) -> String {
    serde_json::to_value(x)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

/// A short, header-safe description of a verdict.
/// The shadow header: the would-be verdict, plus any defer that enforce mode would have
/// applied first.
fn shadow_label(a: &Analysis) -> String {
    let mut s = label(&a.verdict);
    if a.rate_limited {
        s.push_str("; would_defer=rate_limit");
    } else if a.greylist == Some(Check::Defer) {
        s.push_str("; would_defer=greylist");
    }
    s
}

fn label(v: &Verdict) -> String {
    match v {
        Verdict::Reject { why } => format!("reject; why={}", name(why)),
        Verdict::Defer { why } => format!("defer; why={}", name(why)),
        Verdict::Challenge { price_musd } => {
            format!("challenge; price={} USD", challenge::price_str(*price_musd))
        }
        Verdict::Deliver { .. } => "deliver".into(),
    }
}

fn log(kind: &str, v: &serde_json::Value) {
    worker::console_log!("{kind}: {v}");
}

/// The receiver signs its payment requests (phase 10): `REQUEST_SIGNING_SELECTOR` is set.
fn signing(env: &Env) -> bool {
    env.var("REQUEST_SIGNING_SELECTOR")
        .is_ok_and(|v| !v.to_string().trim().is_empty())
}

/// The `max` published in the receiver policy record, from `POLICY_MAX_USD`.
fn policy_max(env: &Env) -> Option<MicroUsd> {
    env.var("POLICY_MAX_USD")
        .ok()
        .and_then(|v| edge_mail_core::payreq::parse_musd(&v.to_string()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn exemption_never_vouches_for_an_unsigned_envelope() {
        use super::exemption_addresses;
        assert_eq!(
            exemption_addresses(
                true,
                Some("attacker.example"),
                "Me@Attacker.example",
                false,
                "friend@victim.example"
            ),
            vec!["me@attacker.example"]
        );
        assert!(exemption_addresses(false, None, "x@a.example", false, "y@b.example").is_empty());
        // DMARC judged another domain (a second From header): the From read here is not
        // the one that passed.
        assert!(
            exemption_addresses(
                true,
                Some("attacker.example"),
                "friend@victim.example",
                false,
                "x@attacker.example"
            )
            .is_empty()
        );
        assert_eq!(
            exemption_addresses(false, None, "x@a.example", true, "Bounce@B.example"),
            vec!["bounce@b.example"]
        );
        assert_eq!(
            exemption_addresses(true, Some("x.example"), "a@x.example", true, "a@x.example"),
            vec!["a@x.example"]
        );
        // The other party's plus tag is dropped, as on the pairs we record.
        assert_eq!(
            exemption_addresses(
                true,
                Some("x.example"),
                "Ann+List@X.example",
                false,
                "b@y.example"
            ),
            vec!["ann@x.example"]
        );
    }
}
