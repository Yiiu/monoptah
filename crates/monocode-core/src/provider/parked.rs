//! Bounded, expiring provider processes. Each parked process belongs to one
//! conversation, account, directory and launch configuration.
use super::*;
use std::sync::{atomic::AtomicUsize, OnceLock};
type WriteRequest = (Vec<u8>, mpsc::Sender<std::io::Result<()>>);
pub(super) struct Input {
    sender: Option<mpsc::Sender<WriteRequest>>,
    pub(super) write_deadline: Option<Instant>,
}
impl Write for Input {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let timeout = self
            .write_deadline
            .map_or(Duration::from_secs(15), |deadline| {
                deadline.saturating_duration_since(Instant::now())
            });
        if timeout.is_zero() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "Provider stdin write timed out",
            ));
        }
        let (reply, result) = mpsc::channel();
        self.sender
            .as_ref()
            .ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::BrokenPipe, "Provider input closed")
            })?
            .send((bytes.to_vec(), reply))
            .map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::BrokenPipe, "Provider input closed")
            })?;
        result.recv_timeout(timeout).map_err(|error| {
            std::io::Error::new(
                if error == mpsc::RecvTimeoutError::Timeout {
                    std::io::ErrorKind::TimedOut
                } else {
                    std::io::ErrorKind::BrokenPipe
                },
                "Provider stdin write failed or timed out",
            )
        })??;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
pub(super) struct Wire {
    pub child: std::process::Child,
    pub stdin: Input,
    pub rx: mpsc::Receiver<Result<Vec<u8>, String>>,
    pub tail: Arc<Mutex<Vec<u8>>>,
    /// The most recent turn using this process. A warm checkout rebinds it.
    pub trace: Option<TurnTrace>,
    pub end_reason: ProcessEnd,
    pub(super) checkpoint_writer: Option<crate::checkpoint::CheckpointWriter>,
    reader: Option<thread::JoinHandle<()>>,
    stderr_reader: Option<thread::JoinHandle<()>>,
    writer: Option<thread::JoinHandle<()>>,
    terminated: bool,
    /// Our own handles to the child's stdio pipes, used only to cancel the pipe
    /// threads' blocked I/O after the child is gone (see `retire_pipe_threads`).
    #[cfg(windows)]
    pipes: Vec<std::os::windows::io::OwnedHandle>,
    /// `process::session_epoch` when the turn took this process; it is parked
    /// for reuse only while that is unchanged (see `provider::retire_session`).
    pub epoch: u64,
    // Held until the child is gone, which may be after `Wire` is dropped.
    _registration: Option<process::Registration>,
    _account: Option<crate::accounts::Tracked>,
}
#[cfg(unix)]
fn spawn_process(command: &mut Command) -> std::io::Result<std::process::Child> {
    const ATTEMPTS: u32 = 5;
    for attempt in 1..ATTEMPTS {
        match command.spawn() {
            Err(e) if e.raw_os_error() == Some(libc::ETXTBSY) => {
                thread::sleep(Duration::from_millis(25 * attempt as u64));
            }
            settled => return settled,
        }
    }
    command.spawn()
}

#[cfg(not(unix))]
fn spawn_process(command: &mut Command) -> std::io::Result<std::process::Child> {
    command.spawn()
}

impl Wire {
    pub fn spawn(command: &mut Command, request: &Request) -> Result<Self, String> {
        let trace = TurnTrace::current();
        if let Some(trace) = &trace {
            trace.record(Phase::ProviderStart);
            if request.kind == Kind::Claude && request.provider_id.is_some() {
                trace.record(Phase::ClaudeResumeStart);
            }
        }
        let mut child = spawn_process(command).map_err(|e| {
            if let Some(trace) = &trace {
                trace.record(Phase::ProcessSpawnFailed);
            }
            format!(
                "Cannot start {} at {}: {e}",
                request.kind.label(),
                request.binary.display()
            )
        })?;
        if let Some(trace) = &trace {
            trace.record(Phase::ProcessReady {
                pid: child.id(),
                reused: false,
            });
        }
        let registration = process::register(child.id());
        let account = crate::accounts::track(child.id(), request.kind, &request.settings.account);
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        // Duplicates, not raw values: a raw handle closed by a finished thread
        // could be reused by an unrelated object before it is cancelled.
        #[cfg(windows)]
        let pipes = {
            use std::os::windows::io::AsHandle;
            [stdin.as_handle(), stdout.as_handle(), stderr.as_handle()]
                .into_iter()
                .filter_map(|handle| handle.try_clone_to_owned().ok())
                .collect()
        };
        // Tauri's JSON-RPC transport has a 15s write deadline. A wedged child
        // must not leave a worker stuck forever in a full stdin pipe.
        let (writes, requests) = mpsc::channel::<WriteRequest>();
        let writer = thread::spawn(move || {
            while let Ok((bytes, reply)) = requests.recv() {
                let result = stdin.write_all(&bytes).and_then(|_| stdin.flush());
                let failed = result.is_err();
                let _ = reply.send(result);
                if failed {
                    break;
                }
            }
        });
        let (tx, rx) = mpsc::sync_channel(16);
        let reader = thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let mut bytes = Vec::new();
                // Match the Tauri transport: history and tool snapshots can be
                // large, so read each complete JSON line without a size cap.
                match reader.read_until(b'\n', &mut bytes) {
                    Ok(0) => break,
                    Ok(_) => {
                        if tx.send(Ok(bytes)).is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(Err(e.to_string()));
                        break;
                    }
                }
            }
        });
        let tail = Arc::new(Mutex::new(Vec::new()));
        let stderr_tail = tail.clone();
        let stderr_reader = thread::spawn(move || {
            let mut reader = BufReader::new(stderr);
            let mut chunk = [0; 4096];
            while let Ok(n) = reader.read(&mut chunk) {
                if n == 0 {
                    break;
                }
                let mut tail = stderr_tail.lock().unwrap();
                tail.extend_from_slice(&chunk[..n]);
                let excess = tail.len().saturating_sub(8192);
                tail.drain(..excess);
            }
        });
        Ok(Self {
            child,
            stdin: Input {
                sender: Some(writes),
                write_deadline: None,
            },
            rx,
            tail,
            trace,
            end_reason: ProcessEnd::Retired,
            reader: Some(reader),
            stderr_reader: Some(stderr_reader),
            writer: Some(writer),
            checkpoint_writer: None,
            terminated: false,
            #[cfg(windows)]
            pipes,
            epoch: process::turn_epoch(),
            _registration: Some(registration),
            _account: Some(account),
        })
    }

    pub(super) fn reuse_for_turn(&mut self, trace: Option<TurnTrace>) {
        if let Some(trace) = &trace {
            trace.record(Phase::ProcessReady {
                pid: self.child.id(),
                reused: true,
            });
        }
        self.trace = trace;
        self.end_reason = ProcessEnd::Retired;
    }

    /// Existing idle/settling probes can reap an exited CLI. Record that status
    /// here while it is known, especially on Unix where waitpid consumes it.
    fn poll_exit(&mut self) -> std::io::Result<bool> {
        let Some(status) = self.child.try_wait()? else {
            return Ok(false);
        };
        let reason = if self.end_reason == ProcessEnd::Stopped {
            ProcessEnd::Stopped
        } else {
            ProcessEnd::Exited
        };
        record_end(
            self.trace.take(),
            self.child.id(),
            reason,
            status.code(),
            &self.tail,
        );
        Ok(true)
    }

    /// A bounded Codex Stop that could not prove the old turn ended retires the
    /// isolated child before the session can launch another writer.
    pub(super) fn terminate_and_wait(mut self) {
        self.stdin.sender.take();
        process::terminate(&mut self.child);
        self.terminated = true;
    }
}

