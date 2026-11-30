use super::*;
use gpui::{TestAppContext, WindowHandle};
use monocode_core::{
    store::Store,
    transcript::{Row, attachments},
};
use std::sync::Mutex;

fn conversation(cx: &mut TestAppContext) -> WindowHandle<Conversation> {
    let store = Store::open(Path::new(":memory:")).unwrap();
    // Fail after saving the turn, without ever launching a real provider.
    let mut summary = store
        .create("codex", "/missing/optimistic-send-project")
        .unwrap();
    summary.provider = "fixture".into();
    cx.update(|cx| {
        input::bind(cx);
        cx.open_window(Default::default(), |_, cx| {
            cx.new(|cx| {
                let mut view = Conversation::new(summary, Arc::new(Mutex::new(store)), cx);
                view.loaded = true;
                view
            })
        })
        .unwrap()
    })
}

struct BlockedReplyDir(std::path::PathBuf);
impl Drop for BlockedReplyDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn blocked_final_reply(
    cx: &mut TestAppContext,
) -> (
    BlockedReplyDir,
    WindowHandle<Conversation>,
    monocode_core::transcript::Transcript,
    rusqlite::Connection,
) {
    use crate::runtime::recovery;
    use monocode_core::transcript::Transcript;

    let root = BlockedReplyDir(
        std::env::temp_dir().join(format!("reply-retry-{}", monocode_core::mono::new_id())),
    );
    std::fs::create_dir_all(&root.0).unwrap();
    let path = root.0.join("sessions.db");
    let mut db = Store::open(&path).unwrap();
    let mut summary = db.create("codex", root.0.to_str().unwrap()).unwrap();
    summary.has_messages = true;
    let session = summary.id;
    let mut previous = Transcript::default();
    previous.begin("user");
    previous.append("First question");
    db.write_rows(session, 0, &previous.rows).unwrap();
    let revision = db.reply_recovery_revision(session).unwrap();
    let answer = previous.begin("assistant");
    previous.append("Retained first answer");
    let blocker = rusqlite::Connection::open(&path).unwrap();
    blocker.execute_batch("CREATE TRIGGER block_reply BEFORE INSERT ON native_rows BEGIN SELECT RAISE(FAIL,'test disk full'); END;").unwrap();
    let db = Arc::new(Mutex::new(db));
    assert!(
        recovery::retain(
            &db,
            session,
            revision,
            &previous.rows,
            &[(answer, &previous.rows[answer..])]
        )
        .unwrap()
        .is_some()
    );
    let window = cx.update(|cx| {
        input::bind(cx);
        cx.open_window(Default::default(), |_, cx| {
            cx.new(|cx| {
                let mut view = Conversation::new(summary, db.clone(), cx);
                view.loaded = true;
                view.transcript
                    .update(cx, |v, cx| v.replace_history(previous.rows.clone(), cx));
                view
            })
        })
        .unwrap()
    });
    (root, window, previous, blocker)
}

#[gpui::test]
fn unsaved_reply_rejection_keeps_one_retry_with_attachments_and_the_new_draft(
    cx: &mut TestAppContext,
) {
    let (root, window, previous, blocker) = blocked_final_reply(cx);
    let original = root.0.join("original.png");
    let later = root.0.join("later.png");
    std::fs::write(&original, b"first attachment").unwrap();
    std::fs::write(&later, b"later attachment").unwrap();
    window
        .update(cx, |view, _, cx| {
            view.input
                .update(cx, |v, cx| v.set_text("Next question".into(), cx));
            view.attachments.push(original.clone());
            view.send(cx);
            assert!(view.busy);
            view.input
                .update(cx, |v, cx| v.set_text("Newer draft".into(), cx));
            view.attachments.push(later.clone());
        })
        .unwrap();
    for attempt in 0..2 {
        cx.run_until_parked();
        window
            .update(cx, |view, _, cx| {
                assert!(!view.busy);
                assert!(view.follow_ups.state.paused);
                assert_eq!(view.follow_ups.state.messages.len(), 1);
                let message = &view.follow_ups.state.messages[0];
                assert_eq!(message.text, "Next question");
                assert_eq!(message.attachments.len(), 1);
                assert_eq!(message.attachments[0].file_name(), original.file_name());
                assert_eq!(
                    std::fs::read(&message.attachments[0]).unwrap(),
                    b"first attachment"
                );
                assert!(
                    message
                        .error
                        .as_ref()
                        .unwrap()
                        .contains("last reply isn't saved")
                );
                assert_eq!(view.input.read(cx).content.as_ref(), "Newer draft");
                assert_eq!(view.attachments, std::slice::from_ref(&later));
                assert_eq!(view.transcript.read(cx).source_rows(), previous.rows);
                if attempt == 0 {
                    view.follow_ups.requested = Some(message.id.clone());
                    view.pump_follow_ups(cx);
                    assert!(view.busy);
                }
            })
            .unwrap();
    }
    blocker.execute_batch("DROP TRIGGER block_reply").unwrap();
}

