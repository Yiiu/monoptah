//! A view adapter over the desktop schema: no imported sessions, replacement IDs,
//! persistent native_* tables, or history conversion on open.
mod accounts;
pub(super) mod blocks;
mod cloud_rows;
mod edit;
mod index_search;
mod settings;
#[cfg(test)]
mod tests;
mod window;
pub use window::{HistoryPage, PAGE_TURNS};

use super::native_chunks;
use super::{Reminder, Session, Store};
use crate::surface::Surface;
use crate::{
    agent::Settings,
    context::Usage,
    transcript::{Row, Transcript},
};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
};

pub(super) struct Shared {
    columns: HashSet<String>,
    ids: RefCell<HashMap<i64, String>>,
    extras: RefCell<BTreeMap<String, String>>,
    extras_db: Option<Connection>,
    snapshots: RefCell<HashMap<i64, HistoryRevision>>,
    /// The first block sequence of each indexed Mono's row numbering.
    windows: RefCell<HashMap<i64, i64>>,
    queues: RefCell<HashMap<i64, String>>,
    /// The chunked-storage revision each session was last read or written at.
    /// A chunked save plans against this value and refuses when the stored
    /// revision moved: the revision guard blob sessions get from
    /// `snapshots`.
    native_revisions: RefCell<HashMap<i64, i64>>,
    /// The representation used by the last successful load or save. Revision
    /// counters in different representations cannot validate each other.
    storage_modes: RefCell<HashMap<i64, native_chunks::StorageMode>>,
    /// Whether sessions this store creates opt into the chunked backend.
    /// Off by default; the native runtime turns it on for the sessions it
    /// owns. Terminal (TUI) sessions never opt in — their transcript stays a
    /// desktop blob by contract.
    native_creation: std::cell::Cell<bool>,
    account_source: RefCell<Option<crate::accounts::Book>>,
    preferences: std::sync::Arc<crate::desktop_preferences::DesktopPreferences>,
    read_only: bool,
    /// The refusal every write path surfaces when a storage-mode marker in
    /// this database claims a version newer than this build understands.
    /// `None` when writes are allowed; reads never consult it.
    storage_mode_refusal: Option<String>,
}

/// A revision guard, rather than another owned copy of every rich source block.
/// Keep this small guard even when a view releases its history: pending writes
/// must still refuse a source edit made by another window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HistoryRevision([u8; 32]);

/// The exact source revision a successful turn write left behind.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ReplyRecoveryRevision(Option<(native_chunks::StorageMode, ReplySource)>);

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReplySource {
    Blob(HistoryRevision),
    Chunks(i64),
}
impl HistoryRevision {
    pub(crate) fn of(blocks: &[Value]) -> Self {
        let mut hash = Self::start(blocks.len());
        for block in blocks {
            Self::push(&mut hash, block);
        }
        Self(hash.finalize().into())
    }
    fn start(len: usize) -> Sha256 {
        let mut hash = Sha256::new();
        hash.update((len as u64).to_le_bytes());
        hash
    }
    fn push(hash: &mut Sha256, block: &Value) {
        fn size(hash: &mut Sha256, len: usize) {
            hash.update((len as u64).to_le_bytes());
        }
        fn value(hash: &mut Sha256, item: &Value) {
            match item {
                Value::Null => hash.update([0]),
                Value::Bool(boolean) => hash.update([1, u8::from(*boolean)]),
                Value::Number(number) => {
                    hash.update([2]);
                    // serde_json treats floating negative zero as equal to
                    // positive zero, while retaining its distinction from an integer.
                    let number = if number.is_f64() && number.as_f64() == Some(0.0) {
                        "0.0".into()
                    } else {
                        number.to_string()
                    };
                    size(hash, number.len());
                    hash.update(number.as_bytes());
                }
                Value::String(text) => {
                    hash.update([3]);
                    size(hash, text.len());
                    hash.update(text.as_bytes());
                }
                Value::Array(values) => {
                    hash.update([4]);
                    size(hash, values.len());
                    for item in values {
                        value(hash, item);
                    }
                }
                Value::Object(fields) => {
                    hash.update([5]);
                    size(hash, fields.len());
                    // Be canonical even if another crate enables preserve_order.
                    let mut fields: Vec<_> = fields.iter().collect();
                    fields.sort_unstable_by(|a, b| a.0.cmp(b.0));
                    for (key, item) in fields {
                        size(hash, key.len());
                        hash.update(key.as_bytes());
                        value(hash, item);
                    }
                }
            }
        }
        value(hash, block);
    }
    pub(crate) fn matches(&self, blocks: &[Value]) -> bool {
        *self == Self::of(blocks)
    }
}

fn sql<T>(result: rusqlite::Result<T>) -> Result<T, String> {
    result.map_err(|e| e.to_string())
}
fn parse<T: serde::de::DeserializeOwned>(raw: &str) -> Result<T, String> {
    serde_json::from_str(raw).map_err(|e| e.to_string())
}
/// Desktop app CLI requests name children `app-<caller>-<request>`.
/// Both parts can contain hyphens, so the longest existing caller wins.
fn started_caller<'a>(id: &'a str, ids: &HashSet<String>) -> Option<&'a str> {
    let rest = id.strip_prefix("app-")?;
    rest.match_indices('-')
        .rev()
        .map(|(index, _)| &rest[..index])
        .find(|candidate| ids.contains(*candidate))
}
pub(super) fn encode<T: serde::Serialize>(value: &T) -> Result<String, String> {
    serde_json::to_string(value).map_err(|e| e.to_string())
}
pub(crate) fn handle(id: &str) -> i64 {
    let bytes = Sha256::digest(id.as_bytes());
    (i64::from_le_bytes(bytes[..8].try_into().unwrap()) & ((1_i64 << 53) - 1)).max(1)
}
pub(super) fn has_table(conn: &Connection, table: &str) -> Result<bool, String> {
    sql(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        [table],
        |r| r.get(0),
    ))
}
/// Clock slack between a prompt's send time and its run's start.
const START_SLACK_MS: u64 = 1_000;
/// A prompt's run start. No run starts before its prompt was sent: an earlier
/// start was copied from another turn and marks a steer, not a new turn.
fn turn_start(block: &Value) -> Option<u64> {
    block["startedAt"].as_u64().filter(|at| {
        block["sentAt"]
            .as_u64()
            .is_none_or(|sent| at.saturating_add(START_SLACK_MS) >= sent)
    })
}
/// Turn keys are row offsets, including invisible document/card metadata rows.
/// Never substitute the session's current model for missing historical provenance.
pub(super) fn project_turns(
    blocks: &[Value],
) -> Result<HashMap<usize, crate::agent::TurnInfo>, String> {
    let mut turns = HashMap::new();
    let mut offset = 0;
    let mut root_turn = None;
    for block in blocks {
        let rows = blocks::project(std::slice::from_ref(block))?;
        record_turn(block, &rows, offset, &mut root_turn, &mut turns);
        offset += rows.len();
    }
    Ok(turns)
}

fn record_turn(
    block: &Value,
    rows: &[Row],
    offset: usize,
    root_turn: &mut Option<usize>,
    turns: &mut HashMap<usize, crate::agent::TurnInfo>,
) {
    let Some(prompt) = rows.iter().rposition(Row::is_prompt) else {
        return;
    };
    let turn = offset + prompt + 1;
    let model = &block["turnModel"];
    let duration = block["durationMs"].as_u64();
    let started_at = turn_start(block);
    let stopped = block["nativeStopped"] == true;
    if started_at.is_some() {
        *root_turn = Some(turn);
    }
    let joined_turn =
        (block["role"] == "user" && block["sentAt"].is_number() && started_at.is_none())
            .then_some(*root_turn)
            .flatten();
    let metrics = block
        .get("turnMetrics")
        .filter(|value| value.is_object())
        .and_then(|value| serde_json::from_value(value.clone()).ok());
    if model.is_object()
        || duration.is_some()
        || started_at.is_some()
        || metrics.is_some()
        || block["providerTurnId"].is_string()
        || joined_turn.is_some()
        || stopped
    {
        turns.insert(
            turn,
            crate::agent::TurnInfo {
                joined_turn,
                provider_turn_id: block["providerTurnId"].as_str().map(str::to_owned),
                provider: model["harness"].as_str().unwrap_or("").into(),
                model: model["name"].as_str().unwrap_or("").into(),
                model_id: model["id"].as_str().map(str::to_owned),
                duration_ms: duration.unwrap_or(0),
                duration_known: duration.is_some(),
                started_at,
                completed_at: started_at.and_then(|at| at.checked_add(duration.unwrap_or(0))),
                metrics,
                stopped,
            },
        );
    }
}

fn operator_prompt(block: &Value) -> bool {
    block["role"] == "user"
        && block["draft"] != true
        && block["internal"] != true
        && (block["monocode"] == true
            || ["mono", "monocode"].into_iter().any(|command| {
                crate::composer::consume_command(
                    block["text"].as_str().unwrap_or_default(),
                    command,
                )
                .is_some()
            }))
}

impl Store {
    fn save_encode<T: serde::Serialize>(&self, value: &T) -> Result<String, String> {
        let started = std::time::Instant::now();
        let result = encode(value);
        self.save_stats.update(|sample| {
            sample.encoding += started.elapsed();
            if let Ok(raw) = &result {
                sample.serialized_bytes += raw.len() as u64;
            }
        });
        result
    }

    /// Open the same sessions, notes and reminders as the desktop app. Only a
    /// brand-new file gets a schema; existing schema/data is not migrated.
    pub fn open_monocode(path: &Path) -> Result<Self, String> {
        Self::open_shared(path, false, None)
    }
    pub fn read_monocode(path: &Path) -> Result<Self, String> {
        Self::open_shared(path, true, None)
    }
    #[cfg(test)]
    pub(crate) fn read_monocode_with_preferences_for_test(
        path: &Path,
        preferences: std::sync::Arc<crate::desktop_preferences::DesktopPreferences>,
    ) -> Result<Self, String> {
        Self::open_shared(path, true, Some(preferences))
    }
    #[cfg(test)]
    pub(crate) fn open_monocode_with_preferences_for_test(
        path: &Path,
        preferences: std::sync::Arc<crate::desktop_preferences::DesktopPreferences>,
    ) -> Result<Self, String> {
        Self::open_shared(path, false, Some(preferences))
    }
    fn open_shared(
        path: &Path,
        read_only: bool,
        preferences: Option<std::sync::Arc<crate::desktop_preferences::DesktopPreferences>>,
    ) -> Result<Self, String> {
        let memory = path == Path::new(":memory:");
        let exists = !memory && path.exists();
        if !read_only && !exists {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
        }
        let flags = if read_only {
            OpenFlags::SQLITE_OPEN_READ_ONLY
        } else {
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE
        };
        let conn = sql(Connection::open_with_flags(path, flags))?;
        sql(conn.busy_timeout(std::time::Duration::from_secs(5)))?;
        sql(conn.execute_batch("PRAGMA foreign_keys=ON;"))?;
        if !exists && !read_only {
            sql(conn.execute_batch("PRAGMA journal_mode=WAL;"))?;
            let tx = sql(conn.unchecked_transaction())?;
            sql(tx.execute_batch(include_str!("shared_schema.sql")))?;
            // The chunked backend lives in this same database, but only a
            // brand-new file gains its tables: existing databases are
            // validated, never altered at open.
            sql(native_chunks::ensure_native_chunks_tables(&tx))?;
            sql(tx.commit())?;
        }
        let columns = sql(sql(conn.prepare("PRAGMA table_info(sessions)"))?
            .query_map([], |r| r.get::<_, String>(1)))?
        .collect::<rusqlite::Result<HashSet<_>>>()
        .map_err(|e| e.to_string())?;
        for required in [
            "id",
            "cwd",
            "harness",
            "model",
            "model_settings",
            "runtime_mode",
            "title",
            "provider_session_id",
            "blocks_json",
            "created_at",
            "updated_at",
        ] {
            if !columns.contains(required) {
                return Err(format!(
                    "Unsupported Monoptah database: missing sessions.{required}. No schema changes were made."
                ));
            }
        }
        // Open-time write barrier: a storage-mode marker newer than this build
        // keeps the whole connection read-only. Reads stay available, and every
        // write path surfaces the distinct UnsupportedStorageMode kind instead
        // of silently writing the older format alongside the newer one.
        let storage_mode_refusal = sql(native_chunks::unsupported_storage_mode_refusal(&conn))?;
        if !read_only {
            super::restrict_database_files(path);
        }
        let (extras, extras_db) = settings::open(path, read_only)?;
        let store = Self {
            conn,
            path: path.into(),
            save_stats: Default::default(),
            shared: Some(Shared {
                columns,
                ids: RefCell::new(HashMap::new()),
                extras: RefCell::new(extras),
                extras_db,
                snapshots: RefCell::new(HashMap::new()),
                windows: RefCell::new(HashMap::new()),
                queues: RefCell::new(HashMap::new()),
                native_revisions: RefCell::new(HashMap::new()),
                storage_modes: RefCell::new(HashMap::new()),
                native_creation: std::cell::Cell::new(false),
                account_source: RefCell::new(None),
                preferences: preferences.unwrap_or_else(|| {
                    std::sync::Arc::new(
                        path.parent()
                            .filter(|_| !memory)
                            .map(crate::desktop_preferences::DesktopPreferences::load)
                            .unwrap_or_default(),
                    )
                }),
                read_only,
                storage_mode_refusal,
            }),
        };
        // Register only identities here. No blocks_json is read at startup.
        let mut query = sql(store.conn.prepare("SELECT id FROM sessions"))?;
        for id in sql(query.query_map([], |r| r.get::<_, String>(0)))? {
            store.shared_register(&sql(id)?)?;
        }
        drop(query);
        Ok(store)
    }
    pub fn uses_monocode_schema(&self) -> bool {
        self.shared.is_some()
    }
    /// Where native-only tables live: the sidecar beside a desktop database,
    /// which the desktop schema never sees, or a prototype database itself.
    pub(super) fn native_db(&self) -> Option<&Connection> {
        match &self.shared {
            Some(shared) => shared.extras_db.as_ref(),
            None => Some(&self.conn),
        }
    }
    /// A read-only snapshot of desktop preferences, shared by this store's
    /// consumers. Reopening the store refreshes it without per-message WebKit I/O.
    pub fn desktop_preferences(&self) -> Option<&crate::desktop_preferences::DesktopPreferences> {
        self.shared
            .as_ref()
            .map(|shared| shared.preferences.as_ref())
    }