/// Take the trace at the first confirmed exit so a later Drop cannot report it
/// again. Stderr is arbitrary provider output, so only its bounded size is safe.
pub(super) fn record_end(
    trace: Option<TurnTrace>,
    pid: u32,
    reason: ProcessEnd,
    code: Option<i32>,
    tail: &Mutex<Vec<u8>>,
) {
    if let Some(trace) = trace {
        let reason = if trace.forced_stop_requested() {
            ProcessEnd::ForcedStop
        } else {
            reason
        };
        trace.record(Phase::ProcessEnded {
            pid,
            code,
            reason,
            stderr_bytes: tail.try_lock().map_or(0, |tail| tail.len().min(2048)),
        });
    }
}

impl Drop for Wire {
    /// Close stdin and let the provider exit on its own before any signal, on
    /// a background thread: `process::retire_pid` explains why a hard kill can
    /// sign Claude out. Pool locks and turn completion never wait on this.
    #[cfg(unix)]
    fn drop(&mut self) {
        self.stdin.sender.take();
        // Disconnect before joining so a bounded stdout sender cannot deadlock.
        let (_, empty) = mpsc::channel();
        drop(std::mem::replace(&mut self.rx, empty));
        let pid = self.child.id();
        let threads = [
            self.writer.take(),
            self.reader.take(),
            self.stderr_reader.take(),
        ];
        let held = (self._registration.take(), self._account.take());
        let checkpoint_writer = self.checkpoint_writer.take();
        let terminated = self.terminated;
        let trace = self.trace.take();
        // The explicitly terminated child was already waited on.
        let status = terminated
            .then(|| self.child.try_wait().ok().flatten())
            .flatten();
        let reason = self.end_reason;
        let tail = self.tail.clone();
        thread::spawn(move || {
            let status = if terminated {
                status
            } else {
                process::retire_pid_with_status(pid)
            };
            drop(checkpoint_writer);
            record_end(trace, pid, reason, status.and_then(|s| s.code()), &tail);
            for t in threads.into_iter().flatten() {
                let _ = t.join();
            }
            drop(held);
        });
    }
    /// The child is ended before this returns. Its pipe threads are retired on
    /// a background thread: a process the provider started can hold the
    /// provider's pipes open after it is gone (see [`retire_pipe_threads`]).
    #[cfg(windows)]
    fn drop(&mut self) {
        let trace = self.trace.take();
        let exited = trace.is_some() && self.child.try_wait().ok().flatten().is_some();
        if !self.terminated {
            process::terminate(&mut self.child);
        }
        if let Some(trace) = trace {
            if let Ok(Some(status)) = self.child.try_wait() {
                let reason = if exited && self.end_reason != ProcessEnd::Stopped {
                    ProcessEnd::Exited
                } else {
                    self.end_reason
                };
                record_end(
                    Some(trace),
                    self.child.id(),
                    reason,
                    status.code(),
                    &self.tail,
                );
            }
        }
        self.stdin.sender.take();
        // Disconnect before joining so a bounded stdout sender cannot deadlock.
        let (_, empty) = mpsc::channel();
        drop(std::mem::replace(&mut self.rx, empty));
        let threads = [
            self.writer.take(),
            self.reader.take(),
            self.stderr_reader.take(),
        ];
        let pipes = std::mem::take(&mut self.pipes);
        thread::spawn(move || retire_pipe_threads(threads.into_iter().flatten().collect(), pipes));
    }
}

/// How long the pipe threads of an ended child may take to see EOF by themselves.
#[cfg(windows)]
const PIPE_EOF_GRACE: Duration = Duration::from_secs(1);

