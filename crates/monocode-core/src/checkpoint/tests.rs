use super::*;

#[test]
fn overlapping_store_marks_peer_generation_without_rewriting_its_review() {
    let f = Fixture::new();
    f.store.begin_turn("sender", f.cwd(), "original").unwrap();
    let directory = f.store.session_dir("sender");
    let path = directory.join("turn-review.json");
    let original = std::fs::read(&path).unwrap();
    let reopened = Store::new(f.store.root.clone());
    reopened.begin_turn("other", f.cwd(), "overlap").unwrap();
    assert_eq!(std::fs::read(path).unwrap(), original);
    assert!(
        read_review(&directory)
            .unwrap()
            .unwrap()
            .active
            .unwrap()
            .shared
    );
}

#[test]
fn another_store_cannot_replace_a_live_skipped_generations_writer_marker() {
    let f = Fixture::new();
    let CheckpointStart::Skipped(skipped) = f
        .store
        .begin_turn_with_budget(
            "sender",
            f.cwd(),
            "original",
            Duration::ZERO,
            || false,
            Vec::new,
        )
        .unwrap()
    else {
        panic!("expected skipped baseline");
    };
    skipped.start_writing().unwrap();

    let reopened = Store::new(f.store.root.clone());
    let error = reopened.begin_turn("sender", f.cwd(), "new").unwrap_err();
    assert!(error.contains("Another instance"));
    let error = reopened
        .begin_turn_with_budget(
            "sender",
            f.cwd(),
            "new-skipped",
            Duration::ZERO,
            || false,
            Vec::new,
        )
        .unwrap_err();
    assert!(error.contains("Another instance"));
    assert_eq!(
        read_skipped(&reopened.skipped_path("sender"))
            .unwrap()
            .unwrap()
            .turn,
        "original"
    );

    drop(skipped);
    reopened.begin_turn("sender", f.cwd(), "after").unwrap();
}

#[test]
fn another_store_reserving_undo_blocks_overlapping_capture_and_skip() {
    let f = Fixture::new();
    let undo = f.store.reserve_undo(f.cwd()).unwrap();
    let reopened = Store::new(f.store.root.clone());
    let nested = f.repo.join("nested");
    std::fs::create_dir(&nested).unwrap();
    let cwd = nested.to_str().unwrap();

    assert!(reopened
        .begin_turn("sender", cwd, "blocked")
        .unwrap_err()
        .contains("Undo is restoring"));
    let exhausted = reopened
        .begin_turn_with_budget(
            "sender",
            cwd,
            "blocked-skip",
            Duration::ZERO,
            || false,
            Vec::new,
        )
        .unwrap_err();
    assert!(exhausted.contains("Undo is restoring"), "{exhausted}");
    assert!(!reopened.skipped_path("sender").exists());

    // A separate repository can still capture while Undo owns the first range.
    let other = Fixture::new();
    reopened
        .begin_turn("other", other.cwd(), "unrelated")
        .unwrap();
    drop(undo);
    reopened.begin_turn("sender", cwd, "allowed").unwrap();
}

#[test]
fn different_repositories_finish_capture_before_the_first_gate_releases() {
    let a = Fixture::new();
    let b = Fixture::new();
    capture_while_another_checkout_is_reserved(&a, b.cwd());
}

#[test]
fn linked_worktrees_finish_private_capture_before_the_first_gate_releases() {
    let a = Fixture::new();
    let linked = a.dir.join("linked");
    let cwd = linked.to_str().unwrap();
    run_git(&a.repo, &["worktree", "add", "--detach", cwd]).unwrap();
    capture_while_another_checkout_is_reserved(&a, cwd);
}

fn capture_while_another_checkout_is_reserved(a: &Fixture, cwd: &str) {
    use std::sync::mpsc;

    let store = &a.store;
    let first_scope = checkpoint_scope("a", a.cwd());
    assert!(matches!(first_scope, Scope::Repository { .. }));
    let _held = store
        .gate
        .enter(&first_scope, CheckpointOperation::Capture)
        .unwrap();

    // A is still holding its capture reservation when B records a real Git
    // baseline through the same Store.
    std::thread::scope(|threads| {
        let (done, result) = mpsc::channel();
        threads.spawn(move || {
            let capture = store.begin_turn_with_budget(
                "b",
                cwd,
                "b-turn",
                Duration::from_secs(3),
                || false,
                Vec::new,
            );
            done.send(capture).unwrap();
        });
        assert!(matches!(
            result
                .recv_timeout(Duration::from_secs(4))
                .unwrap()
                .unwrap(),
            CheckpointStart::FinishAfterTurn
        ));
        assert_usable_baseline(store, "b", "b-turn");
    });
}

fn assert_usable_baseline(store: &Store, session: &str, id: &str) {
    let active = read_review(&store.session_dir(session))
        .unwrap()
        .unwrap()
        .active
        .unwrap();
    assert_eq!(active.id, id);
    assert!(active.before.is_some());
    assert!(active.error.is_none(), "{:?}", active.error);
}

#[test]
fn checkpoint_timeout_identifies_the_operation_holding_the_gate() {
    use crate::{
        provider::Kind,
        turn_log::{with_test_sink, TurnTrace},
    };
    let f = Fixture::new();
    let (tx, rx) = std::sync::mpsc::channel();
    f.store
        .exclusive(CheckpointOperation::ReviewStatus, |store| {
            with_test_sink(
                move |record| {
                    let _ = tx.send(record.phase.to_string());
                },
                || {
                    TurnTrace::start(12, Kind::Codex).scope(|| {
                        assert!(matches!(
                            store
                                .begin_turn_with_budget(
                                    "waiting",
                                    f.cwd(),
                                    "waiting-turn",
                                    Duration::from_millis(750),
                                    || false,
                                    Vec::new,
                                )
                                .unwrap(),
                            CheckpointStart::Skipped(_)
                        ));
                    });
                },
            );
            Ok(())
        })
        .unwrap();
    let phases: Vec<_> = rx.try_iter().collect();
    assert!(
        phases
            .iter()
            .any(|p| p.starts_with("checkpoint_gate_timeout holder=review_status held_ms=")),
        "{phases:?}"
    );
    assert!(
        !phases.iter().any(|p| p == "checkpoint_acquired"),
        "{phases:?}"
    );
}

struct Fixture {
    dir: PathBuf,
    repo: PathBuf,
    store: Store,
}

impl Fixture {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("monocode-turn-test-{}", unique_id()));
        let repo = dir.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        run_git(&repo, &["init"]).unwrap();
        run_git(&repo, &["config", "user.name", "Test"]).unwrap();
        run_git(&repo, &["config", "user.email", "test@example.invalid"]).unwrap();
        run_git(&repo, &["config", "core.autocrlf", "false"]).unwrap();
        std::fs::write(repo.join("a.txt"), "original\n").unwrap();
        std::fs::write(repo.join("delete.txt"), "remove me\n").unwrap();
        run_git(&repo, &["add", "."]).unwrap();
        run_git(&repo, &["commit", "-m", "initial"]).unwrap();
        Self {
            store: Store::new(dir.join("checkpoints")),
            dir,
            repo,
        }
    }
    fn cwd(&self) -> &str {
        self.repo.to_str().unwrap()
    }
    fn write(&self, path: &str, text: &str) {
        let path = self.repo.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn interrupted_final_checkpoint_keeps_the_baseline_for_the_next_turn() {
    let f = Fixture::new();
    f.store.begin_turn("session", f.cwd(), "original").unwrap();
    f.write("a.txt", "edited during original turn\n");
    let finish = cancellation::during(
        || true,
        None,
        || f.store.finish_turn("session", f.cwd(), "original"),
    );
    assert_eq!(finish, Err("Stopped".into()));
    let original = read_review(&f.store.session_dir("session"))
        .unwrap()
        .unwrap()
        .active
        .unwrap();
    assert_eq!(original.id, "original");
    assert!(original.before.is_some());
    f.store.begin_turn("session", f.cwd(), "next").unwrap();
    f.store.finish_turn("session", f.cwd(), "next").unwrap();
    let files = f.store.status("session", f.cwd()).unwrap().files;
    assert!(files.iter().any(|f| f.relative == "a.txt"));
}

#[test]
fn captured_writer_protects_its_review_until_the_provider_releases_it() {
    let f = Fixture::new();
    f.store.begin_turn("session", f.cwd(), "original").unwrap();
    let writer = f
        .store
        .captured_writer("session", "original")
        .unwrap()
        .unwrap();
    writer.start_writing().unwrap();
    let reopened = Store::new(f.store.root.clone());
    assert!(reopened
        .begin_turn("session", f.cwd(), "replacement")
        .unwrap_err()
        .contains("still write"));
    assert!(reopened
        .undo("neighbor", f.cwd(), None)
        .unwrap_err()
        .contains("Another turn"));
    assert!(reopened
        .finish_turn_with_budget(
            "session",
            f.cwd(),
            "original",
            Duration::ZERO,
            || false,
            Vec::new
        )
        .unwrap_err()
        .contains("still write"));

    drop(writer);
    reopened
        .begin_turn("session", f.cwd(), "replacement")
        .unwrap();
    assert!(f.store.captured_writer("session", "original").is_err());
}

#[test]
fn recorded_sparse_baseline_error_allows_a_protected_writer() {
    let f = Fixture::new();
    run_git(&f.repo, &["config", "core.sparseCheckout", "true"]).unwrap();
    assert!(matches!(
        f.store.begin_turn_with_budget(
            "session",
            f.cwd(),
            "sparse",
            Duration::from_secs(30),
            || false,
            Vec::new,
        ),
        Ok(CheckpointStart::FinishAfterTurn)
    ));
    let active = read_review(&f.store.session_dir("session"))
        .unwrap()
        .unwrap()
        .active
        .unwrap();
    let error = active.error.unwrap();
    assert!(error.contains("sparse"));
    assert!(active.before.is_none());

    let writer = f
        .store
        .captured_writer("session", "sparse")
        .unwrap()
        .unwrap();
    writer.start_writing().unwrap();
    let reopened = Store::new(f.store.root.clone());
    assert!(reopened.reserve_undo(f.cwd()).is_err());
    assert!(reopened
        .begin_turn("session", f.cwd(), "replacement")
        .is_err());
    drop(writer);
    assert!(reopened.reserve_undo(f.cwd()).is_ok());

    assert_eq!(
        reopened.finish_turn_with_budget(
            "session",
            f.cwd(),
            "sparse",
            Duration::from_secs(30),
            || false,
            || panic!("there is no baseline to finalize"),
        ),
        Ok(CheckpointFinish::Unavailable(error.clone())),
    );
    assert!(reopened
        .status("session", f.cwd())
        .unwrap_err()
        .contains(&error));
}

#[test]
fn finalization_without_the_exact_active_checkpoint_is_a_no_op() {
    let f = Fixture::new();
    f.store.begin_turn("session", f.cwd(), "active").unwrap();
    for (session, turn) in [("missing", "active"), ("session", "older")] {
        assert_eq!(
            f.store.finish_turn_with_budget(
                session,
                f.cwd(),
                turn,
                Duration::from_secs(30),
                || false,
                || panic!("missing or replaced checkpoints need no edit scan"),
            ),
            Ok(CheckpointFinish::NoCheckpoint),
        );
    }
    let review = read_review(&f.store.session_dir("session"))
        .unwrap()
        .unwrap();
    assert_eq!(review.active.unwrap().id, "active");
    assert!(review.latest.is_none());
}

#[test]
fn releasing_a_finished_workers_owner_keeps_its_baseline_and_leaves_newer_turns_alone() {
    let f = Fixture::new();
    f.store.begin_turn("session", f.cwd(), "current").unwrap();
    let writer = f
        .store
        .captured_writer("session", "current")
        .unwrap()
        .unwrap();
    writer.start_writing().unwrap();
    let reopened = Store::new(f.store.root.clone());
    assert!(reopened.release_turn_owner("session", "current").is_err());
    drop(writer);
    reopened.release_turn_owner("session", "older").unwrap();
    let read = || {
        read_review(&f.store.session_dir("session"))
            .unwrap()
            .unwrap()
    };
    let original = read().active.unwrap();
    assert!(original.owner.is_some());
    reopened.release_turn_owner("session", "current").unwrap();
    let released = read();
    let active = released.active.unwrap();
    assert_eq!(active.id, original.id);
    assert_eq!(active.before, original.before);
    assert!(active.owner.is_none());
    assert!(active.after.is_none());
    assert!(released.latest.is_none());
    assert!(reopened.captured_writer("session", "current").is_err());
}

#[test]
fn final_checkpoint_timeout_survives_reopen_and_cannot_be_reused_for_undo() {
    let f = Fixture::new();
    f.store.begin_turn("session", f.cwd(), "original").unwrap();
    f.write("a.txt", "edited before the timeout\n");
    let finish = f.store.finish_turn_with_budget(
        "session",
        f.cwd(),
        "original",
        Duration::ZERO,
        || false,
        || panic!("a timed out finish must not start a capture"),
    );
    assert_eq!(finish, Ok(CheckpointFinish::TimedOut));

    let reopened = Store::new(f.store.root.clone());
    let undo = reopened.undo("session", f.cwd(), None).unwrap_err();
    assert!(undo.contains(cancellation::EXPIRED), "{undo}");
    reopened.begin_turn("session", f.cwd(), "next").unwrap();
    f.write("delete.txt", "edited only in the next turn\n");
    let finish = reopened.finish_turn_with_budget(
        "session",
        f.cwd(),
        "next",
        Duration::from_secs(10),
        || false,
        Vec::new,
    );
    assert_eq!(finish, Ok(CheckpointFinish::Saved));
    let files = reopened.status("session", f.cwd()).unwrap().files;
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].relative, "delete.txt");
    assert_eq!(
        std::fs::read_to_string(f.repo.join("a.txt")).unwrap(),
        "edited before the timeout\n"
    );
}

