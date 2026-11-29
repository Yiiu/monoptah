//! Recovery for a final local reply that the transcript store could not commit.
#[cfg(test)]
mod replay_tests;
use super::{Database, Row, Store, locked};
use monocode_core::{files::remote_write::sha256_hex, store::ReplyReplay, transcript::Transcript};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use monocode_core::store::LocalSessionIdentity as Owner;

fn owner(db: &Store, id: i64) -> Result<Option<Owner>, String> {
    let Some(owner) = db.local_session_identity(id)? else {
        return Ok(None);
    };
    if db.cloud_location(id)?.is_cloud() {
        return Ok(None);
    }
    Ok(Some(owner))
}

#[derive(Serialize, Deserialize)]
struct Reply {
    session: i64,
    owner: Owner,
    before: String,
    after: String,
    ranges: Vec<(usize, Vec<Row>)>,
}

struct Pending {
    reply: Reply,
    journal: Option<PathBuf>,
    journaled: AtomicBool,
    writer: Mutex<()>,
    settled: (async_channel::Sender<()>, async_channel::Receiver<()>),
}

type Key = (usize, i64);
type Entry = Arc<Pending>;
type Registry = HashMap<Key, VecDeque<Entry>>;
static PENDING: LazyLock<Mutex<Registry>> = LazyLock::new(Default::default);
pub(crate) const REPLY_RETAINED: &str = "The reply is kept and will be saved again.";
pub(crate) const REPLY_IN_MEMORY: &str =
    "The reply is kept in memory and will be saved again. Keep the app open until it saves.";

pub(crate) fn is_retained_status(status: &str) -> bool {
    status.contains(REPLY_RETAINED) || status.contains(REPLY_IN_MEMORY)
}

fn key(store: &Database, session: i64) -> Key {
    (Arc::as_ptr(store) as usize, session)
}

fn pending() -> std::sync::MutexGuard<'static, Registry> {
    PENDING.lock().unwrap_or_else(|error| error.into_inner())
}

fn first(store: &Database, session: i64) -> Option<Entry> {
    pending().get(&key(store, session))?.front().cloned()
}

pub(crate) struct PendingNotice {
    pub(crate) status: &'static str,
    pub(crate) settled: async_channel::Receiver<()>,
}

pub(crate) fn watch_pending(store: &Database, session: i64) -> Option<PendingNotice> {
    Some(first(store, session)?.notice())
}

fn journal_dir(db: &Store) -> Option<PathBuf> {
    db.data_dir()?;
    let mut dir = db.database_path().as_os_str().to_owned();
    dir.push(".gpui-unsaved");
    Some(dir.into())
}

fn row_content(row: &Row) -> (&str, &str, bool) {
    (&row.role, &row.text, row.first)
}

fn revision(rows: &[Row]) -> Result<String, String> {
    // A later turn receipt may enrich sent_at through Store::load; the row's
    // text, role and boundary are the parts this recovery would modify.
    let rows: Vec<_> = rows.iter().map(row_content).collect();
    serde_json::to_vec(&rows)
        .map(|bytes| sha256_hex(&bytes))
        .map_err(|error| error.to_string())
}

fn apply(rows: &mut Vec<Row>, ranges: &[(usize, Vec<Row>)]) -> bool {
    for (start, replacement) in ranges {
        if *start > rows.len() {
            return false;
        }
        let end = start.saturating_add(replacement.len()).min(rows.len());
        rows.splice(*start..end, replacement.iter().cloned());
    }
    true
}

/// Keep the exact pending row ranges. Confirm that the saved user turns and
/// unaffected rows still belong to this run before taking a recovery baseline.
#[cfg(test)]
pub(crate) fn retain(
    store: &Database,
    session: i64,
    expected: monocode_core::store::ReplyRecoveryRevision,
    finished_rows: &[Row],
    ranges: &[(usize, &[Row])],
) -> Result<Option<bool>, String> {
    retain_locked(
        store,
        locked(store)?,
        session,
        expected,
        finished_rows,
        ranges,
    )
}