#[gpui::test]
fn stopping_a_send_before_reply_replay_finishes_keeps_one_explicit_retry(cx: &mut TestAppContext) {
    use crate::runtime::recovery;
    cx.executor().allow_parking();
    let (_root, window, _, blocker) = blocked_final_reply(cx);
    let _no_clis = crate::shell::surface_tests::NoClis::new();
    window
        .update(cx, |view, _, cx| {
            view.status = FORCED_STOP_STATUS.into();
            view.show_recovery_status(recovery::watch_pending(&view.store, view.summary.id), cx);
            assert!(recovery::is_retained_status(&view.status));
            view.hold_turn_worker = true;
            view.input
                .update(cx, |input, cx| input.set_text("B".into(), cx));
            view.send(cx);
        })
        .unwrap();
    cx.run_until_parked();
    window
        .update(cx, |view, _, cx| {
            assert_eq!(view.held_workers.len(), 1);
            assert!(view.busy);
            // B has not passed the retained reply's admission check or reached the CLI.
            assert!(
                !locked(&view.store)
                    .unwrap()
                    .load(view.summary.id)
                    .unwrap()
                    .rows
                    .iter()
                    .any(|r| r.is_prompt() && r.text == "B")
            );
            view.input
                .update(cx, |field, cx| field.set_text("Later draft".into(), cx));
            view.stop(cx);
            view.force_stop(cx);
        })
        .unwrap();
    cx.run_until_parked();
    let id = window
        .read_with(cx, |view, cx| {
            assert!(!view.busy);
            assert_eq!(
                view.follow_ups.state.messages.len(),
                1,
                "the second Stop discarded B"
            );
            assert!(view.follow_ups.state.paused);
            let message = &view.follow_ups.state.messages[0];
            assert_eq!(message.text, "B");
            assert!(!message.delivery_unconfirmed());
            assert_eq!(view.input.read(cx).content, "Later draft");
            message.id.clone()
        })
        .unwrap();
    blocker.execute_batch("DROP TRIGGER block_reply").unwrap();
    window
        .update(cx, |view, _, cx| {
            view.pump_follow_ups(cx);
            assert!(
                !view.busy,
                "releasing the database must not resend on its own"
            );
            // Retry this known-unaccepted queue item.
            view.hold_turn_worker = false;
            view.follow_ups.requested = Some(id.clone());
            view.pump_follow_ups(cx);
            view.pump_follow_ups(cx);
            assert!(view.busy);
        })
        .unwrap();
    cx.run_until_parked();
    window
        .read_with(cx, |view, cx| {
            let db = locked(&view.store).unwrap();
            // NoClis proves the retry stops before any transport write.
            assert!(!db.message_delivered(view.summary.id, &id).unwrap());
            let attempts = db.send_attempts(view.summary.id).unwrap();
            let [attempt] = attempts.as_slice() else {
                panic!("the explicit retry must create exactly one durable attempt");
            };
            assert_eq!(attempt.message.id, id);
            assert_eq!(attempt.state, monocode_core::follow_up::SendState::Prepared);
            let saved = db.load(view.summary.id).unwrap().rows;
            assert_eq!(
                saved
                    .iter()
                    .filter(|r| r.is_prompt() && r.text == "B")
                    .count(),
                1
            );
            let [message] = view.follow_ups.state.messages.as_slice() else {
                panic!("the known-unsent message must stay available for retry");
            };
            assert_eq!(message.id, id);
            assert!(message.requires_explicit_retry());
            assert_eq!(view.input.read(cx).content, "Later draft");
            assert_eq!(
                view.launched.iter().filter(|s| s.as_str() == "B").count(),
                2,
                "one held preflight and one explicit retry"
            );
        })
        .unwrap();
}

#[gpui::test]
fn deferred_coordinator_report_precedes_an_operator_report_after_stop(cx: &mut TestAppContext) {
    let window = conversation(cx);
    window
        .update(cx, |chat, _, cx| {
            chat.stopping = true;
            chat.send_coordinator_report("Earlier report".into(), cx);
            assert!(chat.launched.is_empty());
            chat.stopping = false;
            assert!(!chat.ready_for_coordinator_report(cx));
            chat.run_history_actions(cx);
            assert_eq!(chat.launched, ["Earlier report"]);
            assert!(!chat.ready_for_coordinator_report(cx));
        })
        .unwrap();
    cx.run_until_parked();
    window
        .update(cx, |chat, _, cx| {
            assert!(chat.ready_for_coordinator_report(cx));
            chat.send_operator_report("later-id".into(), "Later report".into(), cx);
            assert_eq!(chat.launched, ["Earlier report", "Later report"]);
        })
        .unwrap();
}

#[gpui::test]
fn compact_clears_the_submitted_command_as_soon_as_it_starts(cx: &mut TestAppContext) {
    let window = conversation(cx);
    window
        .update(cx, |view, _, cx| {
            view.summary.provider = "codex".into();
            // The slash picker leaves a trailing space when it inserts the command.
            view.input
                .update(cx, |input, cx| input.set_text("/compact ".into(), cx));
            view.send(cx);
            assert!(!view.busy);
            assert_eq!(view.input.read(cx).content, "/compact ");

            view.summary.provider_id = Some("fixture-session".into());
            view.send(cx);
            assert!(view.busy);
            assert!(view.input.read(cx).content.is_empty());
            view.input
                .update(cx, |input, cx| input.set_text("next question".into(), cx));
            view.cancel.store(true, Ordering::Relaxed);
        })
        .unwrap();
    cx.run_until_parked();
    window
        .read_with(cx, |view, cx| {
            assert!(!view.busy);
            assert_eq!(view.input.read(cx).content, "next question");
        })
        .unwrap();
}

#[gpui::test]
fn a_mono_chat_binds_its_file_links_to_its_first_local_project_not_the_home_folder(
    cx: &mut TestAppContext,
) {
    let window = conversation(cx);
    window
        .update(cx, |view, _, cx| {
            // The chat is created in the home folder: `summary.cwd`.
            assert_eq!(view.summary.cwd, "/missing/optimistic-send-project");
            let mono = |projects: &[&str]| monocode_core::mono::Mono {
                projects: projects.iter().map(|p| (*p).to_owned()).collect(),
                ..Default::default()
            };
            view.configure_mono(
                mono(&["remote://env/repo", "/work/first", "/work/second"]),
                "/tmp".into(),
                Default::default(),
                cx,
            );
            let transcript = view.transcript.read(cx);
            assert_eq!(transcript.file_link_base.as_deref(), Some("/work/first"));
            assert_eq!(transcript.link_roots(), ["/work/first", "/work/second"]);
            // A Mono that works on no project keeps the folder its chat runs in.
            view.configure_mono(mono(&[]), "/tmp".into(), Default::default(), cx);
            let transcript = view.transcript.read(cx);
            assert_eq!(
                transcript.file_link_base.as_deref(),
                Some("/missing/optimistic-send-project")
            );
            assert!(transcript.link_roots().is_empty());
        })
        .unwrap();
}

#[gpui::test]
fn mono_messages_steer_the_ready_provider_once_and_keep_their_send_time(cx: &mut TestAppContext) {
    let window = conversation(cx);
    let (send, receive) = std::sync::mpsc::channel();
    window
        .update(cx, |view, _, cx| {
            view.summary.provider = "codex".into();
            view.configure_mono(
                monocode_core::mono::Mono::default(),
                "/tmp".into(),
                Default::default(),
                cx,
            );
            view.busy = true;
            view.controls = Some(send);
            let message = monocode_core::mono::Message {
                id: "follow-up".into(),
                text: "is".into(),
                sent_at: Some(1234),
                internal: false,
                error: None,
                attachments: vec!["/tmp/image.png".into()],
            };
            assert!(
                !view.mono_dispatch(&message, cx),
                "wait for provider readiness"
            );
            view.follow_ups.ready = true;
            assert!(view.mono_dispatch(&message, cx));
            let control = receive.try_recv().unwrap();
            let Decision::Steer(steer) = control.decision else {
                panic!("expected a real steer");
            };
            assert_eq!(steer.id, message.id);
            assert_eq!(steer.text, "is");
            assert_eq!(steer.sent_at, Some(1234));
            assert_eq!(
                steer.attachments,
                vec![std::path::PathBuf::from("/tmp/image.png")]
            );
            assert!(view.busy);
            assert!(
                !view.mono_dispatch(&message, cx),
                "do not send twice while acknowledgement is pending"
            );
            assert!(receive.try_recv().is_err());
            view.mono_message_delivered(message.id.clone(), cx);
            assert!(
                !view.mono_dispatch(&message, cx),
                "an acknowledged message cannot be resent"
            );
            let second = monocode_core::mono::Message {
                id: "next".into(),
                ..message
            };
            assert!(view.mono_dispatch(&second, cx));
            view.mono_message_failed(second.id.clone(), "Could not steer".into());
            assert_eq!(
                view.mono_take_failures(),
                vec![(second.id, "Could not steer".into())]
            );
            assert!(view.mono_ui.sending.is_none());
        })
        .unwrap();
}