/// Windows passes every inheritable handle to a `CreateProcess` child, so a
/// process the provider started (a dev server, a detached app) inherits the
/// provider's stdio pipes. After the provider ends, that process keeps them
/// open: a read never sees EOF and a write into a full pipe never returns.
/// Give the threads a moment to finish, then cancel their blocked I/O so they
/// and their pipe handles do not live as long as that process.
///
/// std opens our end of each child pipe for overlapped I/O and waits for it in
/// an alertable sleep, which `CancelSynchronousIo` does not reach. `CancelIoEx`
/// on a handle to the same pipe completes that I/O with an error, and the
/// thread leaves its loop.
#[cfg(windows)]
fn retire_pipe_threads(
    threads: Vec<thread::JoinHandle<()>>,
    pipes: Vec<std::os::windows::io::OwnedHandle>,
) {
    use std::os::windows::io::AsRawHandle;
    let settled = |threads: &[thread::JoinHandle<()>]| threads.iter().all(|t| t.is_finished());
    let deadline = Instant::now() + PIPE_EOF_GRACE;
    while !settled(&threads) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    // A cancel that arrives between two reads finds no I/O; retry until each
    // thread is out of its loop.
    for _ in 0..200 {
        if settled(&threads) {
            break;
        }
        for pipe in &pipes {
            // SAFETY: `pipe` is an open handle this function owns.
            unsafe {
                windows_sys::Win32::System::IO::CancelIoEx(pipe.as_raw_handle(), std::ptr::null());
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    for t in threads {
        if t.is_finished() {
            let _ = t.join();
        }
    }
}
pub(super) struct Parked {
    pub wire: Wire,
    pub protocol: Protocol,
    pub key: String,
    at: Instant,
    owner: Option<i64>,
}
static LIMIT: AtomicUsize = AtomicUsize::new(0);
fn selected_sessions() -> &'static Mutex<std::collections::HashSet<i64>> {
    static SELECTED: OnceLock<Mutex<std::collections::HashSet<i64>>> = OnceLock::new();
    SELECTED.get_or_init(Default::default)
}
/// Snapshot the conversations currently shown, including split panes.
pub fn keep(ids: Vec<i64>) {
    let next = ids.into_iter().collect();
    let mut selected = selected_sessions()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if *selected == next {
        return;
    }
    *selected = next;
    drop(selected);
    // Selection runs on the UI thread; child reaping belongs to a worker.
    thread::spawn(enforce_idle_limit);
}
fn idle_pool() -> &'static Mutex<Vec<Parked>> {
    static POOL: OnceLock<Mutex<Vec<Parked>>> = OnceLock::new();
    POOL.get_or_init(Default::default)
}

/// Return the removed entries so callers can release their locks before reaping.
pub(super) fn remove_idle_entries<T>(
    pool: &Mutex<Vec<T>>,
    remove: impl FnMut(&mut T) -> bool,
) -> Vec<T> {
    pool.lock()
        .unwrap_or_else(|e| e.into_inner())
        .extract_if(.., remove)
        .collect()
}
#[derive(Clone, PartialEq, Eq, Hash)]
struct Binding {
    kind: Kind,
    session: Option<String>,
    account: String,
    cwd: PathBuf,
}
impl Binding {
    fn request(request: &Request) -> Self {
        Self {
            kind: request.kind,
            session: request.provider_id.clone(),
            account: request.settings.account.id.clone(),
            cwd: request.cwd.clone(),
        }
    }
}
fn epochs() -> &'static Mutex<HashMap<Binding, u64>> {
    static EPOCHS: OnceLock<Mutex<HashMap<Binding, u64>>> = OnceLock::new();
    EPOCHS.get_or_init(Default::default)
}
pub fn configure(limit: usize) {
    LIMIT.store(limit.min(5), Ordering::Relaxed);
    thread::spawn(enforce_idle_limit);
}

