//! Git-backed recordings of workspace changes during a turn, ported from
//! src-tauri/src/checkpoint/turn.rs. These snapshots record what changed.
//! A turn's baseline keeps the previous turn's pending files as they were
//! before it, so the latest recording covers the session's outstanding work.
//! Shared reviews require successful edit evidence for each displayed file,
//! without inferring which process owns individual lines. Synchronous: callers
//! run these on a background executor.
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ffi::OsString;
use std::fs::TryLockError;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::scm::{expand_home, path_to_js, MAX_TEXT_FILE_BYTES};
use crate::turn_log::CheckpointOperation;

mod availability;
mod cancellation;
pub mod gate;
mod reservation;

use reservation::{OperationGate, Scope};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointFile {
    pub path: String,
    pub relative: String,
    pub status: String,
    pub additions: i64,
    pub deletions: i64,
    /// True when an exact recorded before/after diff is available.
    pub exact: bool,
    /// False when restoring could overwrite a change made outside this session.
    pub undoable: bool,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointStatus {
    pub files: Vec<CheckpointFile>,
}

enum FileState {
    Contents(Vec<u8>),
    Missing,
    Skipped,
}

// Per-session recordings under the app's data directory. Known repository
// scopes reserve only conflicting checkpoint operations.
#[derive(Clone)]
pub struct Store {
    root: PathBuf,
    gate: Arc<OperationGate>,
    // A timeout can occur before acquiring the Git gate. Serialize the small
    // availability marker independently, never holding this lock across Git.
    availability: Arc<Mutex<Availability>>,
}

#[derive(Default)]
struct Availability {
    skipped: HashMap<(String, String), RunningSkip>,
    skipped_cleanup: HashSet<(String, String)>,
}

#[derive(Debug)]
pub enum CheckpointStart {
    FinishAfterTurn,
    Skipped(CheckpointWriter),
}

#[derive(Debug, PartialEq, Eq)]
pub enum CheckpointFinish {
    Saved,
    TimedOut,
    NoCheckpoint,
    Unavailable(String),
}

struct RunningSkip {
    root: PathBuf,
    // Preparation can be cancelled before a provider starts. Once claimed,
    // only a terminal provider turn or process retirement releases this entry.
    preparing: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    writer: Option<availability::ScopeLease>,
}

impl RunningSkip {
    fn running(&self) -> bool {
        !self.preparing.as_ref().is_some_and(|stopped| stopped())
    }
}

/// Checkout protection follows the wire through the last possible write,
/// including a cancelled provider still settling after its view unblocks.
pub struct CheckpointWriter {
    store: Store,
    session: String,
    turn: String,
    captured: Option<CapturedWriter>,
}

struct CapturedWriter {
    root: PathBuf,
    lease: std::cell::OnceCell<(std::fs::File, availability::ScopeLease)>,
}

impl std::fmt::Debug for CheckpointWriter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CheckpointWriter")
            .field("session", &self.session)
            .field("turn", &self.turn)
            .finish()
    }
}

impl CheckpointWriter {
    pub(crate) fn start_writing(&self) -> Result<(), String> {
        if let Some(captured) = &self.captured {
            if captured.lease.get().is_some() {
                return Ok(());
            }
            let session = availability::lock_writer_at(&self.store.root, &self.session)?;
            let registry = availability::Registry::lock_at(&self.store.root)?;
            let current = read_review(&self.store.session_dir(&self.session))?
                .and_then(|review| review.active)
                .is_some_and(|turn| turn.id == self.turn && turn.owner.is_some());
            if !current
                || self
                    .store
                    .skipped_path(&self.session)
                    .try_exists()
                    .map_err(|error| error.to_string())?
            {
                return Err("The workspace checkpoint changed before the agent started".into());
            }
            if registry.has_overlapping_undo(&captured.root)? {
                return Err(
                    "Undo is restoring files in this checkout. Retry after it finishes.".into(),
                );
            }
            let writer = registry.reserve_writer(&captured.root)?;
            let _ = captured.lease.set((session, writer));
            return Ok(());
        }
        let registry = availability::Registry::lock_at(&self.store.root)?;
        let mut state = self
            .store
            .availability
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let entry = state
            .skipped
            .get_mut(&(self.session.clone(), self.turn.clone()))
            .ok_or("Skipped checkpoint ownership was lost")?;
        if !entry.running() {
            return Err("Stopped".into());
        }
        if entry.writer.is_none() {
            if registry.has_overlapping_undo(&entry.root)? {
                return Err(
                    "Undo is restoring files in this checkout. Retry after it finishes.".into(),
                );
            }
            entry.writer = Some(registry.reserve_writer(&entry.root)?);
            entry.preparing = None;
        }
        Ok(())
    }
}

impl Drop for CheckpointWriter {
    fn drop(&mut self) {
        if self.captured.is_none() {
            let _ = self.store.finish_skipped_turn(&self.session, &self.turn);
        }
    }
}

#[derive(Serialize, Deserialize)]
struct SkippedBaseline {
    turn: String,
    cwd: String,
    owner: Option<TurnOwner>,
}

static STORE: OnceLock<Store> = OnceLock::new();

/// Install the app's store once, at `data_dir/checkpoints`.
pub fn init(root: PathBuf) {
    let _ = STORE.set(Store::new(root));
}

pub fn store() -> Option<&'static Store> {
    STORE.get()
}

