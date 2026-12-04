//! The working-tree and commit reads behind the unified review, and partial
//! staging. Ported from fs.rs `git_file_diff_for`, `git_commit_files_for`,
//! `git_commit_file_diff_for` and `git_stage_contents_for`.
use super::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    io::Write,
    path::{Path, PathBuf},
    process::Stdio,
};

/// fs.rs `MAX_TEXT_FILE_BYTES`: larger sides show as too large to diff.
pub const MAX_TEXT_FILE_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct FileDiff {
    pub path: String,
    pub relative: String,
    pub status: String,
    pub original: String,
    pub current: String,
    pub binary: bool,
    pub too_large: bool,
}

/// Changed files and counts, without the branch and upstream reads.
pub fn diff_files(cwd: &Path) -> Result<DiffIndex, String> {
    if remote_workspace::is_remote(cwd) {
        return remote_workspace::command("git_diff_files", json!({"cwd":cwd}));
    }
    Ok(diff_index_with(&expand_home(cwd), false))
}

/// Revalidate the review's file list without computing every file's line
/// counts or querying remotes. Loaded diffs supply their own exact counts.
pub fn review_index(cwd: &Path, previous: Option<&DiffIndex>) -> Result<DiffIndex, String> {
    if remote_workspace::is_remote(cwd) {
        return diff_files(cwd);
    }
    let root = expand_home(cwd);
    let status = git_run(
        &root,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--no-renames",
            "--",
            ".",
        ],
    )
    .ok_or_else(|| "Could not read Git status".to_string())?;
    let prefix = git_stdout(&root, &["rev-parse", "--show-prefix"]).unwrap_or_default();
    let previous: HashMap<_, _> = previous
        .into_iter()
        .flat_map(|i| &i.files)
        .map(|f| (f.relative.as_str(), f))
        .collect();
    let mut files = Vec::new();
    for record in status.split('\0').filter(|r| !r.is_empty()) {
        let bytes = record.as_bytes();
        if bytes.len() < 4 {
            continue;
        }
        let Some(relative) = record[3..].strip_prefix(&prefix) else {
            continue;
        };
        let untracked = &bytes[..2] == b"??";
        let (x, y) = (bytes[0], bytes[1]);
        let old = previous.get(relative);
        files.push(ChangedFile {
            path: path_to_js(&root.join(relative)),
            relative: relative.to_string(),
            status: if untracked {
                "untracked"
            } else if x == b'D' || y == b'D' {
                "deleted"
            } else if x == b'A' {
                "added"
            } else {
                "modified"
            }
            .into(),
            additions: old.map_or(0, |f| f.additions),
            deletions: old.map_or(0, |f| f.deletions),
            staged: !untracked && x != b' ',
            unstaged: untracked || y != b' ',
        });
    }
    files.sort_by(|a, b| a.relative.cmp(&b.relative));
    Ok(DiffIndex {
        head: git_stdout(&root, &["rev-parse", "HEAD"]),
        files,
        ..Default::default()
    })
}

/// The inputs to one diff, without reading its contents. Index object IDs
/// invalidate only the affected paths; disk metadata also catches edits that
/// leave Git's status and line counts unchanged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileDiffVersion {
    index: String,
    head: Option<String>,
    disk: Option<DiskVersion>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct DiskVersion {
    len: u64,
    modified: Option<SystemTime>,
    created: Option<SystemTime>,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
}

impl DiskVersion {
    fn from_metadata(meta: std::fs::Metadata) -> Self {
        Self {
            len: meta.len(),
            modified: meta.modified().ok(),
            created: meta.created().ok(),
            #[cfg(unix)]
            identity: {
                use std::os::unix::fs::MetadataExt;
                (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec())
            },
        }
    }

    fn read(path: &Path) -> Result<Option<Self>, std::io::Error> {
        match std::fs::metadata(path) {
            Ok(meta) => Ok(Some(Self::from_metadata(meta))),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }
}

/// The local file, index, and HEAD inputs to an editor baseline. Comparing
/// these off-thread covers checkouts and writes missed by the shared watch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorGitVersion {
    git_dir: PathBuf,
    common_dir: PathBuf,
    head_refs: Vec<String>,
    link_target: Option<std::ffi::OsString>,
    inputs: [Option<DiskVersion>; 5],
}