/// The desktop registry applies one idle-child budget across every provider.
/// Serialize eviction decisions, but never hold either pool while reaping.
pub(super) fn enforce_idle_limit() {
    static EVICT: OnceLock<Mutex<()>> = OnceLock::new();
    let evict = EVICT.get_or_init(Default::default).lock().unwrap();
    let mut entries: Vec<_> = idle_pool()
        .lock()
        .unwrap()
        .iter()
        .map(|entry| (entry.wire.child.id(), entry.at, entry.owner))
        .collect();
    entries.extend(opencode::idle_entries());
    entries.sort_by_key(|(_, at, _)| *at);
    let limit = LIMIT.load(Ordering::Relaxed);
    let excess = entries.len().saturating_sub(limit);
    let selected = selected_sessions()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let retire: std::collections::HashSet<_> = entries
        .into_iter()
        .filter(|(_, _, owner)| limit == 0 || owner.is_none_or(|owner| !selected.contains(&owner)))
        .take(excess)
        .map(|(pid, _, _)| pid)
        .collect();
    if retire.is_empty() {
        return;
    }
    let mut retired =
        remove_idle_entries(idle_pool(), |entry| retire.contains(&entry.wire.child.id()));
    let retired_opencode = opencode::remove_idle(&retire);
    drop(evict);
    for entry in &mut retired {
        entry.wire.end_reason = ProcessEnd::Idle;
    }
    drop((retired, retired_opencode));
}
/// The key under the Settings → Agents launch as saved now. Live paths key a process by
/// the launch it was started with (`key_for`).
#[cfg(all(test, unix))]
pub(super) fn key(request: &Request) -> String {
    key_for(request, &crate::cli::launch(request.kind))
}
/// The key of a process started with `launch` (Settings → Agents arguments and environment).
pub(super) fn key_for(request: &Request, launch: &crate::launch_args::Launch) -> String {
    let mut settings = request.settings.clone();
    settings.turns.clear();
    settings.attachments.clear();
    settings.revision = 0;
    settings.handoff = None;
    settings.pending_provider_switch = None;
    json!([
        process::owner(),
        request.kind.id(),
        request.binary,
        request.cwd,
        request.provider_id,
        request.model,
        settings,
        request.settings.environment,
        request
            .settings
            .mono
            .as_ref()
            .map(|mono| (&mono.root, &mono.mono.id)),
        request.settings.disable_claude_hooks,
        crate::accounts::claude_entrypoint(),
        // Settings → Agents arguments and environment: an edit starts a fresh process.
        launch
    ])
    .to_string()
}
pub(super) fn take(key: &str) -> Option<Parked> {
    let epoch = process::turn_epoch();
    if LIMIT.load(Ordering::Relaxed) == 0 {
        return None;
    }
    let mut pool = idle_pool().lock().unwrap();
    let ix = pool.iter().position(|p| p.key == key)?;
    let mut parked = pool.remove(ix);
    drop(pool);
    if parked.wire.epoch != epoch {
        // Parked before its session was retired: never reuse it.
        thread::spawn(move || drop(parked));
        return None;
    }
    if parked.at.elapsed() >= Duration::from_secs(180) {
        parked.wire.end_reason = ProcessEnd::Idle;
        return None;
    }
    if parked.wire.poll_exit().unwrap_or(false) {
        return None;
    }
    process::mark_idle(parked.wire.child.id(), false);
    Some(parked)
}
pub(super) fn put(wire: Wire, protocol: Protocol) {
    if insert_parked(wire, protocol).is_none() {
        maintain_idle_pool();
    }
}

/// Return ownership of any wire that cannot be parked for the caller to retire.
fn insert_parked(mut wire: Wire, mut protocol: Protocol) -> Option<Wire> {
    // A prompt still queued in the CLI would answer into the next turn.
    if LIMIT.load(Ordering::Relaxed) == 0
        || protocol.request.provider_id.is_none()
        || !protocol.claude_unstarted_steers.is_empty()
    {
        return Some(wire);
    }
    if !process::may_park(wire.epoch) {
        return Some(wire);
    }
    let key = key_for(&protocol.request, &protocol.launch);
    protocol.emitted.clear();
    protocol.tools.clear();
    protocol.active_compaction = None;
    protocol.claude_tools.clear();
    protocol.request.prompt.clear();
    protocol.request.settings.attachments.clear();
    protocol.request.settings.turns.clear();
    process::mark_idle(wire.child.id(), true);
    let mut pool = idle_pool().lock().unwrap();
    // Checked under the pool lock so `retire_session` cannot miss this entry.
    if !process::may_park(wire.epoch) {
        return Some(wire);
    }
    // Now parked successfully, even if it was settling after an interrupted turn.
    wire.checkpoint_writer.take();
    wire.end_reason = ProcessEnd::Retired;
    pool.push(Parked {
        wire,
        protocol,
        key,
        at: Instant::now(),
        owner: process::owner(),
    });
    None
}

fn maintain_idle_pool() {
    enforce_idle_limit();
    static WATCH: OnceLock<()> = OnceLock::new();
    WATCH.get_or_init(|| {
        thread::spawn(|| loop {
            thread::sleep(Duration::from_secs(1));
            let limit = LIMIT.load(Ordering::Relaxed);
            let retired = remove_idle_entries(idle_pool(), |entry| {
                if limit == 0 || entry.at.elapsed() >= Duration::from_secs(180) {
                    entry.wire.end_reason = ProcessEnd::Idle;
                    true
                } else {
                    entry.wire.poll_exit().unwrap_or(false)
                }
            });
            drop(retired);
            enforce_idle_limit();
        });
    });
}