impl Store {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            gate: Arc::default(),
            availability: Arc::default(),
        }
    }

    pub fn exclusive<T>(
        &self,
        kind: CheckpointOperation,
        operation: impl FnOnce(&Self) -> Result<T, String>,
    ) -> Result<T, String> {
        let _reservation = self.gate.enter(&Scope::Global, kind)?;
        operation(self)
    }

    /// Run a checkpoint operation whose review and Git data belong to one checkout.
    /// Callers that can touch multiple repositories use `exclusive`.
    pub fn exclusive_in_checkout<T>(
        &self,
        kind: CheckpointOperation,
        session: &str,
        cwd: &str,
        operation: impl FnOnce(&Self) -> Result<T, String>,
    ) -> Result<T, String> {
        let scope = checkpoint_scope(session, cwd);
        let _reservation = self.gate.enter(&scope, kind)?;
        self.with_session_checkpoint(session, operation)
    }

    /// Scope cancellation to a checkout operation and its nested Git commands.
    pub fn exclusive_in_checkout_cancellable<T>(
        &self,
        kind: CheckpointOperation,
        session: &str,
        cwd: &str,
        stopped: impl Fn() -> bool + 'static,
        operation: impl FnOnce(&Self) -> Result<T, String>,
    ) -> Result<T, String> {
        cancellation::during(stopped, None, || {
            let scope = checkpoint_scope(session, cwd);
            self.wait_for_operation(&scope, kind, |store| {
                store.with_session_checkpoint(session, operation)
            })
        })
    }

    fn with_session_checkpoint<T>(
        &self,
        session: &str,
        operation: impl FnOnce(&Self) -> Result<T, String>,
    ) -> Result<T, String> {
        validate_id(session, "session")?;
        let _session = availability::lock_session_at(&self.root, session)?;
        operation(self)
    }

    /// A turn may be stopped while waiting for the store or inside a Git command.
    /// Scope cancellation to this synchronous worker, including nested snapshots.
    pub fn exclusive_cancellable<T>(
        &self,
        kind: CheckpointOperation,
        stopped: impl Fn() -> bool + 'static,
        operation: impl FnOnce(&Self) -> Result<T, String>,
    ) -> Result<T, String> {
        cancellation::during(stopped, None, || {
            self.wait_for_operation(&Scope::Global, kind, operation)
        })
    }

    fn wait_for_operation<T>(
        &self,
        scope: &Scope,
        kind: CheckpointOperation,
        operation: impl FnOnce(&Self) -> Result<T, String>,
    ) -> Result<T, String> {
        loop {
            cancellation::check()?;
            if let Some(_reservation) = self.gate.try_enter(scope, kind)? {
                return operation(self);
            }
            std::thread::sleep(cancellation::POLL);
        }
    }

    /// A chat send has a single budget across gate contention and every Git
    /// subprocess. Skipped allows the provider to run without a baseline. An
    /// error leaves the provider stopped when we cannot guarantee a safe review.
    pub fn begin_turn_with_budget(
        &self,
        session: &str,
        cwd: &str,
        turn: &str,
        budget: Duration,
        stopped: impl Fn() -> bool + Send + Sync + 'static,
        edits: impl FnOnce() -> Vec<String>,
    ) -> Result<CheckpointStart, String> {
        use crate::turn_log::{Phase, TurnTrace};
        let trace = TurnTrace::current();
        let record = |phase| {
            if let Some(trace) = &trace {
                trace.record(phase);
            }
        };
        validate_id(session, "session")?;
        validate_id(turn, "turn")?;
        let deadline = Instant::now() + budget;
        let stopped = Arc::new(stopped);
        let stop = stopped.clone();
        let mut acquired = false;
        let mut attempted_scope = None;
        let result = cancellation::during(
            move || stop(),
            Some(deadline),
            || {
                let scope = checkpoint_scope(session, cwd);
                cancellation::check()?;
                let scope = attempted_scope.insert(scope);
                record(Phase::CheckpointStart);
                self.wait_for_operation(scope, CheckpointOperation::Capture, |store| {
                    store.with_session_checkpoint(session, |store| {
                        let _writer = availability::lock_writer_at(&store.root, session)?;
                        acquired = true;
                        record(Phase::CheckpointAcquired);
                        store.check_session_owner(session)?;
                        if !store
                            .skipped_path(session)
                            .try_exists()
                            .map_err(|e| e.to_string())?
                        {
                            store.capture(session, cwd, &edits())?;
                        }
                        let result = store.begin_turn_locked(session, cwd, turn);
                        if result
                            .as_ref()
                            .is_err_and(|error| error == cancellation::EXPIRED)
                        {
                            // We may have published a pending review before
                            // Git timed out. The skip marker has its own owner.
                            store.release_turn_owner_locked(session, turn)?;
                        }
                        result
                    })
                })
            },
        );
        if matches!(&result, Err(error) if error == cancellation::EXPIRED) {
            if let Some(scope) = attempted_scope.filter(|_| !acquired) {
                record(Phase::CheckpointGateTimeout(self.gate.holder_at(
                    &scope,
                    deadline,
                    CheckpointOperation::Capture,
                )));
            }
            let root = std::fs::canonicalize(project_root(cwd)?).map_err(|e| e.to_string())?;
            let _writer = availability::lock_writer_at(&self.root, session)?;
            {
                if stopped() {
                    return Err("Stopped".into());
                }
                let registry = availability::Registry::try_at(&self.root)?
                    .ok_or("Checkpoint admission is busy. Retry after it finishes.")?;
                let mut state = self.availability.lock().unwrap_or_else(|e| e.into_inner());
                if stopped() {
                    return Err("Stopped".into());
                }
                self.ensure_session_owner_available(session, &mut state)?;
                let root_key = review_comparison_path(&root);
                if registry.has_overlapping_undo(&root_key)? {
                    return Err(
                        "Undo is restoring files in this checkout. Retry after it finishes.".into(),
                    );
                }
                // A gate holder can still be writing turn-review.json. The
                // marker takes precedence over that stale review after restart too.
                let skipped = SkippedBaseline {
                    turn: turn.into(),
                    cwd: path_to_js(&root),
                    owner: Some(TurnOwner::current()),
                };
                publish_skipped(&self.skipped_path(session), &skipped, write_json)?;
                state.skipped.insert(
                    (session.to_owned(), turn.to_owned()),
                    RunningSkip {
                        root: root_key,
                        preparing: Some(stopped),
                        writer: None,
                    },
                );
            }
            // We may have timed out waiting for the Git gate. Publish the overlap
            // by exact peer turn ID without overwriting its in-flight review.
            let guard = CheckpointWriter {
                store: self.clone(),
                session: session.to_owned(),
                turn: turn.to_owned(),
                captured: None,
            };
            self.mark_active_peers_shared(&root, session)?;
            record(Phase::CheckpointSkipped);
            return Ok(CheckpointStart::Skipped(guard));
        }
        if let Err(error) = result {
            // Only a failure already recorded for this exact turn is safe to
            // present alongside an ordinary reply. Publication failures abort.
            if stopped()
                || !read_review(&self.session_dir(session))?
                    .and_then(|review| review.active)
                    .is_some_and(|active| {
                        active.id == turn && active.error.as_ref() == Some(&error)
                    })
            {
                return Err(error);
            }
            // The capture error is durable and the turn can continue without a usable baseline.
            record(Phase::CheckpointFailed);
        } else {
            record(Phase::CheckpointReady);
        }
        Ok(CheckpointStart::FinishAfterTurn)
    }

    fn finish_skipped_turn(&self, session: &str, turn: &str) -> Result<(), String> {
        let registry = availability::Registry::lock_at(&self.root);
        let mut state = self.availability.lock().unwrap_or_else(|e| e.into_inner());
        let key = (session.to_owned(), turn.to_owned());
        // Release the provider's actual write lease even if metadata is
        // temporarily unavailable. Only retry cleanup for this exact turn.
        if state.skipped.remove(&key).is_some() {
            if let Err(error) = registry
                .and_then(|_registry| release_skipped_owner(&self.skipped_path(session), turn))
            {
                state.skipped_cleanup.insert(key);
                return Err(error);
            }
        }
        Ok(())
    }

    fn ensure_session_owner_available(
        &self,
        session: &str,
        state: &mut Availability,
    ) -> Result<(), String> {
        let path = self.skipped_path(session);
        if let Some(marker) = read_skipped(&path)? {
            let key = (session.to_owned(), marker.turn);
            let retry_cleanup = state.skipped_cleanup.contains(&key);
            if retry_cleanup {
                release_skipped_owner(&path, &key.1)?;
            }
            if marker.owner.as_ref().is_some_and(TurnOwner::running)
                && !retry_cleanup
                && !state.skipped.contains_key(&key)
            {
                return Err(
                    "Another instance is still finishing this conversation's previous turn".into(),
                );
            }
        }
        state.skipped_cleanup.retain(|(id, _)| id != session);
        if read_review(&self.session_dir(session))?
            .and_then(|review| review.active)
            .and_then(|turn| turn.owner)
            .is_some_and(|owner| owner.pid != std::process::id() && owner.running())
        {
            return Err(
                "Another instance is still finishing this conversation's previous turn".into(),
            );
        }
        Ok(())
    }

    fn check_session_owner(&self, session: &str) -> Result<(), String> {
        let _registry = availability::Registry::lock_at(&self.root)?;
        let mut state = self.availability.lock().unwrap_or_else(|e| e.into_inner());
        self.ensure_session_owner_available(session, &mut state)
    }

    fn clear_skipped_if_current(&self, session: &str, expected: &str) -> Result<(), String> {
        let _registry = availability::Registry::lock_at(&self.root)?;
        let _state = self.availability.lock().unwrap_or_else(|e| e.into_inner());
        cancellation::check()?;
        let path = self.skipped_path(session);
        if read_skipped(&path)?.is_some_and(|skip| skip.turn == expected) {
            std::fs::remove_file(path).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn reserve_undo(&self, cwd: &str) -> Result<availability::ScopeLease, String> {
        let root = std::fs::canonicalize(project_root(cwd)?).map_err(|e| e.to_string())?;
        let root = review_comparison_path(&root);
        let registry = availability::Registry::lock_at(&self.root)?;
        let mut state = self.availability.lock().unwrap_or_else(|e| e.into_inner());
        state.skipped_cleanup.retain(|(session, turn)| {
            release_skipped_owner(&self.skipped_path(session), turn).is_err()
        });
        if registry.has_overlapping_undo(&root)? {
            return Err(
                "Undo is restoring files in this checkout. Retry after it finishes.".into(),
            );
        }
        if registry.has_overlapping_writer(&root)?
            || state
                .skipped
                .values()
                .any(|skip| overlaps(&skip.root, &root) && skip.running())
        {
            return Err("Another turn is running in this checkout".into());
        }
        registry.reserve_undo(&root)
    }

    fn skipped_path(&self, session: &str) -> PathBuf {
        self.session_dir(session).join("skipped-checkpoint.json")
    }

    fn session_dir(&self, session_id: &str) -> PathBuf {
        self.root.join(session_id)
    }

    /// One index per worktree, kept so its stat cache survives between turns.
    /// Linked worktrees have distinct roots and must not share the cache.
    fn index_dir(&self) -> Result<PathBuf, String> {
        let dir = self.root.join("indexes");
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&dir).map_err(|e| e.to_string())?;
        Ok(dir)
    }

    /// Successful structured edits by this session's running turn.
    pub fn capture(&self, session_id: &str, cwd: &str, paths: &[String]) -> Result<(), String> {
        validate_id(session_id, "session")?;
        if paths.is_empty() {
            return Ok(());
        }
        self.capture_turn_paths(session_id, cwd, paths).map(|_| ())
    }

    pub fn status(&self, session_id: &str, cwd: &str) -> Result<CheckpointStatus, String> {
        validate_id(session_id, "session")?;
        Ok(self.turn_status(session_id, cwd)?.unwrap_or_default())
    }

    /// A presentation-only read, without persisting newly resolved paths.
    pub fn status_readonly(&self, session_id: &str, cwd: &str) -> Result<CheckpointStatus, String> {
        validate_id(session_id, "session")?;
        Ok(self
            .turn_status_inner(session_id, cwd, false)?
            .unwrap_or_default())
    }

    /// Native UI handles and desktop UUIDs can name the same conversation.
    /// Read its newest recording in place, without migrating either directory.
    pub fn status_readonly_aliases(
        &self,
        session_ids: &[String],
        cwd: &str,
    ) -> Result<CheckpointStatus, String> {
        for id in session_ids {
            validate_id(id, "session")?;
        }
        let latest = session_ids
            .iter()
            .enumerate()
            .filter_map(|(index, id)| {
                let modified = [
                    self.session_dir(id).join("turn-review.json"),
                    self.skipped_path(id),
                ]
                .into_iter()
                .filter_map(|path| std::fs::metadata(path).ok()?.modified().ok())
                .max()?;
                Some((modified, std::cmp::Reverse(index), id))
            })
            .max_by_key(|(modified, index, _)| (*modified, *index));
        latest.map_or_else(
            || Ok(CheckpointStatus::default()),
            |(_, _, id)| self.status_readonly(id, cwd),
        )
    }

    pub fn file_diff(
        &self,
        session_id: &str,
        cwd: &str,
        relative: &str,
    ) -> Result<crate::scm::FileDiff, String> {
        validate_id(session_id, "session")?;
        self.turn_file_diff(session_id, cwd, relative)?
            .ok_or_else(|| "Session changes are no longer available".into())
    }

    pub fn undo(
        &self,
        session_id: &str,
        cwd: &str,
        relative: Option<&str>,
    ) -> Result<CheckpointStatus, String> {
        validate_id(session_id, "session")?;
        if self
            .skipped_path(session_id)
            .try_exists()
            .map_err(|e| e.to_string())?
        {
            return Err(cancellation::EXPIRED.into());
        }
        let _reservation = self.reserve_undo(cwd)?;
        Ok(self
            .undo_turn(session_id, cwd, relative)?
            .unwrap_or_default())
    }

    pub fn keep(
        &self,
        session_id: &str,
        cwd: &str,
        relative: Option<&str>,
    ) -> Result<CheckpointStatus, String> {
        validate_id(session_id, "session")?;
        Ok(self
            .keep_turn(session_id, cwd, relative)?
            .unwrap_or_default())
    }

    pub fn forget(&self, session_id: &str) -> Result<(), String> {
        self.with_session_checkpoint(session_id, |store| store.forget_locked(session_id))
    }

    fn forget_locked(&self, session_id: &str) -> Result<(), String> {
        let _writer = availability::lock_writer_at(&self.root, session_id)?;
        self.check_session_owner(session_id)?;
        self.forget_turns(session_id)?;
        let dir = self.session_dir(session_id);
        if dir.exists() {
            std::fs::remove_dir_all(dir).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn begin_turn(&self, session_id: &str, cwd: &str, id: &str) -> Result<(), String> {
        self.with_session_checkpoint(session_id, |store| {
            let _writer = availability::lock_writer_at(&store.root, session_id)?;
            store.begin_turn_locked(session_id, cwd, id)
        })
    }

    pub fn captured_writer(
        &self,
        session: &str,
        turn: &str,
    ) -> Result<Option<CheckpointWriter>, String> {
        validate_id(session, "session")?;
        validate_id(turn, "turn")?;
        let Some(review) = read_review(&self.session_dir(session))? else {
            return Ok(None);
        };
        if !review
            .active
            .is_some_and(|active| active.id == turn && active.owner.is_some())
        {
            return Err("The workspace checkpoint changed before the agent started".into());
        }
        Ok(Some(CheckpointWriter {
            store: self.clone(),
            session: session.into(),
            turn: turn.into(),
            captured: Some(CapturedWriter {
                root: review_comparison_path(Path::new(&review.cwd)),
                lease: std::cell::OnceCell::new(),
            }),
        }))
    }

    /// Release a settled provider's metadata ownership without capturing files.
    /// The active generation remains available for recovery and older workers
    /// cannot clear a newer turn's owner.
    pub fn release_turn_owner(&self, session: &str, id: &str) -> Result<(), String> {
        validate_id(id, "turn")?;
        self.with_session_checkpoint(session, |store| {
            let _writer = availability::lock_writer_at(&store.root, session)?;
            store.release_turn_owner_locked(session, id)
        })
    }

    /// The caller holds both the session and writer guards.
    fn release_turn_owner_locked(&self, session: &str, id: &str) -> Result<(), String> {
        let dir = self.session_dir(session);
        let Some(mut review) = read_review(&dir)? else {
            return Ok(());
        };
        if let Some(active) = review
            .active
            .as_mut()
            .filter(|turn| turn.id == id && turn.owner.is_some())
        {
            active.owner = None;
            write_review(&dir, &review)?;
        }
        Ok(())
    }

    fn begin_turn_locked(&self, session_id: &str, cwd: &str, id: &str) -> Result<(), String> {
        validate_id(id, "turn")?;
        let root = std::fs::canonicalize(project_root(cwd)?).map_err(|e| e.to_string())?;
        let discovered = run_git(&root, &["rev-parse", "--show-toplevel"]);
        if let Err(error) = &discovered {
            if error.contains("not a git repository")
                && read_review(&self.session_dir(session_id))?.is_none()
            {
                // Folders without Git have no recorded review.
                return Ok(());
            }
        }
        let dir = self.session_dir(session_id);
        self.check_session_owner(session_id)?;
        let skipped = read_skipped(&self.skipped_path(session_id))?;
        let previous_review = if skipped.is_some() {
            None
        } else {
            read_review(&dir)?
        };
        let mut review = previous_review
            .filter(|saved| saved.cwd == path_to_js(&root))
            .unwrap_or(TurnReview {
                cwd: path_to_js(&root),
                repo: String::new(),
                active: None,
                latest: None,
            });
        let pending = review
            .active
            .clone()
            .filter(|turn| turn.before.is_some() && turn.error.is_none());
        if let Some(pending) = &pending {
            // A reload can interrupt checkpoint completion after the provider
            // already wrote files. Continue from that original boundary.
            self.finish_turn(session_id, cwd, &pending.id)?;
            review = read_review(&dir)?.ok_or("Missing continued turn review")?;
        }
        // Work the previous turn left pending keeps its original contents in
        // this turn's baseline, so the review covers the session until it is
        // kept, undone or committed. Every other file starts fresh.
        let carried = if pending.is_none() {
            self.pending_baseline(session_id, cwd, &review)
        } else {
            Carried::default()
        };
        let mut turn = RecordedTurn {
            id: id.into(),
            previous_skip: skipped.as_ref().map(|s| s.turn.clone()),
            before: pending.as_ref().and_then(|turn| turn.before.clone()),
            after: None,
            head: if let Some(pending) = &pending {
                pending.head.clone()
            } else {
                run_git(&root, &["rev-parse", "--verify", "HEAD"])
                    .ok()
                    .map(|bytes| String::from_utf8_lossy(&bytes).trim().to_string())
            },
            shared: pending.as_ref().is_some_and(|turn| turn.shared) || carried.shared,
            owner: Some(TurnOwner::current()),
            error: None,
            dismissed: BTreeSet::new(),
            edited: pending
                .as_ref()
                .map(|turn| turn.edited.clone())
                .unwrap_or_else(|| carried.edited.clone()),
        };
        // Publish the pending state first. A failed baseline must not leave the
        // previous turn's card underneath the new response.
        cancellation::check()?;
        let previous = review.clone();
        review.active = Some(turn.clone());
        {
            let registry = availability::Registry::lock_at(&self.root)?;
            let mut state = self
                .availability
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            self.ensure_session_owner_available(session_id, &mut state)?;
            if registry.has_overlapping_undo(&review_comparison_path(&root))? {
                return Err(
                    "Undo is restoring files in this checkout. Retry after it finishes.".into(),
                );
            }
            cancellation::check()?;
            write_review(&dir, &review)?;
        }
        let preparation = (|| {
            // Skips already writing can finish during capture. Later skips
            // leave a marker for the exact pending turn published above.
            turn.shared |= !self.active_turns(&root, session_id)?.is_empty();
            let capture = (|| {
                review.repo = String::from_utf8(discovered?)
                    .map_err(|e| e.to_string())?
                    .trim_end_matches(['\r', '\n'])
                    .to_string();
                let reference = turn_ref(session_id, id, "before");
                if let Some(before) = &turn.before {
                    run_git(&root, &["update-ref", &reference, before])?;
                    Ok(before.clone())
                } else {
                    let repo = std::fs::canonicalize(&review.repo).map_err(|e| e.to_string())?;
                    let indexes = self.index_dir()?;
                    let fresh = capture_workspace(&root, &repo, &reference, &indexes)?;
                    if carried.files.is_empty() {
                        Ok(fresh)
                    } else {
                        overlay_baseline(&root, &fresh, &carried.files, &reference)
                    }
                }
            })();
            if matches!(cancellation::check(), Err(ref error) if error == "Stopped") {
                return Err("Stopped".into());
            }
            // Commit overlap only once the baseline attempt can proceed.
            turn.shared |= self.mark_active_peers_shared(&root, session_id)?;
            Ok::<_, String>(capture)
        })();
        if matches!(&preparation, Err(error) if error == "Stopped") {
            // The provider never started, including a Stop while entering
            // either peer scan. Preserve the previous review and edits.
            write_review(&dir, &previous)?;
        }
        match preparation? {
            Ok(oid) => turn.before = Some(oid),
            Err(error) => turn.error = Some(error),
        }
        review.active = Some(turn.clone());
        write_review(&dir, &review)?;
        // The durable review (including a recorded capture failure) now describes
        // this turn. Only its predecessor may be retired here.
        if let Some(skipped) = skipped {
            self.clear_skipped_if_current(session_id, &skipped.turn)?;
        }
        match turn.error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// Gives final capture its own deadline. Before returning a recoverable
    /// timeout, the capture worker has released its reservations and persisted
    /// the exact turn's missing checkpoint.
    pub fn finish_turn_with_budget(
        &self,
        session_id: &str,
        cwd: &str,
        id: &str,
        budget: Duration,
        stopped: impl Fn() -> bool + 'static,
        edits: impl FnOnce() -> Vec<String>,
    ) -> Result<CheckpointFinish, String> {
        use crate::turn_log::{Phase, TurnTrace};

        validate_id(session_id, "session")?;
        validate_id(id, "turn")?;
        let deadline = Instant::now() + budget;
        let _writer = availability::lock_writer_at(&self.root, session_id)?;
        let stopped = std::rc::Rc::new(stopped);
        let stop = stopped.clone();
        let result = cancellation::during(
            move || stop(),
            Some(deadline),
            || {
                let scope = checkpoint_scope(session_id, cwd);
                self.wait_for_operation(&scope, CheckpointOperation::Finalize, |store| {
                    store.with_session_checkpoint(session_id, |store| {
                        if let Some(trace) = TurnTrace::current() {
                            trace.record(Phase::CheckpointFinishAcquired);
                        }
                        cancellation::check()?;
                        let Some(active) = store
                            .matching_turn_review(session_id, cwd)?
                            .and_then(|review| review.active)
                            .filter(|turn| turn.id == id)
                        else {
                            return Ok(CheckpointFinish::NoCheckpoint);
                        };
                        if active.error.is_none() {
                            store.capture(session_id, cwd, &edits())?;
                        }
                        store.finish_turn_result(session_id, cwd, id)
                    })
                })
            },
        );
        // The writer is still held. Cleanup needs the session guard but must
        // run outside the cancelled Git scope. Startup's writer lock is
        // nonblocking, so it cannot wait on us while holding that guard.
        let stopped_result = |store: &Self| {
            store.release_turn_owner_locked(session_id, id)?;
            Err("Stopped".into())
        };
        match result {
            Ok(finish) => Ok(finish),
            Err(error) if error == "Stopped" => {
                self.with_session_checkpoint(session_id, stopped_result)
            }
            Err(error) if error == cancellation::EXPIRED && Instant::now() >= deadline => self
                .with_session_checkpoint(session_id, |store| {
                    if stopped() {
                        return stopped_result(store);
                    }
                    let dir = store.session_dir(session_id);
                    // A skip marker takes precedence over any captured baseline.
                    if read_skipped(&store.skipped_path(session_id))?.is_some() {
                        return Ok(CheckpointFinish::NoCheckpoint);
                    }
                    let Some(active) = read_review(&dir)?
                        .and_then(|review| review.active)
                        .filter(|turn| turn.id == id)
                    else {
                        return Ok(CheckpointFinish::NoCheckpoint);
                    };
                    if let Some(error) = active.error {
                        store.release_turn_owner_locked(session_id, id)?;
                        if error == cancellation::EXPIRED {
                            return Ok(CheckpointFinish::TimedOut);
                        }
                        return Ok(CheckpointFinish::Unavailable(error));
                    }
                    write_json(&finish_timeout_path(&dir, id), &())?;
                    Ok(CheckpointFinish::TimedOut)
                }),
            Err(error) => Err(error),
        }
    }

    pub fn finish_turn(&self, session_id: &str, cwd: &str, id: &str) -> Result<(), String> {
        validate_id(session_id, "session")?;
        validate_id(id, "turn")?;
        match self.finish_turn_result(session_id, cwd, id)? {
            CheckpointFinish::Unavailable(error) => Err(error),
            _ => Ok(()),
        }
    }

    fn finish_turn_result(
        &self,
        session_id: &str,
        cwd: &str,
        id: &str,
    ) -> Result<CheckpointFinish, String> {
        let dir = self.session_dir(session_id);
        let Some(mut review) = self.matching_turn_review(session_id, cwd)? else {
            return Ok(CheckpointFinish::NoCheckpoint);
        };
        let Some(mut turn) = review.active.take().filter(|turn| turn.id == id) else {
            return Ok(CheckpointFinish::NoCheckpoint);
        };
        if turn.before.is_some() && turn.error.is_none() {
            let root = Path::new(&review.cwd);
            let captured = std::fs::canonicalize(&review.repo)
                .map_err(|e| e.to_string())
                .and_then(|repo| {
                    let indexes = self.index_dir()?;
                    capture_workspace(root, &repo, &turn_ref(session_id, id, "after"), &indexes)
                });
            // Leave the original active baseline intact if Stop interrupted
            // capture. The next turn can finish it with the same edit evidence.
            if captured.is_err() {
                cancellation::check()?;
            }
            match captured {
                Ok(oid) => turn.after = Some(oid),
                Err(error) => turn.error = Some(error),
            }
        }
        let outcome = turn
            .error
            .clone()
            .map_or(CheckpointFinish::Saved, CheckpointFinish::Unavailable);
        turn.owner = None;
        write_json(
            &dir.join("turns").join(format!("{id}.json")),
            &SavedTurn {
                cwd: review.cwd.clone(),
                repo: review.repo.clone(),
                turn: turn.clone(),
            },
        )?;
        review.latest = Some(turn);
        write_review(&dir, &review)?;
        Ok(outcome)
    }

    /// The previous turn's still-pending files with their contents before it,
    /// as its review shows them: not kept, undone or committed.
    fn pending_baseline(&self, session_id: &str, cwd: &str, review: &TurnReview) -> Carried {
        let Some(previous) = review.latest.as_ref().filter(|_| review.active.is_none()) else {
            return Carried::default();
        };
        let Ok(Some(status)) = self.turn_status_inner(session_id, cwd, false) else {
            return Carried::default();
        };
        let pending: HashSet<_> = status.files.iter().map(|f| f.relative.as_str()).collect();
        let Ok(recorded) = changes(Path::new(&review.cwd), previous) else {
            return Carried::default();
        };
        let files: Vec<_> = recorded
            .into_iter()
            .filter(|change| pending.contains(change.relative.as_str()))
            .map(|change| (change.relative, change.before))
            .collect();
        Carried {
            shared: previous.shared && !files.is_empty(),
            edited: previous
                .edited
                .iter()
                .filter(|path| pending.contains(path.as_str()))
                .cloned()
                .collect(),
            files,
        }
    }

    fn capture_turn_paths(
        &self,
        session_id: &str,
        cwd: &str,
        paths: &[String],
    ) -> Result<bool, String> {
        let Some(mut review) = self.matching_turn_review(session_id, cwd)? else {
            return Ok(false);
        };
        let Some(active) = review.active.as_mut() else {
            // Late tool events must not change the last completed turn.
            return Ok(true);
        };
        let workspace = project_root(cwd)?;
        let mut dirty = false;
        for path in paths {
            if let Ok(relative) = resolve_edit_path(&workspace, Path::new(&review.cwd), path) {
                dirty |= active.edited.insert(relative);
            }
        }
        if dirty {
            write_review(&self.session_dir(session_id), &review)?;
        }
        Ok(true)
    }

    /// Repair the interrupted-turn state left by versions that replaced its
    /// baseline on Continue. Only transcript-confirmed edits can be recovered.
    pub fn recover_orphaned_turn(
        &self,
        session_id: &str,
        cwd: &str,
        paths: &[String],
    ) -> Result<(), String> {
        if paths.is_empty() {
            return Ok(());
        }
        let Some(mut review) = self.matching_turn_review(session_id, cwd)? else {
            return Ok(());
        };
        if review.active.is_some() {
            return Ok(());
        }
        let turn = completed_turn(&review)?;
        let root = Path::new(&review.cwd);
        if !turn.edited.is_empty() || !changes(root, turn)?.is_empty() {
            return Ok(());
        }
        let workspace = project_root(cwd)?;
        let edited: BTreeSet<_> = paths
            .iter()
            .filter_map(|path| resolve_edit_path(&workspace, root, path).ok())
            .collect();
        if edited.is_empty() {
            return Ok(());
        }
        let prefix = format!("refs/monocode/checkpoints/{session_id}/");
        let refs = run_git(
            root,
            &[
                "for-each-ref",
                "--sort=-committerdate",
                "--format=%(refname) %(objectname)",
                &prefix,
            ],
        )?;
        let refs: Vec<_> = String::from_utf8_lossy(&refs)
            .lines()
            .filter_map(|line| {
                line.split_once(' ')
                    .map(|(name, oid)| (name.to_string(), oid.to_string()))
            })
            .collect();
        let names: HashSet<_> = refs.iter().map(|(name, _)| name.as_str()).collect();
        let dir = self.session_dir(session_id);
        for (reference, before) in &refs {
            let Some(id) = reference
                .strip_prefix(&prefix)
                .and_then(|name| name.strip_suffix("/before"))
            else {
                continue;
            };
            if id == turn.id
                || names.contains(turn_ref(session_id, id, "after").as_str())
                || dir.join("turns").join(format!("{id}.json")).exists()
                || finish_timeout_path(&dir, id).exists()
            {
                continue;
            }
            validate_id(id, "turn")?;
            let mut recovered = turn.clone();
            recovered.before = Some(before.clone());
            recovered.edited = edited.clone();
            // The orphan lost its original HEAD and overlap metadata. Review
            // remains available, but recovery must never make Undo available.
            recovered.head = None;
            recovered.shared = true;
            if !changes(root, &recovered)?
                .iter()
                .any(|change| edited.contains(&change.relative))
            {
                continue;
            }
            let mut archived = recovered.clone();
            archived.id = id.into();
            for saved in [archived, recovered.clone()] {
                write_json(
                    &dir.join("turns").join(format!("{}.json", saved.id)),
                    &SavedTurn {
                        cwd: review.cwd.clone(),
                        repo: review.repo.clone(),
                        turn: saved,
                    },
                )?;
            }
            review.latest = Some(recovered);
            return write_review(&dir, &review);
        }
        Ok(())
    }

    fn matching_turn_review(
        &self,
        session_id: &str,
        cwd: &str,
    ) -> Result<Option<TurnReview>, String> {
        if self
            .skipped_path(session_id)
            .try_exists()
            .map_err(|e| e.to_string())?
        {
            return Err(cancellation::EXPIRED.into());
        }
        let Some(review) = read_review(&self.session_dir(session_id))? else {
            return Ok(None);
        };
        let root = std::fs::canonicalize(project_root(cwd)?).map_err(|e| e.to_string())?;
        Ok((review.cwd == path_to_js(&root)).then_some(review))
    }

    // A different instance may update a peer while we capture. Mark the
    // exact generation without rewriting the peer's review snapshot.
    fn mark_active_peers_shared(&self, root: &Path, session: &str) -> Result<bool, String> {
        let peers = self.active_turns(root, session)?;
        let overlaps = !peers.is_empty();
        for (dir, peer) in peers {
            if let Some(peer) = peer
                .and_then(|review| review.active)
                .filter(|turn| !turn.shared)
            {
                std::fs::File::create(dir.join(format!("{}.shared", peer.id)))
                    .and_then(|file| file.sync_all())
                    .map_err(|error| error.to_string())?;
                #[cfg(unix)]
                std::fs::File::open(&dir)
                    .and_then(|file| file.sync_all())
                    .map_err(|error| error.to_string())?;
            }
        }
        Ok(overlaps)
    }

    fn active_turns(
        &self,
        root: &Path,
        except: &str,
    ) -> Result<Vec<(PathBuf, Option<TurnReview>)>, String> {
        let root = review_comparison_path(root);
        let mut active = Vec::new();
        {
            let registry = availability::Registry::lock_at(&self.root)?;
            if registry.has_overlapping_writer(&root)? {
                active.push((self.root.clone(), None));
            }
        }
        // A later baseline can replace the session's on-disk skip marker
        // while a previous provider is still draining. Count every live
        // generation, including one belonging to the replacement's session.
        let state = self.availability.lock().unwrap_or_else(|e| e.into_inner());
        if state
            .skipped
            .values()
            .any(|skip| skip.running() && overlaps(&root, &skip.root))
        {
            active.push((self.root.clone(), None));
        }
        drop(state);
        if !self.root.exists() {
            return Ok(active);
        }
        for entry in std::fs::read_dir(&self.root).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            if entry.file_name() == except {
                continue;
            }
            let skipped = read_skipped(&entry.path().join("skipped-checkpoint.json"))?;
            if let Some(skipped) = &skipped {
                let other = review_comparison_path(Path::new(&skipped.cwd));
                let owner_running = skipped.owner.as_ref().is_some_and(TurnOwner::running);
                let session = entry.file_name();
                let state = self.availability.lock().unwrap_or_else(|e| e.into_inner());
                let key = (session.to_string_lossy().into_owned(), skipped.turn.clone());
                let owned_here =
                    state.skipped.contains_key(&key) || state.skipped_cleanup.contains(&key);
                if owner_running && !owned_here && overlaps(&root, &other) {
                    active.push((entry.path(), None));
                }
            }
            if let Some(review) = read_review(&entry.path())? {
                // The marker hides older generations, but not the pending review
                // explicitly replacing it while its new baseline is captured.
                if skipped.is_some_and(|skipped| {
                    review
                        .active
                        .as_ref()
                        .and_then(|turn| turn.previous_skip.as_ref())
                        != Some(&skipped.turn)
                }) {
                    continue;
                }
                let other = review_comparison_path(Path::new(&review.cwd));
                // A turn whose process exited never finishes; it must not
                // mark this checkout's later turns as shared.
                let running = review
                    .active
                    .as_ref()
                    .is_some_and(|turn| turn.owner.as_ref().is_some_and(TurnOwner::running));
                if running && overlaps(&root, &other) {
                    active.push((entry.path(), Some(review)));
                }
            }
        }
        Ok(active)
    }

    fn turn_status(&self, session_id: &str, cwd: &str) -> Result<Option<CheckpointStatus>, String> {
        self.turn_status_inner(session_id, cwd, true)
    }

    fn turn_status_inner(
        &self,
        session_id: &str,
        cwd: &str,
        persist_resolved: bool,
    ) -> Result<Option<CheckpointStatus>, String> {
        let Some(mut review) = self.matching_turn_review(session_id, cwd)? else {
            return Ok(None);
        };
        let turn = completed_turn(&review)?;
        let root = PathBuf::from(&review.cwd);
        let head = run_git(&root, &["rev-parse", "--verify", "HEAD"])
            .ok()
            .map(|bytes| String::from_utf8_lossy(&bytes).trim().to_string());
        let recorded = changes(&root, turn)?;
        let mut resolved = resolved_turn_paths(&root, turn, &recorded, head.as_deref())?;
        // Discarded outside the app, as from the changes panel: the file is
        // back to its contents before the session, so nothing is pending.
        resolved.extend(
            recorded
                .iter()
                .filter(|change| {
                    !turn.dismissed.contains(&change.relative)
                        && !resolved.contains(&change.relative)
                        && reverted(&root, change)
                })
                .map(|change| change.relative.clone())
                .collect::<Vec<_>>(),
        );
        if !resolved.is_empty() {
            // Dismiss accepted work durably so later edits cannot resurrect
            // this turn's card. Its saved snapshots remain available to review.
            review.latest.as_mut().unwrap().dismissed.extend(resolved);
            if persist_resolved {
                write_review(&self.session_dir(session_id), &review)?;
            }
        }
        let turn = completed_turn(&review)?;
        let can_restore =
            !turn.shared && head == turn.head && self.active_turns(&root, session_id)?.is_empty();
        let files = recorded
            .into_iter()
            .filter(|change| !turn.dismissed.contains(&change.relative))
            .filter(|change| !turn.shared || turn.edited.contains(&change.relative))
            .map(|change| {
                let undoable = can_restore && restorable(&root, &change);
                CheckpointFile {
                    path: path_to_js(&root.join(&change.relative)),
                    relative: change.relative,
                    status: change.status,
                    additions: change.additions,
                    deletions: change.deletions,
                    exact: true,
                    undoable,
                }
            })
            .collect();
        Ok(Some(CheckpointStatus { files }))
    }

    fn turn_file_diff(
        &self,
        session_id: &str,
        cwd: &str,
        relative: &str,
    ) -> Result<Option<crate::scm::FileDiff>, String> {
        let Some(review) = self.matching_turn_review(session_id, cwd)? else {
            return Ok(None);
        };
        let turn = completed_turn(&review)?;
        let root = Path::new(&review.cwd);
        let relative = resolve_turn_path(relative)?;
        let change = changes(root, turn)?
            .into_iter()
            .find(|change| change.relative == relative)
            .ok_or("This file did not change during the recorded turn")?;
        let original = read_blob(root, change.before.as_ref())?;
        let current = read_blob(root, change.after.as_ref())?;
        let too_large =
            matches!(original, FileState::Skipped) || matches!(current, FileState::Skipped);
        let binary = state_is_binary(&original) || state_is_binary(&current);
        let (original, current) = if too_large || binary {
            (String::new(), String::new())
        } else {
            (state_text(original), state_text(current))
        };
        Ok(Some(crate::scm::FileDiff {
            path: path_to_js(&root.join(&relative)),
            relative,
            status: change.status,
            original,
            current,
            binary,
            too_large,
        }))
    }

    fn keep_turn(
        &self,
        session_id: &str,
        cwd: &str,
        relative: Option<&str>,
    ) -> Result<Option<CheckpointStatus>, String> {
        let Some(mut review) = self.matching_turn_review(session_id, cwd)? else {
            return Ok(None);
        };
        let recorded = completed_turn(&review)?;
        let root = Path::new(&review.cwd);
        let dismissed = match relative {
            Some(relative) => vec![resolve_turn_path(relative)?],
            None => changes(root, recorded)?
                .into_iter()
                .map(|change| change.relative)
                .collect(),
        };
        review.latest.as_mut().unwrap().dismissed.extend(dismissed);
        write_review(&self.session_dir(session_id), &review)?;
        self.turn_status(session_id, cwd)
    }

    fn undo_turn(
        &self,
        session_id: &str,
        cwd: &str,
        relative: Option<&str>,
    ) -> Result<Option<CheckpointStatus>, String> {
        let Some(review) = self.matching_turn_review(session_id, cwd)? else {
            return Ok(None);
        };
        let status = self.turn_status(session_id, cwd)?.unwrap();
        let root = Path::new(&review.cwd);
        let relative = relative.map(resolve_turn_path).transpose()?;
        let selected: Vec<_> = status
            .files
            .iter()
            .filter(|file| {
                relative
                    .as_ref()
                    .is_none_or(|relative| *relative == file.relative)
            })
            .collect();
        if selected.iter().any(|file| !file.undoable) {
            return Err("Cannot safely undo this turn: the workspace was shared, the branch moved, or a recorded file changed afterward".into());
        }
        let turn = completed_turn(&review)?;
        let selected: HashSet<_> = selected.iter().map(|file| file.relative.as_str()).collect();
        let changes: Vec<_> = changes(root, turn)?
            .into_iter()
            .filter(|change| selected.contains(change.relative.as_str()))
            .collect();
        // Validate all paths again before restoring any, preserving later edits
        // and refusing symlink traversal. The user's Git index is never reset.
        if changes.iter().any(|change| !restorable(root, change)) {
            return Err("Cannot safely undo: a recorded file changed after the checkpoint".into());
        }
        for change in changes {
            if change.before.is_some() {
                run_git(
                    root,
                    &[
                        "restore",
                        "--source",
                        turn.before.as_deref().unwrap(),
                        "--worktree",
                        "--",
                        &change.relative,
                    ],
                )?;
            } else {
                std::fs::remove_file(root.join(&change.relative)).map_err(|e| e.to_string())?;
            }
        }
        self.keep_turn(session_id, cwd, relative.as_deref())
    }

    fn forget_turns(&self, session_id: &str) -> Result<(), String> {
        let dir = self.session_dir(session_id);
        let mut repos = BTreeSet::new();
        if let Some(review) = read_review(&dir)? {
            repos.insert(review.repo);
        }
        let history = dir.join("turns");
        if history.exists() {
            for entry in std::fs::read_dir(history).map_err(|e| e.to_string())? {
                let saved: SavedTurn = serde_json::from_slice(
                    &std::fs::read(entry.map_err(|e| e.to_string())?.path())
                        .map_err(|e| e.to_string())?,
                )
                .map_err(|e| e.to_string())?;
                repos.insert(saved.repo);
            }
        }
        let prefix = format!("refs/monocode/checkpoints/{session_id}/");
        for repo in repos {
            if !Path::new(&repo).is_dir() {
                continue;
            }
            let refs = run_git(
                Path::new(&repo),
                &["for-each-ref", "--format=%(refname)", &prefix],
            )?;
            for reference in String::from_utf8_lossy(&refs)
                .lines()
                .filter(|reference| reference.starts_with(&prefix))
            {
                run_git(Path::new(&repo), &["update-ref", "-d", reference])?;
            }
        }
        Ok(())
    }
}

fn checkpoint_scope(session: &str, cwd: &str) -> Scope {
    fn directories(cwd: &str) -> Option<(PathBuf, PathBuf)> {
        cancellation::check().ok()?;
        let cwd = project_root(cwd).ok()?;
        let paths = run_git(
            &cwd,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--show-toplevel",
                "--git-common-dir",
            ],
        )
        .ok()?;
        let paths = std::str::from_utf8(&paths).ok()?;
        let mut paths = paths.lines().map(Path::new);
        let worktree = paths.next()?;
        let common_dir = paths.next()?;
        if paths.next().is_some() || !worktree.is_absolute() || !common_dir.is_absolute() {
            return None;
        }
        let worktree = worktree.canonicalize().ok()?;
        let common_dir = common_dir.canonicalize().ok()?;
        Some((worktree, common_dir))
    }

    directories(cwd).map_or(Scope::Global, |(worktree, common_dir)| Scope::Repository {
        session: session.to_owned(),
        worktree,
        common_dir,
    })
}

fn overlaps(left: &Path, right: &Path) -> bool {
    left.starts_with(right) || right.starts_with(left)
}

fn review_comparison_path(path: &Path) -> PathBuf {
    // path_to_js replaces Windows separators, including in canonical verbatim
    // paths. Restore native separators before comparing path components.
    if cfg!(windows) {
        PathBuf::from(path.to_string_lossy().replace('/', "\\"))
    } else {
        path.to_path_buf()
    }
}

fn completed_turn(review: &TurnReview) -> Result<&RecordedTurn, String> {
    let turn = review
        .active
        .as_ref()
        .or(review.latest.as_ref())
        .ok_or("No recorded turn is available")?;
    if let Some(error) = &turn.error {
        return Err(format!("Could not record workspace changes: {error}"));
    }
    if review.active.is_some() {
        return Err("The turn ended without a final workspace checkpoint".into());
    }
    if turn.before.is_none() || turn.after.is_none() {
        return Err("The turn's workspace checkpoints are incomplete".into());
    }
    Ok(turn)
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordedTurn {
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    previous_skip: Option<String>,
    before: Option<String>,
    after: Option<String>,
    head: Option<String>,
    shared: bool,
    /// The process recording the active turn. Older recordings have none and
    /// count as abandoned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    owner: Option<TurnOwner>,
    error: Option<String>,
    #[serde(default)]
    dismissed: BTreeSet<String>,
    /// Files reported by this session's successful structured edit tools.
    /// Older shared snapshots have no attribution evidence and stay out of the card.
    #[serde(default)]
    edited: BTreeSet<String>,
}

#[derive(Clone, Serialize, Deserialize)]
struct TurnOwner {
    pid: u32,
    /// Tells this launch apart from an earlier process that had the same pid.
    launch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    started: Option<String>,
}

impl TurnOwner {
    fn current() -> Self {
        Self {
            pid: std::process::id(),
            launch: launch_id().to_owned(),
            started: {
                static STAMP: OnceLock<Option<String>> = OnceLock::new();
                STAMP
                    .get_or_init(
                        || match crate::process::owner::process_owner(std::process::id()) {
                            crate::process::owner::Owner::Alive(stamp) => stamp,
                            crate::process::owner::Owner::Gone => None,
                        },
                    )
                    .clone()
            },
        }
    }

    fn running(&self) -> bool {
        if self.pid == std::process::id() {
            return self.launch == launch_id();
        }
        crate::process::owner::process_owner(self.pid).matches(self.started.as_deref())
    }
}

fn launch_id() -> &'static str {
    static LAUNCH: OnceLock<String> = OnceLock::new();
    LAUNCH.get_or_init(new_turn_id)
}

#[derive(Clone, Serialize, Deserialize)]
struct TurnReview {
    cwd: String,
    repo: String,
    active: Option<RecordedTurn>,
    latest: Option<RecordedTurn>,
}

#[derive(Serialize, Deserialize)]
struct SavedTurn {
    cwd: String,
    repo: String,
    turn: RecordedTurn,
}

#[derive(Clone, PartialEq, Eq)]
struct Blob {
    mode: String,
    oid: String,
}

struct Change {
    relative: String,
    before: Option<Blob>,
    after: Option<Blob>,
    status: String,
    additions: i64,
    deletions: i64,
}

fn turn_ref(session: &str, turn: &str, side: &str) -> String {
    format!("refs/monocode/checkpoints/{session}/{turn}/{side}")
}

// Git's NUL-delimited output already contains literal paths. Never trim them
// or interpret rename notation: those characters can be part of a filename.
fn resolve_turn_path(relative: &str) -> Result<String, String> {
    if relative.is_empty()
        || relative.contains('\0')
        || Path::new(relative).is_absolute()
        || Path::new(relative)
            .components()
            .any(|part| !matches!(part, std::path::Component::Normal(_)))
        || relative
            .split('/')
            .any(|part| part.is_empty() || matches!(part, "." | ".." | ".git"))
    {
        return Err("Invalid checkpoint path".into());
    }
    Ok(relative.into())
}

fn resolve_edit_path(workspace: &Path, root: &Path, path: &str) -> Result<String, String> {
    let path = expand_home(Path::new(path));
    let relative = if path.is_absolute() {
        let relative = path
            .strip_prefix(workspace)
            .or_else(|_| path.strip_prefix(root))
            .map_err(|_| "Path is outside the project")?;
        path_to_js(relative)
    } else {
        path_to_js(&path)
    };
    resolve_turn_path(&relative)
}

fn git_command(root: &Path, args: &[&str]) -> Command {
    let mut command = Command::new("git");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
        .args(["--no-pager", "-C"])
        .arg(root)
        .args(["-c", "core.fsmonitor=false"])
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_LITERAL_PATHSPECS", "1")
        .env("PATH", crate::scm::shell::cached_gui_search_path());
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_INDEX_FILE",
    ] {
        command.env_remove(name);
    }
    command
}

