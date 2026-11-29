use super::*;
use monocode_core::transcript::Transcript;

#[test]
fn unreadable_location_keeps_the_same_journal_for_retry_but_a_missing_session_sets_it_aside() {
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let dir =
        Temp(std::env::temp_dir().join(format!("reply-owner-{}", monocode_core::mono::new_id())));
    fs::create_dir_all(&dir.0).unwrap();
    let db = Store::open_monocode(&dir.0.join("sessions.db")).unwrap();
    let session = db.create("claude", dir.0.to_str().unwrap()).unwrap().id;
    // A hidden worker still owns its original local transcript.
    let writer = rusqlite::Connection::open(dir.0.join("sessions.db")).unwrap();
    writer
        .execute(
            "UPDATE sessions SET sidebar_hidden=1 WHERE id=?1",
            [db.persisted_session_id(session).unwrap()],
        )
        .unwrap();
    assert!(!db.sessions().unwrap().iter().any(|s| s.id == session));
    assert!(owner(&db, session).unwrap().is_some());
    let loc = format!("cloud-location:{session}");
    let mut after = Transcript::default();
    after.begin("assistant");
    after.append("recover this reply");
    let reply = Reply {
        session,
        owner: owner(&db, session).unwrap().unwrap(),
        before: revision(&[]).unwrap(),
        after: revision(&after.rows).unwrap(),
        ranges: vec![(0, after.rows.clone())],
    };
    let journal = journal_dir(&db).unwrap().join(format!("{session}.json"));
    let bytes = serde_json::to_vec(&reply).unwrap();
    write_private(&journal, &bytes).unwrap();
    db.save_setting(&loc, "{unreadable").unwrap();
    let store = Arc::new(Mutex::new(db));
    recover_journals(&store);
    assert!(save_pending(&store, session).is_err());
    assert_eq!(fs::read(&journal).unwrap(), bytes);
    assert!(
        locked(&store)
            .unwrap()
            .load(session)
            .unwrap()
            .rows
            .is_empty()
    );

    locked(&store).unwrap().save_setting(&loc, "").unwrap();
    save_pending(&store, session).unwrap();
    assert!(!journal.exists());
    assert_eq!(
        locked(&store).unwrap().load(session).unwrap().rows,
        after.rows
    );

    write_private(&journal, &bytes).unwrap();
    let cloud = r#"{"cloud":{"backend":"codespaces","name":"fixture"},"environmentId":"env","hostSessionId":"remote"}"#;
    locked(&store).unwrap().save_setting(&loc, cloud).unwrap();
    recover_journals(&store);
    assert!(!journal.exists());
    locked(&store).unwrap().save_setting(&loc, "").unwrap();

    write_private(&journal, &bytes).unwrap();
    locked(&store).unwrap().delete(session).unwrap();
    recover_journals(&store);
    assert!(!journal.exists());
    assert_eq!(
        fs::read_dir(journal.parent().unwrap())
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().contains(".stale-"))
            .count(),
        2,
    );
}