pub(super) fn retain_locked(
    store: &Database,
    db: std::sync::MutexGuard<'_, Store>,
    session: i64,
    expected: monocode_core::store::ReplyRecoveryRevision,
    finished_rows: &[Row],
    ranges: &[(usize, &[Row])],
) -> Result<Option<bool>, String> {
    let (reply, journal) = {
        let Some(owner) = owner(&db, session)? else {
            return Ok(None);
        };
        let Some(baseline) = db.reply_recovery_baseline(session, expected)? else {
            return Ok(None);
        };
        let mut saved = baseline.rows;
        if saved.len() > finished_rows.len()
            || finished_rows
                .iter()
                .skip(saved.len())
                .any(|row| row.role == "user")
            || saved.iter().zip(finished_rows).any(|(saved, next)| {
                (saved.role == "user" || next.role == "user")
                    && row_content(saved) != row_content(next)
            })
        {
            return Ok(None);
        }
        let before = revision(&saved)?;
        let ranges: Vec<_> = ranges
            .iter()
            .map(|(start, rows)| (*start, rows.to_vec()))
            .collect();
        if !apply(&mut saved, &ranges)
            || saved
                .iter()
                .map(row_content)
                .ne(finished_rows.iter().map(row_content))
        {
            return Ok(None);
        }
        let after = revision(&saved)?;
        if before == after {
            return Ok(None);
        }
        let journal = journal_dir(&db)
            .map(|dir| dir.join(format!("{session}_{}.json", monocode_core::mono::new_id())));
        (
            Reply {
                session,
                owner,
                before,
                after,
                ranges,
            },
            journal,
        )
    };
    let entry = Pending::new(reply, journal, false);
    // Publish under the same lease-checked store guard as the baseline read.
    // A replacement turn can now find this reply before accepting its prompt.
    // Serialize first-time journal creation with replay without keeping the
    // store locked across the filesystem sync.
    let writer = entry.writer.lock().unwrap_or_else(|e| e.into_inner());
    let first = entry.enqueue(store, session);
    drop(db);
    entry.write_journal();
    let journaled = entry.journaled.load(Ordering::Acquire);
    drop(writer);
    if first {
        retry_later(store.clone(), session);
    }
    Ok(Some(journaled))
}

impl Pending {
    fn new(reply: Reply, journal: Option<PathBuf>, journaled: bool) -> Arc<Self> {
        Arc::new(Self {
            reply,
            journal,
            journaled: AtomicBool::new(journaled),
            writer: Mutex::new(()),
            settled: async_channel::bounded(1),
        })
    }
    fn notice(&self) -> PendingNotice {
        PendingNotice {
            status: if self.journaled.load(Ordering::Acquire) {
                REPLY_RETAINED
            } else {
                REPLY_IN_MEMORY
            },
            settled: self.settled.1.clone(),
        }
    }
    fn enqueue(self: &Arc<Self>, store: &Database, session: i64) -> bool {
        let mut registry = pending();
        let queue = registry.entry(key(store, session)).or_default();
        if self.journal.is_some() && queue.iter().any(|entry| entry.journal == self.journal) {
            return false;
        }
        let first = queue.is_empty();
        queue.push_back(self.clone());
        first
    }
    fn write_journal(&self) {
        if self.journaled.load(Ordering::Acquire) {
            return;
        }
        if let Some(path) = &self.journal {
            self.journaled.store(
                serde_json::to_vec(&self.reply)
                    .is_ok_and(|json| write_private(path, &json).is_ok()),
                Ordering::Release,
            );
        }
    }
}

fn write_private(path: &Path, contents: &[u8]) -> io::Result<()> {
    let dir = path.parent().expect("journal has a directory");
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)?;
    let partial = path.with_extension(format!("{}.partial", monocode_core::mono::new_id()));
    let result = (|| {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&partial)?;
        file.write_all(contents)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&partial, path)?;
        #[cfg(unix)]
        {
            fs::File::open(dir)?.sync_all()?;
            if let Some(parent) = dir.parent() {
                fs::File::open(parent)?.sync_all()?;
            }
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(partial);
    }
    result
}

/// Replay is conditional on the whole durable transcript, not just the first
/// row of the final turn. A newer history keeps its rows and the journal is
/// set aside. A replay interrupted after commit is safe to resume.
pub(super) fn save_pending(store: &Database, session: i64) -> Result<(), String> {
    while let Some(entry) = first(store, session) {
        save_entry(store, session, &entry)?;
    }
    Ok(())
}