#[test]
fn stale_finalize_timeout_does_not_hide_a_saved_checkpoint() {
    let f = Fixture::new();
    f.store.begin_turn("session", f.cwd(), "saved").unwrap();
    f.write("a.txt", "edited in a completed turn\n");
    f.store.finish_turn("session", f.cwd(), "saved").unwrap();

    let outcome = f.store.finish_turn_with_budget(
        "session",
        f.cwd(),
        "saved",
        Duration::ZERO,
        || false,
        || panic!("a stale finalization must not capture edits"),
    );
    assert_eq!(outcome, Ok(CheckpointFinish::NoCheckpoint));
    let marker = finish_timeout_path(&f.store.session_dir("session"), "saved");
    assert!(!marker.exists());

    // An older build could already have written this stray marker.
    write_json(&marker, &()).unwrap();
    let reopened = Store::new(f.store.root.clone());
    let files = reopened.status("session", f.cwd()).unwrap().files;
    assert!(files
        .iter()
        .any(|file| file.relative == "a.txt" && file.undoable));
    reopened.undo("session", f.cwd(), Some("a.txt")).unwrap();
    assert_eq!(
        std::fs::read_to_string(f.repo.join("a.txt")).unwrap(),
        "original\n"
    );
}

#[test]
fn stopped_finalization_disowns_only_its_active_checkpoint() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let f = Fixture::new();
    f.store.begin_turn("session", f.cwd(), "active").unwrap();
    f.write("a.txt", "edited before stopping\n");
    let current = || {
        read_review(&f.store.session_dir("session"))
            .unwrap()
            .unwrap()
            .active
            .unwrap()
    };
    let before = current().before;

    // A stale Stop before it can enter the gate leaves the new owner intact.
    assert_eq!(
        f.store.finish_turn_with_budget(
            "session",
            f.cwd(),
            "older",
            Duration::ZERO,
            || true,
            Vec::new
        ),
        Err("Stopped".into())
    );
    assert!(current().owner.is_some());

    let stopped = Arc::new(AtomicBool::new(false));
    let flag = stopped.clone();
    assert_eq!(
        f.store.finish_turn_with_budget(
            "session",
            f.cwd(),
            "active",
            Duration::from_secs(30),
            move || flag.load(Ordering::Relaxed),
            || {
                stopped.store(true, Ordering::Relaxed);
                Vec::new()
            }
        ),
        Err("Stopped".into())
    );
    let active = current();
    assert_eq!(active.id, "active");
    assert_eq!(active.before, before);
    assert!(active.after.is_none());
    assert!(active.owner.is_none());
}

#[test]
fn timed_out_preparation_leaves_only_the_skipped_writer_in_charge() {
    let f = Fixture::new();
    let held = CaptureGuard::acquire(&private_guard(&f)).unwrap();
    let CheckpointStart::Skipped(writer) = f
        .store
        .begin_turn_with_budget(
            "session",
            f.cwd(),
            "prepared",
            Duration::from_secs(6),
            || false,
            Vec::new,
        )
        .unwrap()
    else {
        panic!("the private capture guard is still held");
    };
    let active = read_review(&f.store.session_dir("session"))
        .unwrap()
        .unwrap()
        .active
        .unwrap();
    assert_eq!(active.id, "prepared");
    assert!(active.before.is_none());
    assert!(active.owner.is_none());

    let reopened = Store::new(f.store.root.clone());
    assert!(reopened.check_session_owner("session").is_err());
    writer.start_writing().unwrap();
    assert!(reopened.reserve_undo(f.cwd()).is_err());
    drop(writer);
    drop(held);
    reopened.check_session_owner("session").unwrap();
    reopened
        .begin_turn("session", f.cwd(), "replacement")
        .unwrap();
    assert_usable_baseline(&reopened, "session", "replacement");
}

#[test]
fn restarting_after_a_skipped_owner_exits_preserves_the_neighbors_undo() {
    let f = Fixture::new();
    // A real child waits for stdin. Closing the pipe also cleans it up on panic.
    let mut owner = Command::new("git")
        .args(["hash-object", "--stdin"])
        .current_dir(&f.repo)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let pid = owner.id();
    let crate::process::owner::Owner::Alive(started) = crate::process::owner::process_owner(pid)
    else {
        panic!("the owner must be waiting for stdin");
    };
    let owner_id = TurnOwner {
        pid,
        launch: "a-different-launch".into(),
        started,
    };
    assert!(owner_id.running());
    #[cfg(windows)]
    {
        assert!(owner_id.started.is_some());
        let reused = TurnOwner {
            started: Some("earlier process".into()),
            ..owner_id.clone()
        };
        assert!(
            !reused.running(),
            "a reused Windows PID is a different owner"
        );
    }
    write_json(
        &f.store.skipped_path("old-session"),
        &SkippedBaseline {
            turn: "old-turn".into(),
            cwd: path_to_js(&std::fs::canonicalize(&f.repo).unwrap()),
            owner: Some(owner_id.clone()),
        },
    )
    .unwrap();
    drop(owner.stdin.take());
    assert!(owner.wait().unwrap().success());
    assert!(!owner_id.running());

    let reopened = Store::new(f.store.root.clone());
    reopened.begin_turn("neighbor", f.cwd(), "new").unwrap();
    f.write("a.txt", "neighbor edit\n");
    reopened.finish_turn("neighbor", f.cwd(), "new").unwrap();
    let status = reopened.status("neighbor", f.cwd()).unwrap();
    assert!(status
        .files
        .iter()
        .any(|file| file.relative == "a.txt" && file.undoable));
    reopened.undo("neighbor", f.cwd(), Some("a.txt")).unwrap();
    assert_eq!(
        std::fs::read_to_string(f.repo.join("a.txt")).unwrap(),
        "original\n"
    );
}

#[test]
fn skip_publication_error_after_rename_disowns_only_that_turn() {
    let f = Fixture::new();
    let path = f.store.skipped_path("session");
    let marker = |id: &str| SkippedBaseline {
        cwd: f.cwd().into(),
        turn: id.into(),
        owner: Some(TurnOwner::current()),
    };
    let publish = |value: &SkippedBaseline, published: &SkippedBaseline| {
        publish_skipped(&path, value, |path, _| {
            write_json(path, published)?;
            Err("directory sync failed".into())
        })
    };
    let err = publish(&marker("aborted"), &marker("aborted")).unwrap_err();
    assert!(err.contains("directory sync failed"));
    assert!(read_skipped(&path).unwrap().unwrap().owner.is_none());
    publish(&marker("aborted"), &marker("newer")).unwrap_err();
    let newer = read_skipped(&path).unwrap().unwrap();
    assert_eq!(newer.turn, "newer");
    assert!(newer.owner.unwrap().running());
}

#[test]
fn skipped_writer_release_survives_marker_cleanup_failure() {
    let f = Fixture::new();
    f.store.begin_turn("peer", f.cwd(), "edit").unwrap();
    f.write("a.txt", "peer's pending edit\n");
    f.store.finish_turn("peer", f.cwd(), "edit").unwrap();
    let CheckpointStart::Skipped(writer) = f
        .store
        .begin_turn_with_budget(
            "session",
            f.cwd(),
            "skip",
            Duration::ZERO,
            || false,
            Vec::new,
        )
        .unwrap()
    else {
        panic!("expected a skipped checkpoint");
    };
    writer.start_writing().unwrap();
    let path = f.store.skipped_path("session");
    let blocked = path.with_extension("json.tmp");
    std::fs::create_dir(&blocked).unwrap();
    drop(writer);

    let reopened = Store::new(f.store.root.clone());
    assert!(f.store.reserve_undo(f.cwd()).is_ok());
    assert!(reopened.reserve_undo(f.cwd()).is_ok());
    assert!(read_skipped(&path).unwrap().unwrap().owner.is_some());

    std::fs::remove_dir(&blocked).unwrap();
    f.store.undo("peer", f.cwd(), Some("a.txt")).unwrap();
    assert_eq!(
        std::fs::read_to_string(f.repo.join("a.txt")).unwrap(),
        "original\n"
    );
    f.store.check_session_owner("session").unwrap();
    assert!(read_skipped(&path).unwrap().unwrap().owner.is_none());
}

#[test]
fn deferred_skip_cleanup_never_clears_a_replacement_owner() {
    let f = Fixture::new();
    f.store
        .availability
        .lock()
        .unwrap()
        .skipped_cleanup
        .insert(("session".into(), "released".into()));
    let path = f.store.skipped_path("session");
    write_json(
        &path,
        &SkippedBaseline {
            turn: "replacement".into(),
            cwd: f.cwd().into(),
            owner: Some(TurnOwner::current()),
        },
    )
    .unwrap();

    assert!(f.store.reserve_undo(f.cwd()).is_ok());
    assert!(f.store.check_session_owner("session").is_err());
    let replacement = read_skipped(&path).unwrap().unwrap();
    assert_eq!(replacement.turn, "replacement");
    assert!(replacement.owner.unwrap().running());
}

#[test]
fn stop_after_pending_review_publication_restores_the_previous_review() {
    let f = Fixture::new();
    run_git(&f.repo, &["config", "core.sparseCheckout", "true"]).unwrap();
    assert!(f.store.begin_turn("session", f.cwd(), "previous").is_err());
    run_git(&f.repo, &["config", "core.sparseCheckout", "false"]).unwrap();
    let dir = f.store.session_dir("session");
    let path = dir.join("turn-review.json");
    let previous = std::fs::read(&path).unwrap();
    let result = cancellation::during(
        move || read_review(&dir).unwrap().unwrap().active.unwrap().id == "stopped",
        None,
        || f.store.begin_turn("session", f.cwd(), "stopped"),
    );
    assert_eq!(result, Err("Stopped".into()));
    assert_eq!(std::fs::read(path).unwrap(), previous);
}

#[test]
fn skip_finishing_after_the_before_snapshot_keeps_only_overlapping_reviews_shared() {
    for overlap in [false, true] {
        let f = Fixture::new();
        let other = Fixture::new();
        let skipped_root = if overlap { &f } else { &other };
        let CheckpointStart::Skipped(skip) = f
            .store
            .begin_turn_with_budget(
                "skip",
                skipped_root.cwd(),
                "skipped",
                Duration::ZERO,
                || false,
                Vec::new,
            )
            .unwrap()
        else {
            panic!("expected a skipped checkpoint")
        };
        skip.start_writing().unwrap();
        let before = f
            .repo
            .join(".git")
            .join(turn_ref("peer", "review", "before"));
        let edit = skipped_root.repo.join("a.txt");
        let release = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(15);
            while !before.exists() {
                assert!(Instant::now() < deadline, "missing peer baseline ref");
                std::thread::sleep(Duration::from_millis(10));
            }
            std::fs::write(&edit, "edit from the finished skip").unwrap();
            drop(skip);
        });
        f.store.begin_turn("peer", f.cwd(), "review").unwrap();
        release.join().unwrap();
        f.write("delete.txt", "peer edit");
        f.store
            .capture("peer", f.cwd(), &["delete.txt".into()])
            .unwrap();
        f.store.finish_turn("peer", f.cwd(), "review").unwrap();
        let review = read_review(&f.store.session_dir("peer")).unwrap().unwrap();
        assert_eq!(review.latest.unwrap().shared, overlap);
        if overlap {
            assert!(f.store.undo("peer", f.cwd(), None).is_err());
            assert_eq!(
                std::fs::read_to_string(f.repo.join("a.txt")).unwrap(),
                "edit from the finished skip"
            );
        } else {
            f.store.undo("peer", f.cwd(), None).unwrap();
        }
    }
}