/// Stop settles after the provider interrupt is written/acknowledged. Keep the
/// old pipe muted until its terminal frame before making it reusable; otherwise
/// that frame could complete a new user prompt on the same process.
pub(super) fn settle_cancelled(mut wire: Wire, mut protocol: Protocol) {
    if LIMIT.load(Ordering::Relaxed) == 0
        || (protocol.request.kind == Kind::Codex && protocol.active_turn.is_none())
        || (protocol.request.kind == Kind::Claude && !protocol.claude_prompt_sent)
        // The CLI runs a queued prompt after an interrupt, so end the process.
        || !protocol.claude_unstarted_steers.is_empty()
        || !process::may_park(wire.epoch)
    {
        return;
    }
    let owner = process::owner();
    let wire_epoch = wire.epoch;
    let binding = Binding::request(&protocol.request);
    let epoch = *epochs().lock().unwrap().entry(binding.clone()).or_default();
    process::mark_idle(wire.child.id(), true);
    thread::spawn(move || {
        let settle = move || {
            let started = Instant::now();
            // This is the existing idle-child retention period after Stop,
            // not a deadline on an active provider conversation.
            while started.elapsed() < Duration::from_secs(180)
                && LIMIT.load(Ordering::Relaxed) > 0
                && process::may_park(wire_epoch)
                && epochs()
                    .lock()
                    .unwrap()
                    .get(&binding)
                    .copied()
                    .unwrap_or_default()
                    == epoch
            {
                match wire.rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(Ok(bytes)) => {
                        let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
                            continue;
                        };
                        let kind = protocol.request.kind;
                        let turn = value["params"]["turnId"]
                            .as_str()
                            .or_else(|| value["params"]["turn"]["id"].as_str());
                        let thread = value["params"]["threadId"].as_str();
                        let codex_terminal = kind == Kind::Codex
                            && matches!(
                                value["method"].as_str(),
                                Some("turn/completed" | "turn/aborted")
                            )
                            && turn.is_none_or(|id| Some(id) == protocol.active_turn.as_deref())
                            && thread.is_none_or(|id| {
                                Some(id) == protocol.request.provider_id.as_deref()
                            });
                        let claude_terminal =
                            kind == Kind::Claude && super::claude_turn_result(&value);
                        if codex_terminal || claude_terminal {
                            // Discard already-buffered trailing frames too.
                            while wire.rx.try_recv().is_ok() {}
                            protocol.done = true;
                            park_cancelled(wire, protocol, &binding, epoch);
                            return;
                        }
                        if kind == Kind::Codex
                            && matches!(
                                value["method"].as_str(),
                                Some("turn/completed" | "turn/aborted")
                            )
                        {
                            continue;
                        }
                        // A stopped tool may still ask for input while it
                        // unwinds. Resolve it without resurfacing a UI card.
                        if let Ok(events) = protocol.frame(value, &mut wire.stdin) {
                            for event in events {
                                let id = match event {
                                    Event::Approval(approval) => Some(approval.id),
                                    Event::Question(question) => Some(question.id),
                                    _ => None,
                                };
                                if let Some(id) = id {
                                    let _ = protocol.respond(
                                        Control {
                                            id,
                                            decision: Decision::Deny,
                                        },
                                        &mut wire.stdin,
                                    );
                                }
                            }
                        }
                        if protocol.request.kind.is_pi() {
                            let _ = protocol.pi_tick(&mut wire.stdin);
                        }
                        if protocol.done {
                            while wire.rx.try_recv().is_ok() {}
                            park_cancelled(wire, protocol, &binding, epoch);
                            return;
                        }
                    }
                    Ok(Err(_)) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if !matches!(wire.poll_exit(), Ok(false)) {
                            return;
                        }
                        if protocol.request.kind.is_pi() {
                            let _ = protocol.pi_tick(&mut wire.stdin);
                            if protocol.done {
                                park_cancelled(wire, protocol, &binding, epoch);
                                return;
                            }
                        }
                    }
                }
            }
        };
        if let Some(owner) = owner {
            process::owned_by(owner, settle)
        } else {
            settle()
        }
    });
}

fn park_cancelled(wire: Wire, protocol: Protocol, binding: &Binding, epoch: u64) {
    // Hold the invalidation lock through insertion: a cold replacement or a
    // forgotten binding must not race an old retirement back into the pool.
    let unparked = {
        let epochs = epochs().lock().unwrap();
        if epochs.get(binding).copied().unwrap_or_default() == epoch {
            insert_parked(wire, protocol)
        } else {
            Some(wire)
        }
    };
    if unparked.is_none() {
        maintain_idle_pool();
    }
}

/// Remove and return the warm processes owned by `session`, and the pids of
/// those entries. Dropping the entries retires them gracefully.
pub(super) fn retire_session(session: i64, pids: &std::collections::HashSet<u32>) -> Vec<u32> {
    let retired = remove_idle_entries(idle_pool(), |entry| {
        entry.owner == Some(session) && pids.contains(&entry.wire.child.id())
    });
    let pids = retired.iter().map(|p| p.wire.child.id()).collect();
    if !retired.is_empty() {
        thread::spawn(move || drop(retired));
    }
    pids
}

pub fn discard_worktree(path: &Path) {
    let root = path.to_string_lossy();
    let in_worktree = |cwd: &Path| crate::files::is_equal_or_inside(&cwd.to_string_lossy(), &root);
    let retired = {
        let mut epochs = epochs().lock().unwrap();
        for (binding, epoch) in epochs.iter_mut() {
            if in_worktree(&binding.cwd) {
                *epoch += 1;
            }
        }
        remove_idle_entries(idle_pool(), |entry| {
            in_worktree(&entry.protocol.request.cwd)
        })
    };
    drop(retired);
}

pub(super) fn forget_session(kind: Kind, session: &str, account: &str, cwd: &Path) {
    let binding = Binding {
        kind,
        session: Some(session.into()),
        account: account.into(),
        cwd: cwd.into(),
    };
    let retired = invalidate_binding(binding);
    if !retired.is_empty() {
        thread::spawn(move || drop(retired));
    }
}

/// A rewind changes provider context independently of the next launch options.
/// Evict every warm configuration for that binding, including an older model
/// or permission mode which the exact launch-key lookup would miss.
pub(super) fn discard_session(request: &Request) {
    drop(invalidate_binding(Binding::request(request)));
}

