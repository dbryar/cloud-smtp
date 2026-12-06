//! Release-recovery item state machine: phase 9 build step 0 (spike).
//!
//! One `release_items` row, as designed in `docs/design/concepts/release-recovery`.
//! Pure transitions, no I/O: every method is one compare-and-set the pay Worker will
//! run against D1, and returns whether it applied. The test module explores every
//! interleaving of consumers, crashes, lease expiry, the DLQ, the reconciler, the
//! refund steps and operator actions, and checks the rule: a paid message is never
//! both delivered and refunded, except by an operator's explicit decision on a
//! possible delivery.

/// Why a row is in review.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReviewReason {
    /// A risk check stopped the automatic refund; it times out into a refund.
    Risk,
    /// An earlier send may have arrived; only an operator decides.
    PossibleDelivery,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ItemState {
    Releasing,
    Sending { lease: u8, expired: bool },
    Stalled,
    RefundPending,
    Review(ReviewReason),
    Refunding,
    Refunded,
    Delivered,
    Unrefundable,
}

/// What a send attempt's outcome is known to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SendOutcome {
    /// The platform accepted the message.
    Accepted,
    /// Refused before sending, for a listed validation or policy reason: permanent.
    Refused,
    /// Refused before sending, temporarily (rate limit): known not sent.
    Transient,
    /// Timeout, 5xx, network error: it may or may not have gone out.
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Item {
    pub state: ItemState,
    /// Set before each send; cleared only when that send's outcome is known.
    pub outcome_unknown: bool,
    /// Sticky: an earlier send's outcome was never learned. Cleared only by a
    /// recorded delivery or an operator's refund decision.
    pub possible_delivery: bool,
    pub next_lease: u8,
}

impl Default for Item {
    fn default() -> Self {
        Self {
            state: ItemState::Releasing,
            outcome_unknown: false,
            possible_delivery: false,
            next_lease: 0,
        }
    }
}

impl Item {
    /// The one predicate every route to a refund goes through.
    pub fn may_have_arrived(&self) -> bool {
        self.possible_delivery || self.outcome_unknown
    }

    /// Towards a refund: review if the message may have arrived, else schedule it.
    fn refund_route(&mut self) {
        if self.may_have_arrived() {
            self.possible_delivery = true;
            self.state = ItemState::Review(ReviewReason::PossibleDelivery);
        } else {
            self.state = ItemState::RefundPending;
        }
    }

    /// A consumer claims the row; returns its lease id.
    pub fn claim(&mut self) -> Option<u8> {
        match self.state {
            ItemState::Releasing | ItemState::Sending { expired: true, .. } => {
                if self.outcome_unknown {
                    self.possible_delivery = true;
                }
                self.outcome_unknown = true;
                let lease = self.next_lease;
                self.next_lease += 1;
                self.state = ItemState::Sending {
                    lease,
                    expired: false,
                };
                Some(lease)
            }
            _ => None,
        }
    }

    /// Records a send's outcome for the holder of `lease`.
    pub fn record(&mut self, lease: u8, outcome: SendOutcome) -> bool {
        let fenced = matches!(self.state, ItemState::Sending { lease: l, .. } if l == lease);
        match outcome {
            // A delivery must always be recorded: fenced, else unfenced from any
            // allowed source.
            SendOutcome::Accepted => match self.state {
                ItemState::Releasing
                | ItemState::Sending { .. }
                | ItemState::Stalled
                | ItemState::RefundPending
                | ItemState::Review(_) => {
                    self.state = ItemState::Delivered;
                    self.outcome_unknown = false;
                    self.possible_delivery = false;
                    true
                }
                _ => false,
            },
            _ if !fenced => false,
            SendOutcome::Refused => {
                self.outcome_unknown = false;
                self.refund_route();
                true
            }
            SendOutcome::Transient => {
                self.outcome_unknown = false;
                self.state = ItemState::Releasing;
                true
            }
            SendOutcome::Unknown => {
                self.state = ItemState::Releasing;
                true
            }
        }
    }