#[test]
fn recorded_retry_error_replaces_the_old_skip_for_overlapping_peers() {
    let f = Fixture::new();
    let other = Fixture::new();
    let CheckpointStart::Skipped(skip) = f
        .store
        .begin_turn_with_budget(
            "session",
            f.cwd(),
            "skipped",
            Duration::ZERO,
            || false,
            Vec::new,
        )
        .unwrap()
    else {
        panic!("expected a skipped checkpoint")
    };
    drop(skip);
    run_git(&f.repo, &["config", "core.sparseCheckout", "true"]).unwrap();
    assert!(matches!(
        f.store
            .begin_turn_with_budget(
                "session",
                f.cwd(),
                "retry",
                Duration::from_secs(30),
                || false,
                Vec::new
            )
            .unwrap(),
        CheckpointStart::FinishAfterTurn
    ));
    let reopened = Store::new(f.store.root.clone());
    assert!(!reopened.skipped_path("session").exists());
    // Active reviews use the canonical checkout path (a verbatim path on Windows).
    let root = std::fs::canonicalize(&f.repo).unwrap();
    let other_root = std::fs::canonicalize(&other.repo).unwrap();
    assert!(reopened
        .active_turns(&root, "peer")
        .unwrap()
        .iter()
        .any(
            |(_, r)| r.as_ref().and_then(|r| r.active.as_ref()).is_some_and(
                |t| t.id == "retry" && t.error.as_deref().is_some_and(|e| e.contains("sparse"))
            )
        ));
    assert!(reopened
        .active_turns(&other_root, "peer")
        .unwrap()
        .is_empty());
}

#[test]
fn skipped_startup_refuses_unsafe_undo_overlap_or_a_marker_it_cannot_publish() {
    let f = Fixture::new();
    let other = Fixture::new();
    let start = |session: &str, cwd: &str, turn: &str| {
        f.store
            .begin_turn_with_budget(session, cwd, turn, Duration::ZERO, || false, Vec::new)
    };
    let _gate = f
        .store
        .gate
        .enter(&Scope::Global, CheckpointOperation::Capture)
        .unwrap();
    let reservation = f.store.reserve_undo(f.cwd()).unwrap();
    let nested = f.repo.join("nested");
    std::fs::create_dir(&nested).unwrap();
    assert!(start("same", nested.to_str().unwrap(), "conflict")
        .unwrap_err()
        .contains("Undo"));
    assert!(!f.store.skipped_path("same").exists());
    let CheckpointStart::Skipped(_independent) =
        start("other", other.cwd(), "independent").unwrap()
    else {
        panic!("expected a skipped checkpoint");
    };
    drop(reservation);
    std::fs::create_dir_all(f.store.skipped_path("broken")).unwrap();
    assert!(start("broken", f.cwd(), "cannot-record").is_err());
    assert!(
        f.store.reserve_undo(f.cwd()).is_ok(),
        "failed publication cannot own a running provider"
    );
    std::fs::remove_dir(f.store.skipped_path("broken")).unwrap();
    let CheckpointStart::Skipped(guard) = start("same", f.cwd(), "new").unwrap() else {
        panic!("expected a skipped checkpoint");
    };
    assert!(f.store.reserve_undo(f.cwd()).is_err());
    // A stale capture that observed another generation must leave the new
    // provider's undo protection in place.
    f.store.clear_skipped_if_current("same", "old").unwrap();
    assert_eq!(
        read_skipped(&f.store.skipped_path("same"))
            .unwrap()
            .unwrap()
            .turn,
        "new"
    );
    assert!(f.store.reserve_undo(f.cwd()).is_err());
    drop(guard);
    assert!(f.store.reserve_undo(f.cwd()).is_ok());
}

#[test]
fn stopped_skipped_claude_protects_peer_undo_until_its_terminal_frame() {
    use crate::provider::{self, Event, Kind, Request};
    use std::sync::atomic::{AtomicBool, Ordering};

    // The provider's warm process pool is app-wide.
    const CHILD: &str = "MONOPT_TEST_SKIPPED_CLAUDE";
    if std::env::var_os(CHILD).is_none() {
        let result = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "checkpoint::tests::stopped_skipped_claude_protects_peer_undo_until_its_terminal_frame", "--nocapture"])
            .env(CHILD, "1")
            .output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        return;
    }

    let f = Fixture::new();
    f.store.begin_turn("peer", f.cwd(), "edit").unwrap();
    f.write("a.txt", "peer's pending edit\n");
    f.store.finish_turn("peer", f.cwd(), "edit").unwrap();
    let reopened = Store::new(f.store.root.clone());
    let can_undo_from = |store: &Store| {
        store
            .status("peer", f.cwd())
            .unwrap()
            .files
            .iter()
            .any(|file| file.relative == "a.txt" && file.undoable)
    };
    let can_undo = || can_undo_from(&f.store);
    assert!(can_undo());
    assert!(can_undo_from(&reopened));

    let script = f.repo.join(".git/claude.py");
    std::fs::write(&script, r#"#!/usr/bin/env python3
import json, pathlib, sys, time
def send(frame): print(json.dumps(frame), flush=True)
for line in sys.stdin:
    frame = json.loads(line)
    if frame.get("request", {}).get("subtype") == "initialize":
        send({"type":"control_response","response":{"request_id":"native-init"}})
    elif frame.get("type") == "user":
        send({"type":"assistant","parent_tool_use_id":None,"message":{"id":"work","content":[{"type":"text","text":"working"}]}})
    elif frame.get("request", {}).get("subtype") == "interrupt":
        deadline = time.monotonic() + 25
        while not pathlib.Path(".git/release-claude").exists() and time.monotonic() < deadline:
            time.sleep(.01)
        pathlib.Path("b.txt").write_text("written while stopping")
        send({"type":"result","subtype":"success","num_turns":1})
"#).unwrap();
    #[cfg(unix)]
    let binary = {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
        script
    };
    #[cfg(windows)]
    let binary = {
        let path = f.repo.join(".git/claude.cmd");
        std::fs::write(&path, "@python -u \"%~dp0claude.py\"\r\n").unwrap();
        path
    };
    provider::configure_idle_agents(1);
    let cancel = Arc::new(AtomicBool::new(false));
    let stopped = cancel.clone();
    let CheckpointStart::Skipped(guard) = f
        .store
        .begin_turn_with_budget(
            "session",
            f.cwd(),
            "old",
            Duration::ZERO,
            move || stopped.load(Ordering::Relaxed),
            Vec::new,
        )
        .unwrap()
    else {
        panic!("expected a skipped checkpoint")
    };
    let request = Request {
        kind: Kind::Claude,
        binary,
        cwd: f.repo.clone(),
        prompt: "edit".into(),
        provider_id: Some("11111111-1111-4111-8111-111111111111".into()),
        model: None,
        settings: Default::default(),
    };
    let result =
        provider::run_with_checkpoint(request, cancel.clone(), None, Some(guard), |events| {
            if events.iter().any(|event| matches!(event, Event::Text(_))) {
                cancel.store(true, Ordering::Relaxed);
            }
            Ok(())
        });
    assert_eq!(result.unwrap_err(), "Stopped");
    assert!(!can_undo_from(&reopened));

    // Both a second skip and a fresh baseline may replace the old marker
    // while Claude is still able to edit. Neither may drop the old writer.
    let replacement = f
        .store
        .begin_turn_with_budget(
            "session",
            f.cwd(),
            "replacement",
            Duration::ZERO,
            || false,
            Vec::new,
        )
        .unwrap();
    assert!(matches!(replacement, CheckpointStart::Skipped(_)));
    drop(replacement);
    f.store.begin_turn("session", f.cwd(), "fresh").unwrap();
    f.store.finish_turn("session", f.cwd(), "fresh").unwrap();
    assert!(!can_undo());
    assert!(!can_undo_from(&reopened));
    assert!(reopened.undo("peer", f.cwd(), Some("a.txt")).is_err());
    assert!(f.store.undo("peer", f.cwd(), Some("a.txt")).is_err());
    assert_eq!(
        std::fs::read_to_string(f.repo.join("a.txt")).unwrap(),
        "peer's pending edit\n"
    );
    std::fs::write(f.repo.join(".git/release-claude"), b"").unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !can_undo() || !can_undo_from(&reopened) {
        assert!(
            Instant::now() < deadline,
            "the terminal frame must release peer Undo"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        std::fs::read_to_string(f.repo.join("b.txt")).unwrap(),
        "written while stopping"
    );
    f.store.undo("peer", f.cwd(), Some("a.txt")).unwrap();
    assert_eq!(
        std::fs::read_to_string(f.repo.join("a.txt")).unwrap(),
        "original\n"
    );
    provider::configure_idle_agents(0);
}

#[test]
fn stopped_skipped_preparation_cannot_claim_a_writer_after_undo_starts() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let f = Fixture::new();
    let stopped = Arc::new(AtomicBool::new(false));
    let cancel = stopped.clone();
    let CheckpointStart::Skipped(guard) = f
        .store
        .begin_turn_with_budget(
            "session",
            f.cwd(),
            "preparing",
            Duration::ZERO,
            move || cancel.load(Ordering::Relaxed),
            Vec::new,
        )
        .unwrap()
    else {
        panic!("expected a skipped checkpoint")
    };
    stopped.store(true, Ordering::Relaxed);
    let _undo = f.store.reserve_undo(f.cwd()).unwrap();
    assert_eq!(guard.start_writing().unwrap_err(), "Stopped");
}

/// Git invokes this test binary as a clean filter in an isolated repository.
/// Its file lock proves the descendant is gone after Stop, on Windows as well
/// as Unix. The deadline also lets a broken implementation unwind in CI.
#[test]
#[ignore = "launched as a Git clean filter by the checkpoint Stop regression"]
fn hold_checkpoint_filter() {
    let path = Path::new(".git/checkpoint-filter.lock");
    let file = std::fs::File::create(path).unwrap();
    file.lock().unwrap();
    std::fs::write(".git/checkpoint-filter-ready", b"ready").unwrap();
    std::thread::sleep(Duration::from_secs(30));
}

#[test]
fn stopping_a_blocked_git_checkpoint_releases_its_helper_and_gate_for_the_next_turn() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;

    let f = Fixture::new();
    let other = Fixture::new();
    let store = &f.store;
    store.begin_turn("peer", f.cwd(), "peer-turn").unwrap();
    let executable = path_to_js(&std::env::current_exe().unwrap());
    let executable = shlex::try_quote(&executable).unwrap();
    let filter = format!(
        "{executable} --exact checkpoint::tests::hold_checkpoint_filter --ignored --nocapture"
    );
    run_git(&f.repo, &["config", "filter.block.clean", &filter]).unwrap();
    run_git(&f.repo, &["config", "filter.block.required", "true"]).unwrap();
    f.write(".gitattributes", "a.txt filter=block\n");
    let stop = Arc::new(AtomicBool::new(false));
    std::thread::scope(|threads| {
        let flag = stop.clone();
        let cwd = f.cwd();
        let blocked = threads.spawn(move || {
            store.begin_turn_with_budget(
                "session",
                cwd,
                "blocked",
                Duration::from_secs(45),
                move || flag.load(Ordering::Relaxed),
                Vec::new,
            )
        });
        let deadline = Instant::now() + Duration::from_secs(15);
        while !f.repo.join(".git/checkpoint-filter-ready").is_file() {
            assert!(
                Instant::now() < deadline,
                "Git never entered the blocking filter"
            );
            std::thread::sleep(Duration::from_millis(20));
        }

        // B completes a real capture before A's Git filter releases.
        let (done, pending) = mpsc::channel();
        let other_cwd = other.cwd();
        threads.spawn(move || {
            done.send(store.begin_turn_with_budget(
                "other-live",
                other_cwd,
                "independent",
                Duration::from_secs(5),
                || false,
                Vec::new,
            ))
            .unwrap();
        });
        assert!(matches!(
            pending
                .recv_timeout(Duration::from_secs(6))
                .unwrap()
                .unwrap(),
            CheckpointStart::FinishAfterTurn
        ));
        assert_usable_baseline(store, "other-live", "independent");

        // Another session can cancel its own waiting checkpoint without
        // touching the worker that holds the gate.
        let waiting_stop = Arc::new(AtomicBool::new(false));
        let waiting_flag = waiting_stop.clone();
        let (entered, waiting) = mpsc::channel();
        let (done, result) = mpsc::channel();
        threads.spawn(move || {
            let outcome = store.exclusive_cancellable(
                CheckpointOperation::Capture,
                move || {
                    let _ = entered.send(());
                    waiting_flag.load(Ordering::Relaxed)
                },
                |_| -> Result<(), String> { panic!("the blocked checkpoint holds the gate") },
            );
            done.send(outcome).unwrap();
        });
        waiting.recv_timeout(Duration::from_secs(5)).unwrap();
        waiting_stop.store(true, Ordering::Relaxed);
        assert_eq!(
            result.recv_timeout(Duration::from_secs(5)).unwrap(),
            Err("Stopped".into())
        );

        let filter_lock = std::fs::OpenOptions::new()
            .write(true)
            .open(f.repo.join(".git/checkpoint-filter.lock"))
            .unwrap();
        assert!(matches!(
            filter_lock.try_lock(),
            Err(TryLockError::WouldBlock)
        ));
        let started = Instant::now();
        stop.store(true, Ordering::Relaxed);
        assert_eq!(blocked.join().unwrap().unwrap_err(), "Stopped");
        assert!(started.elapsed() < Duration::from_secs(10));
        filter_lock
            .try_lock()
            .expect("Stop must release the filter process's lock");
    });
    let peer = || {
        read_review(&store.session_dir("peer"))
            .unwrap()
            .unwrap()
            .active
            .unwrap()
    };
    assert!(
        !peer().shared,
        "a cancelled preparation never shared the checkout"
    );
    let retry = store
        .begin_turn_with_budget(
            "session",
            f.cwd(),
            "retry",
            Duration::from_secs(2),
            || false,
            Vec::new,
        )
        .unwrap();
    let CheckpointStart::Skipped(retry) = retry else {
        panic!("the unchanged, permanently blocked clean filter must not block the send");
    };
    assert!(
        peer().shared,
        "the skipped turn can now write in the peer's checkout"
    );
    let reopened = Store::new(store.root.clone());
    assert!(reopened
        .undo("session", f.cwd(), None)
        .unwrap_err()
        .contains("timed out"));
    assert!(reopened
        .keep("session", f.cwd(), None)
        .unwrap_err()
        .contains("timed out"));
    drop(retry);

    // Also bound a holder unrelated to this turn, which Stop cannot retire.
    store
        .begin_turn("other-peer", other.cwd(), "overlap")
        .unwrap();
    let other_skipped = {
        let _gate = store
            .gate
            .enter(&Scope::Global, CheckpointOperation::Capture)
            .unwrap();
        let CheckpointStart::Skipped(guard) = store
            .begin_turn_with_budget(
                "other",
                other.cwd(),
                "gate-timeout",
                Duration::from_millis(30),
                || false,
                Vec::new,
            )
            .unwrap()
        else {
            panic!("expected a skipped checkpoint")
        };
        guard
    };
    assert!(store
        .status("other", other.cwd())
        .unwrap_err()
        .contains("timed out"));
    let disk_peer = read_review(&store.session_dir("other-peer"))
        .unwrap()
        .unwrap();
    assert!(
        disk_peer.active.unwrap().shared,
        "a skipped baseline still overlaps this turn"
    );
    drop(other_skipped);
    // Once Git works again a fresh baseline removes the skip marker and both
    // projects can record complete, independent turns.
    std::fs::remove_file(f.repo.join(".gitattributes")).unwrap();
    for (session, cwd) in [("session", f.cwd()), ("other", other.cwd())] {
        assert!(matches!(
            store
                .begin_turn_with_budget(
                    session,
                    cwd,
                    "next",
                    Duration::from_secs(30),
                    || false,
                    Vec::new,
                )
                .unwrap(),
            CheckpointStart::FinishAfterTurn
        ));
        store.finish_turn(session, cwd, "next").unwrap();
        assert!(store.status(session, cwd).is_ok());
        let review = read_review(&store.session_dir(session)).unwrap().unwrap();
        let next = review.latest.unwrap();
        assert!(next.before.is_some() && next.after.is_some());
        assert!(next.error.is_none());
    }
}

