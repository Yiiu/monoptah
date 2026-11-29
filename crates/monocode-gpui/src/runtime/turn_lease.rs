//! Which turn worker of a session may still write to the store.
//!
//! Stop ends a turn in the view even when its worker never confirms
//! (`Conversation::force_stop`). That worker may wake up later, after the user sent
//! the next message: from then on every store write it would make, and its final
//! update, must be dropped, or it would overwrite or interleave with the next turn's
//! rows. Each turn claims a lease before its worker runs; `supersede_turn` and the
//! next claim retire the old one. The check is made under the store lock, so a
//! worker that was waiting for the lock when it was superseded still sees it.
use super::{Database, locked};
use monocode_core::{
    provider::Kind,
    store::Store,
    turn_log::{Phase, TurnTrace},
};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

/// What a superseded worker's store access returns. Never shown: that worker's
/// final update is not sent, and the view ignores it anyway.
pub(crate) const SUPERSEDED: &str = "This turn was stopped and replaced";

/// One store and one session. Keyed by the store too, so separate stores (tests)
/// never fence each other's turns.
type Key = (usize, i64);

fn leases() -> &'static Mutex<HashMap<Key, u64>> {
    static LEASES: OnceLock<Mutex<HashMap<Key, u64>>> = OnceLock::new();
    LEASES.get_or_init(Default::default)
}

fn key(store: &Database, session: i64) -> Key {
    (Arc::as_ptr(store) as usize, session)
}

/// Bump the session's lease and return the new value.
fn bump(key: Key) -> u64 {
    let mut leases = leases().lock().unwrap_or_else(|e| e.into_inner());
    let value = leases.entry(key).or_default();
    *value = value.wrapping_add(1);
    *value
}

#[derive(Clone, Debug)]
pub(crate) struct TurnLease {
    key: Key,
    value: u64,
    trace: Option<TurnTrace>,
    /// Shared by every clone: the view keeps one to see how far the worker got.
    finishing: Arc<AtomicBool>,
}

impl TurnLease {
    /// The newest turn of `session`: every earlier worker is superseded.
    pub(crate) fn claim(store: &Database, session: i64, provider: Option<Kind>) -> Self {
        let key = key(store, session);
        Self {
            key,
            value: bump(key),
            trace: provider
                .filter(|_| monocode_core::turn_log::enabled())
                .map(|kind| TurnTrace::start(session, kind)),
            finishing: Arc::default(),
        }
    }

    pub(crate) fn record(&self, phase: Phase) {
        if let Some(trace) = &self.trace {
            trace.record(phase);
        }
    }

    /// Only the foreground provider and its checkpoint should inherit this turn's trace.
    pub(crate) fn trace_scope<T>(&self, run: impl FnOnce() -> T) -> T {
        match &self.trace {
            Some(trace) => trace.scope(run),
            None => run(),
        }
    }

    /// The worker's provider phase is over; what is left is bounded settling
    /// (checkpoint finish, final save, receipt). Stop then waits longer before
    /// it forces the turn to end.
    pub(crate) fn mark_finishing(&self) {
        self.finishing.store(true, Ordering::Relaxed);
    }

    pub(crate) fn finishing(&self) -> bool {
        self.finishing.load(Ordering::Relaxed)
    }

    /// No forced stop or newer turn has replaced this worker.
    pub(crate) fn current(&self) -> bool {
        leases()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&self.key)
            == Some(&self.value)
    }

    /// Lock the store for this worker. Refuses once the worker is superseded,
    /// checked after the lock is held.
    pub(crate) fn lock<'a>(&self, store: &'a Database) -> Result<MutexGuard<'a, Store>, String> {
        let guard = locked(store)?;
        if self.current() {
            Ok(guard)
        } else {
            Err(SUPERSEDED.into())
        }
    }
}

/// A forced stop: the session's running worker, if any, may no longer write.
pub(crate) fn supersede_turn(store: &Database, session: i64) {
    bump(key(store, session));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn new_store() -> Database {
        Arc::new(Mutex::new(Store::open(Path::new(":memory:")).unwrap()))
    }

    #[test]
    fn a_superseded_lease_refuses_the_store_and_a_newer_claim_supersedes_too() {
        let store = new_store();
        let other = new_store();
        let first = TurnLease::claim(&store, 7, None);
        let neighbour = TurnLease::claim(&store, 8, None);
        let elsewhere = TurnLease::claim(&other, 7, None);
        assert!(first.current());
        assert!(first.lock(&store).is_ok());
        supersede_turn(&store, 7);
        assert!(!first.current());
        assert_eq!(first.lock(&store).err().as_deref(), Some(SUPERSEDED));
        // Only that session of that store.
        assert!(neighbour.current());
        assert!(elsewhere.current());
        let second = TurnLease::claim(&store, 7, None);
        assert!(second.current());
        let third = TurnLease::claim(&store, 7, None);
        assert!(!second.current());
        assert!(third.current());
        // The view's clone sees the worker's mark; another turn's lease does not.
        let view = third.clone();
        assert!(!view.finishing());
        third.mark_finishing();
        assert!(view.finishing());
        assert!(!second.finishing());
    }
}