fn checked_output(command: &mut Command) -> Result<Vec<u8>, String> {
    let output = if cancellation::active() {
        cancellation::output(command, None)?
    } else {
        command.output().map_err(|e| e.to_string())?
    };
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(output.stdout)
}

fn run_git(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    checked_output(&mut git_command(root, args))
}

fn index_command(dir: &Path, index: &Path, args: &[&str]) -> Command {
    let mut command = git_command(
        dir,
        &[
            "-c",
            "core.splitIndex=false",
            "-c",
            "core.ignoreStat=false",
            "-c",
            "core.trustctime=true",
            "-c",
            "core.checkStat=default",
        ],
    );
    command
        .args(args)
        .env("GIT_INDEX_FILE", index)
        .env("GIT_AUTHOR_NAME", "Monoptah")
        .env("GIT_AUTHOR_EMAIL", "checkpoint@monocode.local")
        .env("GIT_COMMITTER_NAME", "Monoptah")
        .env("GIT_COMMITTER_EMAIL", "checkpoint@monocode.local");
    command
}

// Git's NUL-delimited listings already contain literal paths. Never trim them
// or interpret quoting: those bytes can be part of a filename.
fn nul_records(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    bytes
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty())
}

fn entry_path(entry: &[u8]) -> Result<&[u8], String> {
    entry
        .iter()
        .position(|byte| *byte == b'\t')
        .map(|tab| &entry[tab + 1..])
        .ok_or_else(|| "Invalid checkpoint index entry".into())
}

