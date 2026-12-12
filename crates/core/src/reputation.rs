//! Reputation dynamics: linear gain, convex loss, lazy decay.
//!
//! Scores run from 0 to 100 and every identity starts at [`NEUTRAL`]. Good outcomes add a
//! small fixed amount. Bad outcomes subtract an amount that grows as the score falls, so a
//! sender who keeps sending unwanted mail drops fast. Payment never changes a score.
//!
//! Complaints from people (spam reports, blocks) are capped per event and count once per
//! recipient, so one malicious or careless recipient can't lock out a legitimate sender.
//! Design: `docs/design/concepts/scoring-core/README.md`.

use serde::{Deserialize, Serialize};

/// Where every identity starts, and where dormant scores drift back to.
pub const NEUTRAL: f64 = 50.0;
pub const MIN: f64 = 0.0;
pub const MAX: f64 = 100.0;

/// Something that happened to a message, as fed back to the sender's reputation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Delivered,
    Read,
    Replied,
    Allowlisted,
    /// A recipient rule blocked it.
    RuleBlocked,
    /// The filter judged it spam.
    Filtered,
    /// A recipient reported it as spam.
    UserSpam,
    /// A recipient blocked the sender.
    UserBlocked,
    /// A recipient wrote to the sender (the store reports each outgoing message to an
    /// external address). Records an established correspondence (draft section 4.6) and
    /// never moves a score, so it can't be used to launder a sender.
    Contacted,
    /// Our user (usually an agent, automatically) answered the sender's message. Unlike
    /// `contacted` it establishes no correspondence: it only lets the sender reply in that
    /// thread unchallenged for a while (draft section 4.6: a reply is never charged).
    /// Never moves a score.
    Answered,
    /// The store has erased the recipient, or given the address to someone else. Deletes
    /// the recipient's correspondent pairs and feedback rows, and never moves a score.
    Forgotten,
}

impl Outcome {
    /// Outcomes reported by a person, which get the per-event cap and per-recipient dedupe.
    pub fn is_complaint(self) -> bool {
        matches!(self, Self::UserSpam | Self::UserBlocked)
    }

    /// Outcomes that establish a correspondence between the recipient and the sender: a
    /// reply from the sender to that recipient is then never challenged.
    pub fn establishes_correspondence(self) -> bool {
        matches!(self, Self::Replied | Self::Contacted)
    }

    /// Whether the outcome can change a score at all. `contacted` and `forgotten` never do.
    pub fn moves_score(self) -> bool {
        !matches!(self, Self::Contacted | Self::Answered | Self::Forgotten)
    }
}

/// Dynamics parameters, read from the `config:v1` KV entry.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DynamicsConfig {
    pub gain_delivered: f64,
    pub gain_read: f64,
    pub gain_replied: f64,
    pub gain_allowlisted: f64,
    pub base_rule_blocked: f64,
    pub base_filtered: f64,
    pub base_user_spam: f64,
    pub base_user_blocked: f64,
    /// Convexity of loss: `penalty = base · e^(loss_curve · (1 − score/100))`.
    pub loss_curve: f64,
    /// Most a single complaint from a person can take off a score.
    pub max_complaint_loss: f64,
    /// Decay half-life toward neutral, in days.
    pub half_life_days: f64,
    /// Scores at or below this never decay upward: a bad actor can't wait it out.
    pub bad_actor_floor: f64,
    /// Share of a change that an agent's report carries, compared with a person's.
    pub agent_weight: f64,
    /// Most a single report from an agent can move a score, either way.
    pub agent_max_change: f64,
    /// Most score one tenant's reports can add to one sender domain per day, in points.
    /// Beyond it reports are recorded but don't raise the score, so one tenant's accounts
    /// can't launder a sender. Counts score movement, not events.
    pub tenant_daily_gain_cap: f64,
}

impl Default for DynamicsConfig {
    fn default() -> Self {
        Self {
            gain_delivered: 1.0,
            gain_read: 2.0,
            gain_replied: 3.0,
            gain_allowlisted: 5.0,
            base_rule_blocked: 5.0,
            base_filtered: 10.0,
            base_user_spam: 20.0,
            base_user_blocked: 50.0,
            loss_curve: 2.0,
            max_complaint_loss: 25.0,
            half_life_days: 90.0,
            bad_actor_floor: 20.0,
            agent_weight: 0.25,
            agent_max_change: 2.0,
            tenant_daily_gain_cap: 10.0,
        }
    }
}

/// Score change for `outcome` at the `current` score. Negative for bad outcomes.
///
/// `repeat_complaint` is true when the same recipient has already complained about this
/// sender. A repeat complaint changes nothing.
pub fn delta(current: f64, outcome: Outcome, repeat_complaint: bool, cfg: &DynamicsConfig) -> f64 {
    let current = clamp(current);
    let base = match outcome {
        Outcome::Delivered => return cfg.gain_delivered,
        Outcome::Read => return cfg.gain_read,
        Outcome::Replied => return cfg.gain_replied,
        Outcome::Allowlisted => return cfg.gain_allowlisted,
        Outcome::RuleBlocked => cfg.base_rule_blocked,
        Outcome::Filtered => cfg.base_filtered,
        Outcome::UserSpam => cfg.base_user_spam,
        Outcome::UserBlocked => cfg.base_user_blocked,
        Outcome::Contacted | Outcome::Answered | Outcome::Forgotten => return 0.0,
    };
    if outcome.is_complaint() && repeat_complaint {
        return 0.0;
    }
    let mut penalty = base * (cfg.loss_curve * (1.0 - current / MAX)).exp();
    if outcome.is_complaint() {
        penalty = penalty.min(cfg.max_complaint_loss);
    }
    -penalty.min(current)
}