#[cfg(unix)]
#[test]
fn retained_index_does_not_reuse_a_clean_filter_result() {
    let f = Fixture::new();
    f.write(".gitattributes", "filtered.txt filter=checkpoint-fixture\n");
    f.write("filtered.txt", "original\n");
    std::fs::File::open(f.repo.join("filtered.txt"))
        .unwrap()
        .set_times(
            std::fs::FileTimes::new()
                .set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1_000_000_000)),
        )
        .unwrap();
    let indexes = f.store.index_dir().unwrap();
    let take = |label: &str, filter: &str| {
        run_git(
            &f.repo,
            &["config", "filter.checkpoint-fixture.clean", filter],
        )
        .unwrap();
        let snapshot =
            capture_workspace(&f.repo, &f.repo, &format!("refs/test/{label}"), &indexes).unwrap();
        run_git(&f.repo, &["show", &format!("{snapshot}:filtered.txt")]).unwrap()
    };
    assert_eq!(take("first", "sed s/original/first/"), b"first\n");
    assert_eq!(take("second", "sed s/original/second/"), b"second\n");
}

#[test]
fn nested_snapshots_exclude_workspace_edits_outside_the_scope() {
    let f = Fixture::new();
    f.write("nested/inside.txt", "inside\n");
    f.write("a.txt", "previous whole-worktree edit\n");
    let indexes = f.store.index_dir().unwrap();
    capture_workspace(&f.repo, &f.repo, "refs/test/whole", &indexes).unwrap();
    let nested = capture_workspace(
        &f.repo.join("nested"),
        &f.repo,
        "refs/test/nested",
        &indexes,
    )
    .unwrap();
    assert_eq!(
        run_git(&f.repo, &["show", &format!("{nested}:a.txt")]).unwrap(),
        b"original\n"
    );
}

#[test]
fn unused_global_filters_and_overridden_autocrlf_allow_a_private_index() {
    assert!(!needs_fresh_index(
        b"filter.lfs.clean\ngit-lfs clean -- %f\0core.autocrlf\ntrue\0core.autocrlf\nfalse\0",
    ));
    assert!(needs_fresh_index(
        b"core.autocrlf\nfalse\0core.autocrlf\ninput\0",
    ));
}

#[test]
fn changed_attributes_recheck_unchanged_line_endings() {
    let f = Fixture::new();
    f.write("line-endings.txt", "one\r\ntwo\r\n");
    set_past_mtime(&f.repo.join("line-endings.txt"));
    let indexes = f.store.index_dir().unwrap();
    let take = |label: &str| {
        let snapshot =
            capture_workspace(&f.repo, &f.repo, &format!("refs/test/{label}"), &indexes).unwrap();
        run_git(&f.repo, &["show", &format!("{snapshot}:line-endings.txt")]).unwrap()
    };
    assert_eq!(take("raw"), b"one\r\ntwo\r\n");
    f.write(".gitattributes", "line-endings.txt text eol=lf\n");
    assert_eq!(take("normalised"), b"one\ntwo\n");
    std::fs::remove_file(f.repo.join(".gitattributes")).unwrap();
    assert_eq!(take("raw-again"), b"one\r\ntwo\r\n");
}

#[test]
fn checkpoint_keeps_the_new_spelling_of_an_untracked_path() {
    let f = Fixture::new();
    run_git(&f.repo, &["config", "core.ignorecase", "true"]).unwrap();
    f.write("Draft/Note.txt", "untracked\n");
    let indexes = f.store.index_dir().unwrap();
    capture_workspace(&f.repo, &f.repo, "refs/test/initial", &indexes).unwrap();
    std::fs::rename(f.repo.join("Draft"), f.repo.join("tmp-folder")).unwrap();
    std::fs::rename(f.repo.join("tmp-folder"), f.repo.join("draft")).unwrap();
    let snapshot = capture_workspace(&f.repo, &f.repo, "refs/test/renamed", &indexes).unwrap();
    let paths = run_git(&f.repo, &["ls-tree", "-r", "-z", "--name-only", &snapshot]).unwrap();
    assert!(nul_records(&paths).any(|path| path == b"draft/Note.txt"));
    assert!(!nul_records(&paths).any(|path| path == b"Draft/Note.txt"));
}

#[test]
fn a_cache_only_gitlink_can_return_to_an_ordinary_directory() {
    let f = Fixture::new();
    f.write("embedded/file.txt", "nested content\n");
    let embedded = f.repo.join("embedded");
    run_git(&embedded, &["init"]).unwrap();
    run_git(&embedded, &["add", "."]).unwrap();
    run_git(
        &embedded,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-m",
            "initial",
        ],
    )
    .unwrap();
    let indexes = f.store.index_dir().unwrap();
    capture_workspace(&f.repo, &f.repo, "refs/test/embedded", &indexes).unwrap();
    std::fs::rename(embedded.join(".git"), f.dir.join("embedded-git")).unwrap();
    let snapshot = capture_workspace(&f.repo, &f.repo, "refs/test/ordinary", &indexes).unwrap();
    assert_eq!(
        run_git(&f.repo, &["show", &format!("{snapshot}:embedded/file.txt")]).unwrap(),
        b"nested content\n"
    );
}

#[test]
fn interrupted_capture_rotates_before_an_orphan_git_process_opens_its_lock() {
    let f = Fixture::new();
    let indexes = f.store.index_dir().unwrap();
    capture_workspace(&f.repo, &f.repo, "refs/test/old", &indexes).unwrap();
    let key = index_key(&f.repo);
    let previous = index_generation(&indexes, &key).unwrap();
    let active = indexes.join(format!("{key}.active"));
    std::fs::write(&active, []).unwrap();
    capture_workspace(&f.repo, &f.repo, "refs/test/new", &indexes).unwrap();
    assert_eq!(index_generation(&indexes, &key).unwrap(), previous + 1);
    assert!(!active.exists());
}

#[test]
#[ignore = "checkpoint performance fixture"]
fn compare_warm_and_fresh_workspace_snapshots() {
    let f = Fixture::new();
    let contents = vec![b'x'; 4 * 1024 * 1024];
    for file in 0..16 {
        let path = f.repo.join(format!("data-{file}"));
        std::fs::write(&path, &contents).unwrap();
        set_past_mtime(&path);
    }
    let indexes = f.store.index_dir().unwrap();
    capture_workspace(&f.repo, &f.repo, "refs/test/prime", &indexes).unwrap();
    let measure = |capture: &mut dyn FnMut() -> Result<String, String>| {
        let started = Instant::now();
        let commit = (0..3).map(|_| capture().unwrap()).last().unwrap();
        (
            started.elapsed(),
            run_git(&f.repo, &["rev-parse", &format!("{commit}^{{tree}}")]).unwrap(),
        )
    };
    let (fresh, expected) =
        measure(&mut || capture_fresh(&f.repo, &f.repo, "refs/test/fresh", Some("HEAD")));
    let (warm, actual) =
        measure(&mut || capture_workspace(&f.repo, &f.repo, "refs/test/warm", &indexes));
    assert_eq!(actual, expected);
    eprintln!("Three captures of 64 MiB: fresh {fresh:?}, warm {warm:?}");
}

#[test]
fn records_shell_changes_and_preserves_the_index_head_and_saved_result() {
    let f = Fixture::new();
    f.write("a.txt", "user change\n");
    f.write("user.txt", "existing untracked work\n");
    run_git(&f.repo, &["add", "a.txt"]).unwrap();
    let index = std::fs::read(f.repo.join(".git/index")).unwrap();
    let head = run_git(&f.repo, &["rev-parse", "HEAD"]).unwrap();
    f.store.begin_turn("session", f.cwd(), "first").unwrap();
    // No structured edit events: the actual file state is authoritative.
    f.write("a.txt", "user change\nagent change\n");
    f.write("new.txt", "one\ntwo\n");
    std::fs::remove_file(f.repo.join("delete.txt")).unwrap();
    f.store.finish_turn("session", f.cwd(), "first").unwrap();
    let status = f.store.status("session", f.cwd()).unwrap();
    assert_eq!(
        status
            .files
            .iter()
            .map(|file| file.relative.as_str())
            .collect::<Vec<_>>(),
        ["a.txt", "delete.txt", "new.txt"]
    );
    assert_eq!(
        (status.files[0].additions, status.files[0].deletions),
        (1, 0)
    );
    assert!(status.files.iter().all(|file| file.exact && file.undoable));
    assert_eq!(std::fs::read(f.repo.join(".git/index")).unwrap(), index);
    assert_eq!(run_git(&f.repo, &["rev-parse", "HEAD"]).unwrap(), head);

    f.write("a.txt", "a later editor change\n");
    // Reopening the store proves the review survives a restart and never reads
    // later contents as though they were this turn's result.
    let reopened = Store::new(f.dir.join("checkpoints"));
    let diff = reopened.file_diff("session", f.cwd(), "a.txt").unwrap();
    assert_eq!(diff.original, "user change\n");
    assert_eq!(diff.current, "user change\nagent change\n");
    let status = reopened.status("session", f.cwd()).unwrap();
    assert!(status.files[0].exact);
    assert!(!status.files[0].undoable);
    assert!(reopened.undo("session", f.cwd(), None).is_err());
    assert!(f.repo.join("new.txt").exists());
    assert!(!f.repo.join("delete.txt").exists());
}

#[test]
fn pending_work_carries_into_later_turns_until_kept_undone_or_committed() {
    let f = Fixture::new();
    f.store.begin_turn("session", f.cwd(), "first").unwrap();
    f.write("a.txt", "original\nfirst turn\n");
    f.write("new.txt", "created\n");
    f.store.finish_turn("session", f.cwd(), "first").unwrap();
    f.store.begin_turn("session", f.cwd(), "second").unwrap();
    f.write("a.txt", "first turn\nsecond turn\n");
    f.store.finish_turn("session", f.cwd(), "second").unwrap();
    // A turn without edits still shows the session's work.
    f.store.begin_turn("session", f.cwd(), "third").unwrap();
    f.store.finish_turn("session", f.cwd(), "third").unwrap();
    let status = f.store.status("session", f.cwd()).unwrap();
    assert_eq!(
        status
            .files
            .iter()
            .map(|file| (file.relative.as_str(), file.additions, file.deletions))
            .collect::<Vec<_>>(),
        [("a.txt", 2, 1), ("new.txt", 1, 0)]
    );
    let diff = f.store.file_diff("session", f.cwd(), "a.txt").unwrap();
    assert_eq!(diff.original, "original\n");
    assert_eq!(diff.current, "first turn\nsecond turn\n");
    assert!(status.files.iter().all(|file| file.undoable));

    // Undo reverts the whole session, including files from earlier turns.
    f.store.undo("session", f.cwd(), None).unwrap();
    assert_eq!(
        std::fs::read_to_string(f.repo.join("a.txt")).unwrap(),
        "original\n"
    );
    assert!(!f.repo.join("new.txt").exists());
    assert!(f.store.status("session", f.cwd()).unwrap().files.is_empty());
    assert!(f.dir.join("checkpoints/session/turns/first.json").exists());
}