fn run_with_input(mut command: Command, input: Vec<u8>) -> Result<(i32, Vec<u8>, Vec<u8>), String> {
    if cancellation::active() {
        let output = cancellation::output(&mut command, Some(input))?;
        return Ok((
            output.status.code().unwrap_or(-1),
            output.stdout,
            output.stderr,
        ));
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or("Failed to open checkpoint input")?;
    // Write on a separate thread: a large listing can fill the stdout pipe
    // while Git still waits for stdin, which would deadlock a serial writer.
    let writer = std::thread::spawn(move || stdin.write_all(&input));
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    let code = output.status.code().unwrap_or(-1);
    if code == 0 {
        writer
            .join()
            .map_err(|_| "Checkpoint input thread failed".to_string())?
            .map_err(|e| e.to_string())?;
    } else {
        let _ = writer.join();
    }
    Ok((code, output.stdout, output.stderr))
}

fn stdin_failure(code: i32, stderr: &[u8]) -> String {
    let stderr = String::from_utf8_lossy(stderr).trim().to_string();
    if stderr.is_empty() {
        format!("Checkpoint index update failed (status {code})")
    } else {
        stderr
    }
}

fn capture_workspace(
    root: &Path,
    repo: &Path,
    reference: &str,
    indexes: &Path,
) -> Result<String, String> {
    let key = index_key(repo);
    // Cooperating captures of one worktree use the same guard even if they
    // recreate the index or fall back to a scratch index.
    let _guard = CaptureGuard::acquire(&indexes.join(format!("{key}.capture")))?;
    if run_git(repo, &["config", "--bool", "core.sparseCheckout"])
        .ok()
        .is_some_and(|bytes| bytes.starts_with(b"true"))
    {
        return Err("Workspace checkpoints are unavailable for sparse checkouts".into());
    }
    let head = run_git(repo, &["rev-parse", "--verify", "HEAD^{tree}"])
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok());
    let head = head.as_deref().map(str::trim);
    let config = run_git(repo, &["config", "--null", "--list"])?;
    if root != repo || needs_fresh_index(&config) {
        return capture_fresh(root, repo, reference, head);
    }
    let mut digest = Sha256::new();
    digest.update(head.unwrap_or_default());
    digest.update(&config);
    let basis = format!("{:x}", digest.finalize());
    // Read the generation only after the guard: another process may have
    // published a newer one while this capture waited.
    let active = indexes.join(format!("{key}.active"));
    let mut generation = index_generation(indexes, &key)?;
    if active.try_exists().map_err(|e| e.to_string())? {
        // A Git child from an interrupted capture may not own index.lock yet.
        generation = bump_generation(indexes, &key, generation)?;
    }
    std::fs::File::create(&active).map_err(|e| e.to_string())?;
    let index = index_file(indexes, &key, generation);
    let ignore_case = enabled_config(&config, b"core.ignorecase");
    let result = match capture_workspace_once(repo, reference, &index, head, &basis, ignore_case) {
        Err(error) if lost_index_lock(&error) || corrupt_index(&error) => {
            // Abandoning the path is the only safe recovery. A `git` child of
            // a killed app renames `<index>.lock` by path, so reusing the name
            // would let it replace whatever this capture had just written.
            let next = bump_generation(indexes, &key, generation)?;
            capture_workspace_once(
                repo,
                reference,
                &index_file(indexes, &key, next),
                head,
                &basis,
                ignore_case,
            )
        }
        result => result,
    };
    // A killed Git may have left a private index lock or a partial generation.
    // Retain the existing recovery marker so the next capture picks a fresh
    // generation without stealing a lock from an interrupted writer.
    if result.is_ok() || cancellation::check().is_ok() {
        let _ = std::fs::remove_file(active);
    }
    result
}

