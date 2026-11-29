use super::*;

fn empty_session(window: WindowHandle<Shell>, caller: i64, cx: &mut TestAppContext) -> i64 {
    let id = window
        .update(cx, |shell, _, cx| {
            let mut summary = locked(&shell.store)
                .unwrap()
                .create("codex", &shell.sessions[&caller].read(cx).summary.cwd)
                .unwrap();
            summary.provider = "fixture".into();
            let id = summary.id;
            shell.add(summary, cx);
            shell.sessions[&id].update(cx, |v, cx| v.load(cx));
            id
        })
        .unwrap();
    cx.run_until_parked();
    id
}

fn reload_shell(window: WindowHandle<Shell>, cx: &mut TestAppContext) {
    window
        .update(cx, |shell, _, cx| {
            let store = shell.store.clone();
            let summaries = shell
                .session_summaries
                .values()
                .map(|s| {
                    shell
                        .sessions
                        .get(&s.id)
                        .map(|v| v.read(cx).summary.clone())
                        .unwrap_or_else(|| s.clone())
                })
                .collect();
            let cwd = shell.workspace.project.clone();
            let saved = Some(serde_json::to_string(&shell.workspace).unwrap());
            *shell = Shell::new(store, summaries, cwd, saved, cx);
        })
        .unwrap();
    cx.run_until_parked();
}

#[gpui::test]
fn operator_reports_a_completed_worker_with_a_reply_waiting_to_save(cx: &mut TestAppContext) {
    let (window, _, caller) = completion_setup(cx);
    let worker = completion_worker(window, caller, "retained", cx);
    window
        .update(cx, |shell, _, cx| {
            shell.sessions[&worker].update(cx, |view, cx| {
                view.busy = false;
                view.install_transfer(view.settings.clone(), None, cx);
                view.finish_for_test(crate::runtime::recovery::REPLY_RETAINED);
                view.agent_outcome = Some(monocode_core::agent_status::Outcome::Completed);
                let start = view.transcript.read(cx).source_rows().len();
                view.transcript.update(cx, |transcript, cx| {
                    transcript.patch(
                        start,
                        vec![monocode_core::transcript::Row {
                            role: "assistant".into(),
                            text: "Retained worker final answer".into(),
                            first: true,
                            sent_at: None,
                        }],
                        cx,
                    );
                });
                cx.emit(SessionChanged);
            });
        })
        .unwrap();
    end_completion_origin(window, caller, cx);
    let reports = completion_prompts(window, caller, cx);
    assert_eq!(reports.len(), 1);
    assert!(reports[0].contains(&format!("Session {worker}: retained\nOutcome: completed")));
    assert!(reports[0].contains("Retained worker final answer"));
}

#[gpui::test]
fn operator_completion_empty_failure_does_not_block_other_workers(cx: &mut TestAppContext) {
    let (window, _, caller) = completion_setup(cx);
    let empty = empty_session(window, caller, cx);
    let other = completion_worker(window, caller, "other", cx);
    window
        .update(cx, |shell, _, cx| {
            assert!(
                shell.sessions[&empty].read(cx).worker_outcome().is_none(),
                "a fresh empty chat is not a completed worker"
            );
            shell
                .arm_operator_completion(
                    caller,
                    OperatorCompletionGroup::Turn(41),
                    empty,
                    "empty".into(),
                )
                .unwrap();
            shell.sessions[&empty].update(cx, |v, cx| {
                let summary = v.summary.clone();
                let settings = Settings {
                    worktree_removed: true,
                    ..v.settings.clone()
                };
                v.worktree_deleted(summary, settings, cx);
                assert!(!v.summary.has_messages);
            });
        })
        .unwrap();
    end_completion_origin(window, caller, cx);
    assert!(completion_prompts(window, caller, cx).is_empty());
    finish_completion_worker(window, other, cx);
    let reports = completion_prompts(window, caller, cx);
    assert_eq!(reports.len(), 1);
    assert!(reports[0].contains(&format!("Session {empty}: empty\nOutcome: failed")));
    assert!(reports[0].contains(&format!("Session {other}: other\nOutcome: completed")));
}

