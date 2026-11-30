//! Native OpenCode HTTP/SSE transport, ported from the Tauri adapter.
//! v1 owns a local `serve` child; v2 connects to OpenCode's managed service,
//! except for threads with app access, which need their own `serve` child.
use super::*;
use std::collections::VecDeque;
use std::sync::{atomic::AtomicUsize, OnceLock};
mod client;
mod events;
use client::Client;

enum Wire {
    Connected,
    Frame(Value),
    Ended(String),
    Admitted(Result<Option<String>, String>),
    Steered(crate::follow_up::Message, Result<Option<String>, String>),
}
struct StreamStop {
    stopped: Arc<AtomicBool>,
    socket: Arc<Mutex<Option<std::net::TcpStream>>>,
}
impl Drop for StreamStop {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
        if let Some(socket) = self.socket.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = socket.shutdown(std::net::Shutdown::Both);
        }
    }
}
struct Server {
    child: std::process::Child,
    url: String,
    password: Option<String>,
    /// `process::session_epoch` when the turn took this server; see `park`.
    epoch: u64,
    /// Set when its session is retired: stop it with SIGTERM and a grace
    /// period instead of an immediate group kill (unix).
    graceful: bool,
    /// Settings → Agents arguments and environment it was started with: its parking key
    /// describes this launch, not one saved while it ran.
    launch: crate::launch_args::Launch,
    _registration: process::Registration,
    _account: crate::accounts::Tracked,
}
impl Drop for Server {
    fn drop(&mut self) {
        #[cfg(unix)]
        if self.graceful {
            unsafe { libc::kill(self.child.id() as i32, libc::SIGTERM) };
            // Waits for exit, escalates to SIGTERM again then a group SIGKILL.
            process::retire_pid(self.child.id(), || {});
            return;
        }
        process::terminate(&mut self.child);
    }
}
pub(super) struct Idle {
    server: Server,
    session: String,
    account_id: String,
    cwd: PathBuf,
    key: String,
    at: Instant,
    owner: Option<i64>,
}
static IDLE_LIMIT: AtomicUsize = AtomicUsize::new(0);
fn idle() -> &'static Mutex<Vec<Idle>> {
    static IDLE: OnceLock<Mutex<Vec<Idle>>> = OnceLock::new();
    IDLE.get_or_init(Default::default)
}
pub(super) fn configure(limit: usize) {
    IDLE_LIMIT.store(limit.min(5), Ordering::Relaxed);
    thread::spawn(parked::enforce_idle_limit);
}
pub(super) fn idle_entries() -> Vec<(u32, Instant, Option<i64>)> {
    idle()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .map(|entry| (entry.server.child.id(), entry.at, entry.owner))
        .collect()
}
pub(super) fn remove_idle(pids: &std::collections::HashSet<u32>) -> Vec<Idle> {
    parked::remove_idle_entries(idle(), |entry| pids.contains(&entry.server.child.id()))
}
/// Remove the idle servers owned by `session`; returns their pids.
pub(super) fn retire_session(session: i64, pids: &std::collections::HashSet<u32>) -> Vec<u32> {
    let mut retired: Vec<Idle> = {
        let mut pool = idle().lock().unwrap_or_else(|e| e.into_inner());
        let (gone, kept) = std::mem::take(&mut *pool).into_iter().partition(|entry| {
            entry.owner == Some(session) && pids.contains(&entry.server.child.id())
        });
        *pool = kept;
        gone
    };
    for entry in &mut retired {
        entry.server.graceful = true;
    }
    let pids = retired.iter().map(|e| e.server.child.id()).collect();
    if !retired.is_empty() {
        // `Server::drop` waits for the child, so never on the caller's thread.
        thread::spawn(move || drop(retired));
    }
    pids
}
pub(super) fn discard_worktree(cwd: &Path) {
    let retired = {
        let mut pool = idle().lock().unwrap_or_else(|e| e.into_inner());
        let mut retired = Vec::new();
        let mut index = 0;
        while index < pool.len() {
            if crate::files::is_equal_or_inside(
                &pool[index].cwd.to_string_lossy(),
                &cwd.to_string_lossy(),
            ) {
                retired.push(pool.remove(index));
            } else {
                index += 1;
            }
        }
        retired
    };
    drop(retired);
}
pub(super) fn forget_session(provider_id: &str, account_id: &str, cwd: &Path) {
    events::forget_session(provider_id, account_id, cwd);
    let retired = {
        let mut pool = idle().lock().unwrap_or_else(|e| e.into_inner());
        let mut retired = Vec::new();
        let mut index = 0;
        while index < pool.len() {
            if pool[index].session == provider_id
                && pool[index].account_id == account_id
                && pool[index].cwd == cwd
            {
                retired.push(pool.remove(index));
            } else {
                index += 1;
            }
        }
        retired
    };
    drop(retired);
}
fn park(server: Server, request: &Request, session: String) {
    if IDLE_LIMIT.load(Ordering::Relaxed) == 0 || !process::may_park(server.epoch) {
        return;
    }
    process::mark_idle(server.child.id(), true);
    let key = parked::key_for(request, &server.launch);
    {
        let mut pool = idle().lock().unwrap_or_else(|e| e.into_inner());
        // Checked under the pool lock so `retire_session` cannot miss it.
        if !process::may_park(server.epoch) {
            return;
        }
        pool.push(Idle {
            server,
            session,
            account_id: request.settings.account.id.clone(),
            cwd: request.cwd.clone(),
            key,
            at: Instant::now(),
            owner: process::owner(),
        });
    }
    parked::enforce_idle_limit();
    thread::spawn(|| {
        thread::sleep(Duration::from_secs(3 * 60));
        let retired = {
            let mut pool = idle().lock().unwrap_or_else(|e| e.into_inner());
            let mut retired = Vec::new();
            let mut index = 0;
            while index < pool.len() {
                if pool[index].at.elapsed() >= Duration::from_secs(3 * 60) {
                    retired.push(pool.remove(index));
                } else {
                    index += 1;
                }
            }
            retired
        };
        drop(retired);
    });
}
fn command(request: &Request, launch: &crate::launch_args::Launch) -> Result<Command, String> {
    // The user's arguments lead the subcommand (`serve`, `service status`).
    let mut command = super::launch_command(request, launch)?;
    command
        .current_dir(&request.cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    process::isolate(&mut command);
    Ok(command)
}
fn exec(request: &Request, args: &[&str], cancel: &AtomicBool) -> Result<String, String> {
    let mut child = command(request, &crate::cli::launch(request.kind))?
        .args(args)
        .spawn()
        .map_err(|e| e.to_string())?;
    let _registration = process::register(child.id());
    let _account = crate::accounts::track(child.id(), request.kind, &request.settings.account);
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let output = Arc::new(Mutex::new(String::new()));
    let mut readers = Vec::new();
    for stream in [Box::new(stdout) as Box<dyn Read + Send>, Box::new(stderr)] {
        let output = output.clone();
        readers.push(thread::spawn(move || {
            // Lossy, as in Tauri: one invalid byte must not discard the whole
            // stream (and with it the version line).
            let mut bytes = Vec::new();
            let _ = stream.take(8 * 1024 * 1024).read_to_end(&mut bytes);
            output
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push_str(&String::from_utf8_lossy(&bytes));
        }));
    }
    let started = Instant::now();
    let result = loop {
        if cancel.load(Ordering::Relaxed) {
            break Err("Stopped".into());
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                break if status.success() {
                    Ok(())
                } else {
                    Err(format!("OpenCode {} failed", args.join(" ")))
                };
            }
            Err(error) => break Err(error.to_string()),
            _ => {}
        }
        if started.elapsed() >= Duration::from_secs(30) {
            break Err(format!("OpenCode {} timed out", args.join(" ")));
        }
        thread::sleep(TICK);
    };
    process::terminate(&mut child);
    for reader in readers {
        let _ = reader.join();
    }
    let text = output.lock().unwrap_or_else(|e| e.into_inner()).clone();
    result.map(|_| text.clone()).map_err(|error: String| {
        if text.trim().is_empty() {
            error
        } else {
            format!("{error}: {}", text.trim())
        }
    })
}
fn generation(request: &Request, cancel: &AtomicBool) -> Result<bool, String> {
    let output = exec(request, &["--version"], cancel)?;
    // No word boundaries: `v1.14.20` and ANSI-colored output must still match,
    // as with the Tauri parser.
    let re = regex::Regex::new(r"(\d+)\.(\d+)\.(\d+)").unwrap();
    let version = re.captures(&output).ok_or_else(|| {
        format!(
            "Unable to determine OpenCode version from {:?}. Monoptah requires v1.14.19 or newer.",
            output.trim().chars().take(200).collect::<String>()
        )
    })?;
    let components: Vec<u64> = (1..=3).map(|ix| version[ix].parse().unwrap_or(0)).collect();
    match components[0] {
        1 if components.as_slice() >= [1, 14, 19].as_slice() => Ok(false),
        2 if components.as_slice() >= [2, 0, 15].as_slice() => Ok(true),
        1 => Err(format!(
            "OpenCode v{} is too old. Upgrade to v1.14.19 or newer.",
            &version[0]
        )),
        2 => Err(format!(
            "OpenCode v{} is too old. Upgrade to v2.0.15 or newer.",
            &version[0]
        )),
        _ => Err(format!(
            "OpenCode v{} is not supported. Monoptah supports OpenCode v1 and v2.",
            &version[0]
        )),
    }
}
fn service_url(output: &str) -> Option<String> {
    let re = regex::Regex::new(r"(?i)^https?://(?:127\.0\.0\.1|localhost):\d+/?$").unwrap();
    output
        .lines()
        .map(str::trim)
        .find(|line| re.is_match(line))
        .map(|line| line.trim_end_matches('/').into())
}
/// OpenCode's shared v2 service is started once, outside any thread, so its
/// shell tools never see a thread's app credentials. Threads with app access
/// (/operator and Monos) run their own `serve` child instead. So does an agent with
/// Settings → Agents arguments or environment: the running service keeps the launch it
/// was started with, so a changed `HTTP_PROXY` would never reach it.
fn shared_service(request: &Request, launch: &crate::launch_args::Launch, v2: bool) -> bool {
    v2 && launch.is_empty()
        && !request
            .settings
            .environment
            .contains_key("MONOCODE_APP_ENDPOINT")
}
fn serve_command(
    request: &Request,
    launch: &crate::launch_args::Launch,
    port: u16,
    v2: bool,
) -> Result<(Command, Option<String>), String> {
    let mut command = command(request, launch)?;
    // v2 `serve` requires Basic auth; choose the password instead of parsing it.
    // OpenCode prefers OPENCODE_PASSWORD over OPENCODE_SERVER_PASSWORD, so set
    // the former to override any inherited value the client would not know.
    let password = v2.then(|| uuid::Uuid::new_v4().simple().to_string());
    if let Some(password) = &password {
        command.env("OPENCODE_PASSWORD", password);
    }
    command.args(["serve", "--hostname=127.0.0.1", &format!("--port={port}")]);
    Ok((command, password))
}
fn connect(
    request: &Request,
    cancel: &AtomicBool,
    v2: bool,
) -> Result<(Client, Option<Server>), String> {
    let directory = request.cwd.to_string_lossy().into_owned();
    // One read of Settings → Agents for the service choice, the lookup, the spawn and the
    // parking key.
    let launch = crate::cli::launch(request.kind);
    if shared_service(request, &launch, v2) {
        let mut url = exec(request, &["service", "status"], cancel)
            .ok()
            .and_then(|output| service_url(&output));
        if url.is_none() {
            url = service_url(&exec(request, &["service", "start"], cancel)?);
            if url.is_none() {
                url = service_url(&exec(request, &["service", "status"], cancel)?);
            }
        }
        let url = url.ok_or("OpenCode background service did not report a local URL.")?;
        let password = exec(request, &["service", "get", "password"], cancel)?
            .trim()
            .to_owned();
        if password.is_empty() {
            return Err("OpenCode background service did not report a password.".into());
        }
        return Ok((Client::new(url, directory, true, Some(password)), None));
    }
    if let Some(id) = request.provider_id.as_deref() {
        let found = {
            let mut pool = idle().lock().unwrap_or_else(|e| e.into_inner());
            let key = parked::key_for(request, &launch);
            pool.iter()
                .position(|idle| idle.session == id && idle.key == key)
                .map(|index| pool.remove(index))
        };
        if let Some(mut found) = found {
            if found.server.epoch != process::turn_epoch() {
                // Parked before its session was retired: never reuse it.
                found.server.graceful = true;
                thread::spawn(move || drop(found));
            } else if found.at.elapsed() < Duration::from_secs(3 * 60)
                && matches!(found.server.child.try_wait(), Ok(None))
            {
                process::mark_idle(found.server.child.id(), false);
                return Ok((
                    Client::new(
                        found.server.url.clone(),
                        directory,
                        v2,
                        found.server.password.clone(),
                    ),
                    Some(found.server),
                ));
            }
        }
    }
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    drop(listener);
    let (mut command, password) = serve_command(request, &launch, port, v2)?;
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    let registration = process::register(child.id());
    let account = crate::accounts::track(child.id(), request.kind, &request.settings.account);
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let (send, receive) = mpsc::channel();
    for stream in [Box::new(stdout) as Box<dyn Read + Send>, Box::new(stderr)] {
        let send = send.clone();
        thread::spawn(move || {
            let mut sent = false;
            for line in BufReader::new(stream).lines().map_while(Result::ok) {
                if !sent && line.to_lowercase().contains("listening") {
                    // The advertised URL may contain punctuation after it.
                    let url = line
                        .split_whitespace()
                        .find(|part| part.starts_with("http://") || part.starts_with("https://"));
                    if let Some(url) = url {
                        let _ = send.send(url.trim_end_matches([',', '.', ';']).to_owned());
                        sent = true;
                    }
                }
            }
        });
    }
    drop(send);
    let mut server = Server {
        child,
        url: String::new(),
        password,
        epoch: process::turn_epoch(),
        graceful: false,
        launch,
        _registration: registration,
        _account: account,
    };
    let started = Instant::now();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("Stopped".into());
        }
        if !matches!(server.child.try_wait(), Ok(None)) {
            return Err("OpenCode server exited before it was ready".into());
        }
        match receive.recv_timeout(TICK) {
            Ok(url) => {
                server.url = url.clone();
                let client = Client::new(url, directory, v2, server.password.clone());
                return Ok((client, Some(server)));
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err("OpenCode server exited before reporting a URL".into());
            }
            _ => {}
        }
        if started.elapsed() >= Duration::from_secs(30) {
            return Err("OpenCode server startup timed out".into());
        }
    }
}