/// The new score after `outcome`.
pub fn apply(current: f64, outcome: Outcome, repeat_complaint: bool, cfg: &DynamicsConfig) -> f64 {
    clamp(clamp(current) + delta(current, outcome, repeat_complaint, cfg))
}

/// The effective score of a `stored` value last updated `elapsed_days` ago.
///
/// Scores drift toward neutral with the configured half-life. Scores at or below the bad
/// actor floor stay where they are.
pub fn decay(stored: f64, elapsed_days: f64, cfg: &DynamicsConfig) -> f64 {
    let stored = clamp(stored);
    if stored <= cfg.bad_actor_floor || elapsed_days <= 0.0 || cfg.half_life_days <= 0.0 {
        return stored;
    }
    NEUTRAL + (stored - NEUTRAL) * 0.5_f64.powf(elapsed_days / cfg.half_life_days)
}

/// Clamps to 0..=100. NaN becomes neutral.
pub fn clamp(score: f64) -> f64 {
    if score.is_nan() {
        NEUTRAL
    } else {
        score.clamp(MIN, MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> DynamicsConfig {
        DynamicsConfig::default()
    }

    #[test]
    fn gains_are_linear() {
        assert_eq!(apply(50.0, Outcome::Delivered, false, &cfg()), 51.0);
        assert_eq!(apply(50.0, Outcome::Read, false, &cfg()), 52.0);
        assert_eq!(apply(50.0, Outcome::Replied, false, &cfg()), 53.0);
        assert_eq!(apply(99.0, Outcome::Allowlisted, false, &cfg()), 100.0);
    }

    #[test]
    fn loss_is_convex() {
        // The same event hurts more the lower the score already is.
        let high = -delta(80.0, Outcome::Filtered, false, &cfg());
        let low = -delta(30.0, Outcome::Filtered, false, &cfg());
        assert!(low > high, "{low} <= {high}");
    }

    #[test]
    fn filtered_twice_from_neutral_is_refused() {
        let s = apply(50.0, Outcome::Filtered, false, &cfg());
        assert!((s - 22.817).abs() < 0.01, "{s}");
        assert_eq!(apply(s, Outcome::Filtered, false, &cfg()), 0.0);
    }

    #[test]
    fn one_complaint_is_capped() {
        // Uncapped, 20·e^1 = 54 would take a new sender straight to 0.
        assert_eq!(apply(50.0, Outcome::UserSpam, false, &cfg()), 25.0);
        assert_eq!(apply(50.0, Outcome::UserBlocked, false, &cfg()), 25.0);
    }

    #[test]
    fn a_second_recipient_finishes_it() {
        let s = apply(50.0, Outcome::UserSpam, false, &cfg());
        assert_eq!(apply(s, Outcome::UserSpam, false, &cfg()), 0.0);
    }

    #[test]
    fn the_same_recipient_counts_once() {
        let s = apply(50.0, Outcome::UserSpam, false, &cfg());
        assert_eq!(apply(s, Outcome::UserSpam, true, &cfg()), s);
        assert_eq!(apply(s, Outcome::UserBlocked, true, &cfg()), s);
    }

    #[test]
    fn repeat_flag_does_not_excuse_pipeline_outcomes() {
        assert!(apply(50.0, Outcome::Filtered, true, &cfg()) < 50.0);
    }

    #[test]
    fn never_leaves_range() {
        assert_eq!(apply(0.0, Outcome::UserBlocked, false, &cfg()), 0.0);
        assert_eq!(apply(3.0, Outcome::Filtered, false, &cfg()), 0.0);
        assert_eq!(apply(100.0, Outcome::Allowlisted, false, &cfg()), 100.0);
        assert_eq!(apply(f64::NAN, Outcome::Delivered, false, &cfg()), 51.0);
        assert_eq!(apply(250.0, Outcome::Delivered, false, &cfg()), 100.0);
    }

    #[test]
    fn decay_halves_the_distance_from_neutral() {
        assert!((decay(90.0, 90.0, &cfg()) - 70.0).abs() < 1e-9);
        assert!((decay(30.0, 90.0, &cfg()) - 40.0).abs() < 1e-9);
        assert_eq!(decay(70.0, 0.0, &cfg()), 70.0);
    }

    #[test]
    fn bad_actors_do_not_decay_upward() {
        assert_eq!(decay(20.0, 3650.0, &cfg()), 20.0);
        assert_eq!(decay(0.0, 3650.0, &cfg()), 0.0);
        assert!(decay(21.0, 3650.0, &cfg()) > 49.0);
    }
}