#[test]
fn files_discarded_outside_the_app_leave_the_review_for_good() {
    let f = Fixture::new();
    f.store.begin_turn("session", f.cwd(), "first").unwrap();
    f.write("a.txt", "agent\n");
    f.write("new.txt", "created\n");
    std::fs::remove_file(f.repo.join("delete.txt")).unwrap();
    f.store.finish_turn("session", f.cwd(), "first").unwrap();
    assert_eq!(f.store.status("session", f.cwd()).unwrap().files.len(), 3);
    // The Git panel's Discard: restore tracked files, remove the new one.
    run_git(&f.repo, &["checkout", "--", "a.txt", "delete.txt"]).unwrap();
    std::fs::remove_file(f.repo.join("new.txt")).unwrap();
    assert!(f.store.status("session", f.cwd()).unwrap().files.is_empty());
    // A later edit outside a turn does not bring the old diff back.
    f.write("a.txt", "agent\n");
    assert!(f.store.status("session", f.cwd()).unwrap().files.is_empty());
}

#[test]
fn discarding_one_file_keeps_the_others_pending() {
    let f = Fixture::new();
    f.store.begin_turn("session", f.cwd(), "first").unwrap();
    f.write("a.txt", "agent\n");
    f.write("b.txt", "agent b\n");
    f.store.finish_turn("session", f.cwd(), "first").unwrap();
    run_git(&f.repo, &["checkout", "--", "a.txt"]).unwrap();
    let status = f.store.status("session", f.cwd()).unwrap();
    assert_eq!(
        status
            .files
            .iter()
            .map(|f| f.relative.as_str())
            .collect::<Vec<_>>(),
        ["b.txt"]
    );
}

#[test]
fn kept_committed_and_untouched_files_start_each_turn_fresh() {
    let f = Fixture::new();
    f.store.begin_turn("session", f.cwd(), "first").unwrap();
    f.write("a.txt", "agent\n");
    f.write("b.txt", "agent b\n");
    f.write("c.txt", "agent c\n");
    f.store.finish_turn("session", f.cwd(), "first").unwrap();
    f.store.keep("session", f.cwd(), Some("b.txt")).unwrap();
    run_git(&f.repo, &["add", "c.txt"]).unwrap();
    run_git(&f.repo, &["commit", "-m", "c"]).unwrap();
    f.write("user.txt", "edited between turns\n");
    f.store.begin_turn("session", f.cwd(), "second").unwrap();
    f.write("b.txt", "agent b\nagain\n");
    f.store.finish_turn("session", f.cwd(), "second").unwrap();
    let status = f.store.status("session", f.cwd()).unwrap();
    assert_eq!(
        status
            .files
            .iter()
            .map(|file| (file.relative.as_str(), file.additions, file.deletions))
            .collect::<Vec<_>>(),
        // a.txt carries over; b.txt was kept, so only its new line counts;
        // the commit took c.txt and nobody's turn wrote user.txt.
        [("a.txt", 1, 1), ("b.txt", 1, 0)]
    );
}

#[test]
fn continuing_an_unfinished_turn_preserves_its_baseline_and_edit_evidence() {
    let f = Fixture::new();
    f.store.begin_turn("session", f.cwd(), "first").unwrap();
    f.store.begin_turn("other", f.cwd(), "other").unwrap();
    f.write("a.txt", "session edit\n");
    f.store
        .capture("session", f.cwd(), &["a.txt".into()])
        .unwrap();
    f.write("foreign.txt", "other session\n");
    // The UI reloads before it can finish the first checkpoint, then continues.
    let reopened = Store::new(f.dir.join("checkpoints"));
    reopened.begin_turn("session", f.cwd(), "continue").unwrap();
    reopened
        .finish_turn("session", f.cwd(), "continue")
        .unwrap();
    let status = reopened.status("session", f.cwd()).unwrap();
    assert_eq!(status.files.len(), 1);
    assert_eq!(status.files[0].relative, "a.txt");
    assert!(!status.files[0].undoable);
    let diff = reopened.file_diff("session", f.cwd(), "a.txt").unwrap();
    assert_eq!(diff.original, "original\n");
    assert_eq!(diff.current, "session edit\n");
}

#[test]
fn recovers_edits_when_an_older_version_replaced_an_unfinished_baseline() {
    for committed in [false, true] {
        let f = Fixture::new();
        f.store.begin_turn("session", f.cwd(), "first").unwrap();
        f.write("a.txt", "session edit\n");
        f.write("foreign.txt", "other session\n");
        // Simulate the old Continue path losing the active metadata, but
        // leaving its original Git-backed baseline reference intact.
        let mut review = read_review(&f.store.session_dir("session"))
            .unwrap()
            .unwrap();
        review.active = None;
        write_review(&f.store.session_dir("session"), &review).unwrap();
        if committed {
            run_git(&f.repo, &["add", "a.txt"]).unwrap();
            run_git(&f.repo, &["commit", "-m", "accept edit"]).unwrap();
        }
        f.store.begin_turn("session", f.cwd(), "continue").unwrap();
        f.store.finish_turn("session", f.cwd(), "continue").unwrap();
        assert!(f.store.status("session", f.cwd()).unwrap().files.is_empty());
        f.store
            .recover_orphaned_turn("session", f.cwd(), &["removed-fixture.txt".into()])
            .unwrap();
        assert!(f.store.status("session", f.cwd()).unwrap().files.is_empty());
        f.store
            .recover_orphaned_turn("session", f.cwd(), &["a.txt".into()])
            .unwrap();
        let reopened = Store::new(f.dir.join("checkpoints"));
        let status = reopened.status("session", f.cwd()).unwrap();
        if committed {
            assert!(status.files.is_empty());
        } else {
            assert_eq!(status.files.len(), 1);
            assert_eq!(status.files[0].relative, "a.txt");
            assert!(!status.files[0].undoable);
            let diff = reopened.file_diff("session", f.cwd(), "a.txt").unwrap();
            assert_eq!(diff.original, "original\n");
            assert_eq!(diff.current, "session edit\n");
        }
    }
}

#[test]
fn overlapping_turns_keep_exact_diffs_but_cannot_restore_shared_work() {
    let f = Fixture::new();
    f.write("a.txt", "top\n\nbottom\n");
    f.store.begin_turn("a", f.cwd(), "first").unwrap();
    f.store.begin_turn("b", f.cwd(), "second").unwrap();
    f.write("a.txt", "top edited by a\n\nbottom edited by b\n");
    for id in ["a", "b"] {
        f.store.capture(id, f.cwd(), &["a.txt".into()]).unwrap();
    }
    f.store.finish_turn("a", f.cwd(), "first").unwrap();
    f.store.finish_turn("b", f.cwd(), "second").unwrap();
    for id in ["a", "b"] {
        let status = f.store.status(id, f.cwd()).unwrap();
        assert_eq!(
            (status.files[0].additions, status.files[0].deletions),
            (2, 2)
        );
        assert!(status.files[0].exact);
        assert!(!status.files[0].undoable);
        assert!(f.store.undo(id, f.cwd(), None).is_err());
        assert_eq!(
            f.store.file_diff(id, f.cwd(), "a.txt").unwrap().current,
            "top edited by a\n\nbottom edited by b\n"
        );
    }
}

#[test]
fn abandoned_turns_from_exited_processes_do_not_share_later_turns() {
    let f = Fixture::new();
    f.store.begin_turn("crashed", f.cwd(), "first").unwrap();
    f.store.begin_turn("legacy", f.cwd(), "second").unwrap();
    let crashed = f.store.session_dir("crashed");
    let mut review = read_review(&crashed).unwrap().unwrap();
    review
        .active
        .as_mut()
        .unwrap()
        .owner
        .as_mut()
        .unwrap()
        .launch = "exited".into();
    write_review(&crashed, &review).unwrap();
    let legacy = f.store.session_dir("legacy");
    let mut review = read_review(&legacy).unwrap().unwrap();
    review.active.as_mut().unwrap().owner = None;
    write_review(&legacy, &review).unwrap();

    f.store.begin_turn("live", f.cwd(), "third").unwrap();
    f.write("a.txt", "edited from the shell\n");
    f.store.finish_turn("live", f.cwd(), "third").unwrap();
    let status = f.store.status("live", f.cwd()).unwrap();
    assert_eq!(status.files.len(), 1);
    assert_eq!(status.files[0].relative, "a.txt");
    assert!(status.files[0].undoable);
}

#[test]
fn shared_turns_only_review_files_with_their_own_successful_edit_events() {
    let f = Fixture::new();
    f.store.begin_turn("reader", f.cwd(), "first").unwrap();
    f.store.begin_turn("writer", f.cwd(), "second").unwrap();
    f.write("a.txt", "edited by the writer\n");
    f.store
        .capture("writer", f.cwd(), &["a.txt".into()])
        .unwrap();
    // The reader's temporary test fixture is removed before it finishes.
    f.write("temporary.txt", "temporary test\n");
    f.store
        .capture("reader", f.cwd(), &["temporary.txt".into()])
        .unwrap();
    std::fs::remove_file(f.repo.join("temporary.txt")).unwrap();
    f.store.finish_turn("reader", f.cwd(), "first").unwrap();
    f.store.finish_turn("writer", f.cwd(), "second").unwrap();

    let reopened = Store::new(f.dir.join("checkpoints"));
    assert!(reopened.status("reader", f.cwd()).unwrap().files.is_empty());
    let status = reopened.status("writer", f.cwd()).unwrap();
    assert_eq!(status.files.len(), 1);
    assert_eq!(status.files[0].relative, "a.txt");
    assert!(!status.files[0].undoable);
    // The complete workspace recording is retained separately from attribution.
    assert_eq!(
        reopened
            .file_diff("reader", f.cwd(), "a.txt")
            .unwrap()
            .current,
        "edited by the writer\n"
    );
}

#[test]
fn shared_turns_with_different_edits_do_not_claim_each_others_files() {
    let f = Fixture::new();
    f.store.begin_turn("a", f.cwd(), "first").unwrap();
    f.store.begin_turn("b", f.cwd(), "second").unwrap();
    f.write("a.txt", "edited by a\n");
    // Windows strips trailing spaces from file names, so only the leading
    // space can be exercised there.
    let literal = if cfg!(windows) {
        " literal name .txt"
    } else {
        " literal name .txt "
    };
    f.write(literal, "edited by b\n");
    f.store.capture("a", f.cwd(), &["a.txt".into()]).unwrap();
    f.store
        .capture(
            "b",
            f.cwd(),
            &[f.repo.join(literal).to_string_lossy().into()],
        )
        .unwrap();
    f.store.finish_turn("a", f.cwd(), "first").unwrap();
    f.store.finish_turn("b", f.cwd(), "second").unwrap();
    for (id, relative) in [("a", "a.txt"), ("b", literal)] {
        let status = f.store.status(id, f.cwd()).unwrap();
        assert_eq!(status.files.len(), 1);
        assert_eq!(status.files[0].relative, relative);
    }
}

#[test]
fn old_shared_recordings_without_edit_evidence_do_not_claim_workspace_changes() {
    let f = Fixture::new();
    f.store.begin_turn("reader", f.cwd(), "first").unwrap();
    f.store.begin_turn("writer", f.cwd(), "second").unwrap();
    f.write("a.txt", "foreign change\n");
    f.store.finish_turn("reader", f.cwd(), "first").unwrap();
    let path = f.dir.join("checkpoints/reader/turn-review.json");
    let mut review: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    review["latest"].as_object_mut().unwrap().remove("edited");
    std::fs::write(path, serde_json::to_vec(&review).unwrap()).unwrap();
    let reopened = Store::new(f.dir.join("checkpoints"));
    assert!(reopened.status("reader", f.cwd()).unwrap().files.is_empty());
}