pub(super) fn run(
    mut request: Request,
    cancel: Arc<AtomicBool>,
    controls: Option<mpsc::Receiver<Control>>,
    probe: bool,
    compact: bool,
    mut emit: impl FnMut(Vec<Event>) -> Result<(), String>,
) -> Result<Option<Value>, String> {
    let v2 = generation(&request, &cancel)?;
    if probe {
        return catalog(&request, &cancel, v2).map(Some);
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("Stopped".into());
    }
    request.prompt = commands::prepare_prompt(
        Kind::OpenCode,
        request
            .settings
            .prepared_prompt
            .as_deref()
            .unwrap_or(&request.prompt),
        &request.cwd.to_string_lossy(),
        &request.settings.attachments,
    )?;
    let (client, mut server) = connect(&request, &cancel, v2)?;
    let session = client.session(&request)?;
    if request.provider_id.is_some() {
        let _ = client.repair_unsupported_file_turn(&session);
    }
    request.provider_id = Some(session.clone());
    emit(vec![Event::SessionId(session.clone())])?;
    let mut state = events::State::new(request.clone(), session.clone(), compact);
    let (send, receive) = mpsc::channel();
    let stop = StreamStop {
        stopped: Arc::new(AtomicBool::new(false)),
        socket: Arc::new(Mutex::new(None)),
    };
    client.events(send.clone(), stop.stopped.clone(), stop.socket.clone());
    let started = Instant::now();
    let mut connected = false;
    let mut steering = false;
    let mut aborted = false;
    let mut queue = VecDeque::new();
    let result = (|| -> Result<(), String> {
        loop {
            if cancel.load(Ordering::Relaxed) {
                state.cancel(&client);
                aborted = true;
                return Err("Stopped".into());
            }
            if let Some(server) = server.as_mut() {
                if !matches!(server.child.try_wait(), Ok(None)) {
                    return Err("OpenCode server exited".into());
                }
            }
            if let Some(controls) = &controls {
                while let Ok(control) = controls.try_recv() {
                    if let Decision::Steer(message) = control.decision {
                        queue.push_back(message);
                    } else {
                        let events = state.respond(&client, control)?;
                        if !events.is_empty() {
                            emit(events)?;
                        }
                    }
                }
            }
            if connected && state.admitted && !steering {
                if let Some(message) = queue.pop_front() {
                    steering = true;
                    let client = client.clone();
                    let session = session.clone();
                    let mut request = request.clone();
                    let send = send.clone();
                    thread::spawn(move || {
                        request.settings.attachments = message.attachments.clone();
                        let result = commands::prepare_prompt(
                            Kind::OpenCode,
                            message.prepared_prompt.as_deref().unwrap_or(&message.text),
                            &request.cwd.to_string_lossy(),
                            &message.attachments,
                        )
                        .and_then(|prompt| {
                            request.prompt = prompt;
                            client.prompt(&request, &session, true, false)
                        });
                        let _ = send.send(Wire::Steered(message, result));
                    });
                }
            }
            match receive.recv_timeout(TICK) {
                Ok(Wire::Connected) => {
                    connected = true;
                    let client = client.clone();
                    let request = request.clone();
                    let session = session.clone();
                    let send = send.clone();
                    thread::spawn(move || {
                        let _ = send.send(Wire::Admitted(
                            client.prompt(&request, &session, false, compact),
                        ));
                    });
                }
                Ok(Wire::Frame(event)) => {
                    let events = state.frame(&client, event, controls.is_some())?;
                    if !events.is_empty() {
                        emit(events)?;
                    }
                }
                Ok(Wire::Admitted(result)) => {
                    state.admit(result?);
                    if compact && !v2 {
                        return emit(vec![Event::Done]);
                    }
                    if !compact {
                        emit(vec![Event::Ready])?;
                    }
                }
                Ok(Wire::Steered(message, result)) => {
                    steering = false;
                    match result {
                        Ok(_) => {
                            state.protocol.text_key = None;
                            emit(vec![Event::FollowUp(message)])?;
                        }
                        Err(error) => emit(vec![Event::FollowUpFailed {
                            id: message.id,
                            error,
                        }])?,
                    }
                }
                Ok(Wire::Ended(error)) => return Err(error),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("OpenCode event stream ended unexpectedly.".into());
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if let Some(result) = state.terminal.take() {
                result?;
                return emit(vec![Event::Done]);
            }
            if crate::visual_bridge::configured(&request.settings.environment) {
                emit(Vec::new())?;
            }
            if !connected && started.elapsed() >= Duration::from_secs(30) {
                return Err("OpenCode event stream startup timed out".into());
            }
            if compact && started.elapsed() >= Duration::from_secs(30 * 60) {
                return Err("OpenCode compaction timed out".into());
            }
            if request.settings.text_only && started.elapsed() >= Duration::from_secs(45) {
                return Err("Background text request timed out".into());
            }
        }
    })();
    drop(stop);
    if result.is_err() && !aborted {
        state.cancel(&client);
        aborted = true;
    }
    // Stop aborts the prompt while retaining the local HTTP server, just as
    // cancelOpenCodeTurn does. A transport failure still retires its server.
    if result.is_ok() || (aborted && cancel.load(Ordering::Relaxed)) {
        if let Some(server) = server.take() {
            park(server, &request, session);
        }
    }
    result.map(|_| None)
}

fn catalog(request: &Request, cancel: &AtomicBool, v2: bool) -> Result<Value, String> {
    let mut models = Vec::new();
    let mut agents = Vec::new();
    if v2 {
        // A server of its own (app access, or a Settings → Agents launch) stops when
        // dropped, so it is kept until every catalog request has returned.
        let (mut client, _server) = connect(request, cancel, true)?;
        client.directory.clear();
        let raw = client.request("GET", &client.path("/model"), None)?;
        let providers = client.request("GET", &client.path("/provider"), None)?;
        let raw_agents = client
            .request("GET", &client.path("/agent"), None)
            .unwrap_or_else(|_| json!([]));
        for agent in raw_agents.as_array().into_iter().flatten() {
            let id = agent["id"]
                .as_str()
                .or_else(|| agent["name"].as_str())
                .unwrap_or("");
            let primary = agent["mode"]
                .as_str()
                .is_none_or(|mode| matches!(mode, "primary" | "all"));
            if primary
                && !id.is_empty()
                && agent["hidden"] != true
                && !matches!(id, "compaction" | "summary" | "title")
            {
                agents.push(json!({"value":id,"name":agent["name"].as_str().unwrap_or(id)}));
            }
        }
        for row in raw.as_array().into_iter().flatten() {
            let Some(provider) = row["providerID"].as_str() else {
                continue;
            };
            let Some(raw_id) = row["id"].as_str().or_else(|| row["modelID"].as_str()) else {
                continue;
            };
            if row["enabled"] == false {
                continue;
            }
            let id = raw_id
                .strip_prefix(&format!("{provider}/"))
                .unwrap_or(raw_id);
            let provider_name = providers
                .as_array()
                .into_iter()
                .flatten()
                .find(|p| p["id"] == provider)
                .and_then(|p| p["name"].as_str())
                .unwrap_or(provider);
            models.push(catalog_row(
                &format!("{provider}/{id}"),
                row,
                Some(provider_name),
                &agents,
            ));
        }
    } else {
        if let Ok(output) = exec(request, &["agent", "list"], cancel) {
            let re = regex::Regex::new(r"^(.+)\s+\((\S+)\)\s*$").unwrap();
            for line in output.lines() {
                if let Some(row) = re.captures(line) {
                    let id = row[1].trim();
                    if matches!(&row[2], "primary" | "all")
                        && !matches!(id, "compaction" | "summary" | "title")
                    {
                        agents.push(json!({"value":id,"name":id}));
                    }
                }
            }
        }
        let output = exec(request, &["models", "--verbose"], cancel)?;
        let slug = regex::Regex::new(r"^(\S+/\S+)\s*$").unwrap();
        let mut current: Option<String> = None;
        let mut json = String::new();
        for line in output.lines() {
            let next = slug.captures(line).map(|row| row[1].to_owned());
            if next.is_some() {
                if let Some(id) = current.take() {
                    if let Ok(row) = serde_json::from_str::<Value>(&json) {
                        models.push(catalog_row(&id, &row, None, &agents));
                    }
                }
                json.clear();
                current = next;
            } else if current.is_some() {
                json.push_str(line);
                json.push('\n');
            }
        }
        if let Some(id) = current {
            if let Ok(row) = serde_json::from_str::<Value>(&json) {
                models.push(catalog_row(&id, &row, None, &agents));
            }
        }
    }
    models.sort_by_key(|row| row["name"].as_str().unwrap_or("").to_lowercase());
    Ok(json!({"availableModels":models}))
}
fn catalog_row(id: &str, row: &Value, provider: Option<&str>, agents: &[Value]) -> Value {
    let mut variants: Vec<Value> = if let Some(rows) = row["variants"].as_array() {
        rows.iter()
            .filter_map(|row| row["id"].as_str().map(|id| json!({"value":id,"name":id})))
            .collect()
    } else {
        row["variants"]
            .as_object()
            .into_iter()
            .flat_map(|rows| rows.keys())
            .map(|id| json!({"value":id,"name":id}))
            .collect()
    };
    let order = [
        "none",
        "minimal",
        "low",
        "medium",
        "high",
        "xhigh",
        "extra-high",
        "max",
        "ultra",
    ];
    variants.sort_by_key(|row| {
        let value = row["value"].as_str().unwrap_or("").to_lowercase();
        (
            order
                .iter()
                .position(|rank| *rank == value)
                .unwrap_or(usize::MAX),
            value,
        )
    });
    let mut config = Vec::new();
    let provider_id = id.split('/').next().unwrap_or("");
    if !variants.is_empty() {
        let preferred = if provider_id == "anthropic" || provider_id.starts_with("google") {
            ["high", ""]
        } else {
            ["medium", "high"]
        };
        let selected = preferred
            .iter()
            .find_map(|preferred| variants.iter().find(|row| row["value"] == *preferred))
            .unwrap_or(&variants[0])["value"]
            .clone();
        config.push(json!({"id":"variant","name":"Variant","type":"select","currentValue":selected,"options":variants}));
    }
    if !agents.is_empty() {
        let selected = agents
            .iter()
            .find(|row| row["value"] == "build")
            .unwrap_or(&agents[0])["value"]
            .clone();
        config.push(json!({"id":"agent","name":"Agent","type":"select","currentValue":selected,"options":agents}));
    }
    let name = row["name"].as_str().unwrap_or(id);
    let name = provider
        .map(|provider| format!("{name} · {provider}"))
        .unwrap_or_else(|| name.into());
    json!({"modelId":id,"name":name,"configOptions":config})
}
pub(super) fn rewind(
    request: &Request,
    _before_turn: Option<&str>,
) -> Result<String, rewind::RewindError> {
    let cancel = AtomicBool::new(false);
    let session = request
        .provider_id
        .as_deref()
        .filter(|id| !id.trim().is_empty())
        .ok_or("The conversation has no saved provider session to rewind")?;
    // Retire every warm launch configuration for this binding before changing
    // durable history, including a process parked with an older model.
    forget_session(session, &request.settings.account.id, &request.cwd);
    let v2 = generation(request, &cancel)?;
    let (client, server) = connect(request, &cancel, v2)?;
    let messages = client.request(
        "GET",
        &client.path(&format!("/session/{}/message", client::encode(session))),
        None,
    )?;
    let mut candidates: Vec<_> = messages
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let info = row.get("info").unwrap_or(row);
            if info["role"] == "user" || info["type"] == "user" {
                info["id"]
                    .as_str()
                    .map(|id| (id.to_owned(), info["time"]["created"].as_f64()))
            } else {
                None
            }
        })
        .collect();
    if candidates.iter().all(|(_, time)| time.is_some()) {
        candidates.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    }
    let message = candidates
        .last()
        .map(|(id, _)| id)
        .ok_or("OpenCode did not expose the last user message")?;
    let result = client.revert(session, message);
    result.map_err(|message| rewind::RewindError {
        message,
        provider_may_have_changed: true,
    })?;
    // A reverted history must never be resumed by the old warm generation.
    drop(server);
    Ok(session.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opencode_permission_feedback_is_only_sent_with_rejection() {
        use std::net::TcpListener;

        let message = "Read the fixture first.";
        for (v2, expected_path, decision_key) in [
            (false, "/permission/perm_one/reply", "reply"),
            (
                true,
                "/api/session/ses_one/permission/perm_one/reply",
                "decision",
            ),
        ] {
            for (decision, expected_body) in [
                (
                    Decision::DenyWith(message.into()),
                    json!({(decision_key):"reject","message":message}),
                ),
                (Decision::Allow, json!({(decision_key):"once"})),
            ] {
                let listener = TcpListener::bind("127.0.0.1:0").unwrap();
                let client = Client::new(
                    format!("http://{}", listener.local_addr().unwrap()),
                    String::new(),
                    v2,
                    None,
                );
                let server = thread::spawn(move || {
                    let (mut stream, _) = listener.accept().unwrap();
                    stream
                        .set_read_timeout(Some(Duration::from_secs(5)))
                        .unwrap();
                    let mut reader = BufReader::new(&mut stream);
                    let mut request_line = String::new();
                    reader.read_line(&mut request_line).unwrap();
                    let mut length = None;
                    loop {
                        let mut line = String::new();
                        let read = reader.read_line(&mut line).unwrap();
                        assert_ne!(read, 0, "request ended before its body");
                        if line == "\r\n" {
                            break;
                        }
                        if let Some((_, value)) = line
                            .split_once(':')
                            .filter(|(key, _)| key.eq_ignore_ascii_case("content-length"))
                        {
                            length = Some(value.trim().parse::<usize>().unwrap());
                        }
                    }
                    let mut body = vec![0; length.expect("JSON request body length")];
                    reader.read_exact(&mut body).unwrap();
                    stream
                        .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                        .unwrap();
                    (
                        request_line,
                        serde_json::from_slice::<Value>(&body).unwrap(),
                    )
                });
                let request = Request {
                    kind: Kind::OpenCode,
                    binary: PathBuf::from("unused"),
                    cwd: PathBuf::from("/project"),
                    prompt: "hello".into(),
                    provider_id: None,
                    model: None,
                    settings: Settings::default(),
                };
                let mut state = events::State::new(request, "ses_one".into(), false);
                let frame = if v2 {
                    json!({"type":"permission.asked","data":{"request":{"id":"perm_one","sessionID":"ses_one","action":"edit"}}})
                } else {
                    json!({"type":"permission.asked","properties":{"id":"perm_one","sessionID":"ses_one","permission":"edit"}})
                };
                let events = state.frame(&client, frame, true).unwrap();
                let [Event::Approval(approval)] = events.as_slice() else {
                    panic!("expected an interactive OpenCode request");
                };
                state
                    .respond(
                        &client,
                        Control {
                            id: approval.id.clone(),
                            decision,
                        },
                    )
                    .unwrap();
                let (request_line, body) = server.join().unwrap();
                assert_eq!(request_line.split_whitespace().next(), Some("POST"));
                assert_eq!(request_line.split_whitespace().nth(1), Some(expected_path));
                assert_eq!(body, expected_body);
                assert!(approval.can_deny_with_message);
            }
        }
    }

    #[test]
    fn app_access_threads_skip_the_shared_v2_service() {
        let mut request = Request {
            kind: Kind::OpenCode,
            binary: PathBuf::from("opencode"),
            cwd: PathBuf::from("/project"),
            prompt: "hello".into(),
            provider_id: None,
            model: None,
            settings: Settings::default(),
        };
        let none = crate::launch_args::Launch::default();
        assert!(shared_service(&request, &none, true));
        assert!(!shared_service(&request, &none, false));
        // A user launch the running service may not have been started with.
        let proxy = crate::launch_args::Launch {
            args: Vec::new(),
            env: vec![("HTTP_PROXY".into(), "http://127.0.0.1:9".into())],
        };
        assert!(!shared_service(&request, &proxy, true));
        request
            .settings
            .environment
            .insert("MONOCODE_APP_ENDPOINT".into(), "127.0.0.1:1".into());
        assert!(!shared_service(&request, &none, true));
    }

    #[test]
    fn serve_password_overrides_an_inherited_opencode_password() {
        let mut request = Request {
            kind: Kind::OpenCode,
            binary: PathBuf::from("opencode"),
            cwd: PathBuf::from("/project"),
            prompt: "hello".into(),
            provider_id: None,
            model: None,
            settings: Settings::default(),
        };
        request
            .settings
            .environment
            .insert("OPENCODE_PASSWORD".into(), "inherited".into());
        let (command, password) = serve_command(&request, &Default::default(), 4096, true).unwrap();
        let password = password.expect("v2 serve needs a password");
        assert_ne!(password, "inherited");
        let sent = command
            .get_envs()
            .find(|(key, _)| *key == "OPENCODE_PASSWORD")
            .and_then(|(_, value)| value);
        assert_eq!(sent, Some(std::ffi::OsStr::new(&password)));

        let (command, password) =
            serve_command(&request, &Default::default(), 4096, false).unwrap();
        assert_eq!(password, None);
        let sent = command
            .get_envs()
            .find(|(key, _)| *key == "OPENCODE_PASSWORD")
            .and_then(|(_, value)| value);
        assert_eq!(sent, Some(std::ffi::OsStr::new("inherited")));
    }

    #[test]
    fn the_server_runs_and_parks_under_the_launch_it_was_given() {
        let request = Request {
            kind: Kind::OpenCode,
            binary: PathBuf::from("opencode"),
            cwd: PathBuf::from("/project"),
            prompt: "hello".into(),
            provider_id: Some("ses_1".into()),
            model: None,
            settings: Settings::default(),
        };
        let launch = crate::launch_args::Launch {
            args: vec!["--print-logs".into()],
            env: vec![("HTTP_PROXY".into(), "http://127.0.0.1:9".into())],
        };
        let (command, _) = serve_command(&request, &launch, 4096, false).unwrap();
        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(&args[..2], ["--print-logs", "serve"]);
        assert!(command.get_envs().any(|(key, value)| key == "HTTP_PROXY"
            && value == Some(std::ffi::OsStr::new("http://127.0.0.1:9"))));
        // The parking key follows the launch the server was started with.
        assert_ne!(
            parked::key_for(&request, &launch),
            parked::key_for(&request, &Default::default())
        );
    }
}