#[gpui::test]
fn send_paints_before_storage_and_keeps_one_message_after_startup_failure(cx: &mut TestAppContext) {
    for text in [
        "First message".to_owned(),
        "🙂 café\n".repeat(400),
        String::new(),
    ] {
        let window = conversation(cx);
        let attachment = std::path::PathBuf::from("/missing/optimistic-attachment.png");
        let sent_at = window
            .update(cx, |view, _, cx| {
                view.attachments.push(attachment.clone());
                view.input
                    .update(cx, |input, cx| input.set_text(text.clone(), cx));
                view.send(cx);
                assert!(view.busy);
                assert!(view.summary.has_messages);
                assert!(view.input.read(cx).content.is_empty());
                assert!(view.attachments.is_empty());
                let rows = view.transcript.read(cx).source_rows();
                assert_eq!(
                    rows.iter()
                        .filter(|row| row.first && row.is_prompt())
                        .count(),
                    1
                );
                assert_eq!(
                    rows.iter()
                        .filter(|row| row.is_prompt())
                        .map(|row| row.text.as_str())
                        .collect::<String>(),
                    text
                );
                assert_eq!(rows.last().unwrap().role, "assistant");
                let manifest = rows
                    .iter()
                    .find(|row| row.role == attachments::ROLE)
                    .unwrap();
                assert_eq!(
                    attachments::paths(manifest).unwrap(),
                    std::slice::from_ref(&attachment)
                );
                assert!(
                    locked(&view.store)
                        .unwrap()
                        .load(view.summary.id)
                        .unwrap()
                        .rows
                        .is_empty(),
                    "the bubble must exist before the background save runs"
                );
                rows[0].sent_at
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, _, cx| {
                assert!(!view.busy);
                let rows = view.transcript.read(cx).source_rows();
                assert_eq!(
                    rows.iter()
                        .filter(|row| row.first && row.is_prompt())
                        .count(),
                    1
                );
                assert_eq!(
                    rows[0].sent_at, sent_at,
                    "acceptance keeps the original send time"
                );
                assert_eq!(rows.last().unwrap().role, "error");
                assert_eq!(
                    rows,
                    locked(&view.store)
                        .unwrap()
                        .load(view.summary.id)
                        .unwrap()
                        .rows
                );
                // A later send must append after the failed message, not replace it.
                view.input
                    .update(cx, |input, cx| input.set_text("Try again".into(), cx));
                view.send(cx);
                assert_eq!(
                    view.transcript
                        .read(cx)
                        .source_rows()
                        .iter()
                        .filter(|row| row.first && row.is_prompt())
                        .count(),
                    2
                );
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, _, cx| {
                let rows = view.transcript.read(cx).source_rows();
                assert_eq!(
                    rows.iter()
                        .filter(|row| row.first && row.is_prompt())
                        .count(),
                    2
                );
                assert_eq!(
                    rows,
                    locked(&view.store)
                        .unwrap()
                        .load(view.summary.id)
                        .unwrap()
                        .rows
                );
            })
            .unwrap();
    }
}

#[gpui::test]
fn worktree_setup_shows_the_prompt_immediately_and_preserves_it_on_failure(
    cx: &mut TestAppContext,
) {
    let window = conversation(cx);
    window
        .update(cx, |view, _, cx| {
            view.settings.new_worktree = true;
            view.settings.plan = true;
            view.input.update(cx, |input, cx| {
                input.set_text("Start in a worktree".into(), cx)
            });
            view.send(cx);
            assert!(view.busy && view.preparing_worktree);
            assert_eq!(view.status, "Creating worktree…");
            assert!(view.input.read(cx).content.is_empty());
            assert!(!view.settings.plan);
            assert_eq!(
                view.transcript.read(cx).source_rows()[0].text,
                "Start in a worktree"
            );
            view.input
                .update(cx, |input, cx| input.set_text("Follow up".into(), cx));
            view.send(cx);
            assert_eq!(view.follow_ups.state.messages[0].text, "Follow up");
            assert_eq!(view.follow_ups.state.messages[0].mode, None);
            view.input
                .update(cx, |input, cx| input.set_text("Unsent draft".into(), cx));
        })
        .unwrap();
    cx.run_until_parked();
    window
        .update(cx, |view, _, cx| {
            assert!(!view.busy && !view.preparing_worktree);
            assert_eq!(view.input.read(cx).content, "Unsent draft");
            assert!(view.follow_ups.state.paused);
            assert_eq!(view.follow_ups.state.messages[0].text, "Follow up");
            let rows = view.transcript.read(cx).source_rows();
            assert_eq!(rows[0].text, "Start in a worktree");
            assert_eq!(rows.last().unwrap().role, "error");
            assert_eq!(
                rows,
                locked(&view.store)
                    .unwrap()
                    .load(view.summary.id)
                    .unwrap()
                    .rows
            );
        })
        .unwrap();
}

#[gpui::test]
fn stopping_before_the_worker_runs_keeps_the_optimistic_message(cx: &mut TestAppContext) {
    for new_worktree in [false, true] {
        let window = conversation(cx);
        window
            .update(cx, |view, _, cx| {
                view.settings.new_worktree = new_worktree;
                view.input.update(cx, |input, cx| {
                    input.set_text("Keep this message".into(), cx)
                });
                view.send(cx);
                view.stop(cx);
                assert!(!view.busy);
                assert_eq!(
                    view.transcript.read(cx).source_rows()[0].text,
                    "Keep this message"
                );
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, _, cx| {
                assert!(!view.stopping);
                assert!(!view.preparing_worktree);
                let rows = view.transcript.read(cx).source_rows();
                assert_eq!(
                    rows.iter()
                        .filter(|row| row.first && row.is_prompt())
                        .count(),
                    1
                );
                assert_eq!(rows[0].text, "Keep this message");
                assert_eq!(
                    rows,
                    locked(&view.store)
                        .unwrap()
                        .load(view.summary.id)
                        .unwrap()
                        .rows
                );
                let turns = locked(&view.store)
                    .unwrap()
                    .agent_settings(view.summary.id)
                    .unwrap()
                    .unwrap_or_default()
                    .turns;
                // Native stops leave no row; the closed receipt keeps the stop
                // for completion reports after a reload.
                assert_eq!(
                    monocode_core::response::turn_end(rows, &turns),
                    monocode_core::response::TurnEnd::Stopped
                );
            })
            .unwrap();
    }
}

/// A real Mono conversation with one stored workflow, its input focused.
fn mono_with_workflow(cx: &mut TestAppContext) -> (WindowHandle<Conversation>, std::path::PathBuf) {
    use monocode_core::mono::workflows::{model::Workflow, store::update_workflows};
    let root = std::env::temp_dir().join(format!("mono-popup-{}", monocode_core::mono::new_id()));
    std::fs::create_dir_all(&root).unwrap();
    update_workflows(
        &monocode_core::mono::workflows::store::MonoDir::new(&root, "mono-a"),
        |mut list| {
            list.push(Workflow::new("wf-popup", "Nightly Deploy"));
            Ok((list, ()))
        },
    )
    .unwrap();
    cx.update(crate::composer_completion::bind);
    let window = conversation(cx);
    window
        .update(cx, |view, window, cx| {
            let mono = monocode_core::mono::Mono {
                id: "mono-a".into(),
                ..Default::default()
            };
            view.configure_mono(mono, root.clone(), Default::default(), cx);
            window.focus(&view.input.focus_handle(cx), cx);
        })
        .unwrap();
    cx.run_until_parked();
    (window, root)
}

#[gpui::test]
fn a_mono_chat_shows_the_workflow_popup_and_enter_picks_before_sending(cx: &mut TestAppContext) {
    let (window, root) = mono_with_workflow(cx);
    let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
    type_into_visual(&window, visual, "@workflow/");
    visual.refresh().unwrap();
    visual.run_until_parked();
    visual.refresh().unwrap();
    assert!(visual.debug_bounds("completion-title-Workflows").is_some());
    let row = visual
        .debug_bounds("completion-row-0")
        .expect("the popup row must exist in the Mono chat");
    let list = visual.debug_bounds("composer-completion-list").unwrap();
    let composer = visual.debug_bounds("mono-composer").unwrap();
    // The row, not the list: the list's edge moves with the opening animation.
    assert!(
        row.bottom() <= composer.top(),
        "popup sits above the composer"
    );
    assert!(list.top() >= gpui::px(0.), "popup is fully visible");
    assert!(row.size.width > gpui::px(0.));
    assert!(list.size.width <= composer.size.width + gpui::px(2.));

    visual.simulate_keystrokes("enter");
    visual.run_until_parked();
    window
        .update(visual, |view, _, cx| {
            assert_eq!(view.input.read(cx).content, "@workflow/nightly-deploy ");
            assert!(!view.summary.has_messages, "the pick must not send");
        })
        .unwrap();
    visual.simulate_keystrokes("enter");
    visual.run_until_parked();
    window
        .update(visual, |view, _, cx| {
            assert!(
                view.input.read(cx).content.is_empty(),
                "the next Enter sends"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(root);
}

fn type_into_visual(
    window: &WindowHandle<Conversation>,
    cx: &mut gpui::VisualTestContext,
    text: &str,
) {
    window
        .update(cx, |view, window, cx| {
            window.focus(&view.input.focus_handle(cx), cx);
            view.input
                .update(cx, |input, cx| input.set_text(text.into(), cx));
        })
        .unwrap();
    cx.run_until_parked();
}

#[gpui::test]
fn enter_on_a_slash_command_in_a_mono_chat_sends_at_once(cx: &mut TestAppContext) {
    let (window, root) = mono_with_workflow(cx);
    let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
    type_into_visual(&window, visual, "/foo");
    visual.refresh().unwrap();
    assert!(visual.debug_bounds("completion-row-0").is_none());
    assert!(visual.debug_bounds("composer-completion-list").is_none());
    visual.simulate_keystrokes("enter");
    visual.run_until_parked();
    window
        .update(visual, |view, _, cx| {
            assert!(
                view.input.read(cx).content.is_empty(),
                "sent on first Enter"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(root);
}

#[gpui::test]
fn escape_closes_the_mono_popup_and_tab_picks(cx: &mut TestAppContext) {
    let (window, root) = mono_with_workflow(cx);
    let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
    type_into_visual(&window, visual, "@workflow/");
    visual.refresh().unwrap();
    assert!(visual.debug_bounds("completion-row-0").is_some());
    visual.simulate_keystrokes("escape");
    visual.run_until_parked();
    visual.refresh().unwrap();
    assert!(visual.debug_bounds("completion-row-0").is_none());
    window
        .update(visual, |view, _, cx| {
            assert!(view.settings.mono.is_some());
            assert_eq!(view.input.read(cx).content, "@workflow/");
        })
        .unwrap();
    type_into_visual(&window, visual, "");
    type_into_visual(&window, visual, "@workflow/");
    visual.refresh().unwrap();
    visual.simulate_keystrokes("tab");
    visual.run_until_parked();
    window
        .update(visual, |view, _, cx| {
            assert_eq!(view.input.read(cx).content, "@workflow/nightly-deploy ");
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(root);
}

#[gpui::test]
fn mcp_in_a_mono_chat_sends_like_any_message(cx: &mut TestAppContext) {
    let (window, root) = mono_with_workflow(cx);
    let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
    type_into_visual(&window, visual, "/mcp");
    visual.refresh().unwrap();
    assert!(visual.debug_bounds("composer-completion-list").is_none());
    visual.simulate_keystrokes("enter");
    visual.run_until_parked();
    visual.refresh().unwrap();
    assert!(visual.debug_bounds("composer-completion-list").is_none());
    window
        .update(visual, |view, _, cx| {
            assert!(
                view.input.read(cx).content.is_empty(),
                "sent on first Enter"
            );
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(root);
}

fn today_chat(
    cx: &mut TestAppContext,
) -> (
    WindowHandle<Conversation>,
    String,
    std::path::PathBuf,
    String,
    std::path::PathBuf,
) {
    let root = std::env::temp_dir().join(format!(
        "today-send-images-{}",
        monocode_core::mono::new_id()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let dir = &root;
    let store = Store::open(&dir.join("monocode.db")).unwrap();
    let task = store
        .today_add(
            &monocode_core::today::NewTask {
                title: "Ship".into(),
                ..Default::default()
            },
            &monocode_core::today::Actor::User,
            1_800_000_000_000,
        )
        .unwrap();
    let picture = dir.join("shot.png");
    image::RgbaImage::new(2, 2)
        .save_with_format(&picture, image::ImageFormat::Png)
        .unwrap();
    let spec = dir.join("spec.pdf");
    std::fs::write(&spec, b"%PDF").unwrap();
    let saved = store
        .today_note_with_files(
            &task.id,
            "see these",
            &[picture, spec],
            &monocode_core::today::Actor::User,
            1_800_000_000_000,
        )
        .unwrap();
    let image_copy = std::path::PathBuf::from(saved.note.attachments[0].path.clone().unwrap());
    let pdf_copy = saved.note.attachments[1].path.clone().unwrap();
    let mut summary = store
        .create("codex", "/missing/optimistic-send-project")
        .unwrap();
    summary.provider = "fixture".into();
    let window = cx.update(|cx| {
        input::bind(cx);
        cx.open_window(Default::default(), |_, cx| {
            cx.new(|cx| {
                let mut view = Conversation::new(summary, Arc::new(Mutex::new(store)), cx);
                view.loaded = true;
                view
            })
        })
        .unwrap()
    });
    (window, task.key, image_copy, pdf_copy, root)
}

#[gpui::test]
fn a_sent_today_mention_carries_the_note_images_as_attachments(cx: &mut TestAppContext) {
    let (window, key, image_copy, pdf_copy, root) = today_chat(cx);
    let own = std::path::PathBuf::from("/missing/own.png");
    window
        .update(cx, |view, _, cx| {
            let text = format!("work on @today/{key} now");
            let prepared = view.completion.read(cx).prepare_prompt(&text);
            assert!(prepared.contains(&pdf_copy), "{prepared}");
            view.attachments.push(own.clone());
            view.input
                .update(cx, |input, cx| input.set_text(text.clone(), cx));
            view.send(cx);
            let rows = view.transcript.read(cx).source_rows();
            let manifest = rows
                .iter()
                .find(|row| row.role == attachments::ROLE)
                .unwrap();
            assert_eq!(
                attachments::paths(manifest).unwrap(),
                [own.clone(), image_copy.clone()]
            );
            // The follow-up path adds them too, and never the non-image file.
            let message = view.message(text, vec![own.clone()], None, cx);
            assert_eq!(message.attachments, [own, image_copy]);
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

#[gpui::test]
fn re_sending_an_edited_last_turn_adds_no_note_images(cx: &mut TestAppContext) {
    let (window, key, _image, _pdf, root) = today_chat(cx);
    let own = std::path::PathBuf::from("/missing/own.png");
    window
        .update(cx, |view, _, cx| {
            let text = format!("work on @today/{key} now");
            view.editing_last_turn.resending = true;
            view.attachments.push(own.clone());
            view.input.update(cx, |input, cx| input.set_text(text, cx));
            view.send(cx);
            view.editing_last_turn.resending = false;
            let rows = view.transcript.read(cx).source_rows();
            let manifest = rows
                .iter()
                .find(|row| row.role == attachments::ROLE)
                .unwrap();
            assert_eq!(attachments::paths(manifest).unwrap(), [own]);
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

/// A local turn whose worker never answers, as when it is blocked before the
/// prompt reaches the agent.
fn held_turn(cx: &mut TestAppContext, prompt: &str) -> WindowHandle<Conversation> {
    let window = conversation(cx);
    window
        .update(cx, |view, _, cx| {
            view.hold_turn_worker = true;
            view.input
                .update(cx, |input, cx| input.set_text(prompt.into(), cx));
            view.send(cx);
            assert!(view.busy);
            assert_eq!(view.held_workers.len(), 1);
        })
        .unwrap();
    cx.run_until_parked();
    window
}

#[gpui::test]
fn stop_ends_a_turn_whose_worker_never_answers_and_the_next_message_sends(cx: &mut TestAppContext) {
    let window = held_turn(cx, "Stuck turn");
    let id = window
        .update(cx, |view, _, cx| {
            view.stop(cx);
            assert!(view.stopping);
            view.summary.id
        })
        .unwrap();
    cx.executor()
        .advance_clock(STOP_GRACE - std::time::Duration::from_millis(1));
    cx.run_until_parked();
    window
        .update(cx, |view, _, _| {
            assert!(view.stopping, "the worker still has time to confirm");
            assert!(view.retired_sessions.is_empty());
        })
        .unwrap();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(1));
    cx.run_until_parked();
    window
        .update(cx, |view, _, cx| {
            assert!(!view.busy);
            assert!(!view.stopping);
            assert_eq!(view.status, FORCED_STOP_STATUS);
            assert_eq!(view.retired_sessions, [id], "only this session's agents");
            assert_eq!(
                view.agent_outcome,
                Some(monocode_core::agent_status::Outcome::Interrupted)
            );
            assert!(view.controls.is_none());
            let transcript = view.transcript.read(cx);
            let turn = transcript.active_turn().unwrap();
            assert!(transcript.turns[&turn].stopped);
            // The next message starts a new turn at once.
            view.input
                .update(cx, |input, cx| input.set_text("Next message".into(), cx));
            view.send(cx);
            assert!(view.busy);
            assert_eq!(view.held_workers.len(), 2);
            assert!(view.follow_ups.state.messages.is_empty());
        })
        .unwrap();
    cx.run_until_parked();
    // The forced-out worker wakes up and reports its end: nothing changes.
    let status = window
        .update(cx, |view, _, cx| {
            let late = crate::runtime::final_update_for_test("Late failure");
            view.held_workers[0].try_send(late).unwrap();
            (
                view.status.clone(),
                view.transcript.read(cx).source_rows().to_vec(),
            )
        })
        .unwrap();
    cx.run_until_parked();
    window
        .update(cx, |view, _, cx| {
            assert!(view.busy, "the new turn keeps running");
            assert_eq!(view.status, status.0);
            assert_eq!(view.transcript.read(cx).source_rows(), status.1);
            assert_eq!(view.retired_sessions, [id]);
        })
        .unwrap();
}

#[gpui::test]
fn a_stop_the_worker_confirms_in_time_is_never_forced(cx: &mut TestAppContext) {
    let window = held_turn(cx, "Answering turn");
    window
        .update(cx, |view, _, cx| {
            view.stop(cx);
            let mut done = crate::runtime::final_update_for_test("Ready");
            done.start = view.transcript.read(cx).source_rows().len();
            view.held_workers[0].try_send(done).unwrap();
        })
        .unwrap();
    cx.run_until_parked();
    cx.executor().advance_clock(STOP_GRACE * 2);
    cx.run_until_parked();
    window
        .update(cx, |view, _, _| {
            assert!(!view.stopping);
            assert_eq!(view.status, "Ready");
            assert!(view.retired_sessions.is_empty());
        })
        .unwrap();
}

#[gpui::test]
fn a_worker_past_its_provider_gets_the_finish_grace_before_it_is_forced(cx: &mut TestAppContext) {
    let window = held_turn(cx, "Slow settle");
    window
        .update(cx, |view, _, cx| {
            view.stop(cx);
            // The worker is saving its checkpoint and rows: slow, not stuck.
            view.turn_lease.as_ref().unwrap().mark_finishing();
        })
        .unwrap();
    cx.executor().advance_clock(STOP_GRACE);
    cx.run_until_parked();
    window
        .update(cx, |view, _, _| {
            assert!(view.stopping, "not forced at STOP_GRACE");
            assert!(view.retired_sessions.is_empty());
        })
        .unwrap();
    cx.executor()
        .advance_clock(STOP_FINISH_GRACE - std::time::Duration::from_millis(1));
    cx.run_until_parked();
    window
        .update(cx, |view, _, _| assert!(view.stopping))
        .unwrap();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(1));
    cx.run_until_parked();
    window
        .update(cx, |view, _, _| {
            assert!(!view.stopping);
            assert_eq!(view.status, FORCED_STOP_STATUS);
            assert_eq!(view.retired_sessions, [view.summary.id]);
        })
        .unwrap();
}

#[gpui::test]
fn a_worker_still_before_its_provider_is_forced_at_the_first_grace(cx: &mut TestAppContext) {
    let window = held_turn(cx, "Stuck in preparation");
    window
        .update(cx, |view, _, cx| {
            view.stop(cx);
            assert!(!view.turn_lease.as_ref().unwrap().finishing());
        })
        .unwrap();
    cx.executor().advance_clock(STOP_GRACE);
    cx.run_until_parked();
    window
        .update(cx, |view, _, _| {
            assert!(!view.stopping);
            assert_eq!(view.status, FORCED_STOP_STATUS);
        })
        .unwrap();
}

#[gpui::test]
fn a_forced_stop_shows_saved_rows_the_worker_never_published_before_the_next_turn(
    cx: &mut TestAppContext,
) {
    let window = held_turn(cx, "Stuck turn");
    let row = |role: &str, text: &str| Row {
        role: role.into(),
        text: text.into(),
        first: true,
        sent_at: None,
    };
    // The stopping agent accepted a queued message: the worker saved it, then hung
    // before it could publish it.
    let stored = vec![
        row("user", "Stuck turn"),
        row("assistant", ""),
        row("user", "Accepted follow-up"),
        row("reasoning", "Thinking"),
        row("assistant", "Partial answer"),
    ];
    window
        .update(cx, |view, _, cx| {
            locked(&view.store)
                .unwrap()
                .write_rows(view.summary.id, 0, &stored)
                .unwrap();
            assert_eq!(view.transcript.read(cx).source_rows().len(), 2);
            view.stop(cx);
            // What the grace timer runs (covered above); called here so the send
            // below lands while the view still reads the store.
            view.force_stop(cx);
            assert_eq!(view.status, FORCED_STOP_STATUS);
            assert!(view.needs_history_restore());
            view.input
                .update(cx, |input, cx| input.set_text("Next message".into(), cx));
            view.send(cx);
            assert_eq!(view.held_workers.len(), 1, "not started before the restore");
        })
        .unwrap();
    cx.run_until_parked();
    window
        .update(cx, |view, _, cx| {
            assert!(view.busy);
            assert_eq!(view.held_workers.len(), 2);
            let saved = locked(&view.store)
                .unwrap()
                .load(view.summary.id)
                .unwrap()
                .rows;
            assert_eq!(saved.len(), stored.len());
            let rows = view.transcript.read(cx).source_rows();
            assert_eq!(
                rows[..stored.len()],
                saved[..],
                "the store's rows come first"
            );
            assert_eq!(rows[stored.len()].text, "Next message");
            // The new worker's first update starts after the stored rows.
            let mut first = crate::runtime::final_update_for_test("Connecting…");
            first.finished = false;
            first.start = stored.len();
            first.rows = vec![row("user", "Next message"), row("assistant", "")];
            view.held_workers[1].try_send(first).unwrap();
        })
        .unwrap();
    cx.run_until_parked();
    window
        .update(cx, |view, _, cx| {
            let saved = locked(&view.store)
                .unwrap()
                .load(view.summary.id)
                .unwrap()
                .rows;
            let rows = view.transcript.read(cx).source_rows();
            assert_eq!(rows.len(), stored.len() + 2);
            assert_eq!(rows[..stored.len()], saved[..]);
            assert_eq!(rows[stored.len()].text, "Next message");
        })
        .unwrap();
}

#[gpui::test]
fn forced_stop_saves_the_optimistic_prompt_and_attachment_before_the_next_worker_appends(
    cx: &mut TestAppContext,
) {
    let window = conversation(cx);
    let file = std::env::current_exe().unwrap();
    window
        .update(cx, |view, _, cx| {
            view.hold_turn_worker = true;
            // The picker has already validated this attachment.
            view.settings.attachments = vec![file.clone()];
            view.launch_prompt("Keep my attachment".into(), cx);
            view.settings.attachments.clear();
            assert!(
                locked(&view.store)
                    .unwrap()
                    .load(view.summary.id)
                    .unwrap()
                    .rows
                    .is_empty()
            );
            view.stop(cx);
            view.force_stop(cx);
            // This worker actually loads the store, chooses its append offset and publishes its rows.
            view.hold_turn_worker = false;
            view.input
                .update(cx, |i, cx| i.set_text("Next request".into(), cx));
            view.send(cx);
        })
        .unwrap();
    cx.run_until_parked();
    window
        .update(cx, |view, _, cx| {
            let stored = locked(&view.store)
                .unwrap()
                .load(view.summary.id)
                .unwrap()
                .rows;
            let prompts: Vec<_> = stored
                .iter()
                .filter(|r| r.is_prompt())
                .map(|r| r.text.as_str())
                .collect();
            assert_eq!(prompts, ["Keep my attachment", "Next request"]);
            assert_eq!(attachments::paths(&stored[1]).unwrap(), [file]);
            assert_eq!(view.transcript.read(cx).source_rows(), stored);
        })
        .unwrap();
}

#[gpui::test]
fn forced_stop_retries_a_failed_history_read_once_and_delivers_the_waiting_send_once(
    cx: &mut TestAppContext,
) {
    for persistent in [false, true] {
        let window = held_turn(cx, "First request");
        let store = window
            .update(cx, |view, _, cx| {
                view.stop(cx);
                view.force_stop(cx);
                view.input
                    .update(cx, |i, cx| i.set_text("Send once".into(), cx));
                view.settings.plan = true;
                view.attachments.push("for-send.txt".into());
                view.send(cx);
                assert!(view.input.read(cx).content.is_empty());
                assert!(view.attachments.is_empty());
                assert!(!view.settings.plan);
                view.input
                    .update(cx, |i, cx| i.set_text("Next draft".into(), cx));
                view.attachments.push("for-draft.txt".into());
                view.settings.operator = true;
                view.reveal_search(0, "First".into(), cx);
                assert_eq!(view.history_actions.len(), 1);
                view.store.clone()
            })
            .unwrap();
        // The background read sees the same Store-unavailable error as a failed lock.
        // The test owns this store and can clear the error between attempts.
        assert!(
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _guard = store.lock().unwrap();
                panic!("temporarily unavailable test store");
            }))
            .is_err()
        );
        cx.run_until_parked();
        window
            .update(cx, |view, _, _| {
                assert!(view.loading && view.recovering_stop);
                assert_eq!(view.held_workers.len(), 1);
                assert_eq!(view.status, "Native session store unavailable");
            })
            .unwrap();
        if !persistent {
            store.clear_poison();
        }
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        if persistent {
            window
                .update(cx, |view, _, _| {
                    assert!(!view.loading && view.recovering_stop);
                    assert_eq!(view.history_actions.len(), 1);
                })
                .unwrap();
            // A second failure does not keep polling. A later explicit load can retry.
            store.clear_poison();
            cx.executor()
                .advance_clock(std::time::Duration::from_secs(10));
            cx.run_until_parked();
            window
                .update(cx, |view, _, cx| {
                    assert_eq!(view.held_workers.len(), 1);
                    view.load(cx);
                })
                .unwrap();
            cx.run_until_parked();
        }
        window
            .update(cx, |view, _, cx| {
                assert!(view.history_actions.is_empty());
                assert!(view.pending_search.is_none());
                assert_eq!(view.held_workers.len(), 2);
                assert_eq!(view.input.read(cx).content, "Next draft");
                assert_eq!(
                    view.attachments,
                    [std::path::PathBuf::from("for-draft.txt")]
                );
                assert!(view.settings.operator);
                assert_eq!(view.follow_ups.state.messages.len(), 1);
                let submitted = &view.follow_ups.state.messages[0];
                assert_eq!(submitted.text, "Send once");
                assert_eq!(submitted.mode.as_deref(), Some("plan"));
                assert_eq!(
                    submitted.attachments,
                    [std::path::PathBuf::from("for-send.txt")]
                );
                assert!(!view.launched.iter().any(|text| text == "Next draft"));
                assert_eq!(
                    view.launched
                        .iter()
                        .filter(|text| text.as_str() == "Send once")
                        .count(),
                    1
                );
            })
            .unwrap();
    }
}

#[gpui::test]
fn forced_stop_restores_text_saved_into_an_existing_row(cx: &mut TestAppContext) {
    let window = held_turn(cx, "Answer before Stop");
    window
        .update(cx, |view, _, cx| {
            let mut saved = view.transcript.read(cx).source_rows().to_vec();
            saved.last_mut().unwrap().text = "Already saved answer".into();
            locked(&view.store)
                .unwrap()
                .write_rows(view.summary.id, 0, &saved)
                .unwrap();
            view.stop(cx);
            view.force_stop(cx);
        })
        .unwrap();
    cx.run_until_parked();
    window
        .update(cx, |view, _, cx| {
            assert_eq!(
                view.transcript.read(cx).source_rows().last().unwrap().text,
                "Already saved answer"
            );
        })
        .unwrap();
}

#[gpui::test]
fn forced_stop_persists_cancelled_tools_only_for_the_interrupted_turn(cx: &mut TestAppContext) {
    let row = |role: &str, text: String| Row {
        role: role.into(),
        text,
        first: true,
        sent_at: None,
    };
    let tool = |state: &str, output: &str| {
        row(
            "tool",
            serde_json::json!({
                "id": "call", "name": "Bash", "input": "{}", "output": output, "state": state,
                "futureMetadata": [7]
            })
            .to_string(),
        )
    };
    let old_tool = tool("running", "old turn");
    let finished = tool("completed", "verified");
    let another_tool = tool("running", "other turn");
    let window = conversation(cx);
    window
        .update(cx, |view, _, cx| {
            let older = vec![row("user", "Earlier request".into()), old_tool.clone()];
            locked(&view.store)
                .unwrap()
                .write_rows(view.summary.id, 0, &older)
                .unwrap();
            view.transcript.update(cx, |v, cx| v.patch(0, older, cx));
            view.hold_turn_worker = true;
            view.launch_prompt("Interrupted request".into(), cx);
            let mut stored = view.transcript.read(cx).source_rows().to_vec();
            stored.extend([
                finished.clone(),
                tool("running", "partial output"),
                row("user", "Another window's request".into()),
                another_tool.clone(),
            ]);
            locked(&view.store)
                .unwrap()
                .write_rows(view.summary.id, 0, &stored)
                .unwrap();
            view.stop(cx);
            view.force_stop(cx);
        })
        .unwrap();
    cx.run_until_parked();
    window
        .update(cx, |view, _, cx| {
            let saved = locked(&view.store)
                .unwrap()
                .load(view.summary.id)
                .unwrap()
                .rows;
            assert_eq!(saved, view.transcript.read(cx).source_rows());
            let tools: Vec<_> = saved.iter().filter(|r| r.role == "tool").collect();
            assert_eq!(tools.len(), 4);
            assert_eq!(tools[0], &old_tool);
            assert_eq!(tools[1], &finished);
            let cancelled: serde_json::Value = serde_json::from_str(&tools[2].text).unwrap();
            assert_eq!(cancelled["state"], "cancelled");
            assert_eq!(cancelled["output"], "partial output");
            assert_eq!(cancelled["futureMetadata"], serde_json::json!([7]));
            assert_eq!(tools[3], &another_tool);
        })
        .unwrap();
}

#[gpui::test]
fn forced_stop_recovers_the_persisted_id_only_for_the_matching_provider_and_account(
    cx: &mut TestAppContext,
) {
    // The worker saved a different Claude ID while the old view still showed its
    // previous one. If another provider or account is armed, that ID belongs to
    // the outgoing side of the handoff.
    for (selected, account, switched) in [
        ("claude", "first", false),
        ("codex", "first", true),
        ("claude", "second", true),
    ] {
        let window = held_turn(cx, "First prompt");
        window
            .update(cx, |view, _, cx| {
                view.summary.provider = selected.into();
                view.settings.account.id = account.into();
                view.summary.provider_id = Some("stale-active".into());
                if switched {
                    view.settings.pending_provider_switch =
                        Some(monocode_core::agent::ProviderSwitch {
                            from: "claude".into(),
                            account: monocode_core::accounts::Profile {
                                id: "first".into(),
                                ..Default::default()
                            },
                            provider_id: Some("stale-outgoing".into()),
                            ..Default::default()
                        });
                }
                let mut saved = view.settings.clone();
                let active_id = if let Some(source) = saved.pending_provider_switch.as_mut() {
                    source.provider_id = Some("saved-claude".into());
                    "selected-session"
                } else {
                    "saved-claude"
                };
                {
                    let db = locked(&view.store).unwrap();
                    db.change_provider(view.summary.id, selected).unwrap();
                    db.save_agent_settings(view.summary.id, &saved).unwrap();
                    db.provider_id(view.summary.id, active_id).unwrap();
                }
                view.stop(cx);
                view.force_stop(cx);
                view.defer_history_action(
                    move |this, _| {
                        assert_eq!(this.summary.provider_id.as_deref(), Some(active_id));
                        if switched {
                            assert_eq!(
                                this.settings
                                    .pending_provider_switch
                                    .as_ref()
                                    .unwrap()
                                    .provider_id
                                    .as_deref(),
                                Some("saved-claude")
                            );
                        }
                    },
                    cx,
                );
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, _, _| {
                assert!(!view.recovering_stop);
                assert!(view.history_actions.is_empty());
                if switched {
                    let saved = locked(&view.store)
                        .unwrap()
                        .agent_settings(view.summary.id)
                        .unwrap()
                        .unwrap();
                    assert_eq!(
                        saved
                            .pending_provider_switch
                            .unwrap()
                            .provider_id
                            .as_deref(),
                        Some("saved-claude")
                    );
                }
            })
            .unwrap();
    }
}

#[gpui::test]
fn forced_stop_keeps_a_completed_handoff_from_resetting_the_new_session(cx: &mut TestAppContext) {
    let window = held_turn(cx, "Switched request");
    window
        .update(cx, |view, _, cx| {
            view.summary.provider = "claude".into();
            view.settings.pending_provider_switch = Some(monocode_core::agent::ProviderSwitch {
                from: "codex".into(),
                ..Default::default()
            });
            // The worker completed the handoff and received the new provider's ID.
            // Both UI updates were missed.
            let mut saved = view.settings.clone();
            saved.pending_provider_switch = None;
            {
                let db = locked(&view.store).unwrap();
                db.change_provider(view.summary.id, "claude").unwrap();
                db.save_agent_settings(view.summary.id, &saved).unwrap();
                db.provider_id(view.summary.id, "incoming-claude").unwrap();
            }
            view.stop(cx);
            view.force_stop(cx);
        })
        .unwrap();
    cx.run_until_parked();
    window
        .update(cx, |view, _, _| {
            assert_eq!(view.summary.provider_id.as_deref(), Some("incoming-claude"));
            assert!(view.settings.pending_provider_switch.is_none());
        })
        .unwrap();
}

#[gpui::test]
fn forced_stop_removes_an_acknowledged_steer_and_keeps_new_queue_entries(cx: &mut TestAppContext) {
    use monocode_core::follow_up::Message;
    let window = held_turn(cx, "Previous request");
    window
        .update(cx, |view, _, cx| {
            let message = Message {
                id: "sent".into(),
                text: "Steered request".into(),
                ..Default::default()
            };
            view.follow_ups.sending = Some(message.id.clone());
            view.follow_ups.state.messages.push(message.clone());
            let mut rows = view.transcript.read(cx).source_rows().to_vec();
            rows.push(Row {
                role: "user".into(),
                text: message.text,
                first: true,
                sent_at: None,
            });
            // Acceptance happened in the worker. Its UI notification never arrived.
            locked(&view.store)
                .unwrap()
                .write_rows_with_message(view.summary.id, 0, &rows, Some(&message.id))
                .unwrap();
            view.stop(cx);
            view.force_stop(cx);
            assert!(
                view.follow_ups.state.messages[0].error.is_none(),
                "no premature Retry"
            );
            view.follow_ups.state.messages.push(Message {
                id: "later".into(),
                text: "Unsent request".into(),
                ..Default::default()
            });
            view.save_follow_ups(cx);
        })
        .unwrap();
    cx.run_until_parked();
    window
        .update(cx, |view, _, cx| {
            let queued = &view.follow_ups.state.messages;
            assert_eq!(queued.len(), 1);
            assert_eq!(queued[0].id, "later");
            assert!(queued[0].error.is_none());
            assert!(view.follow_ups.sending.is_none());
            assert_eq!(
                locked(&view.store)
                    .unwrap()
                    .follow_ups(view.summary.id)
                    .unwrap()
                    .messages,
                *queued
            );
            assert_eq!(
                view.transcript
                    .read(cx)
                    .source_rows()
                    .iter()
                    .filter(|r| r.text == "Steered request")
                    .count(),
                1
            );
        })
        .unwrap();
}

#[gpui::test]
fn a_stop_while_no_turn_runs_never_force_settles_the_finished_turn(cx: &mut TestAppContext) {
    let window = held_turn(cx, "Finished turn");
    window
        .update(cx, |view, _, cx| {
            let mut done = crate::runtime::final_update_for_test("Ready");
            done.start = view.transcript.read(cx).source_rows().len();
            view.held_workers[0].try_send(done).unwrap();
        })
        .unwrap();
    cx.run_until_parked();
    window
        .update(cx, |view, _, cx| {
            assert!(
                view.turn_lease.is_none(),
                "the settled turn's lease is gone"
            );
            // A compaction: busy, but no launched turn and no lease.
            view.busy = true;
            view.stop(cx);
            assert!(view.stopping);
        })
        .unwrap();
    cx.executor().advance_clock(STOP_GRACE + STOP_FINISH_GRACE);
    cx.run_until_parked();
    window
        .update(cx, |view, _, _| {
            assert!(view.retired_sessions.is_empty());
            assert!(view.stopping, "the compaction's own worker settles it");
        })
        .unwrap();
}
