//! Recipient rules: match a message against `rules` rows and pick an action.
//!
//! A trigger is a set of conditions joined by AND (default) or OR. The highest-priority
//! matching rule wins; at equal priority a recipient's own rule beats a global one. The
//! filter decides what each action does on the wire (phase 3): `allow` skips the gate,
//! `block` rejects with the generic text, and `quarantine`, `tag` and `flag` accept and
//! mark the message. Design: `docs/design/concepts/scoring-core/README.md`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Allow,
    Block,
    Quarantine,
    Tag,
    Flag,
}

/// The `trigger_json` column.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Trigger {
    pub from_contains: Option<String>,
    pub domain_equals: Option<String>,
    pub subject_contains: Option<String>,
    /// Each entry is `"Header-Name: text"` (the header contains the text) or
    /// `"Header-Name"` (the header is present). Every entry is its own condition.
    pub header_contains: Vec<String>,
    pub score_below: Option<f64>,
    pub score_above: Option<f64>,
    /// `"and"` (default) or `"or"`.
    pub logic: Option<String>,
}

/// One row of the `rules` table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    pub id: String,
    /// `None` applies to every recipient.
    pub recipient: Option<String>,
    pub trigger: Trigger,
    pub action: Action,
    /// `action_params`, e.g. `{"tag": "newsletters"}`.
    pub params: Option<serde_json::Value>,
    pub priority: i64,
}

impl Rule {
    /// Builds a rule from its stored columns. A bad trigger is an error, not a silent skip.
    pub fn from_row(
        id: &str,
        recipient: Option<&str>,
        trigger_json: &str,
        action: Action,
        params_json: Option<&str>,
        priority: i64,
    ) -> Result<Self, serde_json::Error> {
        Ok(Self {
            id: id.to_string(),
            recipient: recipient.map(str::to_string),
            trigger: serde_json::from_str(trigger_json)?,
            action,
            params: params_json.map(serde_json::from_str).transpose()?,
            priority,
        })
    }
}

/// What the rules can see of a message.
#[derive(Debug, Clone, Default)]
pub struct Message<'a> {
    pub from_address: &'a str,
    pub from_domain: &'a str,
    pub subject: &'a str,
    /// Header (name, value) pairs, in message order.
    pub headers: &'a [(String, String)],
    pub trust_score: f64,
}

/// The first matching rule for `recipient`, by priority.
pub fn evaluate<'r>(rules: &'r [Rule], recipient: &str, msg: &Message<'_>) -> Option<&'r Rule> {
    let mut applicable: Vec<&Rule> = rules
        .iter()
        .filter(|r| {
            r.recipient
                .as_deref()
                .is_none_or(|own| own.eq_ignore_ascii_case(recipient))
        })
        .collect();
    applicable.sort_by(|a, b| {
        b.priority
            .cmp(&a.priority)
            .then(b.recipient.is_some().cmp(&a.recipient.is_some()))
            .then(a.id.cmp(&b.id))
    });
    applicable.into_iter().find(|r| matches(&r.trigger, msg))
}