fn save_entry(store: &Database, session: i64, entry: &Entry) -> Result<(), String> {
    let _writer = entry
        .writer
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if !first(store, session).is_some_and(|current| Arc::ptr_eq(&current, entry)) {
        return Ok(());
    }
    let ranges: Vec<_> = entry
        .reply
        .ranges
        .iter()
        .map(|(start, rows)| (*start, rows.as_slice()))
        .collect();
    let valid = locked(store).and_then(|db| {
        db.replay_reply_rows(session, &ranges, |db| {
            if owner(db, session)?.as_ref() != Some(&entry.reply.owner) {
                return Ok(ReplyReplay::Conflict);
            }
            let mut saved = db.load(session)?.rows;
            let before = revision(&saved)?;
            if before == entry.reply.after {
                return Ok(ReplyReplay::AlreadySaved);
            }
            if before != entry.reply.before
                || !apply(&mut saved, &entry.reply.ranges)
                || revision(&saved)? != entry.reply.after
            {
                return Ok(ReplyReplay::Conflict);
            }
            Ok(ReplyReplay::Apply)
        })
    });
    let valid = match valid {
        Ok(valid) => valid,
        Err(error) => {
            // Space can free for the journal before SQLite can commit.
            entry.write_journal();
            return Err(error);
        }
    };
    if let Some(path) = &entry.journal {
        let result = if valid {
            fs::remove_file(path)
        } else {
            let stale =
                path.with_extension(format!("stale-{}.json", monocode_core::mono::new_id()));
            fs::rename(path, stale)
        };
        if let Err(error) = result
            && error.kind() != io::ErrorKind::NotFound
        {
            eprintln!("Could not clean up a settled reply journal: {error}");
        }
    }
    let mut registry = pending();
    let key = key(store, session);
    if let Some(queue) = registry.get_mut(&key)
        && queue.front().is_some_and(|head| Arc::ptr_eq(head, entry))
    {
        queue.pop_front();
        entry.settled.0.close();
        if queue.is_empty() {
            registry.remove(&key);
        }
    }
    Ok(())
}

fn retry_later(store: Database, session: i64) {
    std::thread::spawn(move || {
        let mut delay = Duration::from_secs(1);
        loop {
            std::thread::sleep(delay);
            if save_pending(&store, session).is_ok() {
                break;
            }
            delay = (delay * 2).min(Duration::from_secs(60));
        }
    });
}

pub(crate) fn load_history(
    store: &Database,
    session: i64,
) -> Result<(Transcript, Option<PendingNotice>), String> {
    // Replay must acquire this store lock before committing. Read the immutable
    // overlay before releasing it so a retry cannot disappear between both reads.
    let db = locked(store)?;
    let mut transcript = db.load(session)?;
    let notice = overlay(store, session, &mut transcript.rows);
    Ok((transcript, notice))
}

/// Call while holding the same store guard used to read the durable rows.
pub(crate) fn overlay(
    store: &Database,
    session: i64,
    rows: &mut Vec<Row>,
) -> Option<PendingNotice> {
    let entry = first(store, session)?;
    if revision(rows).is_ok_and(|before| before == entry.reply.before) {
        let mut restored = rows.clone();
        if apply(&mut restored, &entry.reply.ranges) {
            *rows = restored;
            return Some(entry.notice());
        }
    }
    None
}

#[cfg(all(test, unix))]
pub(super) fn show_pending(
    store: &Database,
    session: i64,
    rows: &mut Vec<Row>,
) -> Option<&'static str> {
    overlay(store, session, rows).map(|notice| notice.status)
}

#[cfg(all(test, unix))]
pub(super) fn forget_pending(store: &Database, session: i64) {
    let existing = first(store, session);
    if let Some(existing) = existing {
        let _settled = existing.writer.lock().unwrap();
        pending().remove(&key(store, session));
    }
}

pub(crate) fn recover_journals(store: &Database) {
    let Some(dir) = locked(store).ok().and_then(|db| journal_dir(&db)) else {
        return;
    };
    let Ok(paths) = fs::read_dir(dir) else { return };
    for path in paths.flatten().map(|entry| entry.path()) {
        let Some(session) = path
            .file_stem()
            .filter(|_| path.extension().is_some_and(|ext| ext == "json"))
            .and_then(|name| name.to_str())
            .and_then(|name| {
                let id = match name.split_once('_') {
                    Some((id, nonce))
                        if nonce.len() == 32
                            && nonce.bytes().all(|byte| byte.is_ascii_hexdigit()) =>
                    {
                        id
                    }
                    Some(_) => return None,
                    None => name,
                };
                id.parse::<i64>().ok()
            })
        else {
            continue;
        };
        let Some(reply) = fs::read(&path)
            .ok()
            .and_then(|json| serde_json::from_slice::<Reply>(&json).ok())
            .filter(|reply| reply.session == session)
        else {
            continue;
        };
        let entry = Pending::new(reply, Some(path), true);
        if entry.enqueue(store, session) && save_pending(store, session).is_err() {
            retry_later(store.clone(), session);
        }
    }
}

#[cfg(test)]
mod tests;
