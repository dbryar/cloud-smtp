//! What the filter does with a message, decided from what it has looked up.
//!
//! Two stages, so the filter can stop before the expensive lookups: [`early`] runs on the
//! recipient, the rate limiters and the greylist; [`decide`] runs on the trust score, the
//! matching rule and payment. The filter carries the verdict out (or, in shadow mode,
//! only logs it). Design: `docs/design/concepts/filter-pipeline/README.md`.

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
    /// The score is in the challenge band, but the envelope sender isn't authenticated
    /// (no SPF pass). The 402 would reach whoever the return path names, so a forged
    /// one would turn the challenge into a payment request sent to a bystander.
    Unauthenticated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeferReason {
    RateLimit,
    Greylist,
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
    /// Permanent reject carrying the 402 reason, plus a held copy (option C). The
    /// challenge lives only in the SMTP reply to the sender's own server: the filter
    /// never sends a payment request by email.
    Challenge {
        price_musd: MicroUsd,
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
///
/// The defers come before the recipient check, and an unknown recipient is greylisted
/// like a real one, so a sender sees the same replies for a mailbox that doesn't exist as
/// for one that does until the point where real mail would be accepted. The reject that
/// follows uses the same policy text as every other reject. We never act as an oracle
/// for which addresses exist.
pub fn early(
    recipient_known: bool,
    rate_limited: bool,
    greylist: Option<Check>,
) -> Option<Verdict> {
    if rate_limited {
        return Some(Verdict::Defer {
            why: DeferReason::RateLimit,
        });
    }
    if greylist == Some(Check::Defer) {
        return Some(Verdict::Defer {
            why: DeferReason::Greylist,
        });
    }
    (!recipient_known).then_some(Verdict::Reject {
        why: RejectReason::UnknownRecipient,
    })
}

pub struct Inputs<'a> {
    /// The trust score after phishing penalties.
    pub score: f64,
    pub rule: Option<&'a Rule>,
    /// A token for this (sending system, sender, recipient) has been paid.
    pub paid: bool,
    /// SPF passed for the envelope sender, so a 402 goes back to a real sender.
    pub sender_authenticated: bool,
    pub cost: &'a CostConfig,
}

/// The gate, with recipient rules on top: `block` rejects, `allow` skips the gate, and
/// `quarantine`, `tag` and `flag` ride along on a delivered message.
/// Applies the established-correspondence rule (draft section 4.6): a sender the recipient
/// has written to or replied to is never challenged, so a challenge becomes a delivery.
/// Rejects stay rejects. The caller checks the sender is authenticated (DMARC pass, or a
/// DKIM signature from the envelope sender's domain) before calling this with `true`.
pub fn exempt_correspondent(v: Verdict, established: bool) -> Verdict {
    match v {
        Verdict::Challenge { .. } if established => Verdict::Deliver { rule: None },
        other => other,
    }
}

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
        Decision::Challenge { .. } if !i.sender_authenticated => Verdict::Reject {
            why: RejectReason::Unauthenticated,
        },
        Decision::Challenge { price_musd } => Verdict::Challenge { price_musd },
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
            sender_authenticated: true,
            cost,
        }
    }

    #[test]
    fn early_checks_in_order() {
        use Check::*;
        // An unknown recipient gets the same defers as a real one, then the reject.
        assert_eq!(
            early(false, true, Some(Pass)),
            Some(Verdict::Defer {
                why: DeferReason::RateLimit
            })
        );
        assert_eq!(
            early(false, false, Some(Defer)),
            Some(Verdict::Defer {
                why: DeferReason::Greylist
            })
        );
        assert_eq!(
            early(false, false, Some(Pass)),
            Some(Verdict::Reject {
                why: RejectReason::UnknownRecipient
            })
        );
        assert_eq!(
            early(false, false, None),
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
        assert_eq!(
            decide(&inputs(45.0, None, &c)),
            Verdict::Challenge { price_musd: 252 }
        );
    }

    #[test]
    fn no_challenge_for_an_unauthenticated_envelope_sender() {
        let c = CostConfig::default();
        let mut i = inputs(30.0, None, &c);
        i.sender_authenticated = false;
        assert_eq!(
            decide(&i),
            Verdict::Reject {
                why: RejectReason::Unauthenticated
            }
        );
        // Mail that would be accepted anyway is unaffected.
        i.score = 70.0;
        assert_eq!(decide(&i), Verdict::Deliver { rule: None });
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
        assert_eq!(Verdict::Challenge { price_musd: 1 }.outcome(), None);
    }

    #[test]
    fn an_established_correspondent_is_never_challenged() {
        let c = Verdict::Challenge { price_musd: 1000 };
        assert_eq!(
            exempt_correspondent(c.clone(), true),
            Verdict::Deliver { rule: None }
        );
        assert_eq!(exempt_correspondent(c.clone(), false), c);
        let r = Verdict::Reject {
            why: RejectReason::Score,
        };
        assert_eq!(
            exempt_correspondent(r.clone(), true),
            r,
            "rejects stay rejects"
        );
    }
}
