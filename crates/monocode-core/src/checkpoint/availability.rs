//! Short cross-instance admission for Undo and publication of writer markers.
//! The registry lock covers only metadata updates. Undo holds its own file lease
//! while restoring, so unrelated operation scopes can proceed.
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

use super::{cancellation, overlaps, unique_id};

pub(super) struct Registry {
    directory: PathBuf,
    _admission: File,
}

pub(super) struct ScopeLease {
    _lease: File,
}

impl Registry {
    pub(super) fn lock_at(root: &Path) -> Result<Self, String> {
        cancellation::check()?;
        let (directory, admission) = open_registry(root)?;
        wait_for_lock(&admission)?;
        Ok(Self {
            directory,
            _admission: admission,
        })
    }

    pub(super) fn try_at(root: &Path) -> Result<Option<Self>, String> {
        let (directory, admission) = open_registry(root)?;
        match admission.try_lock() {
            Ok(()) => Ok(Some(Self {
                directory,
                _admission: admission,
            })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error.to_string()),
        }
    }

    pub(super) fn has_overlapping_undo(&self, scope: &Path) -> Result<bool, String> {
        self.has_overlapping(scope, "undo")
    }

    pub(super) fn has_overlapping_writer(&self, scope: &Path) -> Result<bool, String> {
        self.has_overlapping(scope, "writer")
    }

    fn has_overlapping(&self, scope: &Path, extension: &str) -> Result<bool, String> {
        let entries = fs::read_dir(&self.directory).map_err(|error| error.to_string())?;
        for entry in entries {
            let entry = entry.map_err(|error| error.to_string())?;
            let path = entry.path();
            if path.extension().and_then(|value| value.to_str()) != Some(extension) {
                continue;
            }
            let lease_path = path.with_extension("lock");
            let lease = lock_file(&lease_path)?;
            match lease.try_lock() {
                Ok(()) => {
                    // A released or crashed Undo leaves only stale metadata.
                    drop(lease);
                    remove_stale(&path)?;
                    remove_stale(&lease_path)?;
                }
                Err(TryLockError::WouldBlock) => {
                    let path = fs::read_to_string(path).map_err(|error| error.to_string())?;
                    if overlaps(Path::new(&path), scope) {
                        return Ok(true);
                    }
                }
                Err(TryLockError::Error(error)) => return Err(error.to_string()),
            }
        }
        Ok(false)
    }

    pub(super) fn reserve_undo(&self, scope: &Path) -> Result<ScopeLease, String> {
        self.reserve(scope, "undo")
    }

    pub(super) fn reserve_writer(&self, scope: &Path) -> Result<ScopeLease, String> {
        self.reserve(scope, "writer")
    }

    fn reserve(&self, scope: &Path, extension: &str) -> Result<ScopeLease, String> {
        let scope = scope.to_str().ok_or("Cannot identify this checkout")?;
        let path = self.directory.join(unique_id());
        let lease = lock_file(&path.with_extension("lock"))?;
        lease.try_lock().map_err(|error| error.to_string())?;
        fs::write(path.with_extension(extension), scope).map_err(|error| error.to_string())?;
        Ok(ScopeLease { _lease: lease })
    }
}

pub(super) fn lock_session_at(root: &Path, session: &str) -> Result<File, String> {
    let directory = scope_directory(root)?;
    let lock = lock_file(&directory.join(format!("session-{session}.lock")))?;
    wait_for_lock(&lock)?;
    Ok(lock)
}

pub(super) fn lock_writer_at(root: &Path, session: &str) -> Result<File, String> {
    let directory = scope_directory(root)?;
    let lease = lock_file(&directory.join(format!("writer-{session}.lock")))?;
    match lease.try_lock() {
        Ok(()) => Ok(lease),
        Err(TryLockError::WouldBlock) => Err(
            "The previous agent can still write in this checkout. Retry after it finishes.".into(),
        ),
        Err(TryLockError::Error(error)) => Err(error.to_string()),
    }
}

fn wait_for_lock(lock: &File) -> Result<(), String> {
    loop {
        cancellation::check()?;
        match lock.try_lock() {
            Ok(()) => return Ok(()),
            Err(TryLockError::WouldBlock) => std::thread::sleep(cancellation::POLL),
            Err(TryLockError::Error(error)) => return Err(error.to_string()),
        }
    }
}

fn open_registry(root: &Path) -> Result<(PathBuf, File), String> {
    let directory = scope_directory(root)?;
    let admission = lock_file(&directory.join("admission.lock"))?;
    Ok((directory, admission))
}

fn scope_directory(root: &Path) -> Result<PathBuf, String> {
    let directory = root.join(".availability");
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    Ok(directory)
}

fn lock_file(path: &Path) -> Result<File, String> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
        .map_err(|error| error.to_string())
}

fn remove_stale(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_opener_observes_only_overlapping_live_undo() {
        let root = std::env::temp_dir().join(format!("monoptah-undo-scope-{}", unique_id()));
        let first = root.join("first");
        let nested = first.join("nested");
        let second = root.join("second");
        let reservation = Registry::lock_at(&root)
            .unwrap()
            .reserve_undo(&first)
            .unwrap();
        {
            let next = Registry::lock_at(&root).unwrap();
            assert!(next.has_overlapping_undo(&nested).unwrap());
            assert!(!next.has_overlapping_undo(&second).unwrap());
        }
        drop(reservation);
        let next = Registry::lock_at(&root).unwrap();
        assert!(!next.has_overlapping_undo(&nested).unwrap());
        drop(next);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_live_undo_reservation_is_visible_in_another_process() {
        use std::time::{Duration, Instant};
        const CHILD_ROOT: &str = "MONOCODE_TEST_UNDO_REGISTRY_CHILD";
        fn await_marker(path: &Path) {
            let deadline = Instant::now() + Duration::from_secs(15);
            while !path.is_file() {
                assert!(
                    Instant::now() < deadline,
                    "missing Undo coordination marker"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        if let Some(root) = std::env::var_os(CHILD_ROOT) {
            let root = PathBuf::from(root);
            let _undo = Registry::lock_at(&root)
                .unwrap()
                .reserve_undo(&root.join("workspace"))
                .unwrap();
            std::fs::write(root.join("ready"), "").unwrap();
            await_marker(&root.join("release"));
            return;
        }

        let root = std::env::temp_dir().join(format!("monoptah-process-undo-{}", unique_id()));
        let module = module_path!().split_once("::").unwrap().1;
        let name = format!("{module}::a_live_undo_reservation_is_visible_in_another_process");
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &name])
            .env(CHILD_ROOT, &root)
            .spawn()
            .unwrap();
        await_marker(&root.join("ready"));
        let registry = Registry::lock_at(&root).unwrap();
        assert!(registry
            .has_overlapping_undo(&root.join("workspace/inside"))
            .unwrap());
        assert!(!registry
            .has_overlapping_undo(&root.join("another"))
            .unwrap());
        drop(registry);
        std::fs::write(root.join("release"), "").unwrap();
        assert!(child.wait().unwrap().success());
        let registry = Registry::lock_at(&root).unwrap();
        assert!(!registry
            .has_overlapping_undo(&root.join("workspace"))
            .unwrap());
        drop(registry);
        std::fs::remove_dir_all(root).unwrap();
    }
}