fn needs_fresh_index(config: &[u8]) -> bool {
    // A configured clean filter runs only when an attribute selects it.
    // Inspect those attributes separately and use Git's last autocrlf value.
    enabled_config(config, b"core.autocrlf")
}

fn enabled_config(config: &[u8], key: &[u8]) -> bool {
    let value = nul_records(config)
        .filter_map(|entry| {
            let mut parts = entry.splitn(2, |byte| *byte == b'\n');
            (parts.next()? == key).then(|| parts.next().unwrap_or(b"true"))
        })
        .last();
    value.is_some_and(|value| {
        !matches!(
            value.to_ascii_lowercase().as_slice(),
            b"false" | b"off" | b"no" | b"0"
        )
    })
}

fn has_exact_spelling(
    root: &Path,
    bytes: &[u8],
    directories: &mut HashMap<PathBuf, HashSet<OsString>>,
) -> bool {
    #[cfg(unix)]
    let path = {
        use std::os::unix::ffi::OsStrExt;
        Path::new(std::ffi::OsStr::from_bytes(bytes))
    };
    #[cfg(not(unix))]
    let path = match std::str::from_utf8(bytes) {
        Ok(path) => Path::new(path),
        Err(_) => return false,
    };
    let mut parent = root.to_path_buf();
    for name in path {
        let names = directories.entry(parent.clone()).or_insert_with(|| {
            if !std::fs::symlink_metadata(&parent).is_ok_and(|info| info.file_type().is_dir()) {
                return HashSet::new();
            }
            std::fs::read_dir(&parent)
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .map(|entry| entry.file_name())
                .collect()
        });
        if !names.contains(name) {
            return false;
        }
        parent.push(name);
    }
    true
}