#[test]
fn nested_turns_share_work_but_sibling_path_prefixes_do_not() {
    let f = Fixture::new();
    f.write("nested/a.txt", "child baseline\n");
    f.write("nested-other/a.txt", "sibling baseline\n");
    let child = f.repo.join("nested");
    let sibling = f.repo.join("nested-other");
    let child_cwd = child.to_str().unwrap();
    let sibling_cwd = sibling.to_str().unwrap();

    f.store.begin_turn("child", child_cwd, "first").unwrap();
    f.store.begin_turn("sibling", sibling_cwd, "first").unwrap();
    f.write("nested/a.txt", "independent child change\n");
    f.store.finish_turn("child", child_cwd, "first").unwrap();
    let status = f.store.status("child", child_cwd).unwrap();
    assert_eq!(status.files.len(), 1);
    assert!(status.files[0].undoable);
    f.store
        .finish_turn("sibling", sibling_cwd, "first")
        .unwrap();

    f.store.begin_turn("parent", f.cwd(), "second").unwrap();
    f.store.begin_turn("child", child_cwd, "second").unwrap();
    f.write("nested/a.txt", "shared parent and child change\n");
    f.store
        .capture("parent", f.cwd(), &["nested/a.txt".into()])
        .unwrap();
    f.store
        .capture("child", child_cwd, &["a.txt".into()])
        .unwrap();
    f.store.finish_turn("parent", f.cwd(), "second").unwrap();
    f.store.finish_turn("child", child_cwd, "second").unwrap();
    for (id, cwd) in [("parent", f.cwd()), ("child", child_cwd)] {
        let status = f.store.status(id, cwd).unwrap();
        assert_eq!(status.files.len(), 1);
        assert!(status.files[0].exact);
        assert!(!status.files[0].undoable);
        assert!(f.store.undo(id, cwd, None).is_err());
    }
}

#[test]
fn undo_restores_only_recorded_files_and_keep_retains_history() {
    let f = Fixture::new();
    f.write("user.txt", "user baseline\n");
    f.store.begin_turn("session", f.cwd(), "first").unwrap();
    f.write("a.txt", "agent\n");
    f.write("user.txt", "user baseline\nagent addition\n");
    f.write("new.txt", "created\n");
    std::fs::remove_file(f.repo.join("delete.txt")).unwrap();
    f.store.finish_turn("session", f.cwd(), "first").unwrap();
    f.write("unrelated.txt", "later work\n");
    let index = std::fs::read(f.repo.join(".git/index")).unwrap();
    f.store.keep("session", f.cwd(), Some("a.txt")).unwrap();
    f.store.undo("session", f.cwd(), None).unwrap();
    assert_eq!(
        std::fs::read_to_string(f.repo.join("a.txt")).unwrap(),
        "agent\n"
    );
    assert_eq!(
        std::fs::read_to_string(f.repo.join("user.txt")).unwrap(),
        "user baseline\n"
    );
    assert_eq!(
        std::fs::read_to_string(f.repo.join("delete.txt")).unwrap(),
        "remove me\n"
    );
    assert!(f.repo.join("unrelated.txt").exists());
    assert!(!f.repo.join("new.txt").exists());
    assert!(f.store.status("session", f.cwd()).unwrap().files.is_empty());
    assert_eq!(std::fs::read(f.repo.join(".git/index")).unwrap(), index);
    assert!(f.dir.join("checkpoints/session/turns/first.json").exists());
    f.store.forget("session").unwrap();
    assert!(run_git(
        &f.repo,
        &["for-each-ref", "refs/monocode/checkpoints/session/"]
    )
    .unwrap()
    .is_empty());
}

#[test]
fn failures_and_incomplete_turns_never_fall_back_to_the_previous_result() {
    let f = Fixture::new();
    f.store.begin_turn("session", f.cwd(), "first").unwrap();
    f.write("a.txt", "first\n");
    f.store.finish_turn("session", f.cwd(), "first").unwrap();
    f.store.begin_turn("session", f.cwd(), "second").unwrap();
    assert!(f
        .store
        .status("session", f.cwd())
        .unwrap_err()
        .contains("without a final"));
    // Stale completion from a cancelled turn must not settle a newer turn.
    f.store.finish_turn("session", f.cwd(), "first").unwrap();
    assert!(f.store.status("session", f.cwd()).is_err());
    run_git(&f.repo, &["config", "core.sparseCheckout", "true"]).unwrap();
    assert!(f.store.finish_turn("session", f.cwd(), "second").is_err());
    assert!(f
        .store
        .status("session", f.cwd())
        .unwrap_err()
        .contains("sparse"));
    run_git(&f.repo, &["config", "core.sparseCheckout", "false"]).unwrap();
    f.store.begin_turn("session", f.cwd(), "third").unwrap();
    f.store.finish_turn("session", f.cwd(), "third").unwrap();
    assert!(f.store.status("session", f.cwd()).unwrap().files.is_empty());
}

#[test]
fn records_empty_binary_and_unusual_paths_without_the_old_file_limit() {
    let f = Fixture::new();
    f.write(".gitignore", "ignored/\n");
    f.store.begin_turn("session", f.cwd(), "first").unwrap();
    f.write("ignored/file.txt", "ignored\n");
    for index in 0..501 {
        f.write(&format!("new/{index}.txt"), "");
    }
    f.write("binary.bin", "\0binary");
    let path = if cfg!(windows) {
        "café name.txt"
    } else {
        "café\tname\n.txt"
    };
    f.write(path, "new\n");
    f.store.finish_turn("session", f.cwd(), "first").unwrap();
    let status = f.store.status("session", f.cwd()).unwrap();
    assert_eq!(status.files.len(), 503);
    assert!(status
        .files
        .iter()
        .any(|file| file.relative == path && file.additions == 1));
    assert!(
        f.store
            .file_diff("session", f.cwd(), "binary.bin")
            .unwrap()
            .binary
    );
    assert_eq!(
        f.store.file_diff("session", f.cwd(), path).unwrap().current,
        "new\n"
    );
}

#[test]
fn commits_during_the_turn_clear_review_but_preserve_the_recorded_diff() {
    let f = Fixture::new();
    f.store.begin_turn("session", f.cwd(), "first").unwrap();
    f.write("a.txt", "committed during the turn\n");
    run_git(&f.repo, &["add", "."]).unwrap();
    run_git(&f.repo, &["commit", "-m", "agent changes"]).unwrap();
    f.store.finish_turn("session", f.cwd(), "first").unwrap();
    assert!(run_git(&f.repo, &["status", "--porcelain"])
        .unwrap()
        .is_empty());
    assert!(f.store.status("session", f.cwd()).unwrap().files.is_empty());
    let diff = f.store.file_diff("session", f.cwd(), "a.txt").unwrap();
    assert_eq!(diff.original, "original\n");
    assert_eq!(diff.current, "committed during the turn\n");
}

#[test]
fn commits_after_the_turn_clear_modified_created_and_deleted_files() {
    let f = Fixture::new();
    f.store.begin_turn("session", f.cwd(), "first").unwrap();
    f.write("a.txt", "agent change\n");
    f.write("new.txt", "new file\n");
    std::fs::remove_file(f.repo.join("delete.txt")).unwrap();
    f.store.finish_turn("session", f.cwd(), "first").unwrap();
    assert_eq!(f.store.status("session", f.cwd()).unwrap().files.len(), 3);

    // The commit can include further edits made after the recorded turn.
    f.write("a.txt", "agent change\nuser addition\n");
    run_git(&f.repo, &["add", "-A"]).unwrap();
    run_git(&f.repo, &["commit", "-m", "accept changes"]).unwrap();
    assert!(f.store.status("session", f.cwd()).unwrap().files.is_empty());
    assert_eq!(
        f.store
            .file_diff("session", f.cwd(), "a.txt")
            .unwrap()
            .current,
        "agent change\n"
    );
    assert!(f.dir.join("checkpoints/session/turns/first.json").exists());
}

#[test]
fn unrelated_and_partial_commits_preserve_pending_files_and_exact_counts() {
    let f = Fixture::new();
    f.store.begin_turn("session", f.cwd(), "first").unwrap();
    f.write("a.txt", "agent change\n");
    f.write("new.txt", "new file\n");
    f.store.finish_turn("session", f.cwd(), "first").unwrap();

    f.write("unrelated.txt", "other work\n");
    run_git(&f.repo, &["add", "unrelated.txt"]).unwrap();
    run_git(&f.repo, &["commit", "-m", "unrelated work"]).unwrap();
    assert_eq!(f.store.status("session", f.cwd()).unwrap().files.len(), 2);

    run_git(&f.repo, &["add", "a.txt"]).unwrap();
    run_git(&f.repo, &["commit", "-m", "accept one file"]).unwrap();
    let status = f.store.status("session", f.cwd()).unwrap();
    assert_eq!(status.files.len(), 1);
    assert_eq!(status.files[0].relative, "new.txt");
    assert_eq!(
        (status.files[0].additions, status.files[0].deletions),
        (1, 0)
    );
    assert!(status.files[0].exact);
    assert!(!status.files[0].undoable);
}

#[test]
fn committing_only_part_of_a_files_changes_keeps_it_pending() {
    let f = Fixture::new();
    f.store.begin_turn("session", f.cwd(), "first").unwrap();
    f.write("a.txt", "first change\nsecond change\n");
    f.store.finish_turn("session", f.cwd(), "first").unwrap();
    f.write("a.txt", "first change\n");
    run_git(&f.repo, &["add", "a.txt"]).unwrap();
    run_git(&f.repo, &["commit", "-m", "accept part of the file"]).unwrap();
    f.write("a.txt", "first change\nsecond change\n");
    let status = f.store.status("session", f.cwd()).unwrap();
    assert_eq!(status.files.len(), 1);
    assert_eq!(status.files[0].relative, "a.txt");
    assert_eq!(
        (status.files[0].additions, status.files[0].deletions),
        (2, 1)
    );
}

#[test]
fn committed_results_do_not_reappear_after_later_edits_or_restarts() {
    let f = Fixture::new();
    f.store.begin_turn("session", f.cwd(), "first").unwrap();
    f.write("a.txt", "agent change\n");
    f.store.finish_turn("session", f.cwd(), "first").unwrap();
    run_git(&f.repo, &["add", "a.txt"]).unwrap();
    run_git(&f.repo, &["commit", "-m", "accept changes"]).unwrap();
    // A later edit must not keep the already committed turn's card alive.
    f.write("a.txt", "later editor change\n");
    assert!(f.store.status("session", f.cwd()).unwrap().files.is_empty());

    run_git(&f.repo, &["add", "a.txt"]).unwrap();
    run_git(&f.repo, &["commit", "-m", "later work"]).unwrap();
    f.write("a.txt", "another editor change\n");
    let reopened = Store::new(f.dir.join("checkpoints"));
    assert!(reopened
        .status("session", f.cwd())
        .unwrap()
        .files
        .is_empty());
    assert_eq!(
        reopened
            .file_diff("session", f.cwd(), "a.txt")
            .unwrap()
            .current,
        "agent change\n"
    );
}

#[test]
fn presentation_status_never_writes_the_recording_index_head_or_dirty_files() {
    let f = Fixture::new();
    f.store.begin_turn("session", f.cwd(), "first").unwrap();
    f.write("a.txt", "agent change\n");
    f.store.finish_turn("session", f.cwd(), "first").unwrap();
    assert_eq!(
        f.store
            .status_readonly("session", f.cwd())
            .unwrap()
            .files
            .len(),
        1
    );
    run_git(&f.repo, &["add", "a.txt"]).unwrap();
    run_git(&f.repo, &["commit", "-m", "accept changes"]).unwrap();
    f.write("a.txt", "later user edit\n");
    f.write("user.txt", "untracked user work\n");
    let review = f.store.session_dir("session").join("turn-review.json");
    let recording = std::fs::read(&review).unwrap();
    let index = std::fs::read(f.repo.join(".git/index")).unwrap();
    let head = run_git(&f.repo, &["rev-parse", "HEAD"]).unwrap();
    assert!(f
        .store
        .status_readonly("session", f.cwd())
        .unwrap()
        .files
        .is_empty());
    assert_eq!(std::fs::read(&review).unwrap(), recording);
    assert_eq!(std::fs::read(f.repo.join(".git/index")).unwrap(), index);
    assert_eq!(run_git(&f.repo, &["rev-parse", "HEAD"]).unwrap(), head);
    assert_eq!(
        std::fs::read_to_string(f.repo.join("a.txt")).unwrap(),
        "later user edit\n"
    );
    assert_eq!(
        std::fs::read_to_string(f.repo.join("user.txt")).unwrap(),
        "untracked user work\n"
    );
    // The ordinary review read still durably dismisses accepted paths.
    assert!(f.store.status("session", f.cwd()).unwrap().files.is_empty());
    assert_ne!(std::fs::read(&review).unwrap(), recording);
}

#[test]
fn presentation_status_reads_the_latest_native_or_original_desktop_session_id_in_place() {
    let f = Fixture::new();
    let desktop = "44f70dd0-6ad2-47f0-baea-aebad5f36d2c";
    let aliases = vec!["42".to_string(), desktop.to_string()];
    f.store.begin_turn(desktop, f.cwd(), "desktop").unwrap();
    f.write("a.txt", "desktop result\n");
    f.store.finish_turn(desktop, f.cwd(), "desktop").unwrap();
    assert_eq!(
        f.store
            .status_readonly_aliases(&aliases, f.cwd())
            .unwrap()
            .files[0]
            .relative,
        "a.txt"
    );
    assert!(!f.store.session_dir("42").exists());
    f.store.begin_turn("42", f.cwd(), "native").unwrap();
    f.write("delete.txt", "native result\n");
    f.store.finish_turn("42", f.cwd(), "native").unwrap();
    let set_time = |session: &str, seconds| {
        std::fs::File::options()
            .write(true)
            .open(f.store.session_dir(session).join("turn-review.json"))
            .unwrap()
            .set_times(
                std::fs::FileTimes::new()
                    .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds)),
            )
            .unwrap();
    };
    set_time(desktop, 1_000);
    set_time("42", 2_000);
    assert_eq!(
        f.store
            .status_readonly_aliases(&aliases, f.cwd())
            .unwrap()
            .files[0]
            .relative,
        "delete.txt"
    );
    set_time(desktop, 3_000);
    assert_eq!(
        f.store
            .status_readonly_aliases(&aliases, f.cwd())
            .unwrap()
            .files[0]
            .relative,
        "a.txt"
    );
}

