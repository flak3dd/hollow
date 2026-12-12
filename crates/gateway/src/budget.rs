//! A per-session cap on CDP actions.
//!
//! # Why a budget rather than a timeout
//!
//! A timeout bounds wall-clock time, which is the wrong quantity for a busy
//! loop. An agent can issue a thousand `fill` calls in two seconds and a timeout
//! will not notice, while a single slow navigation that takes four minutes is
//! fine and should not be cut off. What actually costs something is the *number
//! of actions*: each is a command to a real browser, and an unbounded number of
//! them is a program stuck in a loop with a live browser attached to it.
//!
//! So the budget counts actions, and a timeout is left to the CDP layer where
//! it already exists per command.
//!
//! # The budget is spent, not hidden
//!
//! Every place that spends reports the remainder back, and an action refused for
//! lack of budget returns a distinct error rather than a generic failure. An
//! agent that hits the ceiling can then stop, lower its own ambitions, or ask a
//! human - which it cannot do if the only symptom is that things stopped
//! working for no stated reason.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

/// A shared, thread-safe action counter.
///
/// Shared by `Arc` because the HTTP handlers and the MCP tools both hold
/// references to the same session, and either may be the one to spend from it.
#[derive(Debug, Clone)]
pub struct ActionBudget {
    remaining: Arc<AtomicU32>,
    total: u32,
}

/// The budget ran out.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "this session has used all {total} of its {total} allowed actions; \
     observe again for a fresh view, or launch a new session with a larger budget"
)]
pub struct BudgetError {
    pub total: u32,
}

impl ActionBudget {
    /// A budget of `total` actions.
    pub fn new(total: u32) -> Self {
        Self {
            remaining: Arc::new(AtomicU32::new(total)),
            total,
        }
    }

    /// Spends one action, or refuses.
    ///
    /// `fetch_update` rather than a load-then-store so two callers cannot both
    /// observe the last action and both spend it.
    pub fn spend(&self) -> Result<(), BudgetError> {
        // `try_update` replaced `fetch_update` in Rust 1.95. Keep the older name
        // until the workspace MSRV moves past 1.89.
        #[allow(deprecated)]
        let updated = self
            .remaining
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1));
        updated
            .map(|_| ())
            .map_err(|_| BudgetError { total: self.total })
    }

    /// Actions left. Reported to the caller on every reply, so a script can see
    /// itself approaching the ceiling rather than being surprised by it.
    pub fn remaining(&self) -> u32 {
        self.remaining.load(Ordering::SeqCst)
    }

    /// The ceiling this budget started at.
    pub fn total(&self) -> u32 {
        self.total
    }

    /// True once every action has been spent.
    pub fn is_exhausted(&self) -> bool {
        self.remaining() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_budget_has_nothing_spent() {
        let b = ActionBudget::new(3);
        assert_eq!(b.remaining(), 3);
        assert_eq!(b.total(), 3);
        assert!(!b.is_exhausted());
    }

    #[test]
    fn actions_are_spent_one_at_a_time() {
        let b = ActionBudget::new(2);
        b.spend().unwrap();
        assert_eq!(b.remaining(), 1);
        b.spend().unwrap();
        assert!(b.is_exhausted());
    }

    #[test]
    fn spending_a_depleted_budget_is_refused() {
        let b = ActionBudget::new(1);
        b.spend().unwrap();
        let err = b.spend().unwrap_err();
        assert_eq!(err.total, 1);
    }

    /// A zero budget must refuse everything rather than wrapping around into
    /// `u32::MAX` actions. `checked_sub` is what makes this correct, and this
    /// test is what would notice if it were ever replaced with a plain `-= 1`.
    #[test]
    fn a_zero_budget_stays_at_zero() {
        let b = ActionBudget::new(0);
        assert!(b.is_exhausted());
        for _ in 0..100 {
            assert!(b.spend().is_err());
        }
        assert_eq!(b.remaining(), 0, "a depleted budget went negative");
    }

    /// Clones share the counter, which is the point of the `Arc` - two front
    /// ends acting on one session must not each get the full budget.
    #[test]
    fn a_clone_spends_from_the_same_pot() {
        let a = ActionBudget::new(2);
        let b = a.clone();
        a.spend().unwrap();
        assert_eq!(b.remaining(), 1);
        b.spend().unwrap();
        assert!(a.is_exhausted());
    }

    /// Under concurrency the total spent can never exceed the ceiling. Spawning
    /// real threads is heavier than it looks here, but `fetch_update` is the
    /// only thing making that true and a lock-free counter is easy to get wrong.
    #[test]
    fn concurrent_spenders_never_exceed_the_ceiling() {
        let budget = ActionBudget::new(100);
        let mut handles = Vec::new();
        for _ in 0..8 {
            let b = budget.clone();
            handles.push(std::thread::spawn(move || {
                let mut spent = 0;
                for _ in 0..50 {
                    if b.spend().is_ok() {
                        spent += 1;
                    }
                }
                spent
            }));
        }
        let total: u32 = handles.into_iter().map(|h| h.join().unwrap()).sum();
        assert_eq!(total, 100, "the budget overspent or underspent");
        assert!(budget.is_exhausted());
    }
}