/// Checks the worktree without starting Git. Linked worktrees have their own
/// index and HEAD, but usually keep the active branch ref in the common dir.
pub fn editor_git_version(
    cwd: &Path,
    relative: &str,
) -> Result<Option<EditorGitVersion>, std::io::Error> {
    let root = match expand_home(cwd).canonicalize() {
        Ok(root) => root,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut git_dir = None;
    for parent in root.ancestors() {
        let marker = parent.join(".git");
        match marker.metadata() {
            Ok(meta) if meta.is_dir() => git_dir = Some(marker),
            Ok(_) => {
                let pointer = std::fs::read_to_string(&marker)?;
                let path = pointer
                    .strip_prefix("gitdir:")
                    .ok_or_else(|| std::io::Error::other("Invalid Git worktree pointer"))?;
                git_dir = Some(parent.join(path.trim()));
            }
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        }
        break;
    }
    let Some(git_dir) = git_dir else {
        return Ok(None);
    };
    let common_dir = match std::fs::read_to_string(git_dir.join("commondir")) {
        Ok(pointer) => git_dir.join(pointer.trim()),
        Err(error) if error.kind() == ErrorKind::NotFound => git_dir.clone(),
        Err(error) => return Err(error),
    };
    let mut head_refs = vec![std::fs::read_to_string(git_dir.join("HEAD"))?];
    // Follow loose symbolic refs, including aliases to other branches. The depth
    // bound also covers malformed cycles. Missing refs may use a packed backend.
    for _ in 0..8 {
        let Some(reference) = head_refs
            .last()
            .and_then(|contents| contents.strip_prefix("ref:"))
            .map(str::trim)
            .filter(|reference| reference.starts_with("refs/"))
            .filter(|reference| {
                !reference
                    .split('/')
                    .any(|part| matches!(part, "" | "." | "..") || part.contains('\\'))
            })
        else {
            break;
        };
        let directory = if ["refs/bisect/", "refs/worktree/", "refs/rewritten/"]
            .into_iter()
            .any(|prefix| reference.starts_with(prefix))
        {
            &git_dir
        } else {
            &common_dir
        };
        match std::fs::read_to_string(directory.join(reference)) {
            Ok(contents) => head_refs.push(contents),
            Err(error) if error.kind() == ErrorKind::NotFound => break,
            Err(error) => return Err(error),
        }
    }
    let worktree_refs = if git_dir == common_dir {
        None
    } else {
        DiskVersion::read(&git_dir.join("reftable/tables.list"))?
    };
    let file = root.join(relative);
    let (file_version, link_target) = match std::fs::symlink_metadata(&file) {
        // Git tracks the raw link text, while the editor also reads the target.
        Ok(meta) if meta.is_symlink() => (
            DiskVersion::read(&file)?,
            Some(std::fs::read_link(&file)?.into_os_string()),
        ),
        Ok(meta) => (Some(DiskVersion::from_metadata(meta)), None),
        Err(error) if error.kind() == ErrorKind::NotFound => (None, None),
        Err(error) => return Err(error),
    };
    let inputs = [
        file_version,
        DiskVersion::read(&git_dir.join("index"))?,
        DiskVersion::read(&common_dir.join("packed-refs"))?,
        DiskVersion::read(&common_dir.join("reftable/tables.list"))?,
        worktree_refs,
    ];
    Ok(Some(EditorGitVersion {
        git_dir,
        common_dir,
        head_refs,
        link_target,
        inputs,
    }))
}

pub fn file_diff_versions(
    cwd: &Path,
    snapshot: &DiffIndex,
) -> Result<HashMap<String, FileDiffVersion>, String> {
    if remote_workspace::is_remote(cwd) {
        // The host exposes no index object IDs. Fingerprint the bounded diff
        // contents so equal line counts cannot hide an external host edit.
        use sha2::{Digest, Sha256};
        let mut versions = HashMap::new();
        for file in &snapshot.files {
            for staged in [true, false] {
                if if staged { !file.staged } else { !file.unstaged } {
                    continue;
                }
                let diff = file_diff(cwd, &file.relative, staged)?;
                let bytes = serde_json::to_vec(&diff).map_err(|error| error.to_string())?;
                versions.insert(
                    format!(
                        "{}:{}",
                        if staged { "staged" } else { "unstaged" },
                        file.relative
                    ),
                    FileDiffVersion {
                        index: format!("{:x}", Sha256::digest(bytes)),
                        head: snapshot.head.clone(),
                        disk: None,
                    },
                );
            }
        }
        return Ok(versions);
    }
    let root = expand_home(cwd);
    let listing = git_run(&root, &["ls-files", "--stage", "-z", "--", "."])
        .ok_or_else(|| "Could not read Git index versions".to_string())?;
    let mut index: HashMap<&str, String> = HashMap::new();
    for record in listing.split('\0') {
        if let Some((version, path)) = record.split_once('\t') {
            let entry = index.entry(path).or_default();
            entry.push_str(version);
            entry.push('\n');
        }
    }
    let mut versions = HashMap::new();
    for file in &snapshot.files {
        let indexed = index
            .get(file.relative.as_str())
            .cloned()
            .unwrap_or_default();
        if file.staged {
            versions.insert(
                format!("staged:{}", file.relative),
                FileDiffVersion {
                    index: indexed.clone(),
                    head: snapshot.head.clone(),
                    disk: None,
                },
            );
        }
        if file.unstaged {
            let disk =
                DiskVersion::read(&root.join(&file.relative)).map_err(|error| error.to_string())?;
            versions.insert(
                format!("unstaged:{}", file.relative),
                FileDiffVersion {
                    index: indexed,
                    head: None,
                    disk,
                },
            );
        }
    }
    Ok(versions)
}

/// One file's index or HEAD side against its other side. `staged` compares
/// HEAD with the index; otherwise the index with the working tree.
pub fn file_diff(cwd: &Path, relative: &str, staged: bool) -> Result<FileDiff, String> {
    if remote_workspace::is_remote(cwd) {
        return remote_workspace::command(
            "git_file_diff",
            json!({"cwd":cwd,"relative":relative,"staged":staged}),
        );
    }
    let root = expand_home(cwd);
    let relative = resolve_repo_path(&root, relative)?;
    local_file_diff(&root, relative, Some(staged)).map(|(diff, _)| diff)
}

/// Compare to HEAD when the working file only has staged changes, or the
/// index otherwise. Resolve that side for the requested file alone.
pub fn editor_file_diff(cwd: &Path, relative: &str) -> Result<(FileDiff, bool), String> {
    if remote_workspace::is_remote(cwd) {
        // Older hosts only offer the repository's changed files and a per-file diff.
        let staged = diff_files(cwd)?
            .files
            .iter()
            .find(|file| file.relative == relative)
            .is_some_and(|file| file.staged && !file.unstaged);
        return file_diff(cwd, relative, staged).map(|diff| (diff, staged));
    }
    let root = expand_home(cwd);
    // An editor already has the literal file name, including whitespace.
    let relative = path_to_js(Path::new(relative));
    validate_repo_path(&root, &relative)?;
    local_file_diff(&root, relative, None)
}

fn local_file_diff(
    root: &Path,
    relative: String,
    staged: Option<bool>,
) -> Result<(FileDiff, bool), String> {
    let abs = root.join(&relative);
    if !git_is_work_tree(root) {
        return Err("Not a git repository".into());
    }
    let prefix = git_run(root, &["rev-parse", "--show-prefix"]).unwrap_or_default();
    let prefix = prefix.strip_suffix('\n').unwrap_or(&prefix);
    let repo_path = format!("{prefix}{relative}");
    let staged = if let Some(staged) = staged {
        staged
    } else {
        let output = git_output(
            root,
            &[
                "--literal-pathspecs",
                "status",
                "--porcelain=v1",
                "-z",
                "--untracked-files=all",
                "--no-renames",
                "--",
                &relative,
            ],
        )
        .ok_or("Could not read Git status for the file")?;
        let mut staged_only = false;
        for entry in output.split(|byte| *byte == 0) {
            let [index, worktree, b' ', path @ ..] = entry else {
                continue;
            };
            if path != repo_path.as_bytes() {
                continue;
            }
            // A staged deletion can also have an untracked entry at the same path.
            if *worktree != b' ' {
                staged_only = false;
                break;
            }
            staged_only |= *index != b' ';
        }
        staged_only
    };
    let index_spec = format!(":{repo_path}");
    let (original, current) = if staged {
        let head_spec = format!("HEAD:{repo_path}");
        (git_blob(root, &head_spec), git_blob(root, &index_spec))
    } else {
        let current = abs
            .is_file()
            .then(|| std::fs::read(&abs).unwrap_or_default());
        (git_blob(root, &index_spec), current)
    };
    let status = match (original.is_some(), current.is_some()) {
        (false, true) if staged => "added",
        (false, true) => "untracked",
        (true, false) => "deleted",
        _ => "modified",
    };
    Ok((
        text_diff(
            path_to_js(&abs),
            relative,
            status,
            original.unwrap_or_default(),
            current.unwrap_or_default(),
        ),
        staged,
    ))
}

/// The files a commit changed, against its first parent (or nothing).
pub fn commit_files(cwd: &Path, sha: &str) -> Result<Vec<ChangedFile>, String> {
    if remote_workspace::is_remote(cwd) {
        return remote_workspace::command("git_commit_files", json!({"cwd":cwd,"sha":sha}));
    }
    let root = expand_home(cwd);
    if !git_is_work_tree(&root) {
        return Err("Not a git repository".into());
    }
    let sha = peel_commit(&root, sha)?;
    let mut files: HashMap<String, FileAcc> = HashMap::new();
    let mut statuses: HashMap<String, &'static str> = HashMap::new();
    let tree = |kind: &str| {
        git_run(
            &root,
            &[
                "diff-tree",
                "-z",
                "--no-commit-id",
                "-r",
                "--root",
                "--no-renames",
                kind,
                &sha,
            ],
        )
    };
    if let Some(text) = tree("--numstat") {
        add_numstat_map(&text, &mut files);
    }
    if let Some(names) = tree("--name-status") {
        add_name_status(&names, &mut statuses);
    }
    let mut out = Vec::with_capacity(files.len().max(statuses.len()));
    let mut seen = HashSet::new();
    let file = |relative: String, status: &str, additions, deletions| ChangedFile {
        path: path_to_js(&root.join(&relative)),
        relative,
        status: status.to_string(),
        additions,
        deletions,
        staged: false,
        unstaged: false,
    };
    for (relative, acc) in files {
        seen.insert(relative.clone());
        let status = statuses.get(&relative).copied().unwrap_or("modified");
        out.push(file(relative, status, acc.additions, acc.deletions));
    }
    for (relative, status) in statuses {
        if !seen.contains(&relative) {
            out.push(file(relative, status, 0, 0));
        }
    }
    out.sort_by(|a, b| a.relative.cmp(&b.relative));
    Ok(out)
}

/// One file in a commit against its first parent.
pub fn commit_file_diff(cwd: &Path, sha: &str, relative: &str) -> Result<FileDiff, String> {
    if remote_workspace::is_remote(cwd) {
        return remote_workspace::command(
            "git_commit_file_diff",
            json!({"cwd":cwd,"sha":sha,"relative":relative}),
        );
    }
    let root = expand_home(cwd);
    let relative = resolve_repo_path(&root, relative)?;
    if !git_is_work_tree(&root) {
        return Err("Not a git repository".into());
    }
    let sha = peel_commit(&root, sha)?;
    let parent = git_stdout(&root, &["rev-parse", "--verify", &format!("{sha}^")]);
    let original = parent
        .and_then(|parent| git_blob(&root, &format!("{parent}:{relative}")))
        .unwrap_or_default();
    let current = git_blob(&root, &format!("{sha}:{relative}")).unwrap_or_default();
    let status = if original.is_empty() && !current.is_empty() {
        "added"
    } else if !original.is_empty() && current.is_empty() {
        "deleted"
    } else {
        "modified"
    };
    Ok(text_diff(
        path_to_js(&root.join(&relative)),
        relative,
        status,
        original,
        current,
    ))
}

/// Writes `contents` as the file's index entry, keeping its mode: stages a
/// single hunk without touching the working tree.
pub fn stage_contents(cwd: &Path, relative: &str, contents: &[u8]) -> Result<(), String> {
    if remote_workspace::is_remote(cwd) {
        let contents = std::str::from_utf8(contents).map_err(|_| "File is not valid UTF-8.")?;
        return remote_workspace::command(
            "git_stage_contents",
            json!({"cwd":cwd,"relative":relative,"contents":contents}),
        );
    }
    let root = expand_home(cwd);
    let relative = path_to_js(Path::new(relative));
    validate_repo_path(&root, &relative)?;
    if contents.len() as u64 > MAX_TEXT_FILE_BYTES {
        return Err("File too large".into());
    }
    let hash = hash_object(&root, &relative, contents)?;
    let mode = index_mode(&root, &relative).unwrap_or_else(|| "100644".into());
    git_checked(
        &root,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &mode,
            &hash,
            &relative,
        ],
    )
}