/// Whether `msg` meets `trigger`. A trigger with no conditions matches nothing.
pub fn matches(trigger: &Trigger, msg: &Message<'_>) -> bool {
    let contains = |hay: &str, needle: &str| hay.to_lowercase().contains(&needle.to_lowercase());
    let mut conditions = Vec::new();
    if let Some(t) = &trigger.from_contains {
        conditions.push(contains(msg.from_address, t));
    }
    if let Some(d) = &trigger.domain_equals {
        conditions.push(msg.from_domain.eq_ignore_ascii_case(d.trim()));
    }
    if let Some(t) = &trigger.subject_contains {
        conditions.push(contains(msg.subject, t));
    }
    for entry in &trigger.header_contains {
        let (name, text) = match entry.split_once(':') {
            Some((n, t)) => (n.trim(), Some(t.trim())),
            None => (entry.trim(), None),
        };
        conditions.push(
            msg.headers
                .iter()
                .any(|(n, v)| n.eq_ignore_ascii_case(name) && text.is_none_or(|t| contains(v, t))),
        );
    }
    if let Some(b) = trigger.score_below {
        conditions.push(msg.trust_score < b);
    }
    if let Some(a) = trigger.score_above {
        conditions.push(msg.trust_score > a);
    }
    if conditions.is_empty() {
        return false;
    }
    if trigger
        .logic
        .as_deref()
        .is_some_and(|l| l.eq_ignore_ascii_case("or"))
    {
        conditions.into_iter().any(|c| c)
    } else {
        conditions.into_iter().all(|c| c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers() -> Vec<(String, String)> {
        vec![
            ("List-Id".into(), "Weekly Deals <deals.shop.example>".into()),
            ("X-Mailer".into(), "BulkBlaster 9".into()),
        ]
    }

    fn msg(h: &[(String, String)]) -> Message<'_> {
        Message {
            from_address: "Offers@Shop.example",
            from_domain: "shop.example",
            subject: "Huge SALE today",
            headers: h,
            trust_score: 42.0,
        }
    }

    fn rule(
        id: &str,
        recipient: Option<&str>,
        trigger: &str,
        action: Action,
        priority: i64,
    ) -> Rule {
        Rule::from_row(id, recipient, trigger, action, None, priority).unwrap()
    }

    #[test]
    fn header_contains_is_evaluated() {
        let h = headers();
        let t = |j: &str| serde_json::from_str::<Trigger>(j).unwrap();
        assert!(matches(
            &t(r#"{"header_contains":["list-id: deals.shop"]}"#),
            &msg(&h)
        ));
        assert!(matches(&t(r#"{"header_contains":["X-Mailer"]}"#), &msg(&h)));
        assert!(!matches(
            &t(r#"{"header_contains":["X-Mailer: Outlook"]}"#),
            &msg(&h)
        ));
        assert!(!matches(
            &t(r#"{"header_contains":["Precedence"]}"#),
            &msg(&h)
        ));
    }

    #[test]
    fn and_by_default_or_on_request() {
        let h = headers();
        let and = r#"{"subject_contains":"sale","domain_equals":"other.example"}"#;
        let or = r#"{"subject_contains":"sale","domain_equals":"other.example","logic":"OR"}"#;
        assert!(!matches(&serde_json::from_str(and).unwrap(), &msg(&h)));
        assert!(matches(&serde_json::from_str(or).unwrap(), &msg(&h)));
    }

    #[test]
    fn empty_trigger_matches_nothing() {
        assert!(!matches(&Trigger::default(), &msg(&headers())));
    }

    #[test]
    fn score_bounds() {
        let h = headers();
        assert!(matches(
            &serde_json::from_str(r#"{"score_below":50}"#).unwrap(),
            &msg(&h)
        ));
        assert!(!matches(
            &serde_json::from_str(r#"{"score_above":50}"#).unwrap(),
            &msg(&h)
        ));
    }

    #[test]
    fn priority_then_own_rule_then_id() {
        let h = headers();
        let rules = vec![
            rule("a", None, r#"{"from_contains":"offers@"}"#, Action::Tag, 1),
            rule(
                "b",
                Some("alice@example.org"),
                r#"{"from_contains":"offers@"}"#,
                Action::Block,
                1,
            ),
            rule(
                "c",
                Some("bob@example.org"),
                r#"{"from_contains":"offers@"}"#,
                Action::Allow,
                9,
            ),
            rule(
                "d",
                None,
                r#"{"subject_contains":"nothing like this"}"#,
                Action::Block,
                99,
            ),
        ];
        let m = msg(&h);
        assert_eq!(
            evaluate(&rules, "ALICE@example.org", &m).map(|r| r.action),
            Some(Action::Block)
        );
        assert_eq!(
            evaluate(&rules, "bob@example.org", &m).map(|r| r.action),
            Some(Action::Allow)
        );
        assert_eq!(
            evaluate(&rules, "carol@example.org", &m).map(|r| r.action),
            Some(Action::Tag)
        );
    }

    #[test]
    fn bad_trigger_json_is_an_error() {
        assert!(
            Rule::from_row("x", None, r#"{"from_contans":"a"}"#, Action::Tag, None, 0).is_err()
        );
        assert!(Rule::from_row("x", None, "not json", Action::Tag, None, 0).is_err());
    }

    #[test]
    fn params_are_kept() {
        let r = Rule::from_row(
            "x",
            None,
            r#"{"from_contains":"a"}"#,
            Action::Tag,
            Some(r#"{"tag":"news"}"#),
            0,
        )
        .unwrap();
        assert_eq!(r.params.unwrap()["tag"], "news");
    }
}
