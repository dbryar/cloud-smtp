//! What the filter does with a message, decided from what it has looked up.
//!
//! Two stages, so the filter can stop before the expensive lookups: [`early`] runs on the
//! recipient, the rate limiters and the greylist; [`decide`] runs on the trust score, the
//! matching rule and payment. The filter carries the verdict out (or, in shadow mode,
//! only logs it). Design: `docs/design/concepts/filter-pipeline/README.md`.

use crate::config::ChallengeStyle;
use crate::gate::{self, CostConfig, Decision, MicroUsd};
use crate::greylist::Check;
use crate::reputation::Outcome;
use crate::rules::{Action, Rule};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RejectReason {
    UnknownRecipient,
    Rule,
    Score,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeferReason {
    RateLimit,
    Greylist,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Via {
    /// Option D: temporary failure plus one reply carrying the pay link.
    DeferAndReply,
    /// Option C: permanent reject carrying the 402 reason, plus a held copy.
    RejectAndHold,
}

/// The rule that matched, as carried into delivery headers and the verdict log.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RuleHit {
    pub id: String,
    pub action: Action,
    pub params: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum Verdict {
    /// Permanent reject with the generic text (no mailbox or score oracle).
    Reject {
        why: RejectReason,
    },
    /// Temporary failure: throw, so the sender retries.
    Defer {
        why: DeferReason,
    },
    Challenge {
        price_musd: MicroUsd,
        via: Via,
    },
    Deliver {
        rule: Option<RuleHit>,
    },
}

impl Verdict {
    /// What this verdict feeds back to the sender's reputation, if anything.
    ///
    /// Deferrals and challenges are neutral: payment never moves a score, and a sender
    /// isn't punished for being asked.
    pub fn outcome(&self) -> Option<Outcome> {
        match self {
            Self::Deliver { .. } => Some(Outcome::Delivered),
            Self::Reject {
                why: RejectReason::Rule,
            } => Some(Outcome::RuleBlocked),
            Self::Reject {
                why: RejectReason::Score,
            } => Some(Outcome::Filtered),
            _ => None,
        }
    }
}

/// The cheap checks. `greylist` is `None` when it doesn't apply (known sender, or off).
pub fn early(
    recipient_known: bool,
    rate_limited: bool,
    greylist: Option<Check>,
) -> Option<Verdict> {
    if !recipient_known {
        return Some(Verdict::Reject {
            why: RejectReason::UnknownRecipient,
        });
    }
    if rate_limited {
        return Some(Verdict::Defer {
            why: DeferReason::RateLimit,
        });
    }
    (greylist == Some(Check::Defer)).then_some(Verdict::Defer {
        why: DeferReason::Greylist,
    })
}

pub struct Inputs<'a> {
    /// The trust score after phishing penalties.
    pub score: f64,
    pub rule: Option<&'a Rule>,
    /// A token for this (sending system, sender, recipient) has been paid.
    pub paid: bool,
    pub dmarc_pass: bool,
    pub challenge: ChallengeStyle,
    pub cost: &'a CostConfig,
}

/// The gate, with recipient rules on top: `block` rejects, `allow` skips the gate, and
/// `quarantine`, `tag` and `flag` ride along on a delivered message.
pub fn decide(i: &Inputs<'_>) -> Verdict {
    let hit = i.rule.map(|r| RuleHit {
        id: r.id.clone(),
        action: r.action,
        params: r.params.clone(),
    });
    match i.rule.map(|r| r.action) {
        Some(Action::Block) => {
            return Verdict::Reject {
                why: RejectReason::Rule,
            };
        }
        Some(Action::Allow) => return Verdict::Deliver { rule: hit },
        _ => {}
    }
    if i.paid {
        return Verdict::Deliver { rule: hit };
    }
    match gate::decide(i.score, i.cost) {
        Decision::Accept => Verdict::Deliver { rule: hit },
        Decision::Reject => Verdict::Reject {
            why: RejectReason::Score,
        },
        Decision::Challenge { price_musd } => Verdict::Challenge {
            price_musd,
            via: match (i.challenge, i.dmarc_pass) {
                (ChallengeStyle::Hybrid, true) => Via::DeferAndReply,
                _ => Via::RejectAndHold,
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(action: Action) -> Rule {
        Rule::from_row("r1", None, r#"{"from_contains":"x"}"#, action, None, 0).unwrap()
    }

    fn inputs<'a>(score: f64, rule: Option<&'a Rule>, cost: &'a CostConfig) -> Inputs<'a> {
        Inputs {
            score,
            rule,
            paid: false,
            dmarc_pass: true,
            challenge: ChallengeStyle::Hybrid,
            cost,
        }
    }

    #[test]
    fn early_checks_in_order() {
        use Check::*;
        assert_eq!(
            early(false, true, Some(Defer)),
            Some(Verdict::Reject {
                why: RejectReason::UnknownRecipient
            })
        );
        assert_eq!(
            early(true, true, Some(Pass)),
            Some(Verdict::Defer {
                why: DeferReason::RateLimit
            })
        );
        assert_eq!(
            early(true, false, Some(Defer)),
            Some(Verdict::Defer {
                why: DeferReason::Greylist
            })
        );
        assert_eq!(early(true, false, Some(Pass)), None);
        assert_eq!(early(true, false, None), None);
    }

    #[test]
    fn gate_bands() {
        let c = CostConfig::default();
        assert_eq!(
            decide(&inputs(62.5, None, &c)),
            Verdict::Deliver { rule: None }
        );
        assert_eq!(
            decide(&inputs(4.0, None, &c)),
            Verdict::Reject {
                why: RejectReason::Score
            }
        );
        assert!(matches!(
            decide(&inputs(45.0, None, &c)),
            Verdict::Challenge {
                price_musd: 252,
                via: Via::DeferAndReply
            }
        ));
    }

    #[test]
    fn hybrid_splits_on_dmarc_and_reject_style_is_c_for_all() {
        let c = CostConfig::default();
        let mut i = inputs(30.0, None, &c);
        i.dmarc_pass = false;
        assert!(matches!(
            decide(&i),
            Verdict::Challenge {
                via: Via::RejectAndHold,
                ..
            }
        ));
        i.dmarc_pass = true;
        i.challenge = ChallengeStyle::Reject;
        assert!(matches!(
            decide(&i),
            Verdict::Challenge {
                via: Via::RejectAndHold,
                ..
            }
        ));
    }

    #[test]
    fn rules_override_the_gate() {
        let c = CostConfig::default();
        let block = rule(Action::Block);
        let allow = rule(Action::Allow);
        let tag = rule(Action::Tag);
        assert_eq!(
            decide(&inputs(90.0, Some(&block), &c)),
            Verdict::Reject {
                why: RejectReason::Rule
            }
        );
        assert!(matches!(
            decide(&inputs(1.0, Some(&allow), &c)),
            Verdict::Deliver { rule: Some(_) }
        ));
        // A tag rides along; it doesn't let a low score through.
        assert!(matches!(
            decide(&inputs(30.0, Some(&tag), &c)),
            Verdict::Challenge { .. }
        ));
        assert!(matches!(
            decide(&inputs(70.0, Some(&tag), &c)),
            Verdict::Deliver {
                rule: Some(RuleHit {
                    action: Action::Tag,
                    ..
                })
            }
        ));
    }

    #[test]
    fn paid_skips_the_gate_but_not_a_block() {
        let c = CostConfig::default();
        let mut i = inputs(20.0, None, &c);
        i.paid = true;
        assert_eq!(decide(&i), Verdict::Deliver { rule: None });
        let block = rule(Action::Block);
        i.rule = Some(&block);
        assert!(matches!(decide(&i), Verdict::Reject { .. }));
    }

    #[test]
    fn outcomes() {
        assert_eq!(
            Verdict::Deliver { rule: None }.outcome(),
            Some(Outcome::Delivered)
        );
        assert_eq!(
            Verdict::Reject {
                why: RejectReason::Score
            }
            .outcome(),
            Some(Outcome::Filtered)
        );
        assert_eq!(
            Verdict::Reject {
                why: RejectReason::UnknownRecipient
            }
            .outcome(),
            None
        );
        assert_eq!(
            Verdict::Challenge {
                price_musd: 1,
                via: Via::DeferAndReply
            }
            .outcome(),
            None
        );
    }
}