fn text_diff(
    path: String,
    relative: String,
    status: &str,
    original: Vec<u8>,
    current: Vec<u8>,
) -> FileDiff {
    let binary = original.contains(&0) || current.contains(&0);
    let too_large =
        original.len() as u64 > MAX_TEXT_FILE_BYTES || current.len() as u64 > MAX_TEXT_FILE_BYTES;
    let (original, current) = if binary || too_large {
        (String::new(), String::new())
    } else {
        (
            String::from_utf8_lossy(&original).into_owned(),
            String::from_utf8_lossy(&current).into_owned(),
        )
    };
    FileDiff {
        path,
        relative,
        status: status.into(),
        original,
        current,
        binary,
        too_large,
    }
}
fn git_blob(root: &Path, spec: &str) -> Option<Vec<u8>> {
    git_output(root, &["cat-file", "-p", spec])
}
fn peel_commit(root: &Path, spec: &str) -> Result<String, String> {
    let spec = spec.trim();
    if spec.len() < 4 || spec.len() > 40 || !spec.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Invalid commit".into());
    }
    git_stdout(
        root,
        &["rev-parse", "--verify", &format!("{spec}^{{commit}}")],
    )
    .ok_or_else(|| "Unknown commit".into())
}
fn index_mode(root: &Path, relative: &str) -> Option<String> {
    let out = git_run(
        root,
        &["--literal-pathspecs", "ls-files", "--stage", "--", relative],
    )?;
    let mode = out.lines().next()?.split_whitespace().next()?;
    (mode.len() == 6 && mode.bytes().all(|b| b.is_ascii_digit())).then(|| mode.to_string())
}
fn hash_object(root: &Path, relative: &str, contents: &[u8]) -> Result<String, String> {
    let mut command = git_cmd();
    command
        .arg("--no-pager")
        .arg("-C")
        .arg(root)
        .args(["hash-object", "-w", "--path", relative, "--stdin"])
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::process::configure_child(&mut command);
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "hash-object stdin".to_string())?;
    stdin.write_all(contents).map_err(|e| e.to_string())?;
    drop(stdin);
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err([stderr.trim(), stdout.trim()]
            .into_iter()
            .find(|m| !m.is_empty())
            .unwrap_or("git hash-object failed")
            .to_string());
    }
    let hash = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if hash.len() != 40 && hash.len() != 64 {
        return Err("git hash-object returned an invalid hash".into());
    }
    Ok(hash)
}
