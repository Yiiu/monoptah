//! Native-only delivery evidence. Each transition is one guarded SQLite write.
use super::{shared, Store};
use crate::follow_up::{Message, SendAttempt, SendSettings, SendState};
use crate::provider::Kind;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

const TABLE: &str = "native_send_attempts";
const CREATE_TABLE: &str = "
    CREATE TABLE IF NOT EXISTS native_send_attempts (
        session_id TEXT NOT NULL,
        message_id TEXT NOT NULL,
        attempt_id TEXT NOT NULL,
        state TEXT NOT NULL,
        payload TEXT NOT NULL,
        PRIMARY KEY (session_id, message_id)
    )";

#[derive(Serialize, Deserialize)]
struct Payload {
    message: Message,
    settings: SendSettings,
    provider: String,
    binding: Option<String>,
}

impl Payload {
    fn into_attempt(self, id: String, state: SendState) -> SendAttempt {
        SendAttempt {
            id,
            message: self.message,
            settings: self.settings,
            provider: self.provider,
            binding: self.binding,
            state,
        }
    }
}

impl Store {
    fn send_attempts_writable(&self) -> Result<&Connection, String> {
        if self.shared.is_some() {
            self.shared_writable()?;
        }
        let conn = self
            .native_db()
            .ok_or("Local send storage is unavailable")?;
        if !shared::has_table(conn, TABLE)? {
            conn.execute_batch(CREATE_TABLE)
                .map_err(|error| error.to_string())?;
        }
        Ok(conn)
    }

    /// Persist a submitted message whose attachment paths have already been retained.
    /// The caller snapshots files before locking the session database.
    pub fn prepare_send_attempt(
        &self,
        session: i64,
        message: Message,
        settings: SendSettings,
        provider: Kind,
        binding: Option<&str>,
    ) -> Result<SendAttempt, String> {
        if session < 0
            || message.id.trim().is_empty()
            || !matches!(provider, Kind::Claude | Kind::Codex)
        {
            return Err("Local send recovery requires a Claude or Codex message identity".into());
        }
        let conn = self.send_attempts_writable()?;
        let session_key = self.persisted_session_id(session)?;
        let payload = Payload {
            message,
            settings,
            provider: provider.id().to_owned(),
            binding: binding.map(str::to_owned),
        };
        let serialized = serde_json::to_string(&payload).map_err(|error| error.to_string())?;
        let id = uuid::Uuid::new_v4().to_string();
        let changed = conn
            .execute(
                "INSERT INTO native_send_attempts(session_id,message_id,attempt_id,state,payload)
             VALUES(?1,?2,?3,'prepared',?4)
             ON CONFLICT(session_id,message_id) DO UPDATE SET
                 attempt_id=excluded.attempt_id,state=excluded.state,payload=excluded.payload
             WHERE native_send_attempts.state IN ('prepared','rejected')",
                params![session_key, payload.message.id, id, serialized],
            )
            .map_err(|error| error.to_string())?;
        if changed == 0 {
            return Err(
                "This message has already reached the transport and cannot be retried".into(),
            );
        }
        Ok(payload.into_attempt(id, SendState::Prepared))
    }

    /// Grant this exact attempt one write. A second call cannot send it again.
    pub fn mark_send_writing(
        &self,
        session: i64,
        message: &str,
        attempt: &str,
        binding: Option<&str>,
    ) -> Result<(), String> {
        let conn = self.send_attempts_writable()?;
        let changed = conn
            .execute(
                "UPDATE native_send_attempts
                 SET state='writing',
                     payload=json_set(payload, '$.binding', COALESCE(?4, json_extract(payload, '$.binding')))
                 WHERE session_id=?1 AND message_id=?2 AND attempt_id=?3 AND state='prepared'
                   AND (?4 IS NULL OR json_extract(payload, '$.binding') IS NULL
                                   OR json_extract(payload, '$.binding') = ?4)",
                params![self.persisted_session_id(session)?, message, attempt, binding],
            )
            .map_err(|error| error.to_string())?;
        if changed == 0 {
            return Err("This send attempt is no longer available to write".into());
        }
        Ok(())
    }

