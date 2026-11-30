//! A turn worker that Stop could not reach in time (`Conversation::force_stop`).
use super::turn_progress::TurnPhase;
use super::*;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Instant;

fn conversation() -> (Database, Session) {
    let store = Store::open(Path::new(":memory:")).unwrap();
    // Codex parses as a provider; the binary is never resolved to a real one.
    let summary = store.create("codex", "/missing/stop-project").unwrap();
    (Arc::new(Mutex::new(store)), summary)
}

fn input(summary: &Session, prompt: &str) -> TurnInput {
    TurnInput {
        summary: summary.clone(),
        prompt: prompt.into(),
        settings: Settings::default(),
    }
}

/// What a worker leaves in the store: its rows and its turn receipts.
fn saved(store: &Database, id: i64) -> (Vec<Row>, String) {
    let db = locked(store).unwrap();
    let turns = db.agent_settings(id).unwrap().unwrap_or_default().turns;
    (
        db.load(id).unwrap().rows,
        serde_json::to_string(&turns).unwrap(),
    )
}

/// A worker blocked in turn preparation (here: resolving the provider binary)
/// until the test releases it.
struct Blocked {
    worker: std::thread::JoinHandle<()>,
    release: mpsc::Sender<()>,
    updates: async_channel::Receiver<Update>,
    cancel: Arc<AtomicBool>,
    /// The view's copy of the worker's lease.
    lease: TurnLease,
}

fn blocked_turn(store: &Database, summary: &Session, prompt: &str) -> Blocked {
    let (entered, wait_entered) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let (tx, updates) = async_channel::bounded(8);
    let cancel = Arc::new(AtomicBool::new(false));
    let lease = TurnLease::claim(store, summary.id, Kind::parse(&summary.provider));
    let worker = {
        let store = store.clone();
        let cancel = cancel.clone();
        let input = input(summary, prompt);
        let lease = lease.clone();
        std::thread::spawn(move || {
            let (_controls, controls) = mpsc::channel();
            run_leased_turn_using(lease, input, controls, store, cancel, tx, move |_| {
                entered.send(()).unwrap();
                let _ = released.recv();
                Some(PathBuf::from("/missing/agent"))
            });
        })
    };
    wait_entered.recv().unwrap();
    Blocked {
        worker,
        release,
        updates,
        cancel,
        lease,
    }
}

impl Blocked {
    /// Release the worker and return every update it sent.
    fn finish(self) -> Vec<Update> {
        let _ = self.release.send(());
        self.worker.join().unwrap();
        let mut updates = Vec::new();
        while let Ok(update) = self.updates.try_recv() {
            updates.push(update);
        }
        updates
    }
}

#[test]
fn a_blocked_provider_lookup_logs_its_phase_before_the_call_returns() {
    let (store, summary) = conversation();
    let (tx, events) = mpsc::channel();
    let blocked = monocode_core::turn_log::with_test_sink(
        move |record| {
            let _ = tx.send(record);
        },
        || blocked_turn(&store, &summary, "private test prompt"),
    );
    // Read while the worker is still blocked. An after-the-fact duration would miss this.
    let before: Vec<_> = events.try_iter().collect();
    let phase = blocked.lease.progress(Instant::now()).unwrap();
    assert_eq!(phase.phase, TurnPhase::StartingProvider(Kind::Codex));
    assert_eq!(blocked.lease.progress(phase.since).unwrap().reason, None);
    let delayed = blocked
        .lease
        .progress(phase.since + Duration::from_secs(3))
        .unwrap();
    assert_eq!(delayed.reason.unwrap().label(), "Starting Codex…");
    let diagnostic = blocked
        .lease
        .diagnostics(phase.since + Duration::from_secs(3))
        .unwrap();
    assert!(diagnostic.contains("phase=provider_resolve_start"));
    assert!(diagnostic.contains("duration_ms=3000"));
    assert!(!diagnostic.contains("private test prompt"));
    blocked.cancel.store(true, Ordering::Relaxed);
    blocked.finish();
    assert_eq!(
        before.last().map(|r| &r.phase),
        Some(&Phase::ProviderResolveStart)
    );
    assert!(before.iter().any(|r| r.phase == Phase::StoreLoadEnd));
    assert!(before.iter().any(|r| r.phase == Phase::PromptSaved));
    let turn = before[0].turn;
    let all: Vec<_> = before.into_iter().chain(events.try_iter()).collect();
    assert!(
        all.iter()
            .all(|r| r.turn == turn && r.session == summary.id)
    );
    assert!(!all.iter().any(|r| r.phase == Phase::ProviderRunStart));
    assert_eq!(
        all.last().unwrap().phase,
        Phase::TurnEnded(Outcome::Interrupted)
    );
}