    pub(super) fn shared_search_reader(&self) -> Result<Self, String> {
        Self::open_shared(
            &self.path,
            true,
            self.shared
                .as_ref()
                .map(|shared| shared.preferences.clone()),
        )
    }

    /// Resolve only a persisted identity; unlike CLI handle parsing this never
    /// treats a stale numeric-looking desktop ID as an existing session.
    pub fn resolve_existing_session_id(&self, id: &str) -> Option<i64> {
        if self.shared.is_some() {
            let exists = self
                .conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sessions WHERE id=?1)",
                    [id],
                    |r| r.get::<_, bool>(0),
                )
                .ok()?;
            return exists.then(|| self.shared_register(id).ok()).flatten();
        }
        let id = id.parse::<i64>().ok()?;
        self.sessions()
            .ok()?
            .iter()
            .any(|s| s.id == id)
            .then_some(id)
    }
    /// Recovery and resume must also see chats deliberately hidden from the sidebar.
    pub fn local_session_identity(
        &self,
        id: i64,
    ) -> Result<Option<super::LocalSessionIdentity>, String> {
        let (query, key) = if let Some(shared) = &self.shared {
            let Some(key) = shared.ids.borrow().get(&id).cloned() else {
                return Ok(None);
            };
            (
                "SELECT harness,provider_session_id,cwd FROM sessions WHERE id=?1",
                key,
            )
        } else {
            (
                "SELECT provider,provider_id,cwd FROM native_sessions WHERE id=?1",
                id.to_string(),
            )
        };
        sql(self
            .conn
            .query_row(query, [&key], |row| {
                Ok(super::LocalSessionIdentity {
                    id: key.clone(),
                    provider: row.get(0)?,
                    provider_id: row.get(1)?,
                    cwd: row.get(2)?,
                })
            })
            .optional())
    }
    /// UI handles are stable hashes; the database always retains its original IDs.
    pub fn persisted_session_id(&self, id: i64) -> Result<String, String> {
        if id < 0 {
            if let Some(remote) = self.remote_session(id)? {
                return Ok(remote.persisted_key(id));
            }
        }
        if let Some(shared) = &self.shared {
            shared
                .ids
                .borrow()
                .get(&id)
                .cloned()
                .ok_or_else(|| "Session no longer exists".into())
        } else {
            Ok(id.to_string())
        }
    }
    pub fn resolve_session_id(&self, id: &str) -> Result<i64, String> {
        if let Some(shared) = &self.shared {
            if let Some((key, _)) = shared
                .ids
                .borrow()
                .iter()
                .find(|(_, value)| value.as_str() == id)
            {
                return Ok(*key);
            }
            if sql(self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM sessions WHERE id=?1)",
                [id],
                |r| r.get::<_, bool>(0),
            ))? {
                return self.shared_register(id);
            }
        }
        id.parse::<i64>().map_err(|_| "Unknown session ID".into())
    }
    pub(super) fn shared_register(&self, id: &str) -> Result<i64, String> {
        let key = handle(id);
        let mut ids = self.shared.as_ref().unwrap().ids.borrow_mut();
        if ids.get(&key).is_some_and(|existing| existing != id) {
            return Err("Session identity collision; the database has not been modified".into());
        }
        ids.insert(key, id.into());
        Ok(key)
    }
    pub(super) fn shared_writable(&self) -> Result<(), String> {
        let shared = self.shared.as_ref().unwrap();
        if let Some(refusal) = &shared.storage_mode_refusal {
            return Err(refusal.clone());
        }
        if shared.read_only {
            Err("This Monoptah store is read-only".into())
        } else {
            Ok(())
        }
    }
    pub(super) fn shared_field(&self, name: &str, fallback: &str) -> String {
        if self.shared.as_ref().unwrap().columns.contains(name) {
            name.into()
        } else {
            fallback.into()
        }
    }
    pub(super) fn shared_patch(&self, id: i64, fields: &[(&str, Value)]) -> Result<(), String> {
        self.shared_writable()?;
        let id = self.persisted_session_id(id)?;
        let fields: Vec<_> = fields
            .iter()
            .filter(|(name, _)| self.shared.as_ref().unwrap().columns.contains(*name))
            .collect();
        if fields.is_empty() {
            return Ok(());
        }
        let updates = fields
            .iter()
            .enumerate()
            .map(|(ix, (name, _))| format!("{name}=?{}", ix + 2))
            .collect::<Vec<_>>()
            .join(",");
        let mut values = vec![rusqlite::types::Value::Text(id)];
        values.extend(fields.iter().map(|(_, v)| match v {
            Value::Null => rusqlite::types::Value::Null,
            Value::Bool(v) => rusqlite::types::Value::Integer(i64::from(*v)),
            Value::Number(v) => rusqlite::types::Value::Integer(v.as_i64().unwrap_or(i64::MAX)),
            Value::String(v) => rusqlite::types::Value::Text(v.clone()),
            v => rusqlite::types::Value::Text(v.to_string()),
        }));
        sql(self.conn.execute(
            &format!("UPDATE sessions SET {updates} WHERE id=?1"),
            rusqlite::params_from_iter(values),
        ))?;
        Ok(())
    }
    pub(super) fn shared_setting(&self, key: &str) -> Result<Option<String>, String> {
        if let Some((id, message)) = key
            .strip_prefix("mono-delivered:")
            .and_then(|v| v.split_once(':'))
        {
            if let Ok(id) = id.parse::<i64>() {
                // A remote (cloud) session has no row to search: its host owns the transcript.
                let remote = self.remote_session(id).ok().flatten().is_some();
                if !remote && self.shared_delivered(id, message)? {
                    return Ok(Some("1".into()));
                }
            }
        }
        Ok(self
            .shared
            .as_ref()
            .unwrap()
            .extras
            .borrow()
            .get(key)
            .cloned())
    }
    pub(super) fn shared_save_setting(&self, key: &str, value: &str) -> Result<(), String> {
        self.shared_writable()?;
        let shared = self.shared.as_ref().unwrap();
        if shared
            .extras
            .borrow()
            .get(key)
            .is_some_and(|old| old == value)
        {
            return Ok(());
        }
        if let Some(conn) = &shared.extras_db {
            sql(conn.execute(
                "INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                params![key, value],
            ))?;
        }
        // Publish only committed values. A failed save must remain retryable.
        shared.extras.borrow_mut().insert(key.into(), value.into());
        Ok(())
    }
    pub(super) fn shared_delete_setting(&self, key: &str) -> Result<(), String> {
        self.shared_writable()?;
        let shared = self.shared.as_ref().unwrap();
        if !shared.extras.borrow().contains_key(key) {
            return Ok(());
        }
        if let Some(conn) = &shared.extras_db {
            sql(conn.execute("DELETE FROM settings WHERE key=?1", params![key]))?;
        }
        shared.extras.borrow_mut().remove(key);
        Ok(())
    }
    pub(super) fn shared_sessions(&self) -> Result<Vec<Session>, String> {
        let columns = [
            "id",
            "title",
            "harness",
            "cwd",
            "provider_session_id",
            "updated_at",
        ]
        .into_iter()
        .map(str::to_string)
        .chain(
            [
                (
                    "has_user_message",
                    "CASE WHEN blocks_json!='[]' THEN 1 ELSE 0 END",
                ),
                ("archived", "0"),
                ("pinned", "0"),
                ("linked_work_item_json", "NULL"),
                ("sidebar_hidden", "0"),
                ("surface", "NULL"),
            ]
            .into_iter()
            .map(|(name, default)| self.shared_field(name, default)),
        )
        .collect::<Vec<_>>()
        .join(",");
        let index = if sql(self.conn.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='index' AND name='sessions_cwd_cover_idx')",[],|r|r.get::<_,bool>(0)))? {
            " INDEXED BY sessions_cwd_cover_idx"
        } else { "" };
        let mut filters = vec!["1=1".to_string()];
        if self.shared.as_ref().unwrap().columns.contains("inbox_ask") {
            filters.push("id NOT IN (SELECT id FROM sessions WHERE inbox_ask IS NOT NULL)".into());
        }
        if has_table(&self.conn, "orchestration_workers")? {
            filters.push("id NOT IN (SELECT session_id FROM orchestration_workers)".into());
        }
        let mut query = sql(self.conn.prepare(&format!(
            "SELECT {columns} FROM sessions{index} WHERE {} ORDER BY updated_at DESC,id",
            filters.join(" AND ")
        )))?;
        let mut rows = sql(query.query([]))?;
        let mut result = Vec::new();
        let mut hidden = HashSet::new();
        let mut originals = HashMap::new();
        while let Some(row) = sql(rows.next())? {
            let original: String = sql(row.get(0))?;
            let id = self.shared_register(&original)?;
            if sql(row.get::<_, bool>(10))? {
                hidden.insert(id);
            }
            originals.insert(id, original);
            result.push(Session {
                id,
                title: sql(row.get(1))?,
                provider: sql(row.get(2))?,
                cwd: sql(row.get(3))?,
                provider_id: sql(row.get(4))?,
                updated_at: sql(row.get::<_, i64>(5))?.max(0) as u64,
                has_messages: sql(row.get(6))?,
                archived: sql(row.get(7))?,
                pinned: sql(row.get(8))?,
                work_item: sql(row.get::<_, Option<String>>(9))?.and_then(|raw| parse(&raw).ok()),
                surface: Surface::from_stored(sql(row.get::<_, Option<String>>(11))?.as_deref()),
            });
        }
        // Keep the source sidebar's compatibility exception for hidden
        // /operator launches. A Mono's own hidden conversation cannot be a
        // listed caller. The UI also checks project/worktree and Mono scope.
        let shown: HashMap<_, _> = result
            .iter()
            .filter(|s| !hidden.contains(&s.id) && s.has_messages)
            .map(|s| (originals[&s.id].clone(), s.cwd.clone()))
            .collect();
        let shown_ids = shown.keys().cloned().collect();
        result.retain(|s| {
            !hidden.contains(&s.id)
                || started_caller(&originals[&s.id], &shown_ids)
                    .is_some_and(|caller| shown[caller] == s.cwd)
        });
        Ok(result)
    }
    pub(super) fn shared_surface_supported(&self) -> bool {
        self.shared.as_ref().unwrap().columns.contains("surface")
    }
    /// The `surface` column; rows without a value, or a database without the
    /// column, are chats.
    pub(super) fn shared_surface(&self, id: i64) -> Result<Surface, String> {
        if !self.shared_surface_supported() {
            return Ok(Surface::Chat);
        }
        let stored: Option<Option<String>> = sql(self
            .conn
            .query_row(
                "SELECT surface FROM sessions WHERE id=?1",
                [self.persisted_session_id(id)?],
                |r| r.get(0),
            )
            .optional())?;
        Ok(Surface::from_stored(stored.flatten().as_deref()))
    }
    /// When the session was created (Unix milliseconds), for a session of the shared database.
    pub(super) fn shared_created_at(&self, id: i64) -> Result<Option<u64>, String> {
        let created: Option<Option<i64>> = sql(self
            .conn
            .query_row(
                "SELECT created_at FROM sessions WHERE id=?1",
                [self.persisted_session_id(id)?],
                |r| r.get(0),
            )
            .optional())?;
        Ok(created.flatten().and_then(|at| u64::try_from(at).ok()))
    }
    pub(super) fn shared_create(
        &self,
        provider: &str,
        cwd: &str,
        surface: Surface,
    ) -> Result<Session, String> {
        self.shared_create_surface(provider, cwd, &crate::accounts::request_id(), surface)
            .map(|(session, _)| session)
    }
    pub(super) fn shared_create_named(
        &self,
        provider: &str,
        cwd: &str,
        original: &str,
    ) -> Result<(Session, bool), String> {
        self.shared_create_surface(provider, cwd, original, Surface::Chat)
    }
    fn shared_create_surface(
        &self,
        provider: &str,
        cwd: &str,
        original: &str,
        surface: Surface,
    ) -> Result<(Session, bool), String> {
        self.shared_writable()?;
        let surface = if self.shared_surface_supported() {
            surface
        } else {
            Surface::Chat
        };
        let label = crate::provider::Kind::parse(provider)
            .ok_or_else(|| format!("Unknown provider: {provider}"))?
            .label();
        let id = self.shared_register(original)?;
        let exists: bool = sql(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sessions WHERE id=?1)",
            [original],
            |row| row.get(0),
        ))?;
        if exists {
            let existing = self
                .shared_sessions()?
                .into_iter()
                .find(|s| s.id == id)
                .ok_or("The session created by this request was removed")?;
            if existing.provider != provider
                || crate::files::path_key(&existing.cwd) != crate::files::path_key(cwd)
            {
                return Err("Request ID was already used for another session".into());
            }
            return Ok((existing, false));
        }
        let now = crate::time::now_ms().min(i64::MAX as u64) as i64;
        let title = format!("New {label} session");
        let tui = surface.is_tui().then(|| surface.id());
        let (column, value) = if tui.is_some() {
            (",surface", ",?7")
        } else {
            ("", "")
        };
        sql(self.conn.execute(&format!("INSERT INTO sessions(id,cwd,harness,model,model_settings,runtime_mode,title,blocks_json,created_at,updated_at{column})
            VALUES(?1,?2,?3,?4,'{{}}','supervised',?5,'[]',?6,?6{value})"),
            rusqlite::params_from_iter(
                [&original as &dyn rusqlite::ToSql, &cwd, &provider, &format!("{provider}:default"), &title, &now]
                    .into_iter()
                    .chain(tui.as_ref().map(|id| id as &dyn rusqlite::ToSql)),
            )))?;
        // A new ordinary session may opt into the chunked backend at creation:
        // the marker lands before any transcript row, so every later dispatch
        // (load, save, search, move) sees one mode from the start. Terminal
        // sessions never carry it — their transcript stays a desktop blob.
        if self.shared.as_ref().unwrap().native_creation.get() && tui.is_none() {
            sql(self.conn.execute(
                "INSERT INTO native_sessions(session_id,mode_version,session_revision)
                 VALUES(?1,?2,0)",
                params![
                    original,
                    i64::from(native_chunks::INITIAL_NATIVE_CHUNKS_MODE_VERSION)
                ],
            ))?;
        }
        Ok((
            Session {
                id,
                title,
                provider: provider.into(),
                cwd: cwd.into(),
                provider_id: None,
                has_messages: false,
                updated_at: now as u64,
                archived: false,
                pinned: false,
                work_item: None,
                surface,
            },
            true,
        ))
    }
    /// The access of a shared session. `sessions.runtime_mode` is shared with the desktop
    /// app, which does not know `AgentDefault` ("own"), so native writes the peer id there
    /// and keeps "own" in its `agent:{id}` sidecar blob. "own" applies only while the shared
    /// column still holds the peer id written with it. Otherwise the desktop changed the
    /// mode since and its value wins; the stale "own" is then dropped from the blob so a
    /// later return to the peer id cannot revive it. (A desktop edit that sets exactly the
    /// peer id again cannot be told apart and keeps "own".)
    fn shared_read_access(
        &self,
        id: i64,
        saved: Option<&str>,
        native: crate::agent::AccessMode,
        shared: &str,
    ) -> crate::agent::AccessMode {
        use crate::agent::AccessMode;
        let desktop = AccessMode::from_id(shared);
        if native != AccessMode::AgentDefault {
            return desktop;
        }
        if shared == AccessMode::AgentDefault.peer_id() {
            return AccessMode::AgentDefault;
        }
        if let Some(mut blob) = saved.and_then(|raw| serde_json::from_str::<Value>(raw).ok()) {
            blob["access"] = json!(desktop.id());
            // Best effort: a read-only store keeps the blob, and the next read decides again.
            let _ = self.shared_save_setting(&format!("agent:{id}"), &blob.to_string());
        }
        desktop
    }
    pub(super) fn shared_agent(&self, id: i64) -> Result<Option<Settings>, String> {
        let original = self.persisted_session_id(id)?;
        let fields = ["harness", "model", "model_settings", "runtime_mode"]
            .into_iter()
            .map(str::to_owned)
            .chain(
                ["worktree_cwd", "worktree_removed", "provider_account_id"]
                    .into_iter()
                    .map(|name| self.shared_field(name, "NULL")),
            )
            .chain([
                "cwd".to_owned(),
                "provider_session_id".to_owned(),
                self.shared_field(
                    "has_user_message",
                    "CASE WHEN blocks_json!='[]' THEN 1 ELSE 0 END",
                ),
            ])
            .collect::<Vec<_>>()
            .join(",");
        let raw = sql(self
            .conn
            .query_row(
                &format!("SELECT {fields} FROM sessions WHERE id=?1"),
                [&original],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, Option<bool>>(5)?,
                        r.get::<_, Option<String>>(6)?,
                        r.get::<_, String>(7)?,
                        r.get::<_, Option<String>>(8)?,
                        r.get::<_, bool>(9)?,
                    ))
                },
            )
            .optional())?;
        let Some((
            provider,
            model,
            controls,
            access,
            cwd,
            removed,
            account,
            project,
            provider_id,
            has_messages,
        )) = raw
        else {
            return Ok(None);
        };
        let mut controls: HashMap<String, String> = parse(&controls)?;
        let saved = self.shared_setting(&format!("agent:{id}"))?;
        let mut settings: Settings = saved.as_deref().map(parse).transpose()?.unwrap_or_default();
        let native_access = settings.access;
        settings.model = super::monocode_import::native_model(&model, &provider);
        // A prior native launch may have created an untouched default blank.
        // Seed only that blank, never a saved or resumed conversation's model.
        let default_controls = controls.iter().all(|(key, value)| {
            (key == "fast" && value == "false") || (key == "serviceTier" && value == "default")
        });
        if settings.model.is_none()
            && default_controls
            && settings.revision == 0
            && !has_messages
            && provider_id.is_none()
        {
            if let Some(defaults) = self
                .desktop_preferences()
                .and_then(|preferences| preferences.session_defaults(&provider, &project))
            {
                settings.model = defaults.model;
                controls = defaults.model_settings;
            }
        }
        settings.access = self.shared_read_access(id, saved.as_deref(), native_access, &access);
        settings.effort = [
            "effort",
            "reasoning",
            "reasoningEffort",
            "reasoning_effort",
            "variant",
        ]
        .into_iter()
        .find_map(|key| controls.get(key).cloned());
        settings.fast = controls.get("fast").is_some_and(|v| v == "true");
        settings.service_tier = controls.get("serviceTier").cloned();
        settings.thinking = controls.get("thinking").and_then(|s| s.parse().ok());
        settings.model_settings = controls;
        settings.worktree_cwd = cwd;
        settings.worktree_removed = removed.unwrap_or(false);
        settings.account.id = account.unwrap_or_else(|| crate::accounts::DEFAULT.into());
        // Desktop blocks are authoritative. Native-only legacy metadata remains
        // available, but cannot override a saved desktop turn's identity/time.
        let (operator_enabled, turns) = self.shared_history_metadata(id, &original)?;
        settings.operator_enabled |= operator_enabled;
        for (turn, source) in turns {
            let info = settings.turns.entry(turn).or_default();
            if !source.provider.is_empty() {
                info.provider = source.provider;
            }
            if !source.model.is_empty() {
                info.model = source.model;
            }
            if source.model_id.is_some() {
                info.model_id = source.model_id;
            }
            if source.provider_turn_id.is_some() {
                info.provider_turn_id = source.provider_turn_id;
            }
            if source.joined_turn.is_some() {
                info.joined_turn = source.joined_turn;
            }
            if source.duration_known {
                info.duration_ms = source.duration_ms;
                info.duration_known = true;
            }
            if source.started_at.is_some() {
                info.started_at = source.started_at;
                info.completed_at = source.completed_at;
            }
            if source.metrics.is_some() {
                info.metrics = source.metrics;
            }
            info.stopped |= source.stopped;
        }
        Ok(Some(settings))
    }
    fn shared_history_metadata(
        &self,
        id: i64,
        original: &str,
    ) -> Result<(bool, HashMap<usize, crate::agent::TurnInfo>), String> {
        let tx = if self.conn.is_autocommit() {
            Some(sql(self.conn.unchecked_transaction())?)
        } else {
            None
        };
        let metadata = if self.shared_indexed(original)?
            || matches!(
                sql(native_chunks::session_storage_mode(&self.conn, original))?,
                native_chunks::StorageMode::Blob
            ) {
            let blocks = self.shared_blocks(id)?;
            (blocks.iter().any(operator_prompt), project_turns(&blocks)?)
        } else {
            let mut operator_enabled = false;
            let mut root_turn = None;
            let mut turns = HashMap::new();
            for source in native_chunks::reader::prompt_sources(&self.conn, original)? {
                let (offset, block) = source?;
                operator_enabled |= operator_prompt(&block);
                let rows = blocks::project(std::slice::from_ref(&block))?;
                record_turn(&block, &rows, offset, &mut root_turn, &mut turns);
            }
            (operator_enabled, turns)
        };
        if let Some(tx) = tx {
            sql(tx.commit())?;
        }
        Ok(metadata)
    }
    pub(super) fn shared_save_agent(&self, id: i64, settings: &Settings) -> Result<(), String> {
        self.shared_save_turns(id, &settings.turns)?;
        self.shared_save_agent_preferences(id, settings)
    }
    /// Preference-only updates for validated operations which already preserve
    /// their source transcript inside a surrounding transaction (rewind and
    /// worktree cleanup). These must not re-save or re-index turn receipts.
    fn shared_save_agent_preferences(&self, id: i64, settings: &Settings) -> Result<(), String> {
        let current = self.shared_agent(id)?.unwrap_or_default();
        let mut controls = current.model_settings;
        controls.extend(settings.model_settings.clone());
        let effort_key = [
            "effort",
            "reasoning",
            "reasoningEffort",
            "reasoning_effort",
            "variant",
        ]
        .into_iter()
        .find(|key| controls.contains_key(*key))
        .unwrap_or("effort");
        if let Some(effort) = &settings.effort {
            controls.insert(effort_key.into(), effort.clone());
        } else {
            controls.remove(effort_key);
        }
        controls.insert("fast".into(), settings.fast.to_string());
        if let Some(tier) = &settings.service_tier {
            controls.insert("serviceTier".into(), tier.clone());
        }
        if let Some(thinking) = settings.thinking {
            controls.insert("thinking".into(), thinking.to_string());
        }
        let mut fields = vec![
            ("model_settings", json!(encode(&controls)?)),
            // The desktop app shares this column and only knows its own modes: "own" is
            // stored as the peer id here, and kept in the native `agent:{id}` blob.
            ("runtime_mode", json!(settings.access.peer_id())),
            ("worktree_cwd", json!(settings.worktree_cwd)),
            ("worktree_removed", json!(settings.worktree_removed)),
            ("provider_account_id", json!(settings.account.id)),
        ];
        let (provider, saved_model): (String, String) = sql(self.conn.query_row(
            "SELECT harness,model FROM sessions WHERE id=?1",
            [self.persisted_session_id(id)?],
            |r| Ok((r.get(0)?, r.get(1)?)),
        ))?;
        if settings.model != super::monocode_import::native_model(&saved_model, &provider) {
            let model = settings.model.as_deref().unwrap_or("default");
            let model = if provider == "claude" {
                model.strip_prefix("claude-").unwrap_or(model)
            } else {
                model
            };
            fields.push(("model", json!(format!("{provider}:{model}"))));
        }
        self.shared_patch(id, &fields)?;
        self.shared_save_setting(&format!("agent:{id}"), &encode(settings)?)
    }
    /// Add native turn receipts to their original desktop prompt objects.
    /// Unknown rich fields and existing provenance are retained verbatim.
    fn shared_save_turns(
        &self,
        id: i64,
        turns: &HashMap<usize, crate::agent::TurnInfo>,
    ) -> Result<(), String> {
        if turns.is_empty() {
            return Ok(());
        }
        self.shared_writable()?;
        let tx = sql(self.conn.unchecked_transaction())?;
        let mut blocks = self.shared_blocks(id)?;
        if self.shared_history_moved(id, &blocks)? {
            return Err("This conversation changed in another window. Reopen it before saving; its data was preserved.".into());
        }
        let (session_provider, session_model): (String, String) = sql(self.conn.query_row(
            "SELECT harness,model FROM sessions WHERE id=?1",
            [self.persisted_session_id(id)?],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ))?;
        let mut offset = 0;
        let mut changed = false;
        for block in &mut blocks {
            let rows = blocks::project(std::slice::from_ref(block))?;
            let turn = rows
                .iter()
                .rposition(Row::is_prompt)
                .map(|prompt| offset + prompt + 1);
            offset += rows.len();
            let Some(info) = turn.and_then(|turn| turns.get(&turn)) else {
                continue;
            };
            let mut fields = Vec::new();
            if !info.provider.is_empty() && (!info.model.is_empty() || info.model_id.is_some()) {
                let mut model = json!({"harness":info.provider});
                if !info.model.is_empty() {
                    model["name"] = json!(info.model);
                }
                if let Some(id) = &info.model_id {
                    model["id"] = json!(if info.provider == session_provider
                        && super::monocode_import::native_model(&session_model, &session_provider)
                            .as_ref()
                            == Some(id)
                    {
                        session_model.clone()
                    } else if id.starts_with(&format!("{}:", info.provider)) {
                        id.clone()
                    } else {
                        format!("{}:{id}", info.provider)
                    });
                }
                fields.push(("turnModel", model));
            }
            if info.has_duration() {
                fields.push(("durationMs", json!(info.duration_ms)));
            }
            if let Some(id) = &info.provider_turn_id {
                fields.push(("providerTurnId", json!(id)));
            }
            // Native stops leave no transcript block, unlike Tauri's "Stopped"
            // notice, so the receipt carries them for completion reports.
            if info.stopped {
                fields.push(("nativeStopped", json!(true)));
            }
            if let Some(at) = info.started_at {
                // A native root prompt is written with its send time before
                // its turn receipt arrives; the desktop schema calls it startedAt.
                // A message sent after that start is a steer, never its root.
                if block["id"]
                    .as_str()
                    .is_some_and(|id| id.starts_with("gpui-"))
                    && block["startedAt"].is_null()
                    && block["sentAt"]
                        .as_u64()
                        .is_none_or(|sent| at.saturating_add(START_SLACK_MS) >= sent)
                {
                    block["startedAt"] = json!(at);
                    if block["sentAt"].as_u64() == Some(at) {
                        block.as_object_mut().unwrap().remove("sentAt");
                    }
                    changed = true;
                }
            }
            if let Some(metrics) = info.metrics.filter(|metrics| metrics.reported()) {
                fields.push(("turnMetrics", json!({"inputTokens":metrics.input_tokens,
                    "outputTokens":metrics.output_tokens,"cacheReadTokens":metrics.cache_read_tokens,
                    "cacheWriteTokens":metrics.cache_write_tokens,"cacheHitPercent":metrics.cache_hit_percent})));
            }
            for (key, value) in fields {
                if block[key].is_null() {
                    block[key] = value;
                    changed = true;
                } else if key == "turnModel" {
                    if let (Some(saved), Some(incoming)) =
                        (block[key].as_object_mut(), value.as_object())
                    {
                        for (name, value) in incoming {
                            if !saved.contains_key(name) {
                                saved.insert(name.clone(), value.clone());
                                changed = true;
                            }
                        }
                    }
                }
            }
        }
        if changed {
            self.shared_store_blocks(id, &blocks)?;
        }
        sql(tx.commit())?;
        if changed {
            self.shared
                .as_ref()
                .unwrap()
                .snapshots
                .borrow_mut()
                .insert(id, HistoryRevision::of(&blocks));
        }
        Ok(())
    }
    pub(super) fn shared_context(&self, id: i64) -> Result<Option<Usage>, String> {
        let fields = format!(
            "{},{}",
            self.shared_field("context_used", "NULL"),
            self.shared_field("context_window", "NULL")
        );
        let (used, window) = sql(self.conn.query_row(
            &format!("SELECT {fields} FROM sessions WHERE id=?1"),
            [self.persisted_session_id(id)?],
            |r| Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, Option<i64>>(1)?)),
        ))?;
        let Some(used) = used.filter(|u| *u >= 0) else {
            return Ok(None);
        };
        let used = used as u64;
        let window = window.filter(|w| *w > 0).map(|w| w as u64);
        let confirmed = self
            .shared_setting(&format!("context:{id}"))?
            .and_then(|raw| serde_json::from_str::<Usage>(&raw).ok())
            .filter(|saved| saved.current && saved.used == used && saved.window == window);
        Ok(Some(confirmed.unwrap_or(Usage {
            used,
            window,
            ..Default::default()
        })))
    }
    /// The blocks whose rows this store numbers: an indexed Mono's window, the
    /// chunked backend's stored blocks, or the whole history of one stored as
    /// a blob.
    pub(super) fn shared_blocks(&self, id: i64) -> Result<Vec<Value>, String> {
        let original = self.persisted_session_id(id)?;
        if let Some(from) = self.shared_window(id, &original)? {
            return self.shared_indexed_blocks(&original, from, i64::MAX);
        }
        // A chunked session's blocks live in the native tables; its blob stays
        // the untouched fixture. Reading one block at a time keeps a long
        // history from being held twice.
        if !matches!(
            native_chunks::session_storage_mode(&self.conn, &original).map_err(|e| e.to_string())?,
            native_chunks::StorageMode::Blob
        ) {
            let mut blocks = Vec::new();
            for block in native_chunks::iter_full_history(&self.conn, &original) {
                blocks.push(block?);
            }
            return Ok(blocks);
        }
        let raw: String = sql(self.conn.query_row(
            "SELECT blocks_json FROM sessions WHERE id=?1",
            [original],
            |r| r.get(0),
        ))?;
        self.save_stats
            .update(|sample| sample.history_bytes_read += raw.len() as u64);
        parse(&raw)
    }
    /// Public raw-block reads acquire the same guard as loading display rows.
    /// The mode, revision and content must all belong to one read snapshot.
    pub(super) fn shared_stored_blocks(&self, id: i64) -> Result<Vec<Value>, String> {
        let tx = if self.conn.is_autocommit() {
            Some(sql(self.conn.unchecked_transaction())?)
        } else {
            None
        };
        let original = self.persisted_session_id(id)?;
        let mode = native_chunks::session_storage_mode(&self.conn, &original)
            .map_err(|error| error.to_string())?;
        let revision = native_chunks::session_revision(&self.conn, &original)
            .map_err(|error| error.to_string())?;
        let blocks = self.shared_blocks(id)?;
        if let Some(tx) = tx {
            sql(tx.commit())?;
        }
        self.shared_record_storage_mode(id, mode);
        let shared = self.shared.as_ref().unwrap();
        if let Some(revision) = revision {
            shared.native_revisions.borrow_mut().insert(id, revision);
        } else {
            shared
                .snapshots
                .borrow_mut()
                .insert(id, HistoryRevision::of(&blocks));
        }
        Ok(blocks)
    }

    fn shared_require_storage_mode(
        &self,
        id: i64,
        mode: native_chunks::StorageMode,
    ) -> Result<(), String> {
        if self
            .shared
            .as_ref()
            .unwrap()
            .storage_modes
            .borrow()
            .get(&id)
            .is_some_and(|seen| *seen != mode)
        {
            return Err("This conversation's storage mode changed in another window. Reopen it before saving; its data was preserved.".into());
        }
        Ok(())
    }

    fn shared_record_storage_mode(&self, id: i64, mode: native_chunks::StorageMode) {
        let shared = self.shared.as_ref().unwrap();
        shared.storage_modes.borrow_mut().insert(id, mode);
        match mode {
            native_chunks::StorageMode::Blob => {
                shared.native_revisions.borrow_mut().remove(&id);
            }
            native_chunks::StorageMode::NativeChunks { .. } => {
                shared.snapshots.borrow_mut().remove(&id);
            }
        }
    }

    pub fn reply_recovery_revision(&self, id: i64) -> Option<ReplyRecoveryRevision> {
        let Some(shared) = &self.shared else {
            return Some(ReplyRecoveryRevision(None));
        };
        let mode = *shared.storage_modes.borrow().get(&id)?;
        let source = match mode {
            native_chunks::StorageMode::Blob => {
                ReplySource::Blob(*shared.snapshots.borrow().get(&id)?)
            }
            native_chunks::StorageMode::NativeChunks { .. } => {
                ReplySource::Chunks(*shared.native_revisions.borrow().get(&id)?)
            }
        };
        Some(ReplyRecoveryRevision(Some((mode, source))))
    }

    pub(super) fn shared_reply_recovery_baseline(
        &self,
        id: i64,
        revision: ReplyRecoveryRevision,
    ) -> Result<Option<Transcript>, String> {
        let Some((expected_mode, source)) = revision.0 else {
            return Ok(None);
        };
        let tx = sql(self.conn.unchecked_transaction())?;
        let original = self.persisted_session_id(id)?;
        let mode = native_chunks::session_storage_mode(&self.conn, &original)
            .map_err(|error| error.to_string())?;
        if expected_mode != mode {
            return Ok(None);
        }
        let matches = match source {
            ReplySource::Blob(expected) => {
                let current = self.shared_blocks(id)?;
                expected.matches(&current)
            }
            ReplySource::Chunks(expected) => {
                let current = native_chunks::session_revision(&self.conn, &original)
                    .map_err(|error| error.to_string())?;
                current == Some(expected)
            }
        };
        if !matches {
            return Ok(None);
        }
        let transcript = self.shared_load(id)?;
        sql(tx.commit())?;
        Ok(Some(transcript))
    }

    pub(super) fn shared_load(&self, id: i64) -> Result<Transcript, String> {
        let tx = if self.conn.is_autocommit() {
            Some(sql(self.conn.unchecked_transaction())?)
        } else {
            None
        };
        let original = self.persisted_session_id(id)?;
        let mode = native_chunks::session_storage_mode(&self.conn, &original)
            .map_err(|error| error.to_string())?;
        let transcript = self.shared_load_inner(id)?;
        if let Some(tx) = tx {
            sql(tx.commit())?;
        }
        self.shared_record_storage_mode(id, mode);
        Ok(transcript)
    }

    fn shared_load_inner(&self, id: i64) -> Result<Transcript, String> {
        let original = self.persisted_session_id(id)?;
        // A chunked session's revision guard: the marker's revision at read
        // time is what its next sparse save plans against, so a write from
        // another window in between refuses instead of overwriting.
        if let Some(revision) =
            native_chunks::session_revision(&self.conn, &original).map_err(|e| e.to_string())?
        {
            self.shared
                .as_ref()
                .unwrap()
                .native_revisions
                .borrow_mut()
                .insert(id, revision);
        }
        if let Some(from) = self.shared_window(id, &original)? {
            // Project one source block at a time. A long Mono must not retain
            // a second complete JSON history alongside its display rows.
            // The scalar count and the rows share one SQLite read snapshot.
            let mut query = sql(self.conn.prepare(
                "SELECT block_json,(SELECT count(*) FROM mono_blocks WHERE session_id=?1 AND seq>=?2)
                 FROM mono_blocks WHERE session_id=?1 AND seq>=?2 ORDER BY seq",
            ))?;
            let mut records = sql(query.query(params![original, from]))?;
            let mut rows = Vec::new();
            let mut digest = HistoryRevision::start(0);
            let mut first = true;
            while let Some(record) = sql(records.next())? {
                if first {
                    digest = HistoryRevision::start(sql(record.get::<_, i64>(1))? as usize);
                    first = false;
                }
                let raw: String = sql(record.get(0))?;
                let block: Value = parse(&raw)?;
                HistoryRevision::push(&mut digest, &block);
                rows.extend(blocks::project(std::slice::from_ref(&block))?);
            }
            self.shared
                .as_ref()
                .unwrap()
                .snapshots
                .borrow_mut()
                .insert(id, HistoryRevision(digest.finalize().into()));
            return Ok(Transcript { rows });
        }
        // A chunked session's rows come from the stored block extents, in the
        // absolute numbering the writer assigned; the revision seeded above is
        // its save guard, so it gets no blob snapshot (a stale entry here would
        // refuse its own writes).
        if !matches!(
            native_chunks::session_storage_mode(&self.conn, &original).map_err(|e| e.to_string())?,
            native_chunks::StorageMode::Blob
        ) {
            let rows = native_chunks::page_rows(&self.conn, &original, 0, 1 << 40)?;
            return Ok(Transcript { rows });
        }
        let blocks = self.shared_blocks(id)?;
        let rows = blocks::project(&blocks)?;
        self.shared
            .as_ref()
            .unwrap()
            .snapshots
            .borrow_mut()
            .insert(id, HistoryRevision::of(&blocks));
        Ok(Transcript { rows })
    }
    pub(super) fn shared_store_blocks_atomic(
        &self,
        id: i64,
        blocks: &[Value],
    ) -> Result<(), String> {
        self.shared_writable()?;
        let shared = self.shared.as_ref().unwrap();
        let previous_revision = shared.native_revisions.borrow().get(&id).copied();
        let previous_mode = shared.storage_modes.borrow().get(&id).copied();
        let result = (|| {
            let tx = sql(rusqlite::Transaction::new_unchecked(
                &self.conn,
                rusqlite::TransactionBehavior::Immediate,
            ))?;
            let mode =
                native_chunks::session_storage_mode(&self.conn, &self.persisted_session_id(id)?)
                    .map_err(|error| error.to_string())?;
            let current = if matches!(mode, native_chunks::StorageMode::Blob) {
                self.shared_blocks(id)?
            } else {
                Vec::new()
            };
            if self.shared_history_moved(id, &current)? {
                return Err("This conversation changed in another window. Reopen it before saving; its data was preserved.".into());
            }
            self.shared_store_blocks(id, blocks)?;
            sql(tx.commit())?;
            // The native writer already recorded the format it wrote.
            if matches!(mode, native_chunks::StorageMode::Blob) {
                self.shared_record_storage_mode(id, mode);
                shared
                    .snapshots
                    .borrow_mut()
                    .insert(id, HistoryRevision::of(blocks));
            }
            Ok(())
        })();
        if result.is_err() {
            // The inner native writer updates both guards before the outer
            // commit. Restore them together so a rolled-back save can retry.
            let mut modes = shared.storage_modes.borrow_mut();
            match previous_mode {
                Some(mode) => modes.insert(id, mode),
                None => modes.remove(&id),
            };
            let mut revisions = shared.native_revisions.borrow_mut();
            match previous_revision {
                Some(revision) => {
                    revisions.insert(id, revision);
                }
                None => {
                    revisions.remove(&id);
                }
            }
        }
        result
    }

    pub(super) fn shared_store_blocks(&self, id: i64, blocks: &[Value]) -> Result<(), String> {
        // A terminal session never stores blocks: writing them would clear
        // `has_user_message`, which is what keeps it in the session list.
        if id >= 0 && self.shared_surface(id)?.is_tui() {
            return Ok(());
        }
        let original = self.persisted_session_id(id)?;
        // A chunked-mode session stores its blocks through the chunked writer
        // instead of the desktop blob: turn receipts, follow-ups, rewind and
        // cloud restores land here, and `blocks_json` stays the untouched
        // fixture the session was created with.
        let mode = native_chunks::session_storage_mode(&self.conn, &original)
            .map_err(|error| error.to_string())?;
        self.shared_require_storage_mode(id, mode)?;
        if !matches!(mode, native_chunks::StorageMode::Blob) {
            return self.shared_store_blocks_native(id, &original, blocks);
        }
        let (has_user, draft) = if let Some(from) = self.shared_window(id, &original)? {
            self.shared_store_indexed_blocks(&original, from, blocks)?;
            // Blocks before the window count too, and were never read.
            sql(self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM mono_blocks WHERE session_id=?1 AND is_user=1),
                 EXISTS(SELECT 1 FROM mono_blocks WHERE session_id=?1 AND is_user=1 AND is_draft=1)",
                [&original],
                |row| Ok((row.get::<_, bool>(0)?, row.get::<_, bool>(1)?)),
            ))?
        } else {
            // The blob write itself refuses if a chunked marker appeared since
            // the dispatch above (another window converted the session): the
            // check rides inside the UPDATE, so the two backends can never
            // fork one history. See `native_chunks::store_blob_blocks`.
            let encoded = self.save_encode(&blocks)?;
            self.shared_writable()?;
            native_chunks::store_blob_blocks(&self.conn, &original, &encoded)?;
            (
                blocks.iter().any(|b| b["role"] == "user"),
                blocks
                    .iter()
                    .any(|b| b["role"] == "user" && b["draft"] == true),
            )
        };
        self.shared_patch(
            id,
            &[
                ("has_user_message", json!(has_user)),
                ("is_draft", json!(draft)),
            ],
        )
    }

    /// The chunked-mode full-replace store: the blob path's equivalent for
    /// saves that re-derive the whole block list (turn receipts, follow-up
    /// drafts, rewind after an edit, cloud restores). It runs inside the
    /// caller's transaction, like the blob branch: unchanged blocks keep
    /// their stored bytes (so a turn receipt rewrites only the block it
    /// patches), and absolute row extents are recomputed only where the block
    /// list itself changed — a truncated history renumbers later blocks
    /// exactly as the blob re-derivation would.
    fn shared_store_blocks_native(
        &self,
        id: i64,
        original: &str,
        blocks: &[Value],
    ) -> Result<(), String> {
        let tx = if self.conn.is_autocommit() {
            Some(sql(rusqlite::Transaction::new_unchecked(
                &self.conn,
                rusqlite::TransactionBehavior::Immediate,
            ))?)
        } else {
            None
        };
        let current_revision = native_chunks::session_revision(&self.conn, original)
            .map_err(|e| e.to_string())?
            .ok_or("This session has no chunked-storage marker")?;
        // The revision this store last read or wrote; a session first written
        // through this entry (never loaded here) plans against what is stored.
        let expected = self
            .shared
            .as_ref()
            .unwrap()
            .native_revisions
            .borrow()
            .get(&id)
            .copied()
            .unwrap_or(current_revision);
        let started = std::time::Instant::now();
        let mut updates = Vec::with_capacity(blocks.len());
        for block in blocks {
            updates.push(self.render_native_block(block)?);
        }
        let flush = native_chunks::replace_blocks_tx(&self.conn, original, expected, &updates)
            .map_err(|e| e.to_string())?;
        self.save_stats.update(|sample| {
            sample.projection += started.elapsed();
            sample.blocks_written = flush.blocks_written;
            sample.chunks_written = flush.chunks_written;
            sample.chunk_bytes_written = flush.chunk_bytes_written;
            sample.skeleton_bytes_written = flush.skeleton_bytes_written;
        });
        let has_user = blocks.iter().any(|b| b["role"] == "user");
        let draft = blocks
            .iter()
            .any(|b| b["role"] == "user" && b["draft"] == true);
        self.shared_patch(
            id,
            &[
                ("has_user_message", json!(has_user)),
                ("is_draft", json!(draft)),
            ],
        )?;
        if let Some(tx) = tx {
            sql(tx.commit())?;
        }
        // Cached inside the caller's transaction: a failed commit leaves a
        // higher cached revision, so the next save refuses (fail-closed)
        // instead of writing under a revision that never landed.
        self.shared
            .as_ref()
            .unwrap()
            .native_revisions
            .borrow_mut()
            .insert(id, flush.session_revision);
        self.shared_record_storage_mode(
            id,
            native_chunks::StorageMode::NativeChunks {
                mode_version: flush.mode_version,
            },
        );
        Ok(())
    }

    /// Whether the stored history moved under this store since it was last
    /// read or written: the blob guard (snapshot hash of the blocks) or the
    /// chunked guard (stored session revision versus the one last seen). A
    /// store that never read the session does not refuse.
    fn shared_history_moved(&self, id: i64, blocks: &[Value]) -> Result<bool, String> {
        let original = self.persisted_session_id(id)?;
        let mode = native_chunks::session_storage_mode(&self.conn, &original)
            .map_err(|error| error.to_string())?;
        self.shared_require_storage_mode(id, mode)?;
        if !matches!(mode, native_chunks::StorageMode::Blob) {
            let Some(current) = native_chunks::session_revision(&self.conn, &original)
                .map_err(|e| e.to_string())?
            else {
                return Ok(false);
            };
            return Ok(self
                .shared
                .as_ref()
                .unwrap()
                .native_revisions
                .borrow()
                .get(&id)
                .is_some_and(|seen| *seen != current));
        }
        Ok(self
            .shared
            .as_ref()
            .unwrap()
            .snapshots
            .borrow()
            .get(&id)
            .is_some_and(|old| !old.matches(blocks)))
    }
    /// Replace the window's blocks, from sequence `from` on. Earlier blocks are
    /// outside every row index this store handed out, so they stay untouched.
    fn shared_store_indexed_blocks(
        &self,
        original: &str,
        from: i64,
        blocks: &[Value],
    ) -> Result<(), String> {
        let mut query = sql(self.conn.prepare(
            "SELECT seq,block_id,block_json FROM mono_blocks WHERE session_id=?1 AND seq>=?2 ORDER BY seq",
        ))?;
        let mut old = HashMap::new();
        // New blocks always land inside the window, after everything stored.
        let first = from.max(1);
        let mut max_seq = sql(self.conn.query_row(
            "SELECT coalesce(max(seq),0) FROM mono_blocks WHERE session_id=?1",
            [original],
            |row| row.get::<_, i64>(0),
        ))?
        .max(first - 1);
        for row in sql(query.query_map(params![original, from], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        }))? {
            let (seq, id, raw) = sql(row)?;
            self.save_stats
                .update(|sample| sample.history_bytes_read += raw.len() as u64);
            old.insert(id, (seq, parse::<Value>(&raw)?));
        }
        let retained: HashSet<_> = blocks.iter().filter_map(|b| b["id"].as_str()).collect();
        if retained.len() != blocks.len() {
            return Err("Indexed conversation contains missing or duplicate block IDs".into());
        }
        let mut previous = 0;
        let mut appended = false;
        let mut resequence = false;
        for block in blocks {
            if let Some((seq, _)) = old.get(block["id"].as_str().unwrap()) {
                if appended || *seq <= previous {
                    resequence = true;
                }
                previous = *seq;
            } else {
                appended = true;
            }
        }
        if resequence {
            // An explicit insertion/reorder changes turn positions. Payloads
            // and block identities survive, in one enclosing transaction.
            sql(self.conn.execute(
                "DELETE FROM mono_turns WHERE session_id=?1 AND seq>=?2",
                params![original, from],
            ))?;
            sql(self.conn.execute(
                "DELETE FROM mono_blocks WHERE session_id=?1 AND seq>=?2",
                params![original, from],
            ))?;
            old.clear();
            max_seq = first - 1;
        } else {
            for (id, (seq, _)) in &old {
                if !retained.contains(id.as_str()) {
                    sql(self.conn.execute(
                        "DELETE FROM mono_turns WHERE session_id=?1 AND seq=?2",
                        params![original, seq],
                    ))?;
                    sql(self.conn.execute(
                        "DELETE FROM mono_blocks WHERE session_id=?1 AND block_id=?2",
                        params![original, id],
                    ))?;
                }
            }
        }
        let mut after_handoff = false;
        for (ix, block) in blocks.iter().enumerate() {
            let id = block["id"].as_str().unwrap();
            let (seq, changed) = match old.get(id) {
                Some((seq, old)) => (*seq, old != block),
                None => {
                    max_seq += 1;
                    (max_seq, true)
                }
            };
            if changed {
                let search = [
                    block["text"].as_str(),
                    block["tool"]["title"].as_str(),
                    block["tool"]["detail"].as_str(),
                    block["image"]["name"].as_str(),
                    block["image"]["alt"].as_str(),
                    block["tool"]["preview"]["path"].as_str(),
                    block["tool"]["preview"]["query"].as_str(),
                    block["tool"]["preview"]["output"].as_str(),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join("\n")
                .to_lowercase();
                sql(self.conn.execute("INSERT INTO mono_blocks(session_id,seq,block_id,block_json,search_text,is_user,is_draft)
                    VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(session_id,seq) DO UPDATE SET block_json=excluded.block_json,
                    search_text=excluded.search_text,is_user=excluded.is_user,is_draft=excluded.is_draft",
                    params![original,seq,id,self.save_encode(block)?,search,block["role"]=="user",block["draft"]==true]))?;
            }
            if ix == 0
                || after_handoff
                || (block["role"] == "user" && block["internal"] != true)
                || block.get("monoHabit").is_some()
            {
                sql(self.conn.execute(
                    "INSERT OR IGNORE INTO mono_turns(session_id,seq) VALUES(?1,?2)",
                    params![original, seq],
                ))?;
            }
            after_handoff = block["role"] == "handoff";
        }
        Ok(())
    }
    pub(super) fn lock_reply_location(
        &self,
        id: i64,
    ) -> Result<Option<rusqlite::Transaction<'_>>, String> {
        let Some(shared) = self.shared.as_ref() else {
            return Ok(None);
        };
        let Some(conn) = &shared.extras_db else {
            return Ok(None);
        };
        let tx = sql(rusqlite::Transaction::new_unchecked(
            conn,
            rusqlite::TransactionBehavior::Immediate,
        ))?;
        let key = format!("cloud-location:{id}");
        let value: Option<String> = sql(tx
            .query_row("SELECT value FROM settings WHERE key=?1", [&key], |row| {
                row.get(0)
            })
            .optional())?;
        let mut extras = shared.extras.borrow_mut();
        if let Some(value) = value {
            extras.insert(key, value);
        } else {
            extras.remove(&key);
        }
        Ok(Some(tx))
    }
    pub(super) fn shared_write_rows<'a>(
        &'a self,
        id: i64,
        ranges: &[(usize, &[Row])],
        message_id: Option<&str>,
        tx: Option<rusqlite::Transaction<'a>>,
    ) -> Result<(), String> {
        self.shared_writable()?;
        if ranges.is_empty() {
            return Ok(());
        }
        let original = self.persisted_session_id(id)?;
        // Dispatch by storage mode: a chunked session saves sparsely, and the
        // blob path below keeps its exact byte-for-byte behavior for every
        // marker-less session.
        let mode = native_chunks::session_storage_mode(&self.conn, &original)
            .map_err(|error| error.to_string())?;
        self.shared_require_storage_mode(id, mode)?;
        if !matches!(mode, native_chunks::StorageMode::Blob) {
            return self.shared_write_rows_native(id, &original, ranges, message_id, tx);
        }
        let tx = match tx {
            Some(tx) => tx,
            None => sql(self.conn.unchecked_transaction())?,
        };
        let current = self.shared_blocks(id)?;
        if self
            .shared
            .as_ref()
            .unwrap()
            .snapshots
            .borrow()
            .get(&id)
            .is_some_and(|old| !old.matches(&current))
        {
            return Err("This conversation changed in another window. Reopen it before saving; its data was preserved.".into());
        }
        let started = std::time::Instant::now();
        let mut changed_rows = 0;
        let mut next = current;
        for (start, rows) in ranges {
            next = blocks::merge_measured(&next, *start, rows, &mut changed_rows)?;
        }
        self.save_stats.update(|sample| {
            sample.projection += started.elapsed();
            sample.changed_rows += changed_rows;
        });
        if let Some(message) = message_id {
            if let Some(prompt) = next
                .iter_mut()
                .rev()
                .find(|b| b["role"] == "user" && b["draft"] != true)
            {
                prompt["appRequestId"] = json!(message);
            }
            next.retain(|b| !(b["draft"] == true && b["id"].as_str() == Some(message)));
        }
        self.shared_store_blocks(id, &next)?;
        let mut next_queue = None;
        if let Some(message) = message_id {
            let field = self.shared_field("queued_messages_json", "'[]'");
            let raw: String = sql(self.conn.query_row(
                &format!("SELECT {field} FROM sessions WHERE id=?1"),
                [self.persisted_session_id(id)?],
                |r| r.get(0),
            ))?;
            let mut queued: Vec<Value> = parse(&raw)?;
            queued.retain(|m| m["id"].as_str() != Some(message));
            let encoded = self.save_encode(&queued)?;
            self.shared_patch(id, &[("queued_messages_json", json!(encoded))])?;
            next_queue = Some(encoded);
        }

        if ranges.iter().any(|(_, rows)| !rows.is_empty()) {
            self.shared_patch(id, &[("updated_at", json!(crate::time::now_ms()))])?;
        }
        let started = std::time::Instant::now();
        let committed = sql(tx.commit());
        self.save_stats.update(|sample| {
            sample.commit += started.elapsed();
            sample.commit_count += u64::from(committed.is_ok());
        });
        committed?;
        if let Some(queue) = next_queue {
            self.shared
                .as_ref()
                .unwrap()
                .queues
                .borrow_mut()
                .insert(id, queue);
        }
        self.shared
            .as_ref()
            .unwrap()
            .snapshots
            .borrow_mut()
            .insert(id, HistoryRevision::of(&next));
        self.shared_record_storage_mode(id, native_chunks::StorageMode::Blob);
        // The source appRequestId is the durable, transactional receipt.
        Ok(())
    }

    /// The chunked-mode save. One `BEGIN IMMEDIATE` transaction covers the
    /// sparse block writes, the queue dequeue and the delivery receipt, so a
    /// failed commit leaves all three absent together. Only the blocks the
    /// ranges touch are read and written; the middle history never enters the
    /// write set.
    fn shared_write_rows_native<'a>(
        &'a self,
        id: i64,
        original: &str,
        ranges: &[(usize, &[Row])],
        message_id: Option<&str>,
        tx: Option<rusqlite::Transaction<'a>>,
    ) -> Result<(), String> {
        // Sorted, disjoint spans: one plan regardless of caller order.
        let mut spans: Vec<(usize, usize)> = ranges
            .iter()
            .map(|(start, rows)| (*start, start + rows.len()))
            .collect();
        spans.sort_unstable();
        for pair in spans.windows(2) {
            if pair[1].0 < pair[0].1 {
                return Err("Overlapping row ranges in one save; nothing was written".into());
            }
        }
        let mut sorted: Vec<_> = ranges.to_vec();
        sorted.sort_by_key(|(start, _)| *start);
        let tx = match tx {
            Some(tx) => tx,
            None => sql(rusqlite::Transaction::new_unchecked(
                &self.conn,
                rusqlite::TransactionBehavior::Immediate,
            ))?,
        };
        let outcome = self.shared_write_rows_native_body(id, original, &sorted, message_id)?;
        let started = std::time::Instant::now();
        let committed = sql(tx.commit()).map(|()| outcome);
        self.save_stats.update(|sample| {
            sample.commit += started.elapsed();
            sample.commit_count += u64::from(committed.is_ok());
        });
        let (flush, next_queue) = committed?;
        // The sparse writer's own counters: what this save actually wrote.
        self.save_stats.update(|sample| {
            sample.blocks_written = flush.blocks_written;
            sample.chunks_written = flush.chunks_written;
            sample.chunk_bytes_written = flush.chunk_bytes_written;
            sample.skeleton_bytes_written = flush.skeleton_bytes_written;
        });
        if let Some(queue) = next_queue {
            self.shared
                .as_ref()
                .unwrap()
                .queues
                .borrow_mut()
                .insert(id, queue);
        }
        self.shared
            .as_ref()
            .unwrap()
            .native_revisions
            .borrow_mut()
            .insert(id, flush.session_revision);
        self.shared_record_storage_mode(
            id,
            native_chunks::StorageMode::NativeChunks {
                mode_version: flush.mode_version,
            },
        );
        Ok(())
    }

    fn shared_write_rows_native_body(
        &self,
        id: i64,
        original: &str,
        ranges: &[(usize, &[Row])],
        message_id: Option<&str>,
    ) -> Result<(native_chunks::SparseFlush, Option<String>), String> {
        let mode = native_chunks::session_storage_mode(&self.conn, original)
            .map_err(|error| error.to_string())?;
        self.shared_require_storage_mode(id, mode)?;
        let index = native_chunks::block_index(&self.conn, original).map_err(|e| e.to_string())?;
        let total = index
            .last()
            .map_or(0, |block| block.first_row + block.row_count);
        for (start, _) in ranges {
            if i64::try_from(*start).unwrap_or(i64::MAX) > total {
                return Err(
                    "Transcript changed; refusing to overwrite a different conversation revision"
                        .into(),
                );
            }
        }
        let current_revision = native_chunks::session_revision(&self.conn, original)
            .map_err(|e| e.to_string())?
            .ok_or("This session has no chunked-storage marker")?;
        let expected = self
            .shared
            .as_ref()
            .unwrap()
            .native_revisions
            .borrow()
            .get(&id)
            .copied()
            .unwrap_or(current_revision);
        let update = blocks::sparse_plan(&index, ranges)?;
        let mut dirty = update.dirty;
        // Render every dirty stored block: only these payloads are read.
        let started = std::time::Instant::now();
        let mut changed_rows = 0;
        let mut renders: HashMap<i64, native_chunks::BlockUpdate> = HashMap::new();
        // The dirty blocks' merged values, kept so a delivery receipt can patch
        // one without re-reading (and double-counting) its payload.
        let mut merged: HashMap<i64, Value> = HashMap::new();
        for block in &dirty {
            let stored = index
                .iter()
                .find(|stored| stored.block_seq == block.block_seq)
                .unwrap();
            let is_last = stored.block_seq == index.last().map_or(-1, |b| b.block_seq);
            let extend_to = if is_last {
                i64::MAX
            } else {
                stored.first_row + stored.row_count
            };
            let (skeleton, chunks, payloads) =
                native_chunks::stored_payload(&self.conn, original, stored.block_seq)
                    .map_err(|e| e.to_string())?;
            let payload_len = skeleton.len()
                + chunks.iter().map(|chunk| chunk.len()).sum::<usize>()
                + payloads.iter().map(|payload| payload.len()).sum::<usize>();
            self.save_stats
                .update(|sample| sample.history_bytes_read += payload_len as u64);
            let mut value: Value = native_chunks::block_value(&skeleton, &chunks, &payloads)?;
            for (span_start, span_rows) in ranges {
                let span_start = i64::try_from(*span_start).unwrap_or(i64::MAX);
                let from = span_start.max(stored.first_row);
                let to = (span_start + span_rows.len() as i64).min(extend_to);
                if from >= to {
                    continue;
                }
                let slice = &span_rows[(from - span_start) as usize..(to - span_start) as usize];
                let merged = blocks::merge_measured(
                    &[value.clone()],
                    (from - stored.first_row) as usize,
                    slice,
                    &mut changed_rows,
                )?;
                let Some(one) = merged.into_iter().next() else {
                    return Err(
                        "A saved message boundary changed; the original conversation was preserved"
                            .into(),
                    );
                };
                value = one;
            }
            merged.insert(block.block_seq, value.clone());
            let update = self.render_native_block(&value)?;
            renders.insert(block.block_seq, update);
        }
        self.save_stats.update(|sample| {
            sample.projection += started.elapsed();
            sample.changed_rows += changed_rows;
        });
        // Appended rows become new blocks after the stored extent.
        let mut new_values = if update.appended.is_empty() {
            Vec::new()
        } else {
            blocks::merge(&[], 0, &update.appended)?
        };
        let mut deleted_drafts = HashSet::new();
        if let Some(message) = message_id {
            // The accepted draft is a zero-row block; removing it cannot move
            // any row. Deleting it in this transaction keeps the dequeue, the
            // message rows and the receipt atomic.
            for stored in &index {
                if stored.row_count != 0 {
                    continue;
                }
                let (skeleton, chunks, payloads) =
                    native_chunks::stored_payload(&self.conn, original, stored.block_seq)
                        .map_err(|e| e.to_string())?;
                let payload_len = skeleton.len()
                    + chunks.iter().map(|chunk| chunk.len()).sum::<usize>()
                    + payloads.iter().map(|payload| payload.len()).sum::<usize>();
                self.save_stats
                    .update(|sample| sample.history_bytes_read += payload_len as u64);
                let value: Value = native_chunks::block_value(&skeleton, &chunks, &payloads)?;
                if value["draft"] == true && value["id"].as_str() == Some(message) {
                    sql(self.conn.execute(
                        "DELETE FROM native_payloads WHERE session_id=?1 AND block_seq=?2",
                        params![original, stored.block_seq],
                    ))?;
                    sql(self.conn.execute(
                        "DELETE FROM native_chunks WHERE session_id=?1 AND block_seq=?2",
                        params![original, stored.block_seq],
                    ))?;
                    sql(self.conn.execute(
                        "DELETE FROM native_blocks WHERE session_id=?1 AND block_seq=?2",
                        params![original, stored.block_seq],
                    ))?;
                    deleted_drafts.insert(stored.block_seq);
                }
            }
            // The blob save recomputes `is_draft` from the whole block list;
            // here the only way this save can change it is the deletion above,
            // and the queue may still hold other drafts — so it drops exactly
            // when the last one went, without reading the session's history
            // (drafts project no rows, so only zero-row payloads are read).
            if !deleted_drafts.is_empty() && !self.shared_native_user_draft_exists(original)? {
                self.shared_patch(id, &[("is_draft", json!(false))])?;
            }
            // The receipt rides the last user prompt: a newly appended one
            // when the turn carries it, else the stored one from the tail.
            if let Some(prompt) = new_values
                .iter_mut()
                .rev()
                .find(|b| b["role"] == "user" && b["draft"] != true)
            {
                prompt["appRequestId"] = json!(message);
            } else {
                let mut found: Option<(i64, Value)> = None;
                for stored in index.iter().rev() {
                    if deleted_drafts.contains(&stored.block_seq) {
                        continue;
                    }
                    // A block this save already rendered carries its merged
                    // value; re-reading it would both double-count its bytes
                    // and drop the merged rows.
                    let value = if let Some(value) = merged.get(&stored.block_seq) {
                        value.clone()
                    } else {
                        let (skeleton, chunks, payloads) =
                            native_chunks::stored_payload(&self.conn, original, stored.block_seq)
                                .map_err(|e| e.to_string())?;
                        let payload_len = skeleton.len()
                            + chunks.iter().map(|chunk| chunk.len()).sum::<usize>()
                            + payloads.iter().map(|payload| payload.len()).sum::<usize>();
                        self.save_stats
                            .update(|sample| sample.history_bytes_read += payload_len as u64);
                        native_chunks::block_value(&skeleton, &chunks, &payloads)?
                    };
                    if value["role"] == "user" && value["draft"] != true {
                        found = Some((stored.block_seq, value));
                        break;
                    }
                }
                if let Some((seq, mut value)) = found {
                    value["appRequestId"] = json!(message);
                    let receipt = self.render_native_block(&value)?;
                    if !dirty.iter().any(|d| d.block_seq == seq) {
                        let stored = index.iter().find(|s| s.block_seq == seq).unwrap();
                        dirty.push(native_chunks::DirtyBlock {
                            block_seq: seq,
                            first_row: stored.first_row,
                            last_row: stored.first_row + stored.row_count - 1,
                        });
                    }
                    renders.insert(seq, receipt);
                }
            }
        }
        // Re-projection re-chunks a merged block's text by the transcript's
        // row width, so a rendered block can hold a different number of rows
        // than the plan laid out (a short tail row and its token become one
        // row; a full one splits). The render is authoritative: re-align every
        // dirty block's extent — and where new blocks may land — before the
        // writer validates the plan against them.
        for block in &mut dirty {
            if let Some(rendered) = renders.get(&block.block_seq) {
                block.last_row = block.first_row + rendered.rows.len() as i64 - 1;
            }
        }
        let mut next_row = update.append_from_row;
        let live_tail = index
            .iter()
            .rev()
            .find(|block| !deleted_drafts.contains(&block.block_seq));
        if let Some(last) = live_tail {
            if let Some(rendered) = renders.get(&last.block_seq) {
                next_row = last.first_row + rendered.rows.len() as i64;
            }
        }
        let max_seq = live_tail.map_or(-1, |block| block.block_seq);
        for (ordinal, value) in new_values.iter().enumerate() {
            let row_count = blocks::project(std::slice::from_ref(value))?.len() as i64;
            let seq = max_seq + 1 + ordinal as i64;
            dirty.push(native_chunks::DirtyBlock {
                block_seq: seq,
                first_row: next_row,
                last_row: next_row + row_count - 1,
            });
            renders.insert(seq, self.render_native_block(value)?);
            next_row += row_count;
        }
        // Keep the session list honest without reading every payload: the
        // flag only ever moves false→true here (the blob path's downward
        // recomputes all go through the full-replace store), and only a
        // block that actually carries a user message can move it.
        if new_values.iter().any(|b| b["role"] == "user")
            && !self.shared_native_has_user(original)?
        {
            self.shared_patch(id, &[("has_user_message", json!(true))])?;
        }
        let plan = native_chunks::SparseSavePlan {
            session_revision_expected: expected,
            dirty,
        };
        let flush = native_chunks::flush_sparse_tx(&self.conn, original, &plan, &|block| {
            renders
                .get(&block.block_seq)
                .cloned()
                .ok_or_else(|| format!("No rendered update for block {}", block.block_seq))
        })
        .map_err(|e| e.to_string())?;
        let mut next_queue = None;
        if let Some(message) = message_id {
            let field = self.shared_field("queued_messages_json", "'[]'");
            let raw: String = sql(self.conn.query_row(
                &format!("SELECT {field} FROM sessions WHERE id=?1"),
                [original],
                |r| r.get(0),
            ))?;
            let mut queued: Vec<Value> = parse(&raw)?;
            queued.retain(|m| m["id"].as_str() != Some(message));
            let encoded = self.save_encode(&queued)?;
            self.shared_patch(id, &[("queued_messages_json", json!(encoded))])?;
            next_queue = Some(encoded);
        }
        if ranges.iter().any(|(_, rows)| !rows.is_empty()) {
            self.shared_patch(id, &[("updated_at", json!(crate::time::now_ms()))])?;
        }
        Ok((flush, next_queue))
    }

    /// Serialize one merged block into its stored skeleton+rows form. A member
    /// whose serialized value alone exceeds the chunk target — a long answer's
    /// `text`, a tool's payload input — is stripped from the skeleton and
    /// stored in bounded segments instead, so the `native_blocks` row stays
    /// small and unchanged segments never re-enter a save.
    fn render_native_block(&self, value: &Value) -> Result<native_chunks::BlockUpdate, String> {
        let rows = blocks::project(std::slice::from_ref(value))?;
        let raw = self.save_encode(value)?;
        let form = native_chunks::store_block_form(value, &raw, &rows)?;
        Ok(native_chunks::BlockUpdate {
            skeleton: form.skeleton,
            rows: form.elements,
            payloads: form.payloads,
        })
    }

    /// Whether a chunked session already counts a user message, without
    /// touching its stored payloads.
    fn shared_native_has_user(&self, original: &str) -> Result<bool, String> {
        let field = self.shared_field("has_user_message", "0");
        sql(self.conn.query_row(
            &format!("SELECT {field} FROM sessions WHERE id=?1"),
            [original],
            |r| r.get(0),
        ))
    }

    /// Whether a chunked session still holds a user draft block. Drafts
    /// project no rows, so they are exactly the zero-row blocks; only those
    /// payloads are read, never the session's history.
    fn shared_native_user_draft_exists(&self, original: &str) -> Result<bool, String> {
        for stored in native_chunks::block_index(&self.conn, original).map_err(|e| e.to_string())? {
            if stored.row_count != 0 {
                continue;
            }
            let (skeleton, chunks, payloads) =
                native_chunks::stored_payload(&self.conn, original, stored.block_seq)
                    .map_err(|e| e.to_string())?;
            let value = native_chunks::block_value(&skeleton, &chunks, &payloads)?;
            if value["role"] == "user" && value["draft"] == true {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The storage-mode version of one session's chunked-backend marker:
    /// `None` while the session is still a desktop `blocks_json` blob. This
    /// reads the same marker the save path dispatches on, so a caller
    /// reporting which backend produced a run (the persistence probe) sees
    /// what the store will actually use — never the flag it asked for.
    pub fn storage_mode_version(&self, session: i64) -> Result<Option<u32>, String> {
        let original = self.persisted_session_id(session)?;
        Ok(
            match native_chunks::session_storage_mode(&self.conn, &original)
                .map_err(|e| e.to_string())?
            {
                native_chunks::StorageMode::Blob => None,
                native_chunks::StorageMode::NativeChunks { mode_version } => Some(mode_version),
            },
        )
    }

    /// Whether sessions this store creates from here on opt into the chunked
    /// storage backend. The flag is a store-level preference picked by the
    /// surface that owns the store (the native runtime turns it on for the
    /// ordinary local sessions it creates); existing sessions are never
    /// converted by it, and terminal (TUI) sessions stay blobs regardless.
    /// On a store without the desktop schema this is a no-op. Enabling it
    /// creates the backend's tables if this database predates them (additive
    /// tables only; no existing schema is altered).
    pub fn prefer_chunked_storage(&self, enabled: bool) -> Result<(), String> {
        let Some(shared) = self.shared.as_ref() else {
            return Ok(());
        };
        if enabled {
            self.shared_writable()?;
            sql(native_chunks::ensure_native_chunks_tables(&self.conn))?;
        }
        shared.native_creation.set(enabled);
        Ok(())
    }

    /// Convert one existing ordinary local session from the desktop blob to
    /// the chunked backend: a consistency backup from the committed state,
    /// then one transaction that stores every block through the chunked
    /// writer's canonical packing and flips the mode marker (the blob column
    /// stays in place, untouched — the marker switches the readers). An
    /// interruption rolls the whole conversion back and it can be retried.
    /// Refuses remote, cloud-owned, terminal and indexed sessions, and any
    /// session whose blocks the chunked layout cannot store; never converts
    /// partially. The write-enable gate applies: a storage-mode version newer
    /// than this build refuses before anything is written.
    pub fn convert_session_to_chunked(
        &mut self,
        id: i64,
    ) -> Result<native_chunks::ConversionReport, String> {
        self.shared_writable()?;
        if self.remote_session(id)?.is_some() {
            return Err("Remote transcripts are owned by the host".into());
        }
        if self.cloud_location(id)?.is_cloud() {
            return Err(super::CLOUD_OWNED.into());
        }
        if id >= 0 && self.shared_surface(id)?.is_tui() {
            return Err(
                "Terminal conversations keep desktop blobs; they cannot be converted".into(),
            );
        }
        let original = self.persisted_session_id(id)?;
        let mode = native_chunks::session_storage_mode(&self.conn, &original)
            .map_err(|error| error.to_string())?;
        self.shared_require_storage_mode(id, mode)?;
        let expected = self
            .shared
            .as_ref()
            .unwrap()
            .snapshots
            .borrow()
            .get(&id)
            .copied();
        let report = native_chunks::convert_session_to_native(&mut self.conn, &original, expected)
            .map_err(|error| error.to_string())?;
        // The same operation that flips the marker re-seeds this handle's
        // guards: the chunked revision cache starts at the marker's revision,
        // and the blob snapshot this handle may still hold must not survive
        // into the new mode (a stale one would refuse this handle's own
        // first sparse save after a later downgrade).
        let shared = self.shared.as_ref().unwrap();
        shared.snapshots.borrow_mut().remove(&id);
        shared
            .native_revisions
            .borrow_mut()
            .insert(id, report.session_revision);
        self.shared_record_storage_mode(
            id,
            native_chunks::StorageMode::NativeChunks {
                mode_version: report.mode_version,
            },
        );
        Ok(report)
    }

    /// The verifiable downgrade: rebuild this chunked session's desktop blob
    /// from its latest native content, prove restart equality, and delete the
    /// native copy — marker, blocks, chunks and payload segments — in the one
    /// transaction that restores the blob. Any failure leaves the native
    /// content valid and untouched. Run this before opening the conversation
    /// with an older build that cannot read the chunked backend.
    pub fn downgrade_session_to_blob(&mut self, id: i64) -> Result<(), String> {
        self.shared_writable()?;
        if self.remote_session(id)?.is_some() {
            return Err("Remote transcripts are owned by the host".into());
        }
        if self.cloud_location(id)?.is_cloud() {
            return Err(super::CLOUD_OWNED.into());
        }
        let original = self.persisted_session_id(id)?;
        let mode = native_chunks::session_storage_mode(&self.conn, &original)
            .map_err(|error| error.to_string())?;
        self.shared_require_storage_mode(id, mode)?;
        let expected = self
            .shared
            .as_ref()
            .unwrap()
            .native_revisions
            .borrow()
            .get(&id)
            .copied();
        let snapshot =
            native_chunks::export_downgrade_to_blob(&mut self.conn, &original, expected)?;
        // Keep a guard for exactly the exported content; clearing it would
        // authorize stale rows after a different handle edits the new blob.
        let shared = self.shared.as_ref().unwrap();
        shared.native_revisions.borrow_mut().remove(&id);
        shared.snapshots.borrow_mut().insert(id, snapshot);
        self.shared_record_storage_mode(id, native_chunks::StorageMode::Blob);
        Ok(())
    }

    /// The stored block extents of a chunked-mode session — block sequence
    /// and inclusive absolute rows, in block order. Empty for a blob session
    /// or a chunked session before its first save. The runtime records the
    /// block an in-place row edit (a tool's streaming status) lands in, so a
    /// save writes that one block instead of every block from the row to the
    /// end of the window.
    pub(super) fn shared_block_extents(
        &self,
        session: i64,
    ) -> Result<Vec<native_chunks::DirtyBlock>, String> {
        let original = self.persisted_session_id(session)?;
        let index = native_chunks::block_index(&self.conn, &original).map_err(|e| e.to_string())?;
        Ok(index
            .into_iter()
            .filter(|block| block.row_count > 0)
            .map(|block| native_chunks::DirtyBlock {
                block_seq: block.block_seq,
                first_row: block.first_row,
                last_row: block.first_row + block.row_count - 1,
            })
            .collect())
    }
    pub(super) fn shared_reset_provider_id_if(
        &self,
        id: i64,
        expected: Option<&str>,
    ) -> Result<(), String> {
        self.shared_writable()?;
        sql(self.conn.execute("UPDATE sessions SET provider_session_id=NULL WHERE id=?1 AND provider_session_id IS ?2",
            params![self.persisted_session_id(id)?,expected]))?;
        Ok(())
    }
    pub(super) fn shared_change_provider(&self, id: i64, provider: &str) -> Result<(), String> {
        self.shared_writable()?;
        sql(self.conn.execute(
            "UPDATE sessions SET harness=?2,provider_session_id=NULL WHERE id=?1 AND harness<>?2",
            params![self.persisted_session_id(id)?, provider],
        ))?;
        Ok(())
    }
    pub(super) fn shared_replace_title(
        &self,
        id: i64,
        expected: &str,
        title: &str,
    ) -> Result<bool, String> {
        self.shared_writable()?;
        sql(self.conn.execute(
            "UPDATE sessions SET title=?3 WHERE id=?1 AND title=?2",
            params![self.persisted_session_id(id)?, expected, title],
        ))
        .map(|n| n == 1)
    }
    pub(super) fn shared_worktrees(&self) -> Result<HashMap<i64, Option<String>>, String> {
        let mut query = sql(self.conn.prepare(&format!(
            "SELECT id,{} FROM sessions",
            self.shared_field("worktree_cwd", "NULL")
        )))?;
        let mut out = HashMap::new();
        for row in sql(query.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
        }))? {
            let (id, path) = sql(row)?;
            out.insert(self.shared_register(&id)?, path);
        }
        Ok(out)
    }
    pub(super) fn shared_working_dirs(&self) -> Result<Vec<(i64, String)>, String> {
        let mut query = sql(self.conn.prepare(&format!(
            "SELECT id, COALESCE(NULLIF({},''), cwd) FROM sessions WHERE {}=0",
            self.shared_field("worktree_cwd", "NULL"),
            self.shared_field("worktree_removed", "0")
        )))?;
        let rows =
            sql(query.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))))?;
        let mut out = Vec::new();
        for row in rows {
            let (id, dir) = sql(row)?;
            out.push((self.shared_register(&id)?, dir));
        }
        Ok(out)
    }
    pub(super) fn shared_sidebar_hidden(&self) -> Result<HashSet<i64>, String> {
        let mut query = sql(self.conn.prepare(&format!(
            "SELECT id FROM sessions WHERE {}!=0",
            self.shared_field("sidebar_hidden", "0")
        )))?;
        let mut out = HashSet::new();
        for id in sql(query.query_map([], |r| r.get::<_, String>(0)))? {
            out.insert(self.shared_register(&sql(id)?)?);
        }
        Ok(out)
    }
    pub(super) fn shared_started_links(&self) -> Result<HashMap<i64, i64>, String> {
        let mut query = sql(self.conn.prepare(&format!(
            "SELECT id,{} FROM sessions",
            self.shared_field("sidebar_hidden", "0")
        )))?;
        let rows: Vec<(String, bool)> = sql(query.query_map([], |r| Ok((r.get(0)?, r.get(1)?))))?
            .collect::<rusqlite::Result<_>>()
            .map_err(|e| e.to_string())?;
        let ids = rows.iter().map(|(id, _)| id.clone()).collect();
        let shown = rows
            .iter()
            .filter(|(_, hidden)| !hidden)
            .map(|(id, _)| id.clone())
            .collect();
        rows.iter()
            .filter_map(|(id, hidden)| {
                started_caller(id, if *hidden { &shown } else { &ids }).map(|caller| (id, caller))
            })
            .map(|(id, caller)| Ok((self.shared_register(id)?, self.shared_register(caller)?)))
            .collect()
    }
    pub(super) fn shared_pins(&self, ids: &[i64], pinned: bool) -> Result<(), String> {
        let tx = sql(self.conn.unchecked_transaction())?;
        for id in ids {
            self.shared_patch(*id, &[("pinned", json!(pinned))])?;
        }
        sql(tx.commit())
    }
    pub(super) fn shared_settings_with_prefix(
        &self,
        prefix: &str,
    ) -> Result<Vec<(i64, String)>, String> {
        Ok(self
            .shared
            .as_ref()
            .unwrap()
            .extras
            .borrow()
            .iter()
            .filter_map(|(key, value)| {
                Some((key.strip_prefix(prefix)?.parse().ok()?, value.clone()))
            })
            .collect())
    }
    pub(super) fn shared_settings_with_key_prefix(
        &self,
        prefix: &str,
    ) -> Result<Vec<(String, String)>, String> {
        Ok(self
            .shared
            .as_ref()
            .unwrap()
            .extras
            .borrow()
            .iter()
            .filter(|(_, value)| !value.is_empty())
            .filter_map(|(key, value)| Some((key.strip_prefix(prefix)?.to_string(), value.clone())))
            .collect())
    }
    pub(super) fn shared_composer_draft_sessions(&self, prefix: &str) -> HashSet<i64> {
        self.shared
            .as_ref()
            .unwrap()
            .extras
            .borrow()
            .keys()
            .filter_map(|key| key.strip_prefix(prefix)?.parse().ok())
            .collect()
    }
    pub(super) fn shared_drafts(&self) -> Result<HashSet<i64>, String> {
        let mut query = sql(self.conn.prepare(&format!(
            "SELECT id FROM sessions WHERE {}!=0",
            self.shared_field("is_draft", "0")
        )))?;
        let mut out = HashSet::new();
        for id in sql(query.query_map([], |r| r.get::<_, String>(0)))? {
            out.insert(self.shared_register(&sql(id)?)?);
        }
        Ok(out)
    }
    pub(super) fn shared_groups(&self, cwd: &str) -> Result<crate::session_groups::Groups, String> {
        if let Some(raw) = self.shared_setting(&format!("groups:{cwd}"))? {
            return parse(&raw);
        }
        Ok(self
            .desktop_preferences()
            .and_then(|preferences| {
                preferences.groups(cwd, |id| self.resolve_existing_session_id(id))
            })
            .unwrap_or_default())
    }
    pub(super) fn shared_ui_state(&self) -> Result<Option<String>, String> {
        let saved = self.shared_setting("workspace")?;
        let mut workspace = saved.as_deref().map(parse::<Value>).transpose()?;
        if has_table(&self.conn, "workspace_snapshot")? {
            let raw: Option<String> = sql(self
                .conn
                .query_row(
                    "SELECT snapshot_json FROM workspace_snapshot WHERE id=1",
                    [],
                    |r| r.get(0),
                )
                .optional())?;
            if let Some(raw) = raw {
                let snapshot: Value = parse(&raw)?;
                if workspace.is_none() {
                    workspace = Some(
                        crate::desktop_preferences::DesktopPreferences::workspace_snapshot(
                            &snapshot,
                            |id| self.resolve_existing_session_id(id),
                        ),
                    );
                } else if let Some(saved) = workspace.as_mut().and_then(Value::as_object_mut) {
                    // Preserve the source snapshot alongside native layouts;
                    // unsupported panes can be recovered without rewriting it.
                    saved
                        .entry("desktop_workspace_snapshot")
                        .or_insert(snapshot);
                }
            }
        }
        let mut merged = workspace.clone().unwrap_or_else(|| json!({}));
        if let Some(preferences) = self.desktop_preferences() {
            preferences.apply_workspace(&mut merged);
        }
        if merged.as_object().is_some_and(|object| !object.is_empty()) {
            Ok(Some(merged.to_string()))
        } else {
            Ok(workspace.map(|value| value.to_string()))
        }
    }
    pub(super) fn shared_reminders(&self) -> Result<Vec<Reminder>, String> {
        if !has_table(&self.conn, "session_reminders")? {
            return Ok(Vec::new());
        }
        let mut query = sql(self.conn.prepare(
            "SELECT session_id,due_at,fired_at FROM session_reminders ORDER BY due_at,session_id",
        ))?;
        let mut out = Vec::new();
        for row in sql(query.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, Option<i64>>(2)?,
            ))
        }))? {
            let (id, due, fired) = sql(row)?;
            out.push(Reminder {
                session_id: self.shared_register(&id)?,
                due_at: due.max(0) as u64,
                fired_at: fired.map(|at| at.max(0) as u64),
            });
        }
        Ok(out)
    }
    pub(super) fn shared_set_reminders(&self, ids: &[i64], due: u64) -> Result<(), String> {
        self.shared_writable()?;
        let tx = sql(self.conn.unchecked_transaction())?;
        for id in ids {
            sql(self.conn.execute(
                "INSERT INTO session_reminders(session_id,due_at,fired_at) VALUES(?1,?2,NULL)
                ON CONFLICT(session_id) DO UPDATE SET due_at=excluded.due_at,fired_at=NULL",
                params![
                    self.persisted_session_id(*id)?,
                    due.min(i64::MAX as u64) as i64
                ],
            ))?;
        }
        sql(tx.commit())
    }
    pub(super) fn shared_snooze_reminder_if(
        &self,
        id: i64,
        expected_due: u64,
        new_due: u64,
    ) -> Result<bool, String> {
        self.shared_writable()?;
        sql(self.conn.execute("UPDATE session_reminders SET due_at=?3,fired_at=NULL WHERE session_id=?1 AND due_at=?2",
            params![self.persisted_session_id(id)?, expected_due.min(i64::MAX as u64) as i64, new_due.min(i64::MAX as u64) as i64])).map(|changed|changed==1)
    }
    pub(super) fn shared_clear_reminders(
        &self,
        ids: &[i64],
        expected: Option<u64>,
    ) -> Result<(), String> {
        self.shared_writable()?;
        for id in ids {
            sql(self.conn.execute(
                "DELETE FROM session_reminders WHERE session_id=?1 AND (?2 IS NULL OR due_at=?2)",
                params![
                    self.persisted_session_id(*id)?,
                    expected.map(|at| at.min(i64::MAX as u64) as i64)
                ],
            ))?;
        }
        Ok(())
    }
    pub(super) fn shared_fire_reminders(
        &self,
        due: &[Reminder],
        now: u64,
    ) -> Result<Vec<Reminder>, String> {
        self.shared_writable()?;
        let tx = sql(self.conn.unchecked_transaction())?;
        let mut fired = Vec::new();
        for reminder in due {
            let changed=sql(self.conn.execute("UPDATE session_reminders SET fired_at=?2 WHERE session_id=?1 AND fired_at IS NULL AND due_at=?3",
                params![self.persisted_session_id(reminder.session_id)?, now.min(i64::MAX as u64) as i64, reminder.due_at.min(i64::MAX as u64) as i64]))?;
            if changed == 1 {
                fired.push(reminder.clone());
            }
        }
        sql(tx.commit())?;
        Ok(fired)
    }
    pub(super) fn shared_delete(&self, id: i64) -> Result<(), String> {
        self.shared_writable()?;
        let original = self.persisted_session_id(id)?;
        let tx = sql(self.conn.unchecked_transaction())?;
        for (table, column) in [
            ("session_reminders", "session_id"),
            ("mono_blocks", "session_id"),
            ("mono_turns", "session_id"),
            ("mono_transcripts", "session_id"),
            ("in_flight_sessions", "session_id"),
            ("orchestration_workers", "session_id"),
            ("orchestration_sidebar", "lead_id"),
            ("orchestration_runs", "lead_id"),
            // The chunked backend's marker and payloads; in a desktop-schema
            // database `native_sessions` is the marker table, never the
            // legacy native-only layout.
            ("native_blocks", "session_id"),
            ("native_chunks", "session_id"),
            ("native_payloads", "session_id"),
            ("native_sessions", "session_id"),
        ] {
            if has_table(&self.conn, table)? {
                sql(self.conn.execute(
                    &format!("DELETE FROM {table} WHERE {column}=?1"),
                    [&original],
                ))?;
            }
        }
        sql(self
            .conn
            .execute("DELETE FROM sessions WHERE id=?1", [original]))?;
        self.shared_delete_setting(&format!("context:{id}"))?;
        self.shared_delete_setting(&format!("agent:{id}"))?;
        self.shared_delete_setting(&super::composer_draft::key(id))?;
        sql(tx.commit())?;
        self.shared
            .as_ref()
            .unwrap()
            .snapshots
            .borrow_mut()
            .remove(&id);
        self.shared
            .as_ref()
            .unwrap()
            .native_revisions
            .borrow_mut()
            .remove(&id);
        self.shared
            .as_ref()
            .unwrap()
            .storage_modes
            .borrow_mut()
            .remove(&id);
        Ok(())
    }
    pub(super) fn shared_detach_worktree(
        &self,
        path: &str,
        main: &str,
    ) -> Result<Vec<(Session, Settings)>, String> {
        let tx = sql(self.conn.unchecked_transaction())?;
        let mut out = Vec::new();
        for mut session in self.shared_sessions()? {
            let mut settings = self.shared_agent(session.id)?.unwrap_or_default();
            let execution = settings.worktree_cwd.as_deref().unwrap_or(&session.cwd);
            if !crate::files::is_equal_or_inside(execution, path) {
                continue;
            }
            settings.worktree_cwd = Some(execution.into());
            settings.worktree_removed = true;
            settings.revision += 1;
            settings.new_worktree = false;
            settings.worktree_base = None;
            if crate::files::is_equal_or_inside(&session.cwd, path) {
                session.cwd = main.into();
            }
            session.provider_id = None;
            self.shared_patch(
                session.id,
                &[
                    ("cwd", json!(session.cwd)),
                    ("provider_session_id", Value::Null),
                ],
            )?;
            self.shared_save_agent_preferences(session.id, &settings)?;
            out.push((session, settings));
        }
        sql(tx.commit())?;
        Ok(out)
    }
    pub(super) fn shared_search(
        &self,
        query: &str,
        cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<(Vec<crate::search::Hit>, bool), String> {
        use std::sync::atomic::Ordering;
        if query.trim().is_empty() || cancel.load(Ordering::Acquire) {
            return Ok((Vec::new(), false));
        }
        let flag = cancel.clone();
        sql(self
            .conn
            .progress_handler(2000, Some(move || flag.load(Ordering::Acquire))))?;
        let result = (|| {
            let summaries = self.shared_sessions()?;
            if self.path != Path::new(":memory:") {
                match self.shared_indexed_search(query, &cancel, &summaries) {
                    Ok((mut hits, truncated)) => {
                        if cancel.load(Ordering::Acquire) {
                            return Ok((Vec::new(), false));
                        }
                        hits.extend(crate::search::titles(&summaries, query));
                        return Ok((hits, truncated));
                    }
                    // A cancelled search interrupts the index connection too; any other
                    // failure falls back to scanning the desktop schema.
                    Err(_) if cancel.load(Ordering::Acquire) => {
                        return Ok((Vec::new(), false));
                    }
                    Err(error) => {
                        eprintln!(
                            "monoptah: search index unavailable ({error}); scanning directly"
                        );
                    }
                }
            }
            let mut hits = Vec::new();
            let mut truncated = false;
            'sessions: for summary in summaries.iter().filter(|s| !s.archived && s.has_messages) {
                if cancel.load(Ordering::Acquire) {
                    return Ok((Vec::new(), false));
                }
                let rows = blocks::project(&self.shared_all_blocks(summary.id)?)?;
                let mut ix = 0;
                while ix < rows.len() {
                    if cancel.load(Ordering::Acquire) {
                        return Ok((Vec::new(), false));
                    }
                    let from = ix;
                    let (text, next, capped) = crate::search::join_message(&rows, from);
                    ix = next;
                    truncated |= capped;
                    if let Some(hit) = crate::search::message_hit(
                        summary,
                        from,
                        &rows[from].role,
                        &text,
                        query,
                        false,
                    ) {
                        hits.push(hit);
                    }
                    if hits.len() >= 400 {
                        truncated = true;
                        break 'sessions;
                    }
                }
            }
            hits.extend(crate::search::titles(&summaries, query));
            Ok((hits, truncated))
        })();
        sql(self.conn.progress_handler(0, None::<fn() -> bool>))?;
        if cancel.load(Ordering::Acquire) {
            Ok((Vec::new(), false))
        } else {
            result
        }
    }
    pub(crate) fn shared_follow_ups(&self, id: i64) -> Result<crate::follow_up::State, String> {
        let fields = format!(
            "{},{}",
            self.shared_field("queued_messages_json", "'[]'"),
            self.shared_field("queue_status", "NULL")
        );
        let (raw, status) = sql(self.conn.query_row(
            &format!("SELECT {fields} FROM sessions WHERE id=?1"),
            [self.persisted_session_id(id)?],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)),
        ))?;
        let mut state: crate::follow_up::State = self
            .shared_setting(&format!("follow-up:{id}"))?
            .map(|raw| parse(&raw))
            .transpose()?
            .unwrap_or_default();
        self.shared
            .as_ref()
            .unwrap()
            .queues
            .borrow_mut()
            .insert(id, raw.clone());
        state.messages = parse::<Vec<Value>>(&raw)?.iter().map(follow_up).collect();
        let blocks = self.shared_blocks(id)?;
        state.draft = None;
        if let Some((at, block)) = blocks.iter().enumerate().find(|(_, b)| b["draft"] == true) {
            let mut draft = follow_up(block);
            draft.at = blocks::project(&blocks[..at])?.len();
            state.draft = Some(draft);
        }
        state.paused = status.as_deref() == Some("paused") || !state.messages.is_empty();
        Ok(state)
    }
    pub(crate) fn shared_save_follow_ups(
        &self,
        id: i64,
        state: &crate::follow_up::State,
    ) -> Result<(), String> {
        self.shared_writable()?;
        let previous: crate::follow_up::State = self
            .shared_setting(&format!("follow-up:{id}"))?
            .map(|raw| parse(&raw))
            .transpose()?
            .unwrap_or_default();
        if previous.revision > state.revision {
            return Ok(());
        }
        let tx = sql(self.conn.unchecked_transaction())?;
        let fields = self.shared_field("queued_messages_json", "'[]'");
        let raw: String = sql(self.conn.query_row(
            &format!("SELECT {fields} FROM sessions WHERE id=?1"),
            [self.persisted_session_id(id)?],
            |r| r.get(0),
        ))?;
        if self
            .shared
            .as_ref()
            .unwrap()
            .queues
            .borrow()
            .get(&id)
            .is_some_and(|expected| expected != &raw)
        {
            return Err("The message queue changed in another window. Reopen it before saving; its data was preserved.".into());
        }
        let old: Vec<Value> = parse(&raw)?;
        let messages = state
            .messages
            .iter()
            .map(|m| {
                let mut value = old
                    .iter()
                    .find(|v| v["id"].as_str() == Some(&m.id))
                    .cloned()
                    .unwrap_or(json!({}));
                update_follow_up(&mut value, m);
                value
            })
            .collect::<Vec<_>>();
        self.shared_patch(
            id,
            &[
                ("queued_messages_json", json!(encode(&messages)?)),
                (
                    "queue_status",
                    json!(if state.paused { "paused" } else { "active" }),
                ),
            ],
        )?;
        let mut blocks = self.shared_blocks(id)?;
        if self.shared_history_moved(id, &blocks)? {
            return Err("This conversation changed in another window. Reopen it before saving; its data was preserved.".into());
        }

        let old_draft = blocks.iter().find(|b| b["draft"] == true).cloned();
        blocks.retain(|b| b["draft"] != true);
        if let Some(draft) = &state.draft {
            let mut value = old_draft
                .filter(|v| v["id"].as_str() == Some(&draft.id))
                .unwrap_or(json!({"id":draft.id,"role":"user","draft":true}));
            update_follow_up(&mut value, draft);
            let mut at = blocks.len();
            let mut row = 0;
            for (ix, block) in blocks.iter().enumerate() {
                if row >= draft.at {
                    at = ix;
                    break;
                }
                row += blocks::project(std::slice::from_ref(block))?.len();
            }
            blocks.insert(at, value);
        }
        self.shared_store_blocks(id, &blocks)?;
        sql(tx.commit())?;
        self.shared
            .as_ref()
            .unwrap()
            .snapshots
            .borrow_mut()
            .insert(id, HistoryRevision::of(&blocks));
        self.shared
            .as_ref()
            .unwrap()
            .queues
            .borrow_mut()
            .insert(id, encode(&messages)?);
        self.shared_save_setting(&format!("follow-up:{id}"), &encode(state)?)
    }
}