    pub fn expire_lease(&mut self) -> bool {
        if let ItemState::Sending {
            lease,
            expired: false,
        } = self.state
        {
            self.state = ItemState::Sending {
                lease,
                expired: true,
            };
            return true;
        }
        false
    }

    /// The queue gave up on the row's job.
    pub fn dlq_stall(&mut self) -> bool {
        if matches!(
            self.state,
            ItemState::Releasing | ItemState::Sending { expired: true, .. }
        ) {
            self.state = ItemState::Stalled;
            return true;
        }
        false
    }

    /// The DLQ consumer, and the reconciler's lost-job step: requeue before the
    /// deadline, else go the refund route.
    pub fn retry_or_refund(&mut self, past_deadline: bool) -> bool {
        if !matches!(
            self.state,
            ItemState::Stalled | ItemState::Releasing | ItemState::Sending { expired: true, .. }
        ) {
            return false;
        }
        if past_deadline {
            self.refund_route();
        } else {
            self.state = ItemState::Releasing;
        }
        true
    }

    pub fn risk_review(&mut self) -> bool {
        if self.state == ItemState::RefundPending {
            self.state = ItemState::Review(ReviewReason::Risk);
            return true;
        }
        false
    }

    /// Into `refunding`: a scheduled refund after its window, or a risk review at its
    /// cap. Never a possible-delivery review (only an operator clears those).
    pub fn start_refund(&mut self, window_over: bool) -> bool {
        let ok = match self.state {
            ItemState::RefundPending => window_over,
            ItemState::Review(ReviewReason::Risk) => true,
            _ => false,
        };
        if ok {
            self.state = ItemState::Refunding;
        }
        ok
    }

    pub fn refund_confirmed(&mut self) -> bool {
        if self.state == ItemState::Refunding {
            self.state = ItemState::Refunded;
            return true;
        }
        false
    }

    pub fn refund_refused_by_issuer(&mut self) -> bool {
        if self.state == ItemState::Refunding {
            self.state = ItemState::Unrefundable;
            return true;
        }
        false
    }

    /// Operator: try delivering again. Leaves `possible_delivery` as it is.
    pub fn operator_redeliver(&mut self) -> bool {
        if matches!(self.state, ItemState::RefundPending | ItemState::Review(_)) {
            self.state = ItemState::Releasing;
            return true;
        }
        false
    }

    /// Operator: refund a reviewed item now. The only way a possible delivery is
    /// refunded.
    pub fn operator_clear(&mut self) -> bool {
        if let ItemState::Review(_) = self.state {
            self.possible_delivery = false;
            self.state = ItemState::Refunding;
            return true;
        }
        false
    }

    pub fn is_terminal(&self) -> bool {
        matches!(
            self.state,
            ItemState::Delivered | ItemState::Refunded | ItemState::Unrefundable
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, VecDeque};

    const PROCS: usize = 2;
    const MAX_LEASES: u8 = 3;
    const MAX_REDELIVERS: u8 = 1;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    enum Proc {
        Idle,
        Claimed(u8),
        Sent(u8, SendOutcome),
    }

    /// The row plus everything outside it: consumer processes, what actually reached
    /// the destination, money, clocks.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    struct World {
        item: Item,
        procs: [Proc; PROCS],
        arrived: bool,
        refund_paid: bool,
        operator_refunded_possible_delivery: bool,
        past_deadline: bool,
        window_over: bool,
        redelivers: u8,
    }

    fn start() -> World {
        World {
            item: Item::default(),
            procs: [Proc::Idle; PROCS],
            arrived: false,
            refund_paid: false,
            operator_refunded_possible_delivery: false,
            past_deadline: false,
            window_over: false,
            redelivers: 0,
        }
    }