fn has_conversion_attributes(repo: &Path, index: &Path) -> Result<bool, String> {
    let paths = checked_output(&mut index_command(
        repo,
        index,
        &[
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "-z",
        ],
    ))?;
    if paths.is_empty() {
        return Ok(false);
    }
    let (code, attributes, stderr) = run_with_input(
        index_command(repo, index, &["check-attr", "--all", "--stdin", "-z"]),
        paths,
    )?;
    if code != 0 {
        return Err(stdin_failure(code, &stderr));
    }
    // check-attr emits path, attribute, value. Even an explicitly disabled
    // conversion uses the fresh path so future attribute edits can't reuse
    // a blob captured under a different policy.
    Ok(attributes
        .split(|byte| *byte == 0)
        .skip(1)
        .step_by(3)
        .any(|name| {
            matches!(
                name,
                b"filter" | b"text" | b"eol" | b"crlf" | b"ident" | b"working-tree-encoding"
            )
        }))
}

fn seed_index(repo: &Path, index: &Path, head: Option<&str>) -> Result<(), String> {
    checked_output(&mut index_command(
        repo,
        index,
        &["read-tree", head.unwrap_or("--empty")],
    ))
    .map(|_| ())
}

fn capture_fresh(
    root: &Path,
    repo: &Path,
    reference: &str,
    head: Option<&str>,
) -> Result<String, String> {
    let index = std::env::temp_dir().join(format!("monocode-checkpoint-{}.index", unique_id()));
    let result = seed_index(repo, &index, head)
        .and_then(|()| finish_workspace_capture(root, repo, reference, &index));
    remove_scratch_index(&index);
    result
}

fn remove_scratch_index(index: &Path) {
    let _ = std::fs::remove_file(index);
    let mut lock = index.as_os_str().to_owned();
    lock.push(".lock");
    let _ = std::fs::remove_file(lock);
}

fn index_key(repo: &Path) -> String {
    format!("{:x}", Sha256::digest(path_to_js(repo).as_bytes()))
}

fn index_file(indexes: &Path, key: &str, generation: u64) -> PathBuf {
    indexes.join(format!("{key}.{generation}.index"))
}

