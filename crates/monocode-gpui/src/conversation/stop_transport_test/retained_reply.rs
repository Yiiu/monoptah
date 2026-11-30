use super::*;
use monocode_core::turn_log::{self, Phase};
use std::sync::mpsc;

#[gpui::test]
fn an_initial_receipt_write_failure_keeps_the_completed_reply(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let project = Project::new();
    let binary = project.install_transport();
    let _restore = crate::shell::surface_tests::NoClis::new();
    unsafe { std::env::set_var("MONOCODE_CLAUDE_BINARY", binary) };

    let database = project.0.join("receipt.db");
    let store = Arc::new(Mutex::new(Store::open_monocode(&database).unwrap()));
    cx.update(input::bind);
    let window = chat(cx, &store, &project);
    let session = window
        .update(cx, |view, _, _| {
            view.settings.text_only = false;
            view.hold_turn_worker = true;
            view.summary.id
        })
        .unwrap();
    let writer = rusqlite::Connection::open(&database).unwrap();
    writer
        .execute_batch(
            "CREATE TRIGGER block_delivery_receipt BEFORE UPDATE OF queued_messages_json ON sessions
             BEGIN SELECT RAISE(ABORT, 'fixture blocked the delivery receipt'); END;",
        )
        .unwrap();

    send(&window, "check-a", cx);
    let worker = background_worker(
        &window,
        cx,
        monocode_core::checkpoint::Store::new(project.0.join("checkpoints")),
        "check-a",
        None,
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    while !worker.is_finished() {
        assert!(Instant::now() < deadline, "the provider did not settle");
        std::thread::sleep(Duration::from_millis(20));
    }
    let status = worker.join().unwrap().expect("missing final worker update");
    let db = Store::open_monocode(&database).unwrap();
    let rows = db.load(session).unwrap().rows;
    assert_eq!(
        rows.iter()
            .filter(|row| row.role == "assistant" && row.text == "received check-a")
            .count(),
        1,
        "the accepted provider batch was lost, final status: {status}"
    );
    assert!(
        status.contains("fixture blocked the delivery receipt"),
        "{status}"
    );
    assert_eq!(
        db.send_attempts(session).unwrap()[0].state,
        monocode_core::follow_up::SendState::Delivered
    );
}

#[gpui::test]
fn forced_stop_recovers_the_retained_reply_and_sends_once_in_the_original_claude_session(
    cx: &mut TestAppContext,
) {
    // The real recovery retry thread may settle the journal and wake the view.
    cx.executor().allow_parking();
    let project = Project::new();
    let binary = project.install_transport();
    let _restore = crate::shell::surface_tests::NoClis::new();
    unsafe { std::env::set_var("MONOCODE_CLAUDE_BINARY", binary) };

    let database = project.0.join("test.db");
    let store = Arc::new(Mutex::new(Store::open_monocode(&database).unwrap()));
    cx.update(input::bind);
    let window = chat(cx, &store, &project);
    let session = window
        .update(cx, |view, _, _| {
            view.settings.text_only = false;
            view.hold_turn_worker = true;
            view.retire_test_processes = true;
            view.summary.id
        })
        .unwrap();

    // This ordinary desktop session stores its transcript in sessions.blocks_json.
    // Allow the user prompt, session ID and recovery journal to persist. Reject
    // every commit containing the assistant's answer, including background retries.
    let writer = rusqlite::Connection::open(&database).unwrap();
    writer
        .execute_batch(
            "CREATE TRIGGER block_assistant_save BEFORE UPDATE OF blocks_json ON sessions
             WHEN instr(NEW.blocks_json, 'received check-a') > 0
             BEGIN SELECT RAISE(ABORT, 'fixture blocked reply write'); END;",
        )
        .unwrap();
    let (checkpoint_reached, checkpoint) = mpsc::channel();
    let (continue_checkpoint, resume) = mpsc::channel();
    let resume = Mutex::new(resume);
    turn_log::with_test_sink(
        move |record| {
            if record.phase == Phase::CheckpointFinishStart && checkpoint_reached.send(()).is_ok() {
                let _ = resume.lock().unwrap().recv_timeout(Duration::from_secs(20));
            }
        },
        || send(&window, "check-a", cx),
    );
    let worker = background_worker(
        &window,
        cx,
        monocode_core::checkpoint::Store::new(project.0.join("checkpoints")),
        "check-a",
        None,
    );
    checkpoint
        .recv_timeout(Duration::from_secs(15))
        .expect("the worker never reached checkpoint finalization");
    let journal_dir = project.0.join("test.db.gpui-unsaved");
    let reply_available_at_checkpoint = fs::read_dir(&journal_dir).is_ok_and(|files| {
        files.flatten().any(|file| {
            fs::read_to_string(file.path()).is_ok_and(|text| text.contains("received check-a"))
        })
    });
    continue_checkpoint.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while !worker.is_finished() {
        assert!(
            Instant::now() < deadline,
            "the first Claude turn did not settle"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let final_status = worker
        .join()
        .unwrap()
        .expect("unpublished final worker update");
    assert!(
        reply_available_at_checkpoint,
        "the reply must already survive a restart when checkpoint finalization starts"
    );
    assert!(
        final_status.contains("fixture blocked reply write")
            && final_status.contains(crate::runtime::recovery::REPLY_RETAINED),
        "{final_status}"
    );
    let original = {
        let db = locked(&store).unwrap();
        let rows = db.load(session).unwrap().rows;
        assert!(
            rows.iter()
                .any(|row| row.role == "user" && row.text == "check-a")
        );
        assert!(!rows.iter().any(|row| row.text == "received check-a"));
        db.local_provider_binding(session).unwrap().1.unwrap()
    };
    let journals: Vec<_> = fs::read_dir(&journal_dir)
        .unwrap()
        .map(|file| file.unwrap().path())
        .collect();
    assert_eq!(journals.len(), 1);
    assert!(
        fs::read_to_string(&journals[0])
            .unwrap()
            .contains("received check-a")
    );
    window
        .read_with(cx, |view, cx| {
            assert!(view.busy);
            assert!(
                view.summary.provider_id.is_none(),
                "an update escaped the withheld receiver"
            );
            assert!(
                !view
                    .transcript
                    .read(cx)
                    .source_rows()
                    .iter()
                    .any(|row| row.text == "received check-a")
            );
        })
        .unwrap();

    stop_unpublished_worker(&window, cx);
    window
        .read_with(cx, |view, cx| {
            assert_eq!(view.retired_sessions, [session]);
            assert!(!view.busy && !view.stopping, "{}", view.status);
            assert!(
                view.status.starts_with(FORCED_STOP_STATUS),
                "{}",
                view.status
            );
            assert!(
                view.status
                    .contains(crate::runtime::recovery::REPLY_RETAINED),
                "{}",
                view.status
            );
            assert!(
                view.transcript
                    .read(cx)
                    .source_rows()
                    .iter()
                    .any(|row| row.role == "assistant" && row.text == "received check-a")
            );
        })
        .unwrap();
    assert!(journals[0].exists(), "Stop discarded the unsaved answer");
    writer
        .execute_batch("DROP TRIGGER block_assistant_save")
        .unwrap();
    send(&window, "check-c", cx);
    expect_reply(&window, "check-c", cx);
    expect_reply(&window, "check-a", cx);

    let reopened = Store::open_monocode(&database).unwrap();
    let rows = reopened.load(session).unwrap().rows;
    let messages: Vec<_> = rows
        .iter()
        .filter(|row| row.is_prompt() || (row.role == "assistant" && !row.text.is_empty()))
        .map(|row| (row.role.as_str(), row.text.as_str()))
        .collect();
    assert_eq!(
        messages,
        [
            ("user", "check-a"),
            ("assistant", "received check-a"),
            ("user", "check-c"),
            ("assistant", "received check-c"),
        ]
    );
    assert_eq!(
        reopened
            .local_provider_binding(session)
            .unwrap()
            .1
            .as_deref(),
        Some(original.as_str())
    );
    assert!(
        fs::read_dir(journal_dir).unwrap().next().is_none(),
        "a recovered reply was still pending or set aside"
    );

    let wire = fs::read_to_string(project.0.join("wire-receipts")).unwrap();
    let frames: Vec<_> = wire
        .lines()
        .map(|line| line.split_whitespace().take(3).collect::<Vec<_>>())
        .collect();
    assert_eq!(
        frames,
        [
            ["check-a", "--session-id", original.as_str()],
            ["check-c", "--resume", original.as_str()],
        ],
        "{wire}"
    );
}