fn invalidate_binding(binding: Binding) -> Vec<Parked> {
    let mut epochs = epochs().lock().unwrap();
    *epochs.entry(binding.clone()).or_default() += 1;
    remove_idle_entries(idle_pool(), |entry| {
        Binding::request(&entry.protocol.request) == binding
    })
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;

    const ROLE: &str = "MONOCODE_WIRE_DROP_TEST_ROLE";
    const NAME: &str =
        "provider::parked::windows_tests::drop_does_not_wait_for_a_grandchild_holding_the_pipes";

    /// Ends the grandchild even when an assertion fails, so it cannot hold the
    /// test runner's pipes for the rest of its sleep.
    struct Kill(Option<u32>);
    impl Drop for Kill {
        fn drop(&mut self) {
            if let Some(pid) = self.0 {
                let _ = Command::new("taskkill")
                    .args(["/PID", &pid.to_string(), "/T", "/F"])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
    }

    fn this_test(role: &str) -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", NAME, "--nocapture"])
            .env(ROLE, role);
        command
    }

    /// Windows hands every inheritable handle to a `CreateProcess` child, so a
    /// process the provider started (a dev server, a detached app) can keep the
    /// provider's stdout open after the provider is gone. Retiring the wire must
    /// not wait for that pipe to close, or the turn never ends.
    #[test]
    fn drop_does_not_wait_for_a_grandchild_holding_the_pipes() {
        match std::env::var(ROLE).as_deref() {
            Ok("grandchild") => {
                thread::sleep(Duration::from_secs(60));
                return;
            }
            Ok("provider") => {
                // It must outlive this process; the test ends it by pid.
                #[allow(clippy::zombie_processes)]
                let grandchild = this_test("grandchild")
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .unwrap();
                // Serial libtest output (RUST_TEST_THREADS=1) leaves "test … ... "
                // open on the line, so start a fresh one.
                println!("\ngrandchild-pid:{}", grandchild.id());
                return;
            }
            _ => {}
        }
        let request = Request {
            kind: Kind::Codex,
            binary: std::env::current_exe().unwrap(),
            cwd: std::env::temp_dir(),
            prompt: String::new(),
            provider_id: None,
            model: None,
            settings: Settings::default(),
        };
        let mut command = this_test("provider");
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        process::isolate(&mut command);
        let mut wire = Wire::spawn(&mut command, &request).unwrap();
        let mut grandchild = Kill(None);
        let deadline = Instant::now() + Duration::from_secs(30);
        while grandchild.0.is_none() {
            let line = wire
                .rx
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .expect("the provider reports its grandchild")
                .unwrap();
            grandchild.0 = String::from_utf8_lossy(&line)
                .split("grandchild-pid:")
                .nth(1)
                .map(|pid| pid.trim().parse().unwrap());
        }
        while wire.child.try_wait().unwrap().is_none() {
            assert!(Instant::now() < deadline, "the provider exits by itself");
            thread::sleep(Duration::from_millis(20));
        }

        let stderr_reader = wire.tail.clone();
        let started = Instant::now();
        drop(wire);
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_secs(5),
            "dropping the wire waited {elapsed:?} for a pipe its grandchild holds"
        );
        // The stderr reader holds the other reference to the tail until it ends.
        let deadline = Instant::now() + Duration::from_secs(10);
        while Arc::strong_count(&stderr_reader) > 1 {
            assert!(
                Instant::now() < deadline,
                "the reader threads stay blocked on the inherited pipe"
            );
            thread::sleep(Duration::from_millis(20));
        }
    }
}