/// Missing means the first capture for this worktree. Anything else is an
/// error: guessing a generation would write to a path another capture owns.
fn index_generation(indexes: &Path, key: &str) -> Result<u64, String> {
    let path = indexes.join(format!("{key}.gen"));
    match std::fs::read_to_string(&path) {
        Ok(text) => text.trim().parse().map_err(|e| {
            format!(
                "Invalid checkpoint index generation {}: {e}",
                path.display()
            )
        }),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(0),
        Err(error) => Err(format!("Could not read {}: {error}", path.display())),
    }
}

fn bump_generation(indexes: &Path, key: &str, generation: u64) -> Result<u64, String> {
    let next = generation
        .checked_add(1)
        .ok_or("Checkpoint index generation overflow")?;
    let path = indexes.join(format!("{key}.gen"));
    // Published atomically, so a reader never sees half a number, and synced
    // so a machine that loses power right after the rename does not read back
    // an empty file and fail every later capture.
    let staged = indexes.join(format!("{key}.gen.tmp"));
    let mut file = std::fs::File::create(&staged).map_err(|e| e.to_string())?;
    file.write_all(next.to_string().as_bytes())
        .map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())?;
    drop(file);
    std::fs::rename(&staged, &path).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    std::fs::File::open(indexes)
        .and_then(|dir| dir.sync_all())
        .map_err(|e| e.to_string())?;
    Ok(next)
}

/// Longest a capture waits for another process's capture of the same
/// workspace. The slowest cold capture here takes about 90s, so this never
/// cuts a real capture short; past it the other owner is wedged.
const CAPTURE_GUARD_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const CAPTURE_GUARD_POLL: Duration = Duration::from_millis(50);

/// Held for a whole capture, so cooperating captures of one workspace run one
/// at a time across app processes. Closing the file releases it, and the
/// kernel does so when this process exits or dies, so a crash costs one failed
/// capture rather than blocking the worktree until a lock file ages out.
///
/// It does not cover a `git` child that outlives a killed app: that child can
/// still hold, and later rename, `Git`'s own lock. See `lost_index_lock`.
struct CaptureGuard {
    _file: std::fs::File,
}

impl CaptureGuard {
    fn acquire(guard: &Path) -> Result<Self, String> {
        Self::acquire_within(guard, CAPTURE_GUARD_TIMEOUT)
    }

    fn acquire_within(path: &Path, timeout: Duration) -> Result<Self, String> {
        // The sidecar outlives each capture on purpose: removing it while an
        // owner holds the old inode would let the next capture lock a new
        // one.
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)
            .map_err(|e| format!("Could not open the capture guard {}: {e}", path.display()))?;
        let deadline = Instant::now() + timeout;
        loop {
            cancellation::check()?;
            match file.try_lock() {
                Ok(()) => return Ok(Self { _file: file }),
                Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                    std::thread::sleep(CAPTURE_GUARD_POLL)
                }
                Err(TryLockError::WouldBlock) => {
                    return Err(format!(
                        "Another MonoCode instance is capturing this workspace: {}",
                        path.display()
                    ));
                }
                Err(TryLockError::Error(error)) => {
                    return Err(format!(
                        "Could not lock the capture guard {}: {error}",
                        path.display()
                    ));
                }
            }
        }
    }
}

/// Git could not take, or lost, the lock it writes the index through.
fn lost_index_lock(error: &str) -> bool {
    [
        "index.lock",
        // Git renames by path: a dead writer that finished first takes this
        // capture's lock, so the rename that follows has no source file.
        "unable to write new index file",
    ]
    .iter()
    .any(|message| error.contains(message))
}

fn corrupt_index(error: &str) -> bool {
    [
        "index file corrupt",
        "bad index file",
        "index file smaller than expected",
        "unknown index entry format",
        "Unable to read index",
    ]
    .iter()
    .any(|message| error.contains(message))
}

fn capture_workspace_once(
    repo: &Path,
    reference: &str,
    index: &Path,
    head: Option<&str>,
    basis: &str,
    ignore_case: bool,
) -> Result<String, String> {
    let basis_path = index.with_extension("basis");
    let reseed =
        !index.exists() || std::fs::read(&basis_path).ok().as_deref() != Some(basis.as_bytes());
    if reseed {
        seed_index(repo, index, head)?;
    }
    let run = |dir: &Path, args: &[&str]| checked_output(&mut index_command(dir, index, args));
    let head_entries = if let Some(head) = head {
        run(
            repo,
            &["ls-tree", "-r", "-z", "--full-name", head, "--", "."],
        )?
    } else {
        Vec::new()
    };
    let listing = run(
        repo,
        &["ls-files", "-z", "--stage", "--full-name", "--", "."],
    )?;
    let indexed = nul_records(&listing)
        .map(entry_path)
        .collect::<Result<Vec<_>, String>>()?;
    let present: HashSet<&[u8]> = indexed.iter().copied().collect();
    let mut head_paths: HashSet<&[u8]> = HashSet::new();
    let mut align = Vec::new();
    for entry in nul_records(&head_entries) {
        let path = entry_path(entry)?;
        head_paths.insert(path);
        if !present.contains(path) {
            // Keep the recorded mode and object id, including symlinks and
            // submodules, and never rewrite an entry that still has stat data.
            align.extend_from_slice(entry);
            align.push(0);
        }
    }
    if !align.is_empty() {
        let (code, _, stderr) = run_with_input(
            index_command(repo, index, &["update-index", "-z", "--index-info"]),
            align,
        )?;
        if code != 0 {
            return Err(stdin_failure(code, &stderr));
        }
    }
    // Git applies no ignore rule to a path already in the index, so an entry
    // Git stopped tracking would be captured again and its bytes written into
    // the object database. Drop those before the add: a file HEAD tracks can
    // legitimately match a rule, and those stay.
    let ignored = run(
        repo,
        &[
            "ls-files",
            "-c",
            "-i",
            "--exclude-standard",
            "-z",
            "--",
            ".",
        ],
    )?;
    let mut removals = Vec::new();
    let mut directories = HashMap::new();
    for entry in nul_records(&listing) {
        let path = entry_path(entry)?;
        if !head_paths.contains(path)
            && (entry.starts_with(b"160000 ")
                || (ignore_case && !has_exact_spelling(repo, path, &mut directories)))
        {
            // A cache-only gitlink may now be an ordinary directory. An
            // untracked case-only rename uses its on-disk spelling.
            removals.extend_from_slice(path);
            removals.push(0);
        }
    }
    for path in nul_records(&ignored) {
        if !head_paths.contains(path) {
            removals.extend_from_slice(path);
            removals.push(0);
        }
    }
    if !removals.is_empty() {
        let (code, _, stderr) = run_with_input(
            index_command(
                repo,
                index,
                &["update-index", "--force-remove", "-z", "--stdin"],
            ),
            removals,
        )?;
        if code != 0 {
            return Err(stdin_failure(code, &stderr));
        }
    }
    match has_conversion_attributes(repo, index) {
        Ok(false) => {}
        Err(error) if lost_index_lock(&error) || corrupt_index(&error) => return Err(error),
        _ => return capture_fresh(repo, repo, reference, head),
    }
    let result = finish_workspace_capture(repo, repo, reference, index)?;
    // A missing or partial marker causes the next run to reseed safely.
    if reseed {
        let _ = std::fs::write(basis_path, basis);
    }
    Ok(result)
}

fn finish_workspace_capture(
    root: &Path,
    repo: &Path,
    reference: &str,
    index: &Path,
) -> Result<String, String> {
    let run = |dir: &Path, args: &[&str]| checked_output(&mut index_command(dir, index, args));
    let durable = [
        "-c",
        "core.fsync=objects,reference",
        "-c",
        "core.fsyncMethod=fsync",
    ];
    run(
        root,
        &[durable.as_slice(), &["add", "-A", "--", "."]].concat(),
    )?;
    let tree = String::from_utf8(run(repo, &[durable.as_slice(), &["write-tree"]].concat())?)
        .map_err(|e| e.to_string())?;
    let commit = String::from_utf8(run(
        repo,
        &[
            durable.as_slice(),
            &[
                "commit-tree",
                tree.trim(),
                "-m",
                "Monoptah workspace checkpoint",
            ],
        ]
        .concat(),
    )?)
    .map_err(|e| e.to_string())?;
    run(
        repo,
        &[
            durable.as_slice(),
            &["update-ref", reference, commit.trim()],
        ]
        .concat(),
    )?;
    Ok(commit.trim().to_string())
}

/// Files carried into a new turn's baseline from the turn before it.
#[derive(Default)]
struct Carried {
    files: Vec<(String, Option<Blob>)>,
    edited: BTreeSet<String>,
    shared: bool,
}

/// `fresh` with each carried file put back as it was before the session's
/// pending work: its earlier blob, or absent when the session created it.
fn overlay_baseline(
    root: &Path,
    fresh: &str,
    files: &[(String, Option<Blob>)],
    reference: &str,
) -> Result<String, String> {
    // A scratch index, not the cached one: the overlay must leave the stat
    // cache that `index_path` keeps for workspace captures untouched.
    let index = std::env::temp_dir().join(format!("monocode-overlay-{}.index", unique_id()));
    let result = overlay_baseline_once(root, &index, fresh, files, reference);
    remove_scratch_index(&index);
    result
}

fn overlay_baseline_once(
    root: &Path,
    index: &Path,
    fresh: &str,
    files: &[(String, Option<Blob>)],
    reference: &str,
) -> Result<String, String> {
    let run = |args: &[&str]| checked_output(&mut index_command(root, index, args));
    run(&["read-tree", fresh])?;
    for (relative, blob) in files {
        match blob {
            Some(blob) => run(&[
                "update-index",
                "--add",
                "--cacheinfo",
                &format!("{},{},{relative}", blob.mode, blob.oid),
            ])?,
            None => run(&["update-index", "--force-remove", "--", relative])?,
        };
    }
    let durable = [
        "-c",
        "core.fsync=objects,reference",
        "-c",
        "core.fsyncMethod=fsync",
    ];
    let tree = String::from_utf8(run(&[durable.as_slice(), &["write-tree"]].concat())?)
        .map_err(|e| e.to_string())?;
    let commit = String::from_utf8(run(&[
        durable.as_slice(),
        &[
            "commit-tree",
            tree.trim(),
            "-m",
            "Monoptah workspace checkpoint",
        ],
    ]
    .concat())?)
    .map_err(|e| e.to_string())?;
    run(&[
        durable.as_slice(),
        &["update-ref", reference, commit.trim()],
    ]
    .concat())?;
    Ok(commit.trim().to_string())
}