    /// Returns true only when reliable evidence advanced the exact writing attempt.
    pub fn settle_send_attempt(
        &self,
        session: i64,
        message: &str,
        attempt: &str,
        state: SendState,
    ) -> Result<bool, String> {
        if !matches!(state, SendState::Delivered | SendState::Rejected) {
            return Err("Send evidence must confirm delivery or rejection".into());
        }
        let conn = self.send_attempts_writable()?;
        let changed = conn
            .execute(
                "UPDATE native_send_attempts SET state=?4
             WHERE session_id=?1 AND message_id=?2 AND attempt_id=?3 AND state='writing'",
                params![
                    self.persisted_session_id(session)?,
                    message,
                    attempt,
                    state.as_str()
                ],
            )
            .map_err(|error| error.to_string())?;
        Ok(changed != 0)
    }

    pub fn send_attempts(&self, session: i64) -> Result<Vec<SendAttempt>, String> {
        let Some(conn) = self.native_db() else {
            return Ok(Vec::new());
        };
        if !shared::has_table(conn, TABLE)? {
            return Ok(Vec::new());
        }
        let mut query = conn.prepare(
            "SELECT attempt_id,state,payload FROM native_send_attempts WHERE session_id=?1 ORDER BY rowid",
        ).map_err(|error| error.to_string())?;
        let rows = query
            .query_map([self.persisted_session_id(session)?], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(|error| error.to_string())?;
        rows.map(|row| {
            let (id, state, payload) = row.map_err(|error| error.to_string())?;
            let payload: Payload =
                serde_json::from_str(&payload).map_err(|error| error.to_string())?;
            Ok(payload.into_attempt(id, SendState::parse(&state)?))
        })
        .collect()
    }

    /// Discard a provably unsent message. A lost race with the writer leaves its evidence intact.
    pub fn discard_send_attempt(&self, session: i64, message: &str) -> Result<bool, String> {
        let Some(conn) = self.native_db() else {
            return Ok(true);
        };
        if !shared::has_table(conn, TABLE)? {
            return Ok(true);
        }
        let key = self.persisted_session_id(session)?;
        let changed = conn
            .execute(
                "UPDATE native_send_attempts SET state='discarded'
             WHERE session_id=?1 AND message_id=?2 AND state IN ('prepared','rejected')",
                params![key, message],
            )
            .map_err(|error| error.to_string())?;
        if changed != 0 {
            return Ok(true);
        }
        let state = conn
            .query_row(
                "SELECT state FROM native_send_attempts WHERE session_id=?1 AND message_id=?2",
                params![key, message],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|error| error.to_string())?;
        match state.as_deref().map(SendState::parse).transpose()? {
            None | Some(SendState::Discarded | SendState::Delivered) => Ok(true),
            Some(_) => Ok(false),
        }
    }

    pub(super) fn delete_send_attempts(&self, session_key: &str) -> Result<(), String> {
        if let Some(conn) = self.native_db() {
            if shared::has_table(conn, TABLE)? {
                conn.execute(
                    "DELETE FROM native_send_attempts WHERE session_id=?1",
                    [session_key],
                )
                .map_err(|error| error.to_string())?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{AccessMode, Settings};

    fn message(id: &str) -> Message {
        Message {
            id: id.into(),
            text: "same visible message".into(),
            ..Default::default()
        }
    }

    #[test]
    fn exact_generation_claim_and_receipt_survive_other_openers_and_restart() {
        for shared in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("send.db");
            let open = || {
                if shared {
                    Store::open_monocode(&path)
                } else {
                    Store::open(&path)
                }
                .unwrap()
            };
            let first = open();
            let session = first.create("claude", "/work/native").unwrap().id;
            let second = open();
            let settings = SendSettings::capture(
                Some("model-choice"),
                &Settings {
                    access: AccessMode::ReadOnly,
                    ..Default::default()
                },
            );
            let attempt = |store: &Store, name: &str| {
                store.prepare_send_attempt(
                    session,
                    message(name),
                    settings.clone(),
                    Kind::Claude,
                    Some("bound-session"),
                )
            };

            assert!(second.send_attempts(session).unwrap().is_empty());
            let old = attempt(&first, "a").unwrap();
            let current = attempt(&second, "a").unwrap();
            assert_ne!(old.id, current.id);
            assert!(first
                .mark_send_writing(session, "a", &old.id, None)
                .is_err());
            assert!(first
                .mark_send_writing(session, "a", &current.id, Some("wrong-session"))
                .is_err());
            first
                .mark_send_writing(session, "a", &current.id, Some("bound-session"))
                .unwrap();
            assert!(second
                .mark_send_writing(session, "a", &current.id, None)
                .is_err());
            assert!(attempt(&second, "a").is_err());
            assert!(attempt(&second, "b").is_ok());
            assert!(!first
                .settle_send_attempt(session, "a", &old.id, SendState::Delivered)
                .unwrap());
            drop(first);
            drop(second);

            let restart = open();
            let pending = restart.send_attempts(session).unwrap();
            assert_eq!(pending[0].state, SendState::Writing);
            assert_eq!(pending[0].settings, settings);
            assert_eq!(pending[0].binding.as_deref(), Some("bound-session"));
            assert_eq!(pending[1].state, SendState::Prepared);
            assert!(attempt(&restart, "a").is_err());
            assert!(restart
                .settle_send_attempt(session, "a", &current.id, SendState::Delivered)
                .unwrap());
            assert!(!restart
                .settle_send_attempt(session, "a", &current.id, SendState::Rejected)
                .unwrap());
            assert!(attempt(&restart, "a").is_err());
            assert_eq!(
                restart.send_attempts(session).unwrap()[0].state,
                SendState::Delivered
            );

            let b = &pending[1];
            restart
                .mark_send_writing(session, "b", &b.id, None)
                .unwrap();
            assert!(restart
                .settle_send_attempt(session, "b", &b.id, SendState::Rejected)
                .unwrap());
            let retry = attempt(&restart, "b").unwrap();
            assert_ne!(retry.id, b.id);
            assert!(!restart
                .settle_send_attempt(session, "b", &b.id, SendState::Delivered)
                .unwrap());
        }
    }

    #[test]
    fn deferred_send_evidence_is_separate_from_desktop_schema_and_removed_with_the_session() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("desktop.db");
        let mut store = Store::open_monocode(&path).unwrap();
        let id = store.create("codex", "/work/native").unwrap().id;
        let key = store.persisted_session_id(id).unwrap();
        let attempt = store
            .prepare_send_attempt(
                id,
                message("queued"),
                SendSettings::default(),
                Kind::Codex,
                None,
            )
            .unwrap();
        assert_eq!(attempt.state, SendState::Prepared);
        assert!(!shared::has_table(&store.conn, TABLE).unwrap());
        store.delete(id).unwrap();
        let rows = store
            .native_db()
            .unwrap()
            .query_row(
                "SELECT count(*) FROM native_send_attempts WHERE session_id=?1",
                [&key],
                |row| row.get::<_, i64>(0),
            )
            .unwrap();
        assert_eq!(rows, 0);
    }

    #[test]
    fn projection_keeps_desktop_queue_order_and_does_not_replay_uncertain_attempts() {
        use crate::follow_up::State;
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_monocode(&dir.path().join("desktop.db")).unwrap();
        let id = store.create("codex", "/work/native").unwrap().id;
        let prepare = |name| {
            store
                .prepare_send_attempt(
                    id,
                    message(name),
                    SendSettings::default(),
                    Kind::Codex,
                    None,
                )
                .unwrap()
        };

        let writing = prepare("writing");
        store
            .mark_send_writing(id, "writing", &writing.id, Some("wire-thread"))
            .unwrap();
        assert_eq!(
            store.send_attempts(id).unwrap()[0].binding.as_deref(),
            Some("wire-thread")
        );
        store
            .save_setting(&format!("mono-delivered:{id}:writing"), "1")
            .unwrap();
        let delivered = prepare("delivered");
        store
            .mark_send_writing(id, "delivered", &delivered.id, Some("wire-thread"))
            .unwrap();
        store
            .settle_send_attempt(id, "delivered", &delivered.id, SendState::Delivered)
            .unwrap();
        let _direct = prepare("direct");
        store
            .save_follow_ups(
                id,
                &State {
                    messages: vec![
                        message("existing"),
                        Message {
                            text: "canonical queue text".into(),
                            ..message("writing")
                        },
                        message("delivered"),
                    ],
                    ..Default::default()
                },
            )
            .unwrap();

        let recovered = store.follow_ups(id).unwrap();
        assert!(recovered.paused);
        assert_eq!(
            recovered
                .messages
                .iter()
                .map(|m| m.id.as_str())
                .collect::<Vec<_>>(),
            ["existing", "writing", "direct"]
        );
        assert_eq!(recovered.messages[1].text, "canonical queue text");
        assert!(recovered.messages[1].delivery_unconfirmed());
        assert!(recovered.messages[2].requires_explicit_retry());
        assert!(!store.discard_send_attempt(id, "writing").unwrap());
        assert!(store.discard_send_attempt(id, "direct").unwrap());
        assert!(!store
            .follow_ups(id)
            .unwrap()
            .messages
            .iter()
            .any(|m| m.id == "direct"));
    }
}