#[test]
fn commits_clear_review_in_nested_workspaces_and_repositories_without_head() {
    let f = Fixture::new();
    let nested = f.repo.join("nested");
    let unborn = f.dir.join("unborn");
    std::fs::create_dir(&nested).unwrap();
    std::fs::create_dir(&unborn).unwrap();
    run_git(&unborn, &["init"]).unwrap();
    run_git(&unborn, &["config", "user.name", "Test"]).unwrap();
    run_git(&unborn, &["config", "user.email", "test@example.invalid"]).unwrap();

    for (session, root) in [("nested", nested), ("unborn", unborn)] {
        let cwd = root.to_str().unwrap();
        let pending = "café pending.txt";
        f.store.begin_turn(session, cwd, "first").unwrap();
        std::fs::write(root.join("committed.txt"), "accepted\n").unwrap();
        std::fs::write(root.join(pending), "pending\n").unwrap();
        f.store.finish_turn(session, cwd, "first").unwrap();
        run_git(&root, &["add", "committed.txt"]).unwrap();
        run_git(&root, &["commit", "-m", "accept one file"]).unwrap();
        let status = f.store.status(session, cwd).unwrap();
        assert_eq!(status.files.len(), 1);
        assert_eq!(status.files[0].relative, pending);
        run_git(&root, &["add", pending]).unwrap();
        run_git(&root, &["commit", "-m", "accept remaining work"]).unwrap();
        assert!(f.store.status(session, cwd).unwrap().files.is_empty());
    }
}

#[test]
fn linked_worktrees_have_independent_recordings_and_indexes() {
    let f = Fixture::new();
    let linked = f.dir.join("linked");
    run_git(
        &f.repo,
        &["worktree", "add", "-b", "linked", linked.to_str().unwrap()],
    )
    .unwrap();
    let cwd = linked.to_str().unwrap();
    let git_dir = run_git(&linked, &["rev-parse", "--absolute-git-dir"]).unwrap();
    let index_path = PathBuf::from(String::from_utf8(git_dir).unwrap().trim()).join("index");
    let index = std::fs::read(&index_path).unwrap();
    f.store.begin_turn("main", f.cwd(), "first").unwrap();
    f.store.begin_turn("linked", cwd, "second").unwrap();
    f.write("a.txt", "main change\n");
    std::fs::write(linked.join("delete.txt"), "linked change\n").unwrap();
    f.store.finish_turn("main", f.cwd(), "first").unwrap();
    f.store.finish_turn("linked", cwd, "second").unwrap();
    assert_eq!(
        f.store.status("main", f.cwd()).unwrap().files[0].relative,
        "a.txt"
    );
    let status = f.store.status("linked", cwd).unwrap();
    assert_eq!(status.files.len(), 1);
    assert_eq!(status.files[0].relative, "delete.txt");
    assert!(status.files[0].undoable);
    assert_eq!(std::fs::read(&index_path).unwrap(), index);
    f.store.undo("linked", cwd, None).unwrap();
    assert_eq!(
        std::fs::read_to_string(f.repo.join("a.txt")).unwrap(),
        "main change\n"
    );
}