    fn in_flight(w: &World) -> bool {
        w.procs.iter().any(|p| *p != Proc::Idle)
    }

    fn held(w: &World, lease: u8) -> bool {
        w.procs
            .iter()
            .any(|p| matches!(p, Proc::Claimed(l) | Proc::Sent(l, _) if *l == lease))
    }

    /// Every action enabled in `w`, with a label for traces.
    fn successors(w: &World) -> Vec<(String, World)> {
        let mut out = Vec::new();
        let mut push = |label: String, n: World| out.push((label, n));

        for i in 0..PROCS {
            match w.procs[i] {
                Proc::Idle if w.item.next_lease < MAX_LEASES => {
                    let mut n = *w;
                    if let Some(l) = n.item.claim() {
                        n.procs[i] = Proc::Claimed(l);
                        push(format!("p{i} claim (lease {l})"), n);
                    }
                }
                Proc::Claimed(l) => {
                    for (o, arrives, label) in [
                        (SendOutcome::Accepted, true, "accepted"),
                        (SendOutcome::Refused, false, "refused"),
                        (SendOutcome::Transient, false, "transient"),
                        (SendOutcome::Unknown, true, "timeout, arrived"),
                        (SendOutcome::Unknown, false, "timeout, not arrived"),
                    ] {
                        let mut n = *w;
                        n.arrived |= arrives;
                        n.procs[i] = Proc::Sent(l, o);
                        push(format!("p{i} send: {label}"), n);
                    }
                }
                Proc::Sent(l, o) => {
                    let mut n = *w;
                    n.item.record(l, o);
                    n.procs[i] = Proc::Idle;
                    push(format!("p{i} record {o:?}"), n);
                }
                Proc::Idle => {}
            }
            if w.procs[i] != Proc::Idle {
                let mut n = *w;
                n.procs[i] = Proc::Idle;
                push(format!("p{i} crash"), n);
            }
        }

        let mut n = *w;
        if n.item.expire_lease() {
            push("lease expires".into(), n);
        }
        // The DLQ and reconciler only act on an expired lease once its holder is gone
        // (the 30-minute horizon is far beyond a Worker's run).
        let holder_gone = match w.item.state {
            ItemState::Sending { lease, .. } => !held(w, lease),
            _ => true,
        };
        if holder_gone {
            let mut n = *w;
            if n.item.dlq_stall() {
                push("DLQ: stalled".into(), n);
            }
            let mut n = *w;
            if n.item.retry_or_refund(w.past_deadline) {
                push(
                    format!(
                        "DLQ/reconciler: retry_or_refund (past deadline: {})",
                        w.past_deadline
                    ),
                    n,
                );
            }
        }
        // Clocks move only when no send is in flight: a send never takes hours.
        if !in_flight(w) {
            if !w.past_deadline {
                let mut n = *w;
                n.past_deadline = true;
                push("delivery deadline passes".into(), n);
            }
            if !w.window_over {
                let mut n = *w;
                n.window_over = true;
                push("refund window ends".into(), n);
            }
        }
        let mut n = *w;
        if n.item.risk_review() {
            push("risk check fails".into(), n);
        }
        let mut n = *w;
        if n.item.start_refund(w.window_over) {
            push("refund starts (copy deleted, forget)".into(), n);
        }
        if w.item.state == ItemState::Refunding && !w.refund_paid {
            let mut n = *w;
            n.refund_paid = true;
            push("refund executes on-chain".into(), n);
        }
        if w.refund_paid {
            let mut n = *w;
            if n.item.refund_confirmed() {
                push("refund confirmed".into(), n);
            }
        }
        if w.item.state == ItemState::Refunding && !w.refund_paid {
            let mut n = *w;
            n.item.refund_refused_by_issuer();
            push("issuer refuses payee".into(), n);
        }
        if w.redelivers < MAX_REDELIVERS {
            let mut n = *w;
            if n.item.operator_redeliver() {
                n.redelivers += 1;
                // A redelivery sets a new deadline and clears the refund window.
                n.past_deadline = false;
                n.window_over = false;
                push("operator redelivers".into(), n);
            }
        }
        let mut n = *w;
        let was_pd = w.item.state == ItemState::Review(ReviewReason::PossibleDelivery);
        if n.item.operator_clear() {
            n.operator_refunded_possible_delivery |= was_pd;
            push("operator clears (refund)".into(), n);
        }
        out
    }