#[gpui::test]
fn operator_completion_restart_reports_empty_interrupted_worker(cx: &mut TestAppContext) {
    let (window, _, caller) = completion_setup(cx);
    let empty = empty_session(window, caller, cx);
    window
        .update(cx, |shell, _, cx| {
            shell
                .arm_operator_completion(
                    caller,
                    OperatorCompletionGroup::Turn(41),
                    empty,
                    "empty".into(),
                )
                .unwrap();
            shell.sessions[&caller].update(cx, |v, _| v.busy = false);
            shell.sessions.remove(&empty);
            shell.restore_operator_completions(cx);
        })
        .unwrap();
    cx.run_until_parked();
    let reports = completion_prompts(window, caller, cx);
    assert_eq!(reports.len(), 1);
    assert!(reports[0].contains(&format!("Session {empty}: empty\nOutcome: stopped")));
}

#[gpui::test]
fn operator_completion_send_rejects_removed_worktree_without_a_subscription(
    cx: &mut TestAppContext,
) {
    let (window, _, caller) = completion_setup(cx);
    let other = completion_worker(window, caller, "other", cx);
    let empty = empty_session(window, caller, cx);
    window
        .update(cx, |shell, _, cx| {
            shell.sessions[&empty].update(cx, |v, cx| {
                v.worktree_deleted(
                    v.summary.clone(),
                    Settings {
                        worktree_removed: true,
                        ..v.settings.clone()
                    },
                    cx,
                );
            });
        })
        .unwrap();
    let error = call(
        window,
        caller,
        "removed-worktree",
        "sessions.send",
        json!({
            "sessionId":empty,"prompt":"Do not accept this prompt","notifyOnComplete":true
        }),
        cx,
    )
    .unwrap_err();
    assert!(error.to_lowercase().contains("worktree"));
    window
        .read_with(cx, |shell, cx| {
            assert_eq!(shell.operator_subscriptions[&caller].len(), 1);
            assert_eq!(shell.operator_subscriptions[&caller][0].session, other);
            assert!(
                shell.sessions[&empty]
                    .read(cx)
                    .input
                    .read(cx)
                    .content
                    .is_empty()
            );
            assert!(!shell.sessions[&empty].read(cx).summary.has_messages);
        })
        .unwrap();
}

#[gpui::test]
fn operator_completion_load_error_preserves_saved_state_until_recovery(cx: &mut TestAppContext) {
    let (window, other, caller) = completion_setup(cx);
    let worker = completion_worker(window, caller, "saved-worker", cx);
    let key = format!("operator-completions:{caller}");
    let broken = format!("operator-completions:{other}");
    let saved = window
        .update(cx, |shell, _, _| {
            let store = locked(&shell.store).unwrap();
            let saved = store.setting(&key).unwrap().unwrap();
            store
                .save_setting(&broken, "invalid subscription JSON")
                .unwrap();
            saved
        })
        .unwrap();
    reload_shell(window, cx);
    window
        .update(cx, |shell, _, cx| {
            let error = shell
                .arm_operator_completion(
                    caller,
                    OperatorCompletionGroup::Label("new".into()),
                    worker,
                    "new-worker".into(),
                )
                .unwrap_err();
            assert!(error.to_lowercase().contains("completion"));
            assert!(
                shell
                    .error
                    .as_deref()
                    .unwrap()
                    .to_lowercase()
                    .contains("completion")
            );
            shell.check_operator_completions(cx);
            let store = locked(&shell.store).unwrap();
            assert_eq!(
                store.setting(&key).unwrap().as_deref(),
                Some(saved.as_str())
            );
            assert_eq!(
                store.setting(&broken).unwrap().as_deref(),
                Some("invalid subscription JSON")
            );
            store.save_setting(&broken, "[]").unwrap();
        })
        .unwrap();
    reload_shell(window, cx);
    window
        .update(cx, |shell, _, _| {
            shell
                .arm_operator_completion(
                    caller,
                    OperatorCompletionGroup::Label("recovered".into()),
                    worker,
                    "recovered-worker".into(),
                )
                .unwrap();
        })
        .unwrap();
}