#[cfg(unix)]
#[test]
fn preserves_literal_paths_and_records_modes_and_symlinks_safely() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let f = Fixture::new();
    run_git(&f.repo, &["config", "core.fileMode", "true"]).unwrap();
    let path = " literal => name .txt ";
    f.write(path, "baseline\n");
    f.store.begin_turn("session", f.cwd(), "first").unwrap();
    f.write(path, "changed\n");
    std::fs::set_permissions(f.repo.join("a.txt"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::rename(f.repo.join("delete.txt"), f.repo.join("renamed.txt")).unwrap();
    symlink("a.txt", f.repo.join("link.txt")).unwrap();
    f.store.finish_turn("session", f.cwd(), "first").unwrap();
    let status = f.store.status("session", f.cwd()).unwrap();
    assert_eq!(status.files.len(), 5);
    let link = status
        .files
        .iter()
        .find(|file| file.relative == "link.txt")
        .unwrap();
    assert!(link.exact);
    assert!(!link.undoable);
    let diff = f.store.file_diff("session", f.cwd(), path).unwrap();
    assert_eq!(diff.original, "baseline\n");
    assert_eq!(diff.current, "changed\n");
    f.store.undo("session", f.cwd(), Some(path)).unwrap();
    assert_eq!(
        std::fs::read_to_string(f.repo.join(path)).unwrap(),
        "baseline\n"
    );
    f.store.undo("session", f.cwd(), Some("a.txt")).unwrap();
    assert_eq!(file_mode(&f.repo.join("a.txt")).unwrap() & 0o111, 0);
    for path in ["../a.txt", "/a.txt", "a/../a.txt", "./a.txt", ".git/config"] {
        assert!(f.store.file_diff("session", f.cwd(), path).is_err());
    }
}

#[test]
fn checkpoints_scope_nested_workspaces_and_repositories_without_head() {
    let f = Fixture::new();
    f.write("nested/a.txt", "nested\n");
    let cwd = f.repo.join("nested");
    let cwd = cwd.to_str().unwrap();
    f.store.begin_turn("nested", cwd, "first").unwrap();
    f.write("nested/a.txt", "nested\nchanged\n");
    f.write("a.txt", "outside scope\n");
    f.store.finish_turn("nested", cwd, "first").unwrap();
    let status = f.store.status("nested", cwd).unwrap();
    assert_eq!(status.files.len(), 1);
    assert_eq!(status.files[0].relative, "a.txt");
    assert_eq!(
        f.store.file_diff("nested", cwd, "a.txt").unwrap().current,
        "nested\nchanged\n"
    );
    f.store.undo("nested", cwd, None).unwrap();
    assert_eq!(
        std::fs::read_to_string(f.repo.join("a.txt")).unwrap(),
        "outside scope\n"
    );

    let unborn = f.dir.join("unborn");
    std::fs::create_dir(&unborn).unwrap();
    run_git(&unborn, &["init"]).unwrap();
    let cwd = unborn.to_str().unwrap();
    f.store.begin_turn("unborn", cwd, "first").unwrap();
    std::fs::write(unborn.join("new.txt"), "new\n").unwrap();
    f.store.finish_turn("unborn", cwd, "first").unwrap();
    assert_eq!(f.store.status("unborn", cwd).unwrap().files[0].additions, 1);
    f.store.undo("unborn", cwd, None).unwrap();
    assert!(!unborn.join("new.txt").exists());
}

fn private_index(f: &Fixture) -> PathBuf {
    let repo = std::fs::canonicalize(&f.repo).unwrap();
    let indexes = f.store.index_dir().unwrap();
    let key = index_key(&repo);
    let generation = index_generation(&indexes, &key).unwrap();
    index_file(&indexes, &key, generation)
}

/// The guard is per worktree, so its path must not follow the generation.
fn private_guard(f: &Fixture) -> PathBuf {
    let repo = std::fs::canonicalize(&f.repo).unwrap();
    f.store
        .index_dir()
        .unwrap()
        .join(format!("{}.capture", index_key(&repo)))
}

fn git_in_index(repo: &Path, index: &Path, args: &[&str]) -> Vec<u8> {
    let output = git_command(repo, args)
        .env("GIT_INDEX_FILE", index)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

/// Git writes the index through a sibling lock file: `x.index.lock`.
fn index_lock(index: &Path) -> PathBuf {
    let mut lock = index.as_os_str().to_owned();
    lock.push(".lock");
    PathBuf::from(lock)
}

fn index_paths(repo: &Path, index: &Path) -> Vec<String> {
    git_in_index(repo, index, &["ls-files", "-z", "--full-name"])
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .map(|path| String::from_utf8(path.to_vec()).unwrap())
        .collect()
}

fn set_past_mtime(path: &Path) {
    let modified = std::time::SystemTime::now() - std::time::Duration::from_secs(4 * 60 * 60);
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_times(std::fs::FileTimes::new().set_modified(modified))
        .unwrap();
}

#[cfg(unix)]
#[test]
fn reuses_one_private_index_and_its_stat_cache_across_turns() {
    let f = Fixture::new();
    f.write("big.big", &"a".repeat(200_000));
    set_past_mtime(&f.repo.join("big.big"));
    f.store.begin_turn("session", f.cwd(), "first").unwrap();
    f.store.finish_turn("session", f.cwd(), "first").unwrap();
    let index = private_index(&f);
    assert!(index.exists());

    // The same store and a reopened store both use the worktree's index.
    f.store.begin_turn("session", f.cwd(), "second").unwrap();
    f.store.finish_turn("session", f.cwd(), "second").unwrap();
    assert_eq!(private_index(&f), index);
    assert!(index.exists());
    let reopened = Store::new(f.dir.join("checkpoints"));
    reopened.begin_turn("session", f.cwd(), "third").unwrap();
    reopened.finish_turn("session", f.cwd(), "third").unwrap();

    // A modified file must be hashed again, and the result must stay exact.
    reopened.begin_turn("session", f.cwd(), "fourth").unwrap();
    f.write("big.big", &"b".repeat(200_001));
    reopened.finish_turn("session", f.cwd(), "fourth").unwrap();
    assert_eq!(
        reopened
            .file_diff("session", f.cwd(), "big.big")
            .unwrap()
            .current,
        "b".repeat(200_001)
    );
}

#[test]
fn records_committed_files_that_the_ignore_rules_match() {
    let f = Fixture::new();
    f.write(".gitignore", "*.log\n");
    run_git(&f.repo, &["add", ".gitignore"]).unwrap();
    run_git(&f.repo, &["commit", "-m", "ignore logs"]).unwrap();
    f.write("debug.log", "first\n");
    // The private index is built while the file is untracked, so it starts
    // without the entry Git will later track through a forced commit.
    f.store.begin_turn("session", f.cwd(), "first").unwrap();
    f.store.finish_turn("session", f.cwd(), "first").unwrap();
    assert!(f.store.status("session", f.cwd()).unwrap().files.is_empty());

    run_git(&f.repo, &["add", "-f", "debug.log"]).unwrap();
    run_git(&f.repo, &["commit", "-m", "track the log"]).unwrap();
    f.store.begin_turn("session", f.cwd(), "second").unwrap();
    f.write("debug.log", "first\nsecond\n");
    f.store.finish_turn("session", f.cwd(), "second").unwrap();
    let status = f.store.status("session", f.cwd()).unwrap();
    assert_eq!(status.files.len(), 1);
    assert_eq!(status.files[0].relative, "debug.log");
    assert_eq!(
        (status.files[0].additions, status.files[0].deletions),
        (1, 0)
    );
    let diff = f.store.file_diff("session", f.cwd(), "debug.log").unwrap();
    assert_eq!(diff.original, "first\n");
    assert_eq!(diff.current, "first\nsecond\n");
}

#[cfg(unix)]
#[test]
fn head_advances_and_branch_switches_keep_the_snapshot_exact() {
    let f = Fixture::new();
    f.write("first.big", &"s".repeat(1000));
    f.write("second.big", &"t".repeat(1000));
    set_past_mtime(&f.repo.join("first.big"));
    set_past_mtime(&f.repo.join("second.big"));
    f.store.begin_turn("session", f.cwd(), "first").unwrap();
    f.store.finish_turn("session", f.cwd(), "first").unwrap();

    // HEAD advances while the working files stay in place.
    f.write("a.txt", "committed on main\n");
    run_git(&f.repo, &["add", "a.txt"]).unwrap();
    run_git(&f.repo, &["commit", "-m", "commit one file"]).unwrap();
    f.store.begin_turn("session", f.cwd(), "second").unwrap();
    f.write("a.txt", "committed on main\nsecond\n");
    f.store.finish_turn("session", f.cwd(), "second").unwrap();
    let diff = f.store.file_diff("session", f.cwd(), "a.txt").unwrap();
    assert_eq!(diff.original, "committed on main\n");
    assert_eq!(diff.current, "committed on main\nsecond\n");

    // A branch switch keeps the current tree and working edits available.
    run_git(&f.repo, &["checkout", "-b", "side"]).unwrap();
    f.store.begin_turn("session", f.cwd(), "third").unwrap();
    f.write("a.txt", "on the side branch\n");
    f.store.finish_turn("session", f.cwd(), "third").unwrap();
    let diff = f.store.file_diff("session", f.cwd(), "a.txt").unwrap();
    // The new baseline carries the previous turn's pending file, so it starts
    // from how it looked before the session changed it.
    assert_eq!(diff.original, "committed on main\n");
    assert_eq!(diff.current, "on the side branch\n");
}

#[test]
fn drops_entries_that_become_ignored_before_recording() {
    let f = Fixture::new();
    f.write("debris/log.txt", "first\n");
    f.store.begin_turn("session", f.cwd(), "first").unwrap();
    f.store.finish_turn("session", f.cwd(), "first").unwrap();
    let index = private_index(&f);
    assert!(index_paths(&f.repo, &index).contains(&"debris/log.txt".to_string()));

    // The sensitive bytes go into the file the index already captured. A new
    // path would be ignored by `add` either way, so it could not tell a prune
    // that runs before the add from one that runs after it.
    let secret = "SENSITIVE-4b0f8f0e\n";
    f.write(".gitignore", "debris/\n");
    f.write("debris/log.txt", secret);
    f.store.begin_turn("session", f.cwd(), "second").unwrap();
    f.store.finish_turn("session", f.cwd(), "second").unwrap();
    // The cached index loses the entry instead of being rotated away.
    assert_eq!(private_index(&f), index);
    assert!(!index_paths(&f.repo, &index).contains(&"debris/log.txt".to_string()));
    // Neither the captured-then-ignored file's new bytes nor anything else the
    // rules now exclude reaches the object database.
    let oid = String::from_utf8(
        run_git(
            &f.repo,
            &["hash-object", "--no-filters", "--", "debris/log.txt"],
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(f.repo.join("debris/log.txt")).unwrap(),
        secret
    );
    assert!(run_git(&f.repo, &["cat-file", "-e", oid.trim()]).is_err());
}

#[test]
fn untracked_nested_ignore_rules_also_drop_entries() {
    let f = Fixture::new();
    // A rule file that is itself ignored still applies. Written before the
    // baseline so the only thing that changes later is the nested rule, which
    // an `--exclude-standard` listing would hide.
    f.write(".gitignore", ".gitignore\n");
    f.write("nested/secret.txt", "visible\n");
    f.store.begin_turn("session", f.cwd(), "first").unwrap();
    f.store.finish_turn("session", f.cwd(), "first").unwrap();
    let index = private_index(&f);
    assert!(index_paths(&f.repo, &index).contains(&"nested/secret.txt".to_string()));

    f.write("nested/.gitignore", "secret.txt\n");
    let secret = "SENSITIVE-9c31ab77\n";
    f.write("nested/secret.txt", secret);
    f.store.begin_turn("session", f.cwd(), "second").unwrap();
    f.store.finish_turn("session", f.cwd(), "second").unwrap();
    assert_eq!(private_index(&f), index);
    assert!(!index_paths(&f.repo, &index).contains(&"nested/secret.txt".to_string()));
    let oid = String::from_utf8(
        run_git(
            &f.repo,
            &["hash-object", "--no-filters", "--", "nested/secret.txt"],
        )
        .unwrap(),
    )
    .unwrap();
    assert!(run_git(&f.repo, &["cat-file", "-e", oid.trim()]).is_err());
}

#[test]
fn drops_a_file_git_stopped_tracking_once_a_rule_covers_it() {
    let f = Fixture::new();
    f.write(".env", "TOKEN=old\n");
    run_git(&f.repo, &["add", "-f", ".env"]).unwrap();
    run_git(&f.repo, &["commit", "-m", "track env"]).unwrap();
    f.store.begin_turn("session", f.cwd(), "first").unwrap();
    f.store.finish_turn("session", f.cwd(), "first").unwrap();
    assert!(index_paths(&f.repo, &private_index(&f)).contains(&".env".to_string()));

    // The rules never change again: the cached entry outlives the tracking.
    f.write(".gitignore", ".env\n");
    run_git(&f.repo, &["rm", "--cached", ".env"]).unwrap();
    run_git(&f.repo, &["commit", "-m", "stop tracking env"]).unwrap();
    let secret = "TOKEN=SENSITIVE-1d5c7a20\n";
    f.write(".env", secret);
    f.store.begin_turn("session", f.cwd(), "second").unwrap();
    f.store.finish_turn("session", f.cwd(), "second").unwrap();
    assert!(!index_paths(&f.repo, &private_index(&f)).contains(&".env".to_string()));
    let oid = String::from_utf8(
        run_git(&f.repo, &["hash-object", "--no-filters", "--", ".env"]).unwrap(),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(f.repo.join(".env")).unwrap(),
        secret
    );
    assert!(run_git(&f.repo, &["cat-file", "-e", oid.trim()]).is_err());
}

#[test]
fn rebuilds_a_missing_or_truncated_private_index_once() {
    let f = Fixture::new();
    let head = run_git(&f.repo, &["rev-parse", "HEAD"]).unwrap();
    let real_index = std::fs::read(f.repo.join(".git/index")).unwrap();
    f.store.begin_turn("session", f.cwd(), "first").unwrap();
    f.write("new.txt", "one\n");
    f.store.finish_turn("session", f.cwd(), "first").unwrap();
    let index = private_index(&f);

    std::fs::remove_file(&index).unwrap();
    f.store.begin_turn("session", f.cwd(), "second").unwrap();
    f.write("new.txt", "one\ntwo\n");
    f.store.finish_turn("session", f.cwd(), "second").unwrap();
    assert_eq!(
        f.store
            .file_diff("session", f.cwd(), "new.txt")
            .unwrap()
            .current,
        "one\ntwo\n"
    );

    std::fs::write(&index, b"DIRC").unwrap();
    f.store.begin_turn("session", f.cwd(), "third").unwrap();
    assert_ne!(
        private_index(&f),
        index,
        "corruption must move the capture on"
    );
    f.write("new.txt", "one\ntwo\nthree\n");
    f.store.finish_turn("session", f.cwd(), "third").unwrap();
    let diff = f.store.file_diff("session", f.cwd(), "new.txt").unwrap();
    // Carried into the baseline as absent: the session created this file.
    assert_eq!(diff.original, "");
    assert_eq!(diff.current, "one\ntwo\nthree\n");

    assert_eq!(
        std::fs::read(f.repo.join(".git/index")).unwrap(),
        real_index
    );
    assert_eq!(run_git(&f.repo, &["rev-parse", "HEAD"]).unwrap(), head);
}

#[cfg(unix)]
#[test]
fn records_nested_unusual_paths_and_symlinks_with_a_persistent_index() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let f = Fixture::new();
    run_git(&f.repo, &["config", "core.fileMode", "true"]).unwrap();
    let nested = f.repo.join("nested");
    std::fs::create_dir_all(&nested).unwrap();
    f.write("nested/normal.txt", "baseline\n");
    f.write("nested/mode.sh", "#!/bin/sh\n");
    run_git(&f.repo, &["add", "nested"]).unwrap();
    run_git(&f.repo, &["commit", "-m", "nested baseline"]).unwrap();
    let cwd = nested.to_str().unwrap();
    let unusual = "tab\tand 中文 name.txt";
    f.store.begin_turn("session", cwd, "first").unwrap();
    f.write(&format!("nested/{unusual}"), "new\n");
    std::fs::remove_file(nested.join("normal.txt")).unwrap();
    std::fs::set_permissions(
        nested.join("mode.sh"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    symlink("mode.sh", nested.join("link.txt")).unwrap();
    f.store.finish_turn("session", cwd, "first").unwrap();
    let status = f.store.status("session", cwd).unwrap();
    assert_eq!(
        status
            .files
            .iter()
            .map(|file| file.relative.as_str())
            .collect::<Vec<_>>(),
        ["link.txt", "mode.sh", "normal.txt", unusual]
    );
    assert_eq!(
        f.store.file_diff("session", cwd, unusual).unwrap().current,
        "new\n"
    );
    assert!(
        status
            .files
            .iter()
            .find(|file| file.relative == "link.txt")
            .unwrap()
            .exact
    );
}

#[test]
fn a_leftover_lock_heals_under_the_capture_guard() {
    let f = Fixture::new();
    f.store.begin_turn("session", f.cwd(), "first").unwrap();
    f.store.finish_turn("session", f.cwd(), "first").unwrap();
    let index = private_index(&f);
    let lock = index_lock(&index);
    // A capture that died mid-write leaves its lock behind. The guard its
    // process held is gone, so the next capture takes a fresh generation
    // immediately instead of waiting for the lock to look old.
    std::fs::write(&lock, b"").unwrap();
    f.store.begin_turn("session", f.cwd(), "second").unwrap();
    assert_ne!(
        private_index(&f),
        index,
        "the lock must move the capture on"
    );
    f.write("new.txt", "one\n");
    f.store.finish_turn("session", f.cwd(), "second").unwrap();
    let status = f.store.status("session", f.cwd()).unwrap();
    assert_eq!(
        status
            .files
            .iter()
            .find(|file| file.relative == "new.txt")
            .map(|file| file.additions),
        Some(1)
    );
}

#[test]
fn concurrent_captures_of_one_workspace_serialize() {
    let f = Fixture::new();
    f.write("new.txt", "one\n");
    let repo = std::fs::canonicalize(&f.repo).unwrap();
    let indexes = f.store.index_dir().unwrap();
    let captures = (0..2)
        .map(|n| {
            let repo = repo.clone();
            let indexes = indexes.clone();
            std::thread::spawn(move || {
                capture_workspace(&repo, &repo, &format!("refs/monocode/test/{n}"), &indexes)
            })
        })
        .collect::<Vec<_>>();
    let results = captures
        .into_iter()
        .map(|capture| capture.join().unwrap())
        .collect::<Vec<_>>();
    assert!(results.iter().all(|result| result.is_ok()), "{results:?}");
    // Both saw the same workspace, so neither read the other's half-written
    // index, and the index they share survived both captures.
    let trees = results
        .iter()
        .map(|commit| {
            let commit = commit.as_ref().unwrap();
            let tree = run_git(&repo, &["rev-parse", &format!("{commit}^{{tree}}")]).unwrap();
            String::from_utf8(tree).unwrap()
        })
        .collect::<Vec<_>>();
    assert_eq!(trees[0], trees[1]);
    assert!(index_paths(&repo, &private_index(&f)).contains(&"new.txt".to_string()));
}

#[test]
fn a_capture_guard_held_elsewhere_times_out() {
    let f = Fixture::new();
    let guard = private_guard(&f);
    let held = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&guard)
        .unwrap();
    held.try_lock().unwrap();
    let error = CaptureGuard::acquire_within(&guard, Duration::from_millis(50))
        .err()
        .expect("a guard another owner holds must not be taken twice");
    assert!(error.contains("Another MonoCode instance"), "{error}");
}

#[cfg(unix)]
#[test]
fn a_file_named_index_does_not_rebuild_the_index() {
    use std::os::unix::fs::MetadataExt;
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new();
    f.write("index.html", "<html>\n");
    f.store.begin_turn("session", f.cwd(), "first").unwrap();
    f.store.finish_turn("session", f.cwd(), "first").unwrap();
    let index = private_index(&f);
    let inode = std::fs::metadata(&index).unwrap().ino();

    let file = f.repo.join("index.html");
    std::fs::write(&file, "<html>two\n").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read(&file).is_ok() {
        // Root ignores file modes, so the failure cannot be provoked here.
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        return;
    }
    let error = f
        .store
        .begin_turn("session", f.cwd(), "second")
        .unwrap_err();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(error.contains("index.html"), "{error}");
    // Rebuilding would replace the file and lose the stat cache.
    assert_eq!(private_index(&f), index);
    assert_eq!(std::fs::metadata(&index).unwrap().ino(), inode);
}

/// A `git` child of a killed app renames its lock by path. Abandoning the
/// index name is what keeps it away from the capture that follows.
#[test]
fn a_dead_writer_cannot_reach_the_next_generation() {
    let f = Fixture::new();
    f.write("a.txt", "one\n");
    f.store.begin_turn("session", f.cwd(), "first").unwrap();
    f.store.finish_turn("session", f.cwd(), "first").unwrap();
    let dead = private_index(&f);
    let lock = index_lock(&dead);
    std::fs::write(&lock, b"").unwrap();

    f.store.begin_turn("session", f.cwd(), "second").unwrap();
    f.write("a.txt", "two\n");
    f.store.finish_turn("session", f.cwd(), "second").unwrap();
    let live = private_index(&f);
    assert_ne!(live, dead);
    // The dead writer's lock is left alone: the capture moved to a path the
    // dead writer never saw.
    assert!(lock.exists());

    // Whatever the dead writer does with its own path ...
    std::fs::write(&lock, b"partial").unwrap();
    std::fs::rename(&lock, &dead).unwrap();
    // ... the current generation and its recording are untouched.
    assert!(live.exists());
    assert!(
        std::fs::read(&live).unwrap().starts_with(b"DIRC"),
        "the live index must not be a lock file renamed over it"
    );
    assert_eq!(
        f.store
            .file_diff("session", f.cwd(), "a.txt")
            .unwrap()
            .current,
        "two\n"
    );
}