#[test]
fn idle_entries_are_reaped_after_the_pool_is_unlocked() {
    struct SlowChild {
        reaping: mpsc::Sender<()>,
        resume: mpsc::Receiver<()>,
    }
    impl Drop for SlowChild {
        fn drop(&mut self) {
            self.reaping.send(()).unwrap();
            let _ = self.resume.recv_timeout(Duration::from_secs(5));
        }
    }

    let (reaping, started) = mpsc::channel();
    let (resume, suspended) = mpsc::channel();
    let pool = Arc::new(Mutex::new(vec![SlowChild {
        reaping,
        resume: suspended,
    }]));
    let worker_pool = pool.clone();
    let worker = thread::spawn(move || {
        drop(remove_idle_entries(&worker_pool, |_| true));
    });

    started.recv_timeout(Duration::from_secs(5)).unwrap();
    let accessible = pool.try_lock().is_ok_and(|entries| entries.is_empty());
    let _ = resume.send(());
    worker.join().unwrap();
    assert!(
        accessible,
        "an unrelated session can access the pool during child cleanup"
    );
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn parked_keys_separate_mono_identity_and_private_storage_from_regular_sessions() {
        let mut request = Request {
            kind: Kind::Codex,
            binary: PathBuf::from("codex"),
            cwd: PathBuf::from("/project"),
            prompt: "hello".into(),
            provider_id: Some("saved-thread".into()),
            model: None,
            settings: Settings::default(),
        };
        let regular = key(&request);
        request.settings.mono = Some(crate::agent::MonoContext {
            mono: crate::mono::Mono {
                id: "first-mono".into(),
                ..Default::default()
            },
            root: PathBuf::from("/desktop/monos"),
            executable: PathBuf::from("monocode"),
        });
        let first = key(&request);
        assert_ne!(regular, first);
        request.settings.mono.as_mut().unwrap().mono.id = "other-mono".into();
        assert_ne!(first, key(&request));
        request.settings.mono.as_mut().unwrap().mono.id = "first-mono".into();
        request.settings.mono.as_mut().unwrap().root = PathBuf::from("/isolated/monos");
        assert_ne!(first, key(&request));
    }

    #[test]
    fn reuses_only_the_same_conversation_and_launch_configuration() {
        const CHILD: &str = "MONOCODE_PARKED_REUSE_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            // The idle limit and pool are process-wide. Other provider tests
            // must not park competing children while this test checks reuse.
            let output = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "provider::parked::tests::reuses_only_the_same_conversation_and_launch_configuration",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("provider");
        let trace = dir.path().join("starts");
        std::fs::write(
            &binary,
            format!(
                r#"#!/usr/bin/env python3
import json,os,sys
with open({:?},'a') as f: f.write(str(os.getpid())+'\n')
def send(v): print(json.dumps(v),flush=True)
for line in sys.stdin:
 v=json.loads(line)
 if v.get('id')==1: send({{'id':1,'result':{{}}}})
 elif v.get('id')==2: send({{'id':2,'result':{{'thread':{{'id':'settings-thread'}}}}}})
 elif v.get('id')==3:
  send({{'method':'item/agentMessage/delta','params':{{'itemId':'answer','delta':'ok'}}}})
  send({{'method':'turn/completed','params':{{'turn':{{'status':'completed'}}}}}})
"#,
                trace.to_str().unwrap()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();
        configure(1);
        let mut request = Request {
            kind: Kind::Codex,
            binary,
            cwd: dir.path().into(),
            prompt: "hello".into(),
            provider_id: None,
            model: None,
            settings: Settings::default(),
        };
        run(
            request.clone(),
            Arc::new(AtomicBool::new(false)),
            |_| Ok(()),
        )
        .unwrap();
        request.provider_id = Some("settings-thread".into());
        run(
            request.clone(),
            Arc::new(AtomicBool::new(false)),
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(std::fs::read_to_string(&trace).unwrap().lines().count(), 1);
        request.model = Some("different-model".into());
        run(
            request.clone(),
            Arc::new(AtomicBool::new(false)),
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(std::fs::read_to_string(&trace).unwrap().lines().count(), 2);
        let original = key(&request);
        request.settings.account.id = "isolated-account".into();
        assert_ne!(original, key(&request));
        request.settings.account = Default::default();
        request.cwd = dir.path().join("other");
        assert_ne!(original, key(&request));
        configure(0);
        idle_pool().lock().unwrap().clear();
    }

    #[test]
    fn a_stopped_claude_process_with_a_queued_prompt_is_not_reused() {
        const CHILD: &str = "MONOCODE_PARKED_QUEUED_STOP_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            // The idle limit and pool are process-wide, as in the reuse test.
            let output = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "provider::parked::tests::a_stopped_claude_process_with_a_queued_prompt_is_not_reused",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("claude");
        let trace = dir.path().join("starts");
        // On interrupt the real CLI reports the aborted request, then still
        // runs the prompt that was queued behind it.
        std::fs::write(
            &binary,
            format!(
                r#"#!/usr/bin/env python3
import json,os,sys
with open({:?},'a') as f: f.write(str(os.getpid())+'\n')
def send(v): print(json.dumps(v),flush=True)
def text(id,value): send({{'type':'assistant','parent_tool_use_id':None,'message':{{'id':id,'content':[{{'type':'text','text':value}}]}}}})
queued=None
for line in sys.stdin:
 v=json.loads(line)
 if v['type']=='control_request' and v['request']['subtype']=='initialize':
  send({{'type':'control_response','response':{{'subtype':'success','request_id':v['request_id']}}}})
 elif v['type']=='control_request' and v['request']['subtype']=='interrupt':
  send({{'type':'result','subtype':'error_during_execution','is_error':True,'num_turns':1,'errors':[]}})
  send({{'type':'system','subtype':'init','session_id':'s'}})
  send({{'type':'user','isReplay':True,'uuid':queued,'parent_tool_use_id':None,'message':{{'content':[]}}}})
  text('stale','STALE')
  send({{'type':'result','subtype':'success','num_turns':1}})
 elif v['type']=='user' and 'third' in json.dumps(v['message']):
  text('fresh','FRESH')
  send({{'type':'result','subtype':'success','num_turns':1}})
 elif v['type']=='user' and 'second' in json.dumps(v['message']):
  queued=v.get('uuid')
 elif v['type']=='user':
  text('first','working')
"#,
                trace.to_str().unwrap()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();
        configure(1);
        let request = Request {
            kind: Kind::Claude,
            binary,
            cwd: dir.path().into(),
            prompt: "first".into(),
            provider_id: Some("11111111-2222-4333-8444-555555555555".into()),
            model: None,
            settings: Settings::default(),
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let (controls, receive) = mpsc::channel();
        let mut steered = false;
        let stopped = run_with_controls(request.clone(), cancel, Some(receive), |events| {
            for event in events {
                match event {
                    Event::Text(_) if !steered => {
                        steered = true;
                        controls
                            .send(Control {
                                id: "queued".into(),
                                decision: Decision::Steer(crate::follow_up::Message {
                                    id: "queued".into(),
                                    text: "second".into(),
                                    ..Default::default()
                                }),
                            })
                            .unwrap();
                    }
                    Event::FollowUp(_) => stop.store(true, Ordering::Relaxed),
                    _ => {}
                }
            }
            Ok(())
        });
        assert_eq!(stopped.unwrap_err(), "Stopped");
        // Give a retained process time to settle into the pool.
        thread::sleep(Duration::from_millis(500));
        assert!(
            idle_pool().lock().unwrap().is_empty(),
            "its queued prompt would answer into the next turn"
        );
        let mut next = request.clone();
        next.prompt = "third".into();
        let mut output = String::new();
        run(next, Arc::new(AtomicBool::new(false)), |events| {
            for event in events {
                if let Event::Text(text) = event {
                    output.push_str(&text);
                }
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(output, "FRESH");
        configure(0);
        idle_pool().lock().unwrap().clear();
    }

    const SESSION: i64 = 4_547_595;

    fn gone(pid: i32) -> bool {
        unsafe {
            libc::kill(pid, 0) == -1
                && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
        }
    }

    /// Re-run `name` in a child test process: the idle pool is process-wide.
    fn in_child(name: &str, marker: &str) -> bool {
        if std::env::var_os(marker).is_some() {
            return true;
        }
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name, "--nocapture"])
            .env(marker, "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
        false
    }

    /// A fake Codex that starts a long-lived helper (like Claude's `visual-mcp`)
    /// on the turn and records both pids. With `finish` it completes the turn.
    fn fake_agent_with_helper(dir: &Path, finish: bool) -> (PathBuf, PathBuf, PathBuf) {
        let binary = dir.join("provider");
        let agent_pid = dir.join("agent.pid");
        let helper_pid = dir.join("helper.pid");
        std::fs::write(
            &binary,
            format!(
                r#"#!/usr/bin/env python3
import json,os,subprocess,sys
open({agent:?},'w').write(str(os.getpid()))
def send(v): print(json.dumps(v),flush=True)
for line in sys.stdin:
 v=json.loads(line)
 if v.get('id')==1: send({{'id':1,'result':{{}}}})
 elif v.get('id')==2: send({{'id':2,'result':{{'thread':{{'id':'archive-thread'}}}}}})
 elif v.get('id')==3:
  helper=subprocess.Popen(['sleep','300'])
  open({helper:?},'w').write(str(helper.pid))
  if {finish}:
   send({{'method':'item/agentMessage/delta','params':{{'itemId':'answer','delta':'ok'}}}})
   send({{'method':'turn/completed','params':{{'turn':{{'status':'completed'}}}}}})
"#,
                agent = agent_pid.to_str().unwrap(),
                helper = helper_pid.to_str().unwrap(),
                finish = if finish { "True" } else { "False" },
            ),
        )
        .unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();
        (binary, agent_pid, helper_pid)
    }

    fn pid_of(path: &Path) -> i32 {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok(text) = std::fs::read_to_string(path) {
                if let Ok(pid) = text.trim().parse() {
                    return pid;
                }
            }
            assert!(Instant::now() < deadline, "no pid in {}", path.display());
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn assert_both_gone(agent: i32, helper: i32) {
        let deadline = Instant::now() + Duration::from_secs(8);
        while !(gone(agent) && gone(helper)) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(50));
        }
        assert!(gone(agent), "agent process {agent} is still running");
        assert!(gone(helper), "helper process {helper} is still running");
    }

    fn request(binary: PathBuf, cwd: &Path) -> Request {
        Request {
            kind: Kind::Codex,
            binary,
            cwd: cwd.into(),
            prompt: "hello".into(),
            provider_id: None,
            model: None,
            settings: Settings::default(),
        }
    }

    #[test]
    fn archiving_a_session_ends_its_warm_agent_and_the_helpers_in_its_group() {
        const NAME: &str = "provider::parked::tests::archiving_a_session_ends_its_warm_agent_and_the_helpers_in_its_group";
        if !in_child(NAME, "MONOCODE_ARCHIVE_WARM_TEST_CHILD") {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (binary, agent, helper) = fake_agent_with_helper(dir.path(), true);
        configure(1);
        process::owned_by(SESSION, || {
            run(
                request(binary, dir.path()),
                Arc::new(AtomicBool::new(false)),
                |_| Ok(()),
            )
        })
        .unwrap();
        assert_eq!(idle_pool().lock().unwrap().len(), 1, "the process is warm");
        let (agent, helper) = (pid_of(&agent), pid_of(&helper));
        assert!(!gone(agent) && !gone(helper));
        crate::provider::retire_session(SESSION);
        assert_both_gone(agent, helper);
        assert!(idle_pool().lock().unwrap().is_empty());
        configure(0);
    }

    #[test]
    fn stopping_a_running_session_ends_the_agent_and_its_helpers_without_parking() {
        const NAME: &str = "provider::parked::tests::stopping_a_running_session_ends_the_agent_and_its_helpers_without_parking";
        if !in_child(NAME, "MONOCODE_STOP_RUNNING_TEST_CHILD") {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (binary, agent, helper) = fake_agent_with_helper(dir.path(), false);
        configure(1);
        let cancel = Arc::new(AtomicBool::new(false));
        let turn = {
            let (cancel, request) = (cancel.clone(), request(binary, dir.path()));
            thread::spawn(move || process::owned_by(SESSION, || run(request, cancel, |_| Ok(()))))
        };
        let (agent, helper) = (pid_of(&agent), pid_of(&helper));
        cancel.store(true, Ordering::Relaxed);
        crate::provider::retire_session(SESSION);
        assert!(turn.join().unwrap().is_err(), "the turn ends");
        assert_both_gone(agent, helper);
        thread::sleep(Duration::from_millis(500));
        assert!(
            idle_pool().lock().unwrap().is_empty(),
            "a stopped session's process must not be parked"
        );
        configure(0);
    }

    #[test]
    fn a_turn_started_right_after_retiring_a_session_is_not_killed_or_given_the_old_process() {
        const NAME: &str = "provider::parked::tests::a_turn_started_right_after_retiring_a_session_is_not_killed_or_given_the_old_process";
        if !in_child(NAME, "MONOCODE_RETIRE_THEN_SEND_TEST_CHILD") {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (binary, agent, helper) = fake_agent_with_helper(dir.path(), true);
        configure(1);
        let turn = |prompt_id: Option<&str>| {
            let mut request = request(binary.clone(), dir.path());
            request.provider_id = prompt_id.map(Into::into);
            process::owned_by(SESSION, || {
                run(request, Arc::new(AtomicBool::new(false)), |_| Ok(()))
            })
        };
        turn(None).unwrap();
        let (old_agent, old_helper) = (pid_of(&agent), pid_of(&helper));
        std::fs::remove_file(&agent).unwrap();
        crate::provider::retire_session(SESSION);
        // The sweep may not have run yet: the warm entry must still not be reused.
        turn(Some("archive-thread")).unwrap();
        let new_agent = pid_of(&agent);
        assert_ne!(new_agent, old_agent, "the retired process was reused");
        assert_both_gone(old_agent, old_helper);
        thread::sleep(Duration::from_secs(3));
        assert!(!gone(new_agent), "the new turn's process was killed");
        configure(0);
    }
}