/// A second connection injects real SQLite statement failures into the GPUI fixture.
fn completion_database(
    cx: &mut TestAppContext,
) -> (WindowHandle<Shell>, i64, rusqlite::Connection) {
    let uri = format!(
        "file:operator-{}?mode=memory&cache=shared",
        monocode_core::mono::new_id()
    );
    let store = Store::open(std::path::Path::new(&uri)).unwrap();
    let db = rusqlite::Connection::open(uri).unwrap();
    let (window, _, caller) = crate::shell::tests::window_with_store(cx, store);
    hold_completion_origin(window, caller, cx);
    (window, caller, db)
}

#[gpui::test]
fn operator_rejected_ancestor_archive_preserves_the_workers_report(cx: &mut TestAppContext) {
    let (window, _, caller) = completion_setup(cx);
    let worker = completion_worker(window, caller, "ancestor", cx);
    window
        .update(cx, |shell, _, _| {
            shell.started_by.insert(caller, worker);
        })
        .unwrap();
    assert!(
        call(
            window,
            caller,
            "forbidden-archive",
            "sessions.archive",
            json!({"sessionId":worker}),
            cx
        )
        .unwrap_err()
        .contains("started by")
    );
    finish_completion_worker(window, worker, cx);
    end_completion_origin(window, caller, cx);
    assert_eq!(completion_prompts(window, caller, cx).len(), 1);
}

#[gpui::test]
fn operator_accepted_report_survives_failed_acknowledgement_and_restart_once(
    cx: &mut TestAppContext,
) {
    let (window, caller, db) = completion_database(cx);
    let worker = completion_worker(window, caller, "ack", cx);
    finish_completion_worker(window, worker, cx);
    db.execute_batch(
        r#"CREATE TRIGGER reject_ack BEFORE INSERT ON native_settings
        WHEN NEW.key LIKE 'operator-completions:%' AND instr(NEW.value, '"delivered":true') > 0
        BEGIN SELECT RAISE(ABORT, 'acknowledgement write failed'); END;"#,
    )
    .unwrap();
    end_completion_origin(window, caller, cx);
    assert_eq!(completion_prompts(window, caller, cx).len(), 1);
    window
        .update(cx, |shell, _, _| {
            let store = locked(&shell.store).unwrap();
            let subscriptions = store.operator_subscriptions().unwrap();
            let sub = &subscriptions[&caller][0];
            assert!(!sub.delivered);
            let id = sub.report_id.as_ref().unwrap();
            assert!(
                store
                    .setting(&format!("mono-delivered:{caller}:{id}"))
                    .unwrap()
                    .is_some()
            );
            assert!(
                shell
                    .error
                    .as_deref()
                    .unwrap()
                    .contains("acknowledgement write failed")
            );
        })
        .unwrap();
    db.execute_batch("DROP TRIGGER reject_ack").unwrap();
    reload_shell(window, cx);
    assert_eq!(completion_prompts(window, caller, cx).len(), 1);
    window
        .update(cx, |shell, _, _| {
            assert!(
                locked(&shell.store)
                    .unwrap()
                    .operator_subscriptions()
                    .unwrap()[&caller][0]
                    .delivered
            );
        })
        .unwrap();
}

