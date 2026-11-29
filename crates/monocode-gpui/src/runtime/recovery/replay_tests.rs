use super::*;

#[test]
fn one_retry_evaluates_every_journal_for_the_session_and_notifies_readers() {
    let root = std::env::temp_dir().join(monocode_core::mono::new_id());
    fs::create_dir(&root).unwrap();
    let db = Store::open(&root.join("sessions.db")).unwrap();
    let id = db.create("claude", "/project").unwrap().id;
    let separate = rusqlite::Connection::open(db.database_path()).unwrap();
    separate
        .execute_batch(
            "CREATE TRIGGER delayed_reply BEFORE INSERT ON native_rows
         BEGIN SELECT RAISE(ABORT,'storage unavailable'); END",
        )
        .unwrap();
    let journals = journal_dir(&db).unwrap();
    let baseline = db.load(id).unwrap();
    for answer in ["First pending reply", "Competing pending reply"] {
        let mut transcript = Transcript::default();
        transcript.begin("assistant");
        transcript.append(answer);
        let reply = Reply {
            session: id,
            owner: owner(&db, id).unwrap().unwrap(),
            before: revision(&baseline.rows).unwrap(),
            after: revision(&transcript.rows).unwrap(),
            ranges: vec![(0, transcript.rows)],
        };
        let path = journals.join(format!("{id}_{}.json", monocode_core::mono::new_id()));
        write_private(&path, &serde_json::to_vec(&reply).unwrap()).unwrap();
    }
    let store = Arc::new(Mutex::new(db));
    recover_journals(&store);
    recover_journals(&store);
    assert_eq!(pending()[&key(&store, id)].len(), 2);
    let (before_retry, notice) = load_history(&store, id).unwrap();
    let notice = notice.unwrap();
    assert_eq!(notice.status, REPLY_RETAINED);
    assert!(!notice.settled.is_closed());
    separate
        .execute_batch("DROP TRIGGER delayed_reply")
        .unwrap();
    save_pending(&store, id).unwrap();
    assert!(notice.settled.is_closed());
    let (after_retry, notice) = load_history(&store, id).unwrap();
    assert!(notice.is_none());
    assert_eq!(after_retry.rows, before_retry.rows);
    let files = fs::read_dir(&journals)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect::<Vec<_>>();
    assert_eq!(files.len(), 1);
    assert!(files[0].to_string_lossy().contains(".stale-"));
    drop(separate);
    drop(store);
    let _ = fs::remove_dir_all(root);
}