fn follow_up(value: &Value) -> crate::follow_up::Message {
    crate::follow_up::Message {
        id: value["id"].as_str().unwrap_or("").into(),
        text: value["text"].as_str().unwrap_or("").into(),
        prepared_prompt: value["preparedPrompt"].as_str().map(str::to_owned),
        attachments: value["attachments"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|a| a["path"].as_str())
            .map(PathBuf::from)
            .collect(),
        mode: value["intent"].as_str().map(str::to_owned),
        error: value["error"].as_str().map(str::to_owned),
        ..Default::default()
    }
}
fn update_follow_up(value: &mut Value, message: &crate::follow_up::Message) {
    value["id"] = json!(message.id);
    value["text"] = json!(message.text);
    value["preparedPrompt"] = json!(message.prepared_prompt);
    if let Some(mode) = &message.mode {
        value["intent"] = json!(mode);
    }
    if let Some(error) = &message.error {
        value["error"] = json!(error);
    } else if let Some(fields) = value.as_object_mut() {
        fields.remove("error");
    }
    if value["attachments"].is_null() {
        value["attachments"]=json!(message.attachments.iter().map(|p|json!({"id":p.to_string_lossy(),"path":p,"name":p.file_name().unwrap_or_default().to_string_lossy(),
            "mimeType":"application/octet-stream","kind":"file","size":std::fs::metadata(p).map(|m|m.len()).unwrap_or(0)})).collect::<Vec<_>>());
    }
}