fn changes(root: &Path, turn: &RecordedTurn) -> Result<Vec<Change>, String> {
    let before = turn.before.as_deref().ok_or("Missing turn baseline")?;
    let after = turn.after.as_deref().ok_or("Missing turn result")?;
    let args = [
        "diff",
        "--relative",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
        "--no-abbrev",
        "-z",
    ];
    let raw = run_git(
        root,
        &[args.as_slice(), &["--raw", before, after, "--", "."]].concat(),
    )?;
    let numstat = run_git(
        root,
        &[args.as_slice(), &["--numstat", before, after, "--", "."]].concat(),
    )?;
    let mut stats = BTreeMap::new();
    for row in numstat
        .split(|byte| *byte == 0)
        .filter(|row| !row.is_empty())
    {
        let mut fields = row.splitn(3, |byte| *byte == b'\t');
        let additions = fields.next().ok_or("Invalid checkpoint line counts")?;
        let deletions = fields.next().ok_or("Invalid checkpoint line counts")?;
        let path = fields.next().ok_or("Invalid checkpoint path")?;
        let count = |bytes: &[u8]| -> Result<i64, String> {
            if bytes == b"-" {
                return Ok(0);
            }
            String::from_utf8_lossy(bytes)
                .parse()
                .map_err(|_| "Invalid checkpoint line counts".into())
        };
        stats.insert(path.to_vec(), (count(additions)?, count(deletions)?));
    }
    let mut records = raw.split(|byte| *byte == 0).filter(|row| !row.is_empty());
    let mut out = Vec::new();
    while let Some(header) = records.next() {
        let path = records.next().ok_or("Invalid checkpoint path")?;
        let fields: Vec<_> = std::str::from_utf8(header)
            .map_err(|e| e.to_string())?
            .split_whitespace()
            .collect();
        if fields.len() != 5 || !fields[0].starts_with(':') {
            return Err("Invalid checkpoint file status".into());
        }
        let blob = |mode: &str, oid: &str| {
            (mode != "000000").then(|| Blob {
                mode: mode.into(),
                oid: oid.into(),
            })
        };
        let (additions, deletions) = stats.remove(path).ok_or("Missing checkpoint line counts")?;
        out.push(Change {
            relative: String::from_utf8(path.to_vec()).map_err(|e| e.to_string())?,
            before: blob(&fields[0][1..], fields[2]),
            after: blob(fields[1], fields[3]),
            status: match fields[4] {
                "A" => "added",
                "D" => "deleted",
                _ => "modified",
            }
            .into(),
            additions,
            deletions,
        });
    }
    out.sort_by(|a, b| a.relative.cmp(&b.relative));
    Ok(out)
}

fn resolved_turn_paths(
    root: &Path,
    turn: &RecordedTurn,
    recorded: &[Change],
    head: Option<&str>,
) -> Result<Vec<String>, String> {
    let Some(head) = head.filter(|head| Some(*head) != turn.head.as_deref()) else {
        return Ok(Vec::new());
    };
    if recorded
        .iter()
        .all(|change| turn.dismissed.contains(&change.relative))
    {
        return Ok(Vec::new());
    }
    let diff = [
        "diff",
        "--relative",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
        "--name-only",
        "-z",
    ];
    let after = turn.after.as_deref().ok_or("Missing turn result")?;
    let differs_from_result =
        git_paths(root, &[diff.as_slice(), &[after, head, "--", "."]].concat())?;
    let mut pending = git_paths(root, &[diff.as_slice(), &[head, "--", "."]].concat())?;
    pending.extend(git_paths(
        root,
        &[
            "ls-files",
            "--others",
            "--exclude-standard",
            "-z",
            "--",
            ".",
        ],
    )?);
    // A file is resolved when its recorded result is in HEAD, even if someone
    // edited it again, or when it is clean after a commit that included more edits.
    Ok(recorded
        .iter()
        .filter(|change| {
            !turn.dismissed.contains(&change.relative)
                && (!differs_from_result.contains(&change.relative)
                    || !pending.contains(&change.relative))
        })
        .map(|change| change.relative.clone())
        .collect())
}

fn git_paths(root: &Path, args: &[&str]) -> Result<HashSet<String>, String> {
    run_git(root, args)?
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .map(|path| String::from_utf8(path.to_vec()).map_err(|e| e.to_string()))
        .collect()
}

/// The file is back to its recorded baseline: absent when the session
/// created it, or a regular file with the earlier blob and mode.
fn reverted(root: &Path, change: &Change) -> bool {
    if path_contains_symlink(root, &change.relative) {
        return false;
    }
    workspace_matches(root, &change.relative, change.before.as_ref())
}

fn workspace_matches(root: &Path, relative: &str, blob: Option<&Blob>) -> bool {
    let path = root.join(relative);
    match (blob, std::fs::symlink_metadata(&path)) {
        (None, Err(error)) => error.kind() == std::io::ErrorKind::NotFound,
        (Some(blob), Ok(meta)) if meta.is_file() => {
            if !matches!(blob.mode.as_str(), "100644" | "100755") {
                return false;
            }
            let mode = if file_mode(&path).is_some_and(|mode| mode & 0o111 != 0) {
                "100755"
            } else {
                "100644"
            };
            mode == blob.mode
                && run_git(
                    root,
                    &["hash-object", &format!("--path={relative}"), "--", relative],
                )
                .is_ok_and(|bytes| String::from_utf8_lossy(&bytes).trim() == blob.oid)
        }
        _ => false,
    }
}

fn restorable(root: &Path, change: &Change) -> bool {
    if path_contains_symlink(root, &change.relative)
        || [change.before.as_ref(), change.after.as_ref()]
            .into_iter()
            .flatten()
            .any(|blob| !matches!(blob.mode.as_str(), "100644" | "100755"))
    {
        return false;
    }
    workspace_matches(root, &change.relative, change.after.as_ref())
}

fn read_blob(root: &Path, blob: Option<&Blob>) -> Result<FileState, String> {
    let Some(blob) = blob else {
        return Ok(FileState::Missing);
    };
    if blob.mode == "160000" {
        return Ok(FileState::Contents(
            format!("Subproject commit {}\n", blob.oid).into_bytes(),
        ));
    }
    let size = run_git(root, &["cat-file", "-s", &blob.oid])?;
    let size: u64 = String::from_utf8_lossy(&size)
        .trim()
        .parse()
        .map_err(|_| "Invalid checkpoint blob size")?;
    if size > MAX_TEXT_FILE_BYTES {
        return Ok(FileState::Skipped);
    }
    Ok(FileState::Contents(run_git(
        root,
        &["cat-file", "blob", &blob.oid],
    )?))
}

/// The caller holds the availability lock. A directory sync can fail after
/// rename has already made this owner visible to peers.
fn publish_skipped(
    path: &Path,
    skipped: &SkippedBaseline,
    publish: impl FnOnce(&Path, &SkippedBaseline) -> Result<(), String>,
) -> Result<(), String> {
    if let Err(error) = publish(path, skipped) {
        release_skipped_owner(path, &skipped.turn)
            .map_err(|cleanup| format!("{error}; clearing skipped checkpoint owner: {cleanup}"))?;
        return Err(error);
    }
    Ok(())
}

fn release_skipped_owner(path: &Path, turn: &str) -> Result<(), String> {
    if let Some(mut skipped) = read_skipped(path)?.filter(|s| s.turn == turn && s.owner.is_some()) {
        skipped.owner = None;
        write_json(path, &skipped)?;
    }
    Ok(())
}

fn read_skipped(path: &Path) -> Result<Option<SkippedBaseline>, String> {
    read_optional_json(path)
}

fn finish_timeout_path(dir: &Path, turn: &str) -> PathBuf {
    dir.join(format!("finalize-{turn}.unavailable"))
}

fn read_review(dir: &Path) -> Result<Option<TurnReview>, String> {
    let Some(mut review): Option<TurnReview> = read_optional_json(&dir.join("turn-review.json"))?
    else {
        return Ok(None);
    };
    for turn in review.active.iter_mut().chain(review.latest.iter_mut()) {
        validate_id(&turn.id, "turn")?;
        // Older builds could publish a timeout even after this checkpoint
        // was saved. A recorded after-ref wins over such a stale marker.
        if turn.after.is_none()
            && turn.error.is_none()
            && finish_timeout_path(dir, &turn.id)
                .try_exists()
                .map_err(|e| e.to_string())?
        {
            turn.owner = None;
            turn.error = Some(cancellation::EXPIRED.into());
        }
        if !turn.shared
            && dir
                .join(format!("{}.shared", turn.id))
                .try_exists()
                .map_err(|e| e.to_string())?
        {
            turn.shared = true;
        }
    }
    Ok(Some(review))
}

fn read_optional_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

fn write_review(dir: &Path, review: &TurnReview) -> Result<(), String> {
    write_json(&dir.join("turn-review.json"), review)
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let parent = path.parent().ok_or("Invalid checkpoint metadata path")?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    let mut file = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    file.write_all(&serde_json::to_vec(value).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())?;
    drop(file);
    std::fs::rename(tmp, path).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    std::fs::File::open(parent)
        .and_then(|dir| dir.sync_all())
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn unique_id() -> String {
    format!("{:032x}", rand::random::<u128>())
}

/// A turn id for `begin_turn`.
pub fn new_turn_id() -> String {
    unique_id()
}

fn project_root(cwd: &str) -> Result<PathBuf, String> {
    let trimmed = cwd.trim();
    if trimmed.is_empty() || trimmed == "~" {
        return Err("cwd is required".into());
    }
    let root = expand_home(Path::new(trimmed));
    if !root.is_dir() {
        return Err(format!("{}: Not a directory", root.display()));
    }
    Ok(root)
}

fn validate_id(value: &str, label: &str) -> Result<(), String> {
    if value.is_empty()
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(format!("Invalid {label} id"));
    }
    Ok(())
}

fn path_contains_symlink(root: &Path, relative: &str) -> bool {
    let mut current = root.to_path_buf();
    for part in relative.split('/') {
        current.push(part);
        match std::fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => return true,
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return false,
            Err(_) => return true,
        }
    }
    false
}

#[cfg(unix)]
fn file_mode(path: &Path) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::symlink_metadata(path)
        .ok()
        .filter(|meta| meta.is_file() && !meta.file_type().is_symlink())
        .map(|meta| meta.permissions().mode() & 0o777)
}

#[cfg(not(unix))]
fn file_mode(_path: &Path) -> Option<u32> {
    None
}

fn state_is_binary(state: &FileState) -> bool {
    matches!(state, FileState::Contents(bytes) if bytes.contains(&0))
}

fn state_text(state: FileState) -> String {
    match state {
        FileState::Contents(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        FileState::Missing | FileState::Skipped => String::new(),
    }
}