#[test]
fn a_superseded_worker_saves_nothing_and_sends_no_final_update() {
    let (store, summary) = conversation();
    let blocked = blocked_turn(&store, &summary, "Stuck turn");
    // Stop, then the forced stop after the grace.
    blocked.cancel.store(true, Ordering::Relaxed);
    supersede_turn(&store, summary.id);
    let at_force = saved(&store, summary.id);
    assert_eq!(at_force.0[0].text, "Stuck turn", "the prompt was accepted");
    assert!(
        !blocked.lease.finishing(),
        "still preparing: Stop forces it at the first grace"
    );
    let lease = blocked.lease.clone();
    let updates = blocked.finish();
    assert!(lease.finishing(), "marked once the provider phase ended");
    assert_eq!(
        saved(&store, summary.id),
        at_force,
        "no flush and no stopped receipt after the forced stop"
    );
    assert!(updates.iter().all(|update| !update.finished));
}

#[test]
fn a_superseded_worker_never_overwrites_the_next_turns_rows() {
    let (store, summary) = conversation();
    let blocked = blocked_turn(&store, &summary, "Stuck turn");
    blocked.cancel.store(true, Ordering::Relaxed);
    supersede_turn(&store, summary.id);
    // The user sends again; this turn runs to its end (no provider binary).
    let (tx, updates) = async_channel::bounded(8);
    let (_controls, controls) = mpsc::channel();
    run_turn_using(
        input(&summary, "Next turn"),
        controls,
        store.clone(),
        Arc::new(AtomicBool::new(false)),
        tx,
        |_| None,
    );
    let mut next_finished = false;
    while let Ok(update) = updates.try_recv() {
        next_finished |= update.finished;
    }
    assert!(next_finished);
    let after_next = saved(&store, summary.id);
    assert!(
        after_next
            .0
            .iter()
            .any(|row| row.is_prompt() && row.text == "Next turn")
    );
    let late = blocked.finish();
    assert_eq!(saved(&store, summary.id), after_next);
    assert!(late.iter().all(|update| !update.finished));
}

#[test]
fn a_turn_stopped_during_preparation_ends_before_its_provider_starts() {
    let (store, summary) = conversation();
    let (tx, updates) = async_channel::bounded(8);
    let (_controls, controls) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let stop = cancel.clone();
    let runs = PROVIDER_RUNS.get();
    run_turn_using(
        input(&summary, "Stopped while preparing"),
        controls,
        store.clone(),
        cancel,
        tx,
        move |_| {
            // Stop arrives while this preparation step blocks.
            stop.store(true, Ordering::Relaxed);
            Some(PathBuf::from("/missing/agent"))
        },
    );
    assert_eq!(PROVIDER_RUNS.get(), runs, "the provider was never started");
    let mut last = None;
    while let Ok(update) = updates.try_recv() {
        last = Some(update);
    }
    let last = last.unwrap();
    assert!(last.finished);
    assert_eq!(last.status, "Ready", "a stop, not a launch failure");
    let (rows, _) = saved(&store, summary.id);
    assert_eq!(rows[0].text, "Stopped while preparing");
    assert!(rows.iter().all(|row| row.role != "error"));
    let db = locked(&store).unwrap();
    let turns = db
        .agent_settings(summary.id)
        .unwrap()
        .unwrap_or_default()
        .turns;
    assert!(turns.values().all(|turn| turn.stopped));
}