#[gpui::test]
fn operator_failed_outcome_write_retries_while_sessions_are_idle(cx: &mut TestAppContext) {
    let (window, caller, db) = completion_database(cx);
    let worker = completion_worker(window, caller, "retry-outcome", cx);
    db.execute_batch(
        "CREATE TRIGGER reject_outcome BEFORE INSERT ON native_settings
        WHEN NEW.key LIKE 'operator-completions:%'
        BEGIN SELECT RAISE(ABORT, 'outcome write failed'); END;",
    )
    .unwrap();
    finish_completion_worker(window, worker, cx);
    end_completion_origin(window, caller, cx);
    assert!(completion_prompts(window, caller, cx).is_empty());
    db.execute_batch("DROP TRIGGER reject_outcome").unwrap();
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(3));
    cx.run_until_parked();
    assert_eq!(completion_prompts(window, caller, cx).len(), 1);
}

#[gpui::test]
fn operator_retry_recovers_prepared_worker_after_registration_failure(cx: &mut TestAppContext) {
    let (window, caller, db) = completion_database(cx);
    db.execute_batch(
        "CREATE TRIGGER reject_registration BEFORE INSERT ON native_settings
        WHEN NEW.key LIKE 'operator-completions:%'
        BEGIN SELECT RAISE(ABORT, 'registration failed'); END;",
    )
    .unwrap();
    let input = json!({"prompt":"Review the code", "title":"recover this worker", "harness":"codex", "notifyOnComplete":true});
    assert!(
        call(
            window,
            caller,
            "recover",
            "sessions.start",
            input.clone(),
            cx
        )
        .unwrap_err()
        .contains("registration failed")
    );
    let child = window
        .update(cx, |shell, _, _| {
            let store = locked(&shell.store).unwrap();
            let sessions = store.sessions().unwrap();
            assert_eq!(sessions.len(), 3);
            let child = sessions
                .iter()
                .find(|s| s.title == "recover this worker")
                .unwrap()
                .id;
            assert!(store.follow_ups(child).unwrap().draft.is_some());
            assert!(
                store
                    .setting(&app::receipt_key(caller, "recover"))
                    .unwrap()
                    .is_none()
            );
            child
        })
        .unwrap();
    db.execute_batch("DROP TRIGGER reject_registration")
        .unwrap();
    let result = call(
        window,
        caller,
        "recover",
        "sessions.start",
        input.clone(),
        cx,
    )
    .unwrap();
    assert_eq!(result["sessionId"], child);
    assert_eq!(
        call(window, caller, "recover", "sessions.start", input, cx).unwrap(),
        result
    );
    window
        .update(cx, |shell, _, _| {
            let store = locked(&shell.store).unwrap();
            assert_eq!(store.sessions().unwrap().len(), 3);
            assert_eq!(shell.started_by[&child], caller);
            assert_eq!(store.operator_subscriptions().unwrap()[&caller].len(), 1);
            assert_eq!(
                store
                    .load(child)
                    .unwrap()
                    .rows
                    .iter()
                    .filter(|r| r.role == "user" && r.first)
                    .count(),
                1
            );
        })
        .unwrap();
}

#[gpui::test]
fn operator_reused_worker_keeps_its_earlier_groups_outcome_and_prose(cx: &mut TestAppContext) {
    let (window, _, caller) = completion_setup(cx);
    let first = completion_worker_in_group(window, caller, "first", Some("pair"), cx);
    let second = completion_worker_in_group(window, caller, "second", Some("pair"), cx);
    finish_completion_worker(window, first, cx);
    call(window, caller, "reuse", "sessions.send", json!({
        "sessionId":first, "prompt":"Another turn", "notifyOnComplete":true, "notifyGroup":"again"
    }), cx).unwrap();
    finish_completion_worker(window, second, cx);
    end_completion_origin(window, caller, cx);
    let reports = completion_prompts(window, caller, cx);
    assert_eq!(reports.len(), 2);
    let pair = reports
        .iter()
        .find(|report| report.contains(&format!("Session {second}: second\nOutcome:")))
        .unwrap();
    assert!(pair.contains(&format!("Session {first}: first\nOutcome: completed")));
    assert!(
        pair.contains(&format!("Worker {first} final response")),
        "{pair}"
    );
}