    fn violation(w: &World) -> Option<&'static str> {
        if w.arrived && w.refund_paid && !w.operator_refunded_possible_delivery {
            return Some("delivered and refunded without an operator decision");
        }
        if w.item.state == ItemState::Delivered && !w.arrived {
            return Some("recorded delivered but never arrived");
        }
        if w.refund_paid && !matches!(w.item.state, ItemState::Refunding | ItemState::Refunded) {
            return Some("refund paid but the row left the refund path");
        }
        None
    }

    fn trace(parents: &HashMap<World, (World, String)>, mut w: World) -> String {
        let mut steps = Vec::new();
        while let Some((p, label)) = parents.get(&w) {
            steps.push(label.clone());
            w = *p;
        }
        steps.reverse();
        steps.join("\n  ")
    }

    /// Breadth-first over every reachable world; returns (states, first violation).
    fn explore() -> (usize, Option<String>) {
        let s = start();
        let mut parents: HashMap<World, (World, String)> = HashMap::new();
        let mut seen = std::collections::HashSet::from([s]);
        let mut queue = VecDeque::from([s]);
        while let Some(w) = queue.pop_front() {
            if let Some(v) = violation(&w) {
                return (seen.len(), Some(format!("{v}:\n  {}", trace(&parents, w))));
            }
            let next = successors(&w);
            if next.is_empty() && !w.item.is_terminal() {
                return (
                    seen.len(),
                    Some(format!(
                        "stuck in {:?}:\n  {}",
                        w.item.state,
                        trace(&parents, w)
                    )),
                );
            }
            for (label, n) in next {
                if seen.insert(n) {
                    parents.insert(n, (w, label));
                    queue.push_back(n);
                }
            }
        }
        (seen.len(), None)
    }

    #[test]
    fn the_rule_holds_in_every_interleaving() {
        let (states, violation) = explore();
        assert!(states > 1_000, "explored only {states} states");
        if let Some(v) = violation {
            panic!("after exploring {states} states, {v}");
        }
    }

    #[test]
    fn ordinary_failure_is_refunded_automatically() {
        let mut i = Item::default();
        let l = i.claim().unwrap();
        assert!(i.record(l, SendOutcome::Refused));
        assert_eq!(i.state, ItemState::RefundPending);
        assert!(i.start_refund(true));
    }

    #[test]
    fn unknown_outcome_never_refunds_automatically() {
        let mut i = Item::default();
        let l = i.claim().unwrap();
        i.record(l, SendOutcome::Unknown);
        // The deadline passes with no further claim: still protected.
        assert!(i.retry_or_refund(true));
        assert_eq!(i.state, ItemState::Review(ReviewReason::PossibleDelivery));
        assert!(!i.start_refund(true));
    }

    #[test]
    fn a_stale_holder_cannot_overwrite_a_newer_one() {
        let mut i = Item::default();
        let old = i.claim().unwrap();
        i.expire_lease();
        let new = i.claim().unwrap();
        assert!(
            i.possible_delivery,
            "an unknown earlier outcome makes it sticky"
        );
        assert!(!i.record(old, SendOutcome::Refused));
        assert_eq!(
            i.state,
            ItemState::Sending {
                lease: new,
                expired: false
            }
        );
        // A late acceptance from the stale holder is still recorded.
        assert!(i.record(old, SendOutcome::Accepted));
        assert_eq!(i.state, ItemState::Delivered);
    }
}
