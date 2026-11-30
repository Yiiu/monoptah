//! Admission for checkpoint operations with known or unknown repository scopes.
use crate::turn_log::CheckpointOperation;
use std::{
    path::PathBuf,
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

use super::overlaps;

/// Global operations can inspect or touch several repositories.
#[derive(Clone)]
pub(super) enum Scope {
    Global,
    Repository {
        session: String,
        worktree: PathBuf,
        common_dir: PathBuf,
    },
}

impl Scope {
    fn conflicts(
        &self,
        operation: CheckpointOperation,
        other: &Self,
        other_operation: CheckpointOperation,
    ) -> bool {
        match (self, other) {
            (
                Self::Repository {
                    session,
                    worktree,
                    common_dir,
                },
                Self::Repository {
                    session: other_session,
                    worktree: other_worktree,
                    common_dir: other_common,
                },
            ) => {
                session == other_session
                    || (common_dir == other_common
                        && (reserves_common_git_dir(operation)
                            || reserves_common_git_dir(other_operation)))
                    || overlaps(worktree, other_worktree)
            }
            _ => true,
        }
    }
}

// Capture/finalize operate on a private index and session-specific refs.
// Keep and Undo coordinate with other worktrees before changing review ownership.
fn reserves_common_git_dir(operation: CheckpointOperation) -> bool {
    matches!(
        operation,
        CheckpointOperation::Keep | CheckpointOperation::Undo | CheckpointOperation::Forget
    )
}

struct Held {
    scope: Scope,
    operation: CheckpointOperation,
    acquired: Instant,
}

#[derive(Default)]
pub(super) struct OperationGate {
    held: Mutex<Vec<Arc<Held>>>,
    released: Condvar,
}

pub(super) struct Reservation<'a> {
    gate: &'a OperationGate,
    held: Arc<Held>,
}

impl OperationGate {
    pub(super) fn enter(
        &self,
        scope: &Scope,
        operation: CheckpointOperation,
    ) -> Result<Reservation<'_>, String> {
        let mut held = self
            .held
            .lock()
            .map_err(|_| "Checkpoint store lock poisoned")?;
        loop {
            if let Some(reservation) = self.reserve(&mut held, scope, operation) {
                return Ok(reservation);
            }
            held = self
                .released
                .wait(held)
                .map_err(|_| "Checkpoint store lock poisoned")?;
        }
    }

    pub(super) fn try_enter(
        &self,
        scope: &Scope,
        operation: CheckpointOperation,
    ) -> Result<Option<Reservation<'_>>, String> {
        let mut held = self
            .held
            .lock()
            .map_err(|_| "Checkpoint store lock poisoned")?;
        Ok(self.reserve(&mut held, scope, operation))
    }

    fn reserve(
        &self,
        held: &mut Vec<Arc<Held>>,
        scope: &Scope,
        operation: CheckpointOperation,
    ) -> Option<Reservation<'_>> {
        if held
            .iter()
            .any(|current| current.scope.conflicts(current.operation, scope, operation))
        {
            return None;
        }
        let reservation = Arc::new(Held {
            scope: scope.clone(),
            operation,
            acquired: Instant::now(),
        });
        held.push(reservation.clone());
        Some(Reservation {
            gate: self,
            held: reservation,
        })
    }

    pub(super) fn holder_at(
        &self,
        scope: &Scope,
        deadline: Instant,
        operation: CheckpointOperation,
    ) -> Option<(CheckpointOperation, Duration)> {
        let held = self.held.lock().ok()?;
        let record = held
            .iter()
            .filter(|record| {
                record.acquired <= deadline
                    && record.scope.conflicts(record.operation, scope, operation)
            })
            .min_by_key(|record| record.acquired)?;
        Some((
            record.operation,
            deadline.saturating_duration_since(record.acquired),
        ))
    }
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        let mut active = self
            .gate
            .held
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        active.retain(|held| !Arc::ptr_eq(held, &self.held));
        self.gate.released.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope(session: &str, worktree: &str, common_dir: &str) -> Scope {
        Scope::Repository {
            session: session.into(),
            worktree: worktree.into(),
            common_dir: common_dir.into(),
        }
    }

    #[test]
    fn admits_an_independent_repository_before_the_first_releases() {
        let gate = OperationGate::default();
        let a = scope("a", "/work/a", "/work/a/.git");
        let b = scope("b", "/work/b", "/work/b/.git");
        let _capture_a = gate.enter(&a, CheckpointOperation::Capture).unwrap();
        let _capture_b = gate
            .try_enter(&b, CheckpointOperation::Finalize)
            .unwrap()
            .expect("an independent repository must not wait for the held reservation");
        assert_eq!(
            gate.holder_at(&a, Instant::now(), CheckpointOperation::Capture)
                .unwrap()
                .0,
            CheckpointOperation::Capture
        );
        assert_eq!(
            gate.holder_at(&b, Instant::now(), CheckpointOperation::Capture)
                .unwrap()
                .0,
            CheckpointOperation::Finalize
        );
    }

    #[test]
    fn same_session_overlapping_root_and_global_operations_conflict() {
        let gate = OperationGate::default();
        let hold = gate
            .enter(
                &scope("a", "/work/a", "/work/a/.git"),
                CheckpointOperation::Capture,
            )
            .unwrap();
        for conflicting in [
            scope("b", "/work/a/nested", "/work/a/nested/.git"),
            scope("a", "/work/other", "/work/other/.git"),
            Scope::Global,
        ] {
            assert!(gate
                .try_enter(&conflicting, CheckpointOperation::Finalize)
                .unwrap()
                .is_none());
        }
        drop(hold);
        assert!(gate
            .try_enter(&Scope::Global, CheckpointOperation::Finalize)
            .unwrap()
            .is_some());
    }

    #[test]
    fn ignores_a_holder_that_entered_after_the_deadline() {
        let gate = OperationGate::default();
        let missed = Instant::now() - Duration::from_secs(1);
        let _capture = gate
            .enter(&Scope::Global, CheckpointOperation::Capture)
            .unwrap();
        assert!(gate
            .holder_at(&Scope::Global, missed, CheckpointOperation::Undo)
            .is_none());
    }

    #[test]
    fn private_worktrees_of_the_same_repository_can_capture_concurrently() {
        let gate = OperationGate::default();
        let primary = scope("a", "/work/a", "/work/a/.git");
        let linked = scope("b", "/work/linked", "/work/a/.git");
        let _first = gate.enter(&primary, CheckpointOperation::Capture).unwrap();
        assert!(gate
            .try_enter(&linked, CheckpointOperation::Capture)
            .unwrap()
            .is_some());
        assert!(gate
            .try_enter(&linked, CheckpointOperation::Undo)
            .unwrap()
            .is_none());
    }
}
