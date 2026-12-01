//! Native provider transports, ported from Monocode's TS adapters.
//! Blocking work belongs to a worker; never call `run` from a render/input handler.
use crate::agent::{AccessMode, Approval, Control, Decision, Settings, TurnMetrics};
use crate::tool::{ToolCall, ToolState};
use crate::turn_log::{Phase, ProcessEnd, TurnTrace};
use crate::{process, transcript::snapshot_remainder};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc, Mutex,
};
use std::thread;
use std::time::{Duration, Instant};

mod acp;
mod commands;
pub use commands::{
    compact, discover_commands, is_advertised_command, native_invocation, native_prompt,
    prepare_prompt, supports_compact, NativeCommand, NativeSubcommand,
};
mod attachments;
mod compaction;
mod delivery;
pub use delivery::{SendOutcome, SendTracker, SendingAttempt};
pub(crate) mod devin;
mod discovery;
mod exit_drain;
mod follow_up;
mod goal;
pub use goal::{recover_claude_goal, recover_claude_send_receipts};
#[cfg(all(test, any(unix, windows)))]
mod codex_stop_tests;
mod kind;
mod lifecycle;
mod limits;
mod opencode;
mod parked;
mod pi;
#[cfg(all(test, any(unix, windows)))]
mod turn_log_tests;
pub fn configure_idle_agents(limit: usize) {
    parked::configure(limit);
    opencode::configure(limit);
}
pub fn keep_idle_agents(ids: Vec<i64>) {
    parked::keep(ids);
}
/// End every agent process that belongs to app session `session` (archive,
/// stop, delete): warm idle processes, a cancelled one still settling, and a
/// running turn's child, with the whole process tree (MCP helpers). Graceful
/// first (stdin closed, then SIGTERM), SIGKILL of the group after a short
/// grace; never blocks the caller. Windows uses `taskkill /T /F`; other
/// platforms do nothing. Safe to call repeatedly, and for sessions with none.
pub fn retire_session(session: i64) {
    // The epoch bump makes running turns drop instead of park.
    process::bump_epoch(session);
    // The sweeps lock the pools and a Windows `Wire` drop blocks: never on the caller.
    // Snapshot now: a turn started after this call must not be signalled.
    let snapshot = process::session_processes(session);
    thread::spawn(move || {
        let pids: std::collections::HashSet<u32> = snapshot.iter().map(|p| p.pid).collect();
        let mut retiring = parked::retire_session(session, &pids);
        retiring.extend(opencode::retire_session(session, &pids));
        process::retire_session_processes(snapshot, retiring);
    });
}
pub fn discard_worktree(path: &Path) {
    parked::discard_worktree(path);
    opencode::discard_worktree(path);
}
pub fn forget_session(kind: Kind, provider_id: &str, account_id: &str, cwd: &Path) {
    parked::forget_session(kind, provider_id, account_id, cwd);
    if kind == Kind::OpenCode {
        opencode::forget_session(provider_id, account_id, cwd);
    }
}
mod questions;
mod rewind;
mod tasks;
pub use rewind::{rewind_last_turn, supports_rewind, RewindError};
#[cfg(all(test, unix))]
mod text_tests;
pub use kind::Kind;

const BATCH_BYTES: usize = 64 * 1024;
const TICK: Duration = Duration::from_millis(16);
const CLAUDE_CONTINUATION_GRACE: Duration = Duration::from_secs(15);

#[derive(Clone, Debug)]
pub struct Request {
    pub kind: Kind,
    pub binary: PathBuf,
    pub cwd: PathBuf,
    pub prompt: String,
    pub provider_id: Option<String>,
    pub model: Option<String>,
    pub settings: Settings,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Ready,
    Commands(Vec<NativeCommand>),
    FollowUp(crate::follow_up::Message),
    FollowUpFailed {
        id: String,
        error: String,
    },
    /// A write was attempted without evidence of acceptance or refusal.
    FollowUpUnknown {
        id: String,
    },
    StopTimedOut {
        stage: &'static str,
    },
    SessionId(String),
    TurnId(String),
    Model(String),
    Context {
        used: Option<u64>,
        window: Option<u64>,
    },
    Metrics(TurnMetrics),
    Approval(Approval),
    ApprovalResolved(String),
    Question(crate::agent::Question),
    QuestionResolved(String),
    BeginAssistant,
    Text(String),
    Reasoning(String),
    Tool(ToolCall),
    Status(String),
    /// Background work for the session, including shells that outlive a result.
    Background(Vec<BackgroundTask>),
    TurnActivity(TurnActivity),
    UsageLimited(crate::usage::Limit),
    Interjection {
        text: String,
        custom_type: String,
        severity: Option<String>,
    },
    Goal(crate::transcript::GoalNotice),
    ConfigChanged {
        model: Option<String>,
        model_settings: HashMap<String, String>,
    },
    Done,
}

/// Assistant progress can change while the process still owns the same wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnActivity {
    Running,
    Yielded { wake_tasks: u32 },
    Completed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskKind {
    Shell,
    Agent,
    Monitor,
    Workflow,
    Other,
}

/// A command or subagent left running after the provider yielded its answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackgroundTask {
    pub id: String,
    pub description: String,
    pub kind: TaskKind,
    pub agent: bool,
    /// The shell command behind a backgrounded Bash call, when known.
    pub command: Option<String>,
    /// Unix milliseconds.
    pub started_at: u64,
}

fn codex_error(error: &Value, fallback: &str) -> String {
    let message = error["message"].as_str().unwrap_or(fallback);
    if error["codexErrorInfo"] == "usageLimitExceeded" {
        format!("Usage limit reached: {message}")
    } else {
        message.into()
    }
}

/// GUI apps may not inherit the login shell PATH. Try the same common user and
/// system install locations as harness.rs, plus Claude's versioned native install.
/// An explicit override wins and errors at launch rather than silently falling back.
pub fn resolve(kind: Kind) -> Option<PathBuf> {
    if let Some(path) = crate::cli::configured(kind) {
        return Some(path);
    }
    resolve_auto(kind)
}
pub fn resolve_auto(kind: Kind) -> Option<PathBuf> {
    let key = format!("MONOCODE_{}_BINARY", kind.id().to_uppercase());
    if let Some(path) = std::env::var_os(key).filter(|s| !s.is_empty()) {
        return Some(path.into());
    }
    let mut candidates: Vec<PathBuf> = Some(std::ffi::OsString::from(
        crate::scm::shell::gui_search_path(),
    ))
    .into_iter()
    .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
    .filter(|p| !p.as_os_str().is_empty())
    .map(|p| p.join(kind.binary_name()))
    .collect();
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        let home = PathBuf::from(home);
        for dir in kind.install_dirs().iter().copied().chain([
            ".local/bin",
            ".bun/bin",
            ".npm-global/bin",
            ".cargo/bin",
            "n/bin",
        ]) {
            candidates.push(home.join(dir).join(kind.binary_name()));
        }
        if kind == Kind::Claude {
            candidates.push(home.join(".claude/local/claude"));
            let dir = home.join(".local/share/claude/versions");
            let mut versions: Vec<_> = std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .collect();
            versions.sort_by_key(|p| {
                p.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .split('.')
                    .map(|s| s.parse::<u32>().unwrap_or(0))
                    .collect::<Vec<_>>()
            });
            candidates.extend(versions.into_iter().rev());
        }
        #[cfg(windows)]
        candidates.push(home.join("AppData/Roaming/npm").join(kind.binary_name()));
    }
    for dir in [
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/usr/bin",
        "/snap/bin",
    ] {
        candidates.push(Path::new(dir).join(kind.binary_name()));
    }
    if matches!(kind, Kind::Cursor | Kind::Pi) {
        let alias = if kind == Kind::Cursor {
            "agent"
        } else {
            "pi-coding-agent"
        };
        let paths: Vec<_> = candidates
            .iter()
            .filter_map(|p| p.parent().map(|dir| dir.join(alias)))
            .collect();
        candidates.extend(paths);
    }
    candidates.into_iter().find_map(|p| {
        #[cfg(windows)]
        for ext in ["exe", "cmd", "bat", "com"] {
            let candidate = p.with_extension(ext);
            if executable(&candidate) && discovery::matches(kind, &candidate) {
                return Some(candidate);
            }
        }
        (executable(&p) && discovery::matches(kind, &p)).then_some(p)
    })
}
fn executable(path: &Path) -> bool {
    let Ok(meta) = path.metadata() else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

/// On resume, Claude Code replays a background-task notification from the
/// earlier session and answers it with an empty result before the real turn.
fn claude_turn_result(value: &Value) -> bool {
    value["type"] == "result"
        && !(value["origin"]["kind"] == "task-notification" && value["num_turns"] == 0)
}

fn write_json(out: &mut impl Write, value: Value) -> Result<(), String> {
    let mut frame = serde_json::to_vec(&value).map_err(|e| e.to_string())?;
    frame.push(b'\n');
    out.write_all(&frame)
        .and_then(|_| out.flush())
        .map_err(|e| e.to_string())
}

fn write_initial_prompt(out: &mut impl Write, frame: Value) -> Result<(), String> {
    let trace = TurnTrace::current();
    if let Some(trace) = &trace {
        trace.record(Phase::PromptWriteStart);
    }
    let result = write_json(out, frame);
    if let Some(trace) = trace {
        trace.record(if result.is_ok() {
            Phase::PromptWritten
        } else {
            Phase::PromptWriteFailed
        });
    }
    result
}

fn codex_frame_turn(frame: &Value) -> Option<&str> {
    frame["params"]["turnId"]
        .as_str()
        .or_else(|| frame["params"]["turn"]["id"].as_str())
}

/// State machine is deliberately testable without spawning a provider.
struct Protocol {
    initialized: bool,
    compact: bool,
    command_probe: bool,
    compact_confirmed: bool,
    active_turn: Option<String>,
    previous_turn: Option<String>,
    send_tracker: Option<Arc<dyn SendTracker>>,
    initial_send: Option<SendingAttempt>,
    codex_prompt_sent: bool,
    codex_turn_accepted: Option<String>,
    interrupt_id: Option<String>,
    claude_prompt_sent: bool,
    claude_result_seen: bool,
    claude_goal: Option<goal::TranscriptCursor>,
    /// Steers written to stdin that the CLI has not replayed back yet. It takes
    /// one at the next tool boundary, or else runs it after the current request
    /// with a result of its own, so a result does not end the turn while any wait.
    claude_unstarted_steers: std::collections::HashSet<String>,
    claude_usage_limit: Option<crate::usage::Limit>,
    /// The deadline for a queued prompt to start after the previous result.
    claude_resume_at: Option<Instant>,
    /// Time for the CLI to start a continuation after a terminal task event.
    claude_task_wake_at: Option<Instant>,
    /// Keep reading for follow-up output after shells end or inventory shrinks.
    claude_drain_at: Option<Instant>,
    claude_turn_activity: TurnActivity,
    follow_up_ready: bool,
    steering: HashMap<String, follow_up::PendingSteer>,
    request: Request,
    emitted: HashMap<String, String>,
    claude_message: usize,
    claude_stream_usage: Option<crate::context::ClaudeMessageUsage>,
    /// Suppress summary-request usage even when the boundary has no post-token count.
    claude_after_boundary: bool,
    begun: bool,
    done: bool,
    tools: HashMap<String, ToolCall>,
    active_compaction: Option<String>,
    activities: tasks::Activities,
    /// Streaming tool id and its partial input JSON, by content block index.
    claude_tools: HashMap<u64, (String, String)>,
    text_key: Option<String>,
    approvals: HashMap<String, (Value, String, Value)>,
    metrics: TurnMetrics,
    usage_total: u64,
    acp: acp::State,
    pi: pi::State,
    probe: bool,
    catalog_result: Option<Value>,
    questions: HashMap<String, (Value, String, Value, crate::agent::Question)>,
    question_order: std::collections::VecDeque<String>,
    visible_question: Option<String>,
    async_question_items: std::collections::HashSet<String>,
    async_answers: HashMap<String, (Value, String, Value, crate::agent::Question)>,
    /// The Settings → Agents arguments and environment this process was started with, so
    /// a settings edit during a turn cannot park it under the new configuration's key.
    launch: crate::launch_args::Launch,
}
impl Protocol {
    fn new(request: Request) -> Self {
        Self {
            request,
            initialized: false,
            compact: false,
            command_probe: false,
            compact_confirmed: false,
            active_turn: None,
            previous_turn: None,
            send_tracker: None,
            initial_send: None,
            codex_prompt_sent: false,
            codex_turn_accepted: None,
            interrupt_id: None,
            claude_prompt_sent: false,
            claude_result_seen: false,
            claude_goal: None,
            claude_unstarted_steers: Default::default(),
            claude_usage_limit: None,
            claude_resume_at: None,
            claude_task_wake_at: None,
            claude_drain_at: None,
            claude_turn_activity: TurnActivity::Running,
            follow_up_ready: false,
            steering: HashMap::new(),
            emitted: HashMap::new(),
            claude_message: 0,
            claude_stream_usage: None,
            claude_after_boundary: false,
            begun: false,
            done: false,
            tools: HashMap::new(),
            active_compaction: None,
            activities: tasks::Activities::default(),
            claude_tools: HashMap::new(),
            text_key: None,
            approvals: HashMap::new(),
            metrics: TurnMetrics::default(),
            usage_total: 0,
            acp: Default::default(),
            pi: Default::default(),
            probe: false,
            catalog_result: None,
            questions: HashMap::new(),
            question_order: Default::default(),
            visible_question: None,
            async_question_items: Default::default(),
            async_answers: HashMap::new(),
            launch: Default::default(),
        }
    }
    fn text(&mut self, key: &str, text: &str, snapshot: bool, events: &mut Vec<Event>) {
        let already = self.emitted.entry(key.to_owned()).or_default();
        let text = if snapshot {
            snapshot_remainder(already, text)
        } else {
            text
        };
        if text.is_empty() {
            return;
        }
        already.push_str(text);
        let text = text.to_owned();
        if self.text_key.as_deref() != Some(key) {
            events.push(Event::BeginAssistant);
            self.begun = true;
            self.text_key = Some(key.to_owned());
        }
        events.push(Event::Text(text));
    }
    /// Assistant snapshots can arrive before the final delta or after message_stop.
    /// Keep the main request's counters until the next request or compaction.
    fn claude_context_used(&mut self, frame: &Value) -> Option<u64> {
        if !frame["parent_tool_use_id"].is_null() {
            return None;
        }
        let message = match frame["type"].as_str()? {
            "system" if frame["subtype"] == "compact_boundary" => {
                self.claude_stream_usage = None;
                self.claude_after_boundary = true;
                return frame["compact_metadata"]["post_tokens"].as_u64();
            }
            "assistant" if frame["message"]["model"] != "<synthetic>" => {
                self.claude_after_boundary = false;
                &frame["message"]
            }
            "stream_event" => {
                let event = &frame["event"];
                match event["type"].as_str()? {
                    "message_start" => {
                        self.claude_after_boundary = false;
                        let message = &event["message"];
                        self.claude_stream_usage
                            .get_or_insert_with(Default::default)
                            .start_message(message["id"].as_str());
                        message
                    }
                    "message_delta" => event,
                    _ => return None,
                }
            }
            _ => return None,
        };
        if let Some(id) = message["id"].as_str() {
            self.claude_stream_usage
                .get_or_insert_with(Default::default)
                .select_message(id);
        }
        let usage = &message["usage"];
        match &mut self.claude_stream_usage {
            Some(stream) => stream.observe(usage),
            None => crate::context::ClaudeMessageUsage::default().observe(usage),
        }
    }
    fn frame(&mut self, v: Value, stdin: &mut impl Write) -> Result<Vec<Event>, String> {
        let mut events = self.frame_inner(v, stdin)?;
        if self.request.kind == Kind::Claude {
            self.sync_claude_result(&mut events);
        }
        Ok(events)
    }

    /// Output can arrive before turn/start finishes. Treat its ID as a
    /// candidate until the response to our request corroborates it.
    fn codex_reply_candidate<'a>(&self, frame: &'a Value) -> Option<&'a str> {
        let turn = codex_frame_turn(frame)?;
        let candidate = self
            .codex_turn_accepted
            .as_deref()
            .or(self.active_turn.as_deref());
        (self.codex_prompt_sent
            && candidate == Some(turn)
            && self.previous_turn.as_deref() != Some(turn)
            && frame["params"]["threadId"]
                .as_str()
                .is_none_or(|thread| self.request.provider_id.as_deref() == Some(thread)))
        .then_some(turn)
    }

    fn frame_inner(&mut self, v: Value, stdin: &mut impl Write) -> Result<Vec<Event>, String> {
        if self.request.kind == Kind::Codex {
            // Codex requests its clock before thread/start may have replied.
            if v["method"] == "currentTime/read" && v.get("id").is_some() {
                write_json(
                    stdin,
                    json!({"id":v["id"],"result":{"currentTimeAt":crate::time::now_ms()/1000}}),
                )?;
                return Ok(Vec::new());
            }
            let turn = codex_frame_turn(&v);
            if turn.is_some() && turn == self.previous_turn.as_deref() {
                return Ok(Vec::new());
            }
            if let Some(id) = v["id"].as_str() {
                if let Some((wire, kind, request, question)) = self.async_answers.remove(id) {
                    if let Some(error) = v.get("error").filter(|e| !e.is_null()) {
                        let message = codex_error(error, "Could not send your answer to Codex");
                        self.questions
                            .insert(question.id.clone(), (wire, kind, request, question.clone()));
                        self.visible_question = Some(question.id.clone());
                        return Ok(vec![Event::Status(message), Event::Question(question)]);
                    }
                    return Ok(vec![Event::QuestionResolved(question.id)]);
                }
                if id.starts_with("native-answer-") || id.starts_with("native-interrupt-") {
                    return Ok(Vec::new());
                }
            }
            let method = v["method"].as_str().unwrap_or("");
            if self.previous_turn.is_some()
                && self.active_turn.is_none()
                && method != "turn/started"
                && (method.starts_with("item/") || method.starts_with("turn/") || method == "error")
            {
                return Ok(Vec::new());
            }
        }
        let mut activity_events = Vec::new();
        if self.request.kind == Kind::Claude {
            if v["type"] == "control_cancel_request" {
                let id = v["request_id"].to_string();
                let mut events = Vec::new();
                if self.approvals.remove(&id).is_some() {
                    events.push(Event::ApprovalResolved(id.clone()));
                }
                if self.questions.remove(&id).is_some() {
                    if self.visible_question.as_deref() == Some(id.as_str()) {
                        self.visible_question = None;
                    }
                    events.push(Event::QuestionResolved(id));
                    events.extend(self.show_next_question());
                }
                return Ok(events);
            }
            if v["type"] == "control_response"
                || (v["type"] == "system"
                    && matches!(v["subtype"].as_str(), Some("init" | "initialized")))
            {
                self.claude_prompt(stdin)?;
            }
            let replay = v["type"] == "user" && v["isReplay"] == true;
            if replay
                && v["parent_tool_use_id"].is_null()
                && self
                    .initial_send
                    .as_ref()
                    .is_some_and(|attempt| v["uuid"].as_str() == Some(attempt.id.as_str()))
            {
                self.settle_initial_send(SendOutcome::Delivered);
            }
            let steer_started = replay
                && v["parent_tool_use_id"].is_null()
                && v["uuid"]
                    .as_str()
                    .is_some_and(|uuid| self.claude_unstarted_steers.remove(uuid));
            if steer_started {
                if let Some(event) = v["uuid"]
                    .as_str()
                    .and_then(|uuid| self.claude_steer_replay(uuid))
                {
                    activity_events.push(event);
                }
            }
            let starts_message = v["parent_tool_use_id"].is_null()
                && (steer_started
                    || (v["type"] == "assistant" && v["message"]["model"] != "<synthetic>")
                    || (v["type"] == "stream_event" && v["event"]["type"] == "message_start")
                    || (v["type"] == "control_request"
                        && v["request"]["subtype"] == "can_use_tool")
                    || (v["origin"]["kind"] == "task-notification" && claude_turn_result(&v)));
            if starts_message && self.claude_result_seen {
                self.claude_result_seen = false;
                self.claude_resume_at = None;
                self.claude_task_wake_at = None;
                self.claude_drain_at = None;
                self.text_key = None;
                self.begun = false;
                self.emitted.clear();
                self.set_claude_turn_activity(TurnActivity::Running, &mut activity_events);
            }
            if replay {
                return Ok(activity_events);
            }
        }
        if self.activity(&v, &mut activity_events) {
            return Ok(activity_events);
        }
        if let Some(events) = self.steer_response(&v) {
            return Ok(events);
        }
        if self.request.kind == Kind::Codex
            && matches!(
                v["method"].as_str(),
                Some("item/started" | "item/completed")
            )
            && v["params"]["item"]["type"] == "userMessage"
        {
            return Ok(self
                .codex_steer_echo(&v["params"], &v["params"]["item"])
                .into_iter()
                .collect());
        }
        let mut started_turn = None;
        if self.request.kind == Kind::Codex {
            if v["id"] == 2 {
                if let Some(id) = v["result"]["thread"]["id"].as_str() {
                    if self.send_tracker.is_some()
                        && self
                            .request
                            .provider_id
                            .as_deref()
                            .is_some_and(|saved| saved != id)
                    {
                        return Err("Codex did not resume the saved thread.".into());
                    }
                    self.request.provider_id = Some(id.into());
                }
            }
            if v["method"] == "turn/started" || v["id"] == 3 {
                let turn = if v["id"] == 3 {
                    &v["result"]["turn"]
                } else {
                    &v["params"]["turn"]
                };
                if let Some(id) = turn["id"].as_str() {
                    // Only the successful reply to our turn/start request is
                    // delivery evidence. A notification can arrive from a
                    // different turn while this request is waiting.
                    if v["id"] == 3
                        && self.codex_prompt_sent
                        && self.codex_turn_accepted.is_none()
                        && self.previous_turn.as_deref() != Some(id)
                        && v["error"].is_null()
                    {
                        self.codex_turn_accepted = Some(id.to_owned());
                        if let Some(trace) = TurnTrace::current() {
                            trace.record(Phase::CodexTurnAccepted);
                        }
                        self.settle_initial_send(SendOutcome::Delivered);
                    }
                    if self.active_turn.as_deref() != Some(id) {
                        started_turn = Some(id.to_owned());
                    }
                    self.active_turn = Some(id.into());
                }
            }
        }
        if (self.request.kind == Kind::Claude && v["type"] == "system" && v["subtype"] == "init")
            || (matches!(self.request.kind, Kind::Pi | Kind::Omp) && v["type"] == "agent_start")
        {
            self.follow_up_ready = true;
        }
        let mut events = activity_events;
        if let Some(id) = started_turn {
            events.push(Event::TurnId(id));
        }
        if self.request.kind == Kind::Claude && v["type"] == "system" {
            if v["status"] == "compacting" {
                self.compaction(None, ToolState::Running, &mut events);
            } else if v["subtype"]
                .as_str()
                .is_some_and(|subtype| subtype.starts_with("compact"))
            {
                self.compaction(None, ToolState::Completed, &mut events);
            }
        }
        if let Some(commands) = self.command_updates(&v) {
            events.push(Event::Commands(commands));
        }
        if self.request.kind == Kind::Codex {
            self.codex_async_questions(&v, &mut events, stdin)?;
        }
        if self.compact
            && self.request.kind == Kind::Claude
            && v["type"] == "system"
            && v["subtype"]
                .as_str()
                .is_some_and(|s| s.starts_with("compact"))
        {
            self.compact_confirmed = true;
        }
        match self.request.kind {
            Kind::Codex => {
                if let Some(error) = v.get("error").filter(|e| !e.is_null()) {
                    let message = codex_error(error, "RPC request failed");
                    if v["id"] == 3 && delivery::rpc_rejected(error) {
                        self.settle_initial_send(SendOutcome::Rejected);
                    }
                    if v["id"] == 2
                        && self.request.provider_id.is_some()
                        && lifecycle::recoverable_codex_resume(&message)
                    {
                        if self.request.settings.mono.is_some() {
                            return Err("The saved Mono Codex context could not be resumed. Retry to keep its saved context.".into());
                        }
                        if self.send_tracker.is_some() {
                            return Err("The saved Codex thread could not be resumed. Retry to keep this conversation's context.".into());
                        }
                        self.request.provider_id = None;
                        return self.frame(json!({"id":1,"result":{}}), stdin);
                    }
                    return Err(message);
                }
                match v["id"].as_u64() {
                    Some(1) if v.get("result").is_some() => {
                        if !self.initialized {
                            write_json(stdin, json!({"method":"initialized"}))?;
                            self.initialized = true;
                        }
                        let mut params = json!({"cwd":self.request.cwd,
                            "developerInstructions":format!("You are the coding agent in Monoptah. Use the available tools to inspect and work in the supplied cwd. Do not ask the user to paste files or git output you can inspect yourself. Respect the selected access policy and request approval when required. {}", if self.request.settings.plan { "This is a planning turn: inspect and propose a plan without changing files." } else { "" })});
                        if let Some((policy, sandbox, sandbox_policy, reviewer)) =
                            self.codex_access()
                        {
                            params["approvalPolicy"] = policy;
                            params["sandbox"] = sandbox.into();
                            params["sandboxPolicy"] = sandbox_policy;
                            params["approvalsReviewer"] = reviewer.into();
                        }
                        if let Some(instructions) = crate::visual_bridge::instructions(
                            &self.request.settings.environment,
                            false,
                        ) {
                            params["developerInstructions"] = format!(
                                "{}\n\n{instructions}",
                                params["developerInstructions"].as_str().unwrap_or_default()
                            )
                            .into();
                        }
                        if let Some(mono) = self
                            .request
                            .settings
                            .mono
                            .as_ref()
                            .filter(|_| !self.request.settings.text_only)
                        {
                            params["developerInstructions"] = format!(
                                "{}\n\n{}",
                                params["developerInstructions"].as_str().unwrap_or_default(),
                                crate::mono::instructions(&mono.mono, &mono.executable)
                            )
                            .into();
                        }
                        if self.request.settings.text_only {
                            params["ephemeral"] = true.into();
                            params["developerInstructions"] = "Answer the supplied text request directly. Do not call tools or inspect the workspace.".into();
                        }
                        if let Some(model) = &self.request.model {
                            params["model"] = model.clone().into();
                        }
                        if let Some(tier) = self
                            .request
                            .settings
                            .service_tier
                            .as_deref()
                            .filter(|tier| *tier != "default")
                        {
                            params["serviceTier"] = tier.into();
                        }
                        let method = if let Some(id) = &self.request.provider_id {
                            params["threadId"] = id.clone().into();
                            // The app already owns its transcript. Resume the
                            // provider context without serializing its history.
                            params["excludeTurns"] = true.into();
                            "thread/resume"
                        } else {
                            "thread/start"
                        };
                        if let Some(trace) = TurnTrace::current() {
                            trace.record(Phase::CodexThreadRequest {
                                resume: method == "thread/resume",
                            });
                        }
                        write_json(stdin, json!({"id":2,"method":method,"params":params}))?;
                    }
                    Some(2) if v.get("result").is_some() => {
                        let id = v["result"]["thread"]["id"]
                            .as_str()
                            .ok_or("Codex returned no thread id")?;
                        if let Some(trace) = TurnTrace::current() {
                            trace.record(Phase::CodexThreadReady);
                        }
                        events.push(Event::SessionId(id.into()));
                        if let Some(model) = v["result"]["model"].as_str() {
                            events.push(Event::Model(model.into()));
                        }
                        if self.compact {
                            write_json(
                                stdin,
                                json!({"id":3,"method":"thread/compact/start","params":{"threadId":id}}),
                            )?;
                            return Ok(events);
                        }
                        let mut params = json!({"threadId":id,"input":self.request.codex_input()});
                        if let Some((policy, _, sandbox, reviewer)) = self.codex_access() {
                            params["approvalPolicy"] = policy;
                            params["sandboxPolicy"] = sandbox;
                            params["approvalsReviewer"] = reviewer.into();
                        }
                        if let Some(effort) = &self.request.settings.effort {
                            params["effort"] = effort.clone().into();
                        }
                        if self.request.settings.fast {
                            params["serviceTier"] = "fast".into();
                        }
                        if let Some(tier) = self
                            .request
                            .settings
                            .service_tier
                            .as_deref()
                            .filter(|tier| *tier != "default")
                        {
                            params["serviceTier"] = tier.into();
                        }
                        if self.request.settings.plan {
                            params["sandboxPolicy"] = json!({"type":"readOnly"});
                            if self.request.settings.operator
                                || self.request.settings.operator_enabled
                                || self.request.settings.orchestrator
                            {
                                params["sandboxPolicy"]["networkAccess"] = true.into();
                            }
                            params["approvalPolicy"] = "never".into();
                        }
                        if let Some(model) = self
                            .request
                            .model
                            .as_deref()
                            .or_else(|| v["result"]["model"].as_str())
                        {
                            params["collaborationMode"] = json!({"mode": if self.request.settings.plan { "plan" } else { "default" }, "settings":{"model":model,"reasoning_effort":self.request.settings.effort,"developer_instructions":null}});
                        }
                        if let Some(model) = &self.request.model {
                            params["model"] = model.clone().into();
                        }
                        self.write_tracked_prompt(
                            stdin,
                            json!({"id":3,"method":"turn/start","params":params}),
                        )?;
                        self.codex_prompt_sent = true;
                    }
                    _ => {}
                }
                let p = &v["params"];
                match v["method"].as_str().unwrap_or("") {
                    "thread/tokenUsage/updated" => {
                        let usage = &p["tokenUsage"];
                        events.push(Event::Context {
                            used: usage["last"]["totalTokens"].as_u64(),
                            window: usage["modelContextWindow"].as_u64().filter(|w| *w > 0),
                        });
                        let total = usage["total"]["totalTokens"].as_u64().unwrap_or(0);
                        if usage["last"].is_object() && (total == 0 || total != self.usage_total) {
                            self.usage_total = total;
                            let last = &usage["last"];
                            self.metrics.input_tokens += last["inputTokens"].as_u64().unwrap_or(0);
                            self.metrics.output_tokens +=
                                last["outputTokens"].as_u64().unwrap_or(0);
                            self.metrics.cache_read_tokens +=
                                last["cachedInputTokens"].as_u64().unwrap_or(0);
                            self.metrics.cache_write_tokens +=
                                last["cacheWriteInputTokens"].as_u64().unwrap_or(0);
                            if (last.get("cachedInputTokens").is_some()
                                || last.get("cacheWriteInputTokens").is_some())
                                && self.metrics.input_tokens > 0
                            {
                                self.metrics.cache_hit_percent = Some(
                                    self.metrics.cache_read_tokens as f64
                                        / (self.metrics.input_tokens
                                            + self.metrics.cache_write_tokens)
                                            as f64
                                        * 100.,
                                );
                            }
                            if self.metrics.reported() {
                                events.push(Event::Metrics(self.metrics));
                            }
                        }
                    }
                    "item/agentMessage/delta" => {
                        self.text(
                            p["itemId"].as_str().unwrap_or("assistant"),
                            p["delta"].as_str().unwrap_or(""),
                            false,
                            &mut events,
                        );
                    }
                    "item/completed" if p["item"]["type"] == "agentMessage" => {
                        self.text(
                            p["item"]["id"].as_str().unwrap_or("assistant"),
                            p["item"]["text"].as_str().unwrap_or(""),
                            true,
                            &mut events,
                        );
                    }
                    "item/started" if p["item"]["type"] == "agentMessage" => {}
                    "item/reasoning/summaryTextDelta" | "item/reasoning/textDelta" => {
                        events.push(Event::Reasoning(p["delta"].as_str().unwrap_or("").into()));
                        events.push(Event::Status("Thinking…".into()));
                    }
                    "item/started" | "item/completed" => {
                        self.codex_tool(&p["item"], v["method"] == "item/completed", &mut events)
                    }
                    "thread/compacted" if self.active_compaction.is_some() => {
                        self.compaction(None, ToolState::Completed, &mut events);
                    }
                    "item/commandExecution/outputDelta" => {
                        let id = p["itemId"].as_str().unwrap_or("");
                        let tool = self
                            .tools
                            .entry(id.into())
                            .or_insert_with(|| ToolCall::new(id, "commandExecution"));
                        tool.append_output(p["delta"].as_str().unwrap_or(""));
                        events.push(Event::Tool(tool.clone()));
                    }
                    "turn/completed" | "turn/aborted" => {
                        self.done = true;
                        let status = p["turn"]["status"].as_str().unwrap_or("completed");
                        if status == "failed" {
                            return Err(codex_error(&p["turn"]["error"], "Codex turn failed"));
                        }
                        let interrupted =
                            matches!(status, "interrupted" | "cancelled" | "canceled")
                                || v["method"] == "turn/aborted";
                        for item in p["turn"]["items"].as_array().into_iter().flatten() {
                            if interrupted && item["type"] == "contextCompaction" {
                                // An aborted turn can include its unfinished
                                // compaction item in the final snapshot.
                                continue;
                            }
                            self.codex_tool(item, true, &mut events);
                        }
                        if interrupted {
                            for tool in self
                                .tools
                                .values_mut()
                                .filter(|tool| tool.state == ToolState::Running)
                            {
                                tool.state = ToolState::Cancelled;
                                events.push(Event::Tool(tool.clone()));
                            }
                        }
                        events.push(Event::Done);
                    }
                    "error" if p["willRetry"] != true => {
                        return Err(codex_error(&p["error"], "Codex stream error"));
                    }
                    "error" => {
                        events.push(Event::Status(codex_error(
                            &p["error"],
                            "Codex is reconnecting…",
                        )));
                    }
                    "mcpServer/elicitation/request" => {
                        self.codex_elicitation(v["id"].clone(), p.clone(), &mut events, stdin)?
                    }
                    "item/tool/requestUserInput" => {
                        self.question(v["id"].clone(), "codex", p.clone(), &mut events, stdin)?
                    }
                    method
                        if v.get("id").is_some()
                            && (method.ends_with("/requestApproval")
                                || matches!(
                                    method,
                                    "execCommandApproval" | "applyPatchApproval"
                                )) =>
                    {
                        let detail = p["command"]
                            .as_str()
                            .or(p["reason"].as_str())
                            .map(str::to_owned)
                            .unwrap_or_default();
                        self.approval(
                            v["id"].clone(),
                            method,
                            p.clone(),
                            detail,
                            stdin,
                            &mut events,
                        )?;
                    }
                    method if v.get("id").is_some() && !method.is_empty() => {
                        // No approval UX in this gate: resolve every server request promptly.
                        write_json(
                            stdin,
                            json!({"id":v["id"],"error":{"code":-32601,"message":format!("Unsupported method: {method}")}}),
                        )?;
                        events.push(Event::Status(format!(
                            "Unsupported Codex request: {method}"
                        )));
                    }
                    _ => {}
                }
            }
            Kind::Claude => {
                if let Some(id) = v["session_id"].as_str() {
                    events.push(Event::SessionId(id.into()));
                }
                if let Some(model) = v["model"].as_str().filter(|_| v["type"] == "system") {
                    events.push(Event::Model(model.into()));
                }
                if let Some(used) = self.claude_context_used(&v) {
                    events.push(Event::Context {
                        used: Some(used),
                        window: None,
                    });
                }
                match v["type"].as_str().unwrap_or("") {
                    "rate_limit_event" if v["parent_tool_use_id"].is_null() => {
                        self.claude_usage_limit =
                            crate::usage::Limit::from_claude_info(&v["rate_limit_info"]);
                    }
                    "control_response" if v["response"]["request_id"] == "native-init" => {
                        self.claude_prompt(stdin)?;
                    }
                    "stream_event" => {
                        let e = &v["event"];
                        if e["type"] == "message_start" {
                            self.claude_message += 1;
                            self.claude_tools.clear();
                        }
                        if e["type"] == "content_block_start"
                            && e["content_block"]["type"] == "tool_use"
                        {
                            let block = &e["content_block"];
                            let id = block["id"].as_str().unwrap_or("");
                            let tool = ToolCall::new(id, block["name"].as_str().unwrap_or("Tool"));
                            self.claude_tools.insert(
                                e["index"].as_u64().unwrap_or(0),
                                (id.into(), String::new()),
                            );
                            self.tools.insert(id.into(), tool.clone());
                            events.push(Event::Tool(tool));
                        }
                        if e["type"] == "content_block_delta"
                            && e["delta"]["type"] == "input_json_delta"
                        {
                            // Like the desktop adapter, keep the last input that
                            // parses; a half-streamed object is not shown.
                            if let Some((id, partial)) =
                                self.claude_tools.get_mut(&e["index"].as_u64().unwrap_or(0))
                            {
                                partial.push_str(e["delta"]["partial_json"].as_str().unwrap_or(""));
                                let parsed = serde_json::from_str::<Value>(partial)
                                    .is_ok_and(|value| value.is_object());
                                if let Some(tool) =
                                    self.tools.get_mut(id.as_str()).filter(|_| parsed)
                                {
                                    tool.input = partial.clone();
                                    events.push(Event::Tool(tool.clone()));
                                }
                            }
                        }
                        if e["type"] == "content_block_delta"
                            && e["delta"]["type"] == "thinking_delta"
                        {
                            events.push(Event::Reasoning(
                                e["delta"]["thinking"].as_str().unwrap_or("").into(),
                            ));
                        }
                        if e["type"] == "content_block_delta" && e["delta"]["type"] == "text_delta"
                        {
                            self.text(
                                &self.claude_message.to_string(),
                                e["delta"]["text"].as_str().unwrap_or(""),
                                false,
                                &mut events,
                            );
                        }
                    }
                    "assistant" => {
                        if let Some(error) = v["error"].as_str() {
                            return Err(self.claude_error(error, &v));
                        }
                        for block in v["message"]["content"].as_array().into_iter().flatten() {
                            if block["type"] == "tool_use" {
                                let id = block["id"].as_str().unwrap_or("");
                                let tool = self.tools.entry(id.into()).or_insert_with(|| {
                                    ToolCall::new(id, block["name"].as_str().unwrap_or("Tool"))
                                });
                                tool.input = serde_json::to_string_pretty(&block["input"])
                                    .unwrap_or_default();
                                tool.refresh_agent_input();
                                events.push(Event::Tool(tool.clone()));
                            }
                        }
                        let text = v["message"]["content"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter(|b| b["type"] == "text")
                            .filter_map(|b| b["text"].as_str())
                            .collect::<String>();
                        // The CLI's own goal notices arrive as synthetic
                        // assistant rows; they are state, not conversation.
                        if v["message"]["model"] == "<synthetic>" {
                            if let Some(notice) = goal::goal_notice(&text) {
                                if v["parent_tool_use_id"].is_null() {
                                    if let Some(cursor) = &mut self.claude_goal {
                                        cursor.observe_notice(&notice);
                                    }
                                }
                                events.push(Event::Goal(notice));
                                return Ok(events);
                            }
                        }
                        self.text(&self.claude_message.to_string(), &text, true, &mut events);
                    }
                    "user" => {
                        for block in v["message"]["content"].as_array().into_iter().flatten() {
                            if block["type"] == "tool_result" {
                                // A background Agent's launch receipt is not its final report.
                                if block["is_error"] != true
                                    && block["tool_use_id"].as_str().is_some_and(|id| {
                                        self.activities.background_calls.contains(id)
                                    })
                                {
                                    continue;
                                }
                                if let Some(tool) = block["tool_use_id"]
                                    .as_str()
                                    .and_then(|id| self.tools.get_mut(id))
                                {
                                    tool.output = block["content"]
                                        .as_str()
                                        .map(str::to_owned)
                                        .unwrap_or_else(|| {
                                            block["content"]
                                                .as_array()
                                                .into_iter()
                                                .flatten()
                                                .filter_map(|b| b["text"].as_str())
                                                .collect::<Vec<_>>()
                                                .join("\n")
                                        });
                                    tool.bound_output();
                                    tool.state = if block["is_error"] == true {
                                        ToolState::Failed
                                    } else {
                                        ToolState::Completed
                                    };
                                    events.push(Event::Tool(tool.clone()));
                                }
                            }
                        }
                    }
                    "result" if claude_turn_result(&v) => {
                        if self.compact && !self.compact_confirmed && v["is_error"] != true {
                            return Err("Claude Code did not confirm context compaction".into());
                        }
                        let usage = &v["usage"];
                        let input = usage["input_tokens"].as_u64().unwrap_or(0);
                        let output = usage["output_tokens"].as_u64().unwrap_or(0);
                        let read = usage["cache_read_input_tokens"].as_u64().unwrap_or(0);
                        let write = usage["cache_creation_input_tokens"].as_u64().unwrap_or(0);
                        let metrics = TurnMetrics {
                            input_tokens: input,
                            output_tokens: output,
                            cache_read_tokens: read,
                            cache_write_tokens: write,
                            cache_hit_percent: ((usage.get("cache_read_input_tokens").is_some()
                                || usage.get("cache_creation_input_tokens").is_some())
                                && input + read + write > 0)
                                .then(|| read as f64 / (input + read + write) as f64 * 100.),
                        };
                        if metrics.reported() {
                            events.push(Event::Metrics(metrics));
                        }
                        // Result totals sum every request in the turn. Without a
                        // last iteration, keep the latest assistant reading.
                        let used = if std::mem::take(&mut self.claude_after_boundary) {
                            None
                        } else {
                            usage["iterations"]
                                .as_array()
                                .and_then(|iterations| iterations.last())
                                .and_then(crate::context::claude_used)
                        };
                        let window = v["modelUsage"]
                            .as_object()
                            .into_iter()
                            .flat_map(|models| models.values())
                            .filter_map(|model| model["contextWindow"].as_u64())
                            .filter(|w| *w > 0)
                            .max();
                        if used.is_some() || window.is_some() {
                            events.push(Event::Context { used, window });
                        }
                        if v["is_error"] == true {
                            let error = v["result"]
                                .as_str()
                                .map(str::to_owned)
                                .unwrap_or_else(|| v["errors"].to_string());
                            return Err(self.claude_error(&error, &v));
                        }
                        // Some versions omit partial/assistant frames in simple turns.
                        if !self.begun {
                            self.text(
                                &self.claude_message.to_string(),
                                v["result"].as_str().unwrap_or(""),
                                true,
                                &mut events,
                            );
                        }
                        if v["subtype"] == "success" {
                            if let (Some(cursor), Some(session)) =
                                (&mut self.claude_goal, v["session_id"].as_str())
                            {
                                if let Some(notice) = cursor.completion(session) {
                                    events.push(Event::Goal(notice));
                                }
                            }
                        }
                        self.claude_result_seen = true;
                        // The queued prompt's run starts right after this result. The
                        // deadline only guards against a steer the CLI never picks up.
                        if !self.claude_unstarted_steers.is_empty() {
                            self.claude_resume_at =
                                Some(Instant::now() + CLAUDE_CONTINUATION_GRACE);
                        }
                    }
                    // A limit reported for the replay must not carry over to the real turn.
                    "result" => self.claude_usage_limit = None,
                    // A failed hook is otherwise invisible: the CLI reports it
                    // only on this frame, with everything the UI needs.
                    "system" if v["subtype"] == "hook_response" && v["outcome"] != "success" => {
                        let name = v["hook_name"].as_str().unwrap_or("hook");
                        let outcome = v["outcome"].as_str().unwrap_or("failed");
                        let exit = v["exit_code"].as_i64().unwrap_or_default();
                        let mut detail = ["stderr", "stdout", "output"]
                            .iter()
                            .filter_map(|field| v[field].as_str())
                            .map(str::trim)
                            .find(|text| !text.is_empty())
                            .unwrap_or("")
                            .to_owned();
                        crate::tool::tasks::bound(&mut detail, 2000);
                        let head = if outcome == "error" {
                            format!("{name} hook failed (exit code {exit})")
                        } else {
                            format!("{name} hook {outcome} (exit code {exit})")
                        };
                        let text = if detail.is_empty() {
                            head
                        } else {
                            format!("{head}\n{detail}")
                        };
                        events.push(Event::Interjection {
                            text,
                            custom_type: "hook".into(),
                            severity: Some("concern".into()),
                        });
                    }
                    "control_request" => {
                        let request = &v["request"];
                        if request["subtype"] == "can_use_tool" {
                            if request["tool_name"] == "AskUserQuestion" {
                                self.question(
                                    v["request_id"].clone(),
                                    "claude",
                                    request.clone(),
                                    &mut events,
                                    stdin,
                                )?;
                                return Ok(events);
                            }
                            let detail =
                                serde_json::to_string_pretty(&request["input"]).unwrap_or_default();
                            self.approval(
                                v["request_id"].clone(),
                                "claude",
                                request.clone(),
                                detail,
                                stdin,
                                &mut events,
                            )?;
                        } else {
                            write_json(
                                stdin,
                                json!({"type":"control_response","response":{"subtype":"error","request_id":v["request_id"],"error":"Unsupported host request"}}),
                            )?;
                        }
                    }
                    _ => {}
                }
            }
            kind if kind.is_pi() => events.extend(self.pi_frame(v, stdin)?),
            _ => events.extend(self.acp_frame(v, stdin)?),
        }
        Ok(events)
    }
    fn approval(
        &mut self,
        wire: Value,
        kind: &str,
        request: Value,
        detail: String,
        stdin: &mut impl Write,
        events: &mut Vec<Event>,
    ) -> Result<(), String> {
        let id = wire.to_string();
        let title = if kind == "claude" {
            format!("Allow {}?", request["tool_name"].as_str().unwrap_or("tool"))
        } else if kind.contains("fileChange") || kind == "applyPatchApproval" {
            "Allow file changes?".into()
        } else if kind.contains("permissions") {
            "Allow additional permissions?".into()
        } else {
            "Allow this command?".into()
        };
        let mut detail =
            if let Some(tool) = request["itemId"].as_str().and_then(|id| self.tools.get(id)) {
                let detail = if detail.is_empty() {
                    tool.summary().1
                } else {
                    detail
                };
                if tool.output.is_empty() {
                    detail
                } else {
                    format!("{detail}\n\n{}", tool.output)
                }
            } else {
                detail
            };
        if detail.is_empty() {
            detail = request
                .get("permissions")
                .and_then(|p| serde_json::to_string_pretty(p).ok())
                .unwrap_or_else(|| "The agent is requesting permission to continue.".into());
        }
        self.approvals
            .insert(id.clone(), (wire, kind.into(), request));
        if self.request.settings.plan || self.request.settings.access == AccessMode::ReadOnly {
            return self.respond(
                Control {
                    id,
                    decision: Decision::Deny,
                },
                stdin,
            );
        }
        let file_change = kind.contains("fileChange") || kind == "applyPatchApproval";
        let permissions = kind.contains("permissions");
        if self.request.settings.access == AccessMode::FullAccess
            || (self.request.kind == Kind::Codex
                && self.request.settings.access == AccessMode::AutoAcceptEdits
                && file_change)
            || (self.request.kind == Kind::Codex
                && permissions
                && matches!(
                    self.request.settings.access,
                    AccessMode::Auto | AccessMode::AutoAcceptEdits
                ))
        {
            return self.respond(
                Control {
                    id,
                    decision: Decision::Allow,
                },
                stdin,
            );
        }
        events.push(Event::Approval(Approval {
            id,
            title,
            detail,
            can_remember: self.request.kind != Kind::Codex && !file_change,
            can_allow_once: true,
            can_deny_with_message: kind == "claude",
        }));
        Ok(())
    }
    fn respond(&mut self, control: Control, stdin: &mut impl Write) -> Result<(), String> {
        if matches!(control.decision, Decision::KeepOpen) {
            if let Some((_, _, _, question)) = self.questions.get_mut(&control.id) {
                question.auto_resolve_at = None;
            }
            return Ok(());
        }
        if let Some((wire, kind, request, mut question)) = self.questions.remove(&control.id) {
            if self.visible_question.as_deref() == Some(control.id.as_str()) {
                self.visible_question = None;
            }
            if kind == "codex-async" {
                if let Decision::Answer(answers) = &control.decision {
                    let text = question
                        .items
                        .iter()
                        .zip(answers)
                        .filter(|(_, a)| !a.is_empty())
                        .map(|(q, a)| format!("{}\n{}", q.prompt, a.join("\n")))
                        .collect::<Vec<_>>()
                        .join("\n\n");
                    if !text.is_empty() && request["turnId"].as_str() == self.active_turn.as_deref()
                    {
                        question.auto_resolve_at = None;
                        let id = format!("native-answer-{}-{}", question.id, crate::time::now_ms());
                        write_json(
                            stdin,
                            json!({"id":id,"method":"turn/steer","params":{"threadId":request["threadId"],"expectedTurnId":request["turnId"],"input":[{"type":"text","text":text}]}}),
                        )?;
                        self.async_answers
                            .insert(id, (wire, kind, request, question));
                    }
                }
                return Ok(());
            }
            return questions::respond(stdin, wire, &kind, &request, &question, control.decision);
        }
        let Some((wire, kind, request)) = self.approvals.remove(&control.id) else {
            return Ok(());
        };
        let allow = matches!(control.decision, Decision::Allow | Decision::Session);
        let session = matches!(control.decision, Decision::Session);
        if kind == "acp" {
            return acp::respond(stdin, wire, &request, control.decision);
        }
        if kind == "codex-mcp" {
            return write_json(
                stdin,
                json!({"id":wire,"result":{"action":if allow {"accept"} else {"decline"},"content":if allow {request["nativeContent"].clone()} else {Value::Null},"_meta":null}}),
            );
        }
        if kind == "pi" {
            return write_json(
                stdin,
                json!({"type":"extension_ui_response","id":wire,"confirmed":allow,"cancelled":!allow}),
            );
        }
        if kind == "claude" {
            let mut response = if allow {
                json!({"behavior":"allow","updatedInput":request["input"]})
            } else {
                let message = control
                    .decision
                    .denial_message()
                    .unwrap_or("Denied by the user");
                json!({"behavior":"deny","message":message})
            };
            if session && allow {
                if let Some(suggestions) = request.get("permission_suggestions") {
                    response["updatedPermissions"] = suggestions.clone();
                }
            }
            write_json(
                stdin,
                json!({"type":"control_response","response":{"subtype":"success","request_id":wire,"response":response}}),
            )
        } else {
            let result = if kind.contains("permissions") {
                json!({"permissions": if allow { request["permissions"].clone() } else { json!({}) }, "scope":if self.request.settings.access == AccessMode::FullAccess { "session" } else { "turn" }})
            } else if kind == "execCommandApproval" || kind == "applyPatchApproval" {
                json!({"decision":if !allow { "denied" } else if session { "approved_for_session" } else { "approved" }})
            } else {
                json!({"decision":if !allow { "decline" } else { "accept" }})
            };
            write_json(stdin, json!({"id":wire,"result":result}))
        }
    }
    fn codex_tool(&mut self, item: &Value, completed: bool, events: &mut Vec<Event>) {
        let name = item["type"].as_str().unwrap_or("");
        if name == "contextCompaction" {
            self.compaction(
                item["id"].as_str(),
                if completed {
                    ToolState::Completed
                } else {
                    ToolState::Running
                },
                events,
            );
            return;
        }
        if !matches!(
            name,
            "commandExecution" | "fileChange" | "mcpToolCall" | "webSearch" | "dynamicToolCall"
        ) {
            return;
        }
        let id = item["id"].as_str().unwrap_or("");
        let tool = self
            .tools
            .entry(id.into())
            .or_insert_with(|| ToolCall::new(id, name));
        tool.name = item["tool"].as_str().unwrap_or(name).to_owned();
        if name == "mcpToolCall" {
            tool.name = format!("{}:{}", item["server"].as_str().unwrap_or("mcp"), tool.name);
        }
        let previous_input = tool.input.clone();
        tool.input = item["command"]
            .as_str()
            .or_else(|| item["query"].as_str())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                serde_json::to_string_pretty(
                    item.get("arguments")
                        .or_else(|| item.get("changes"))
                        .unwrap_or(&Value::Null),
                )
                .unwrap_or_default()
            });
        if name == "commandExecution" {
            // Keep argv and parsed provider metadata intact. Presentation unwraps
            // recognized launchers without changing the recorded execution.
            let previous = serde_json::from_str::<Value>(&previous_input).ok();
            let mut input = previous
                .filter(Value::is_object)
                .unwrap_or_else(|| json!({}));
            for field in [
                "command",
                "commandActions",
                "parsed_cmd",
                "parsedCmd",
                "cwd",
                "exitCode",
                "durationMs",
            ] {
                if let Some(value) = item.get(field) {
                    input[field] = value.clone();
                }
            }
            tool.input = input.to_string();
        }
        if let Some(changes) = item["changes"].as_array().filter(|_| name == "fileChange") {
            tool.input = json!({
                "path": changes.first().and_then(|c| c["path"].as_str()).unwrap_or("Files"),
                "paths": changes.iter().filter_map(|c| c["path"].as_str()).collect::<Vec<_>>(),
            })
            .to_string();
            tool.output = changes
                .iter()
                .map(|c| {
                    format!(
                        "{}\n{}",
                        c["path"].as_str().unwrap_or(""),
                        c["diff"].as_str().unwrap_or("")
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
        }
        if let Some(output) = item["aggregatedOutput"]
            .as_str()
            .or_else(|| item["output"].as_str())
        {
            tool.output = output.to_owned();
        } else if let Some(result) = item.get("result") {
            tool.output = serde_json::to_string_pretty(result).unwrap_or_default();
        }
        tool.bound_output();
        tool.state = match item["status"].as_str().unwrap_or(if completed {
            "completed"
        } else {
            "inProgress"
        }) {
            "completed" => ToolState::Completed,
            "failed" | "declined" => ToolState::Failed,
            "cancelled" | "canceled" | "interrupted" | "aborted" => ToolState::Cancelled,
            _ => ToolState::Running,
        };
        if item["exitCode"].as_i64().is_some_and(|code| code != 0) {
            tool.state = ToolState::Failed;
        }
        events.push(Event::Tool(tool.clone()));
    }
}

/// Stream at bounded memory cost. `emit` implements backpressure and must observe
/// cancellation while waiting for the viewport. Errors are returned after reaping.
pub fn run(
    request: Request,
    cancel: Arc<AtomicBool>,
    emit: impl FnMut(Vec<Event>) -> Result<(), String>,
) -> Result<(), String> {
    run_with_controls(request, cancel, None, emit)
}
pub fn run_with_controls(
    request: Request,
    cancel: Arc<AtomicBool>,
    controls: Option<mpsc::Receiver<Control>>,
    emit: impl FnMut(Vec<Event>) -> Result<(), String>,
) -> Result<(), String> {
    run_with_checkpoint(request, cancel, controls, None, emit)
}

pub fn run_with_checkpoint(
    request: Request,
    cancel: Arc<AtomicBool>,
    controls: Option<mpsc::Receiver<Control>>,
    checkpoint_writer: Option<crate::checkpoint::CheckpointWriter>,
    emit: impl FnMut(Vec<Event>) -> Result<(), String>,
) -> Result<(), String> {
    run_with_tracked_send(request, cancel, controls, checkpoint_writer, None, emit)
}

pub fn run_with_tracked_send(
    request: Request,
    cancel: Arc<AtomicBool>,
    controls: Option<mpsc::Receiver<Control>>,
    checkpoint_writer: Option<crate::checkpoint::CheckpointWriter>,
    tracker: Option<Arc<dyn SendTracker>>,
    emit: impl FnMut(Vec<Event>) -> Result<(), String>,
) -> Result<(), String> {
    if tracker.is_some() && !matches!(request.kind, Kind::Claude | Kind::Codex) {
        return Err("This provider does not support tracked sends.".into());
    }
    run_operation(
        request,
        cancel,
        controls,
        Operation::Turn {
            checkpoint_writer,
            tracker,
        },
        emit,
    )
    .map(|_| ())
}

/// A bounded, separate conversation for titles and other background text work.
/// Never resume the user's conversation or inherit its app capabilities/tools.
pub fn run_text(request: Request, cancel: Arc<AtomicBool>) -> Result<String, String> {
    run_text_inner(request, Vec::new(), cancel)
}

/// Like [`run_text`], but attaches `images` to the one prompt. Still a separate text-only,
/// read-only conversation without tools; a model that cannot read images fails the call.
pub fn run_text_with_images(
    request: Request,
    images: Vec<PathBuf>,
    cancel: Arc<AtomicBool>,
) -> Result<String, String> {
    run_text_inner(request, images, cancel)
}

fn run_text_inner(
    mut request: Request,
    attachments: Vec<PathBuf>,
    cancel: Arc<AtomicBool>,
) -> Result<String, String> {
    request.provider_id = None;
    request.settings = Settings {
        account: request.settings.account.clone(),
        text_only: true,
        access: AccessMode::ReadOnly,
        effort: (request.kind == Kind::Codex).then(|| "low".into()),
        attachments,
        ..Default::default()
    };
    let mut output = String::new();
    run(request, cancel, |events| {
        for event in events {
            match event {
                Event::Text(text) if output.len() + text.len() <= 64 * 1024 => {
                    output.push_str(&text)
                }
                Event::Text(_) => return Err("Background text response exceeded its limit".into()),
                Event::Tool(tool) if tool.is_compaction() => {}
                Event::Tool(_) | Event::Approval(_) | Event::Question(_) => {
                    return Err(
                        "Background text request attempted to use tools or request input".into(),
                    );
                }
                _ => {}
            }
        }
        Ok(())
    })?;
    Ok(output)
}

pub(crate) fn catalog_for(kind: Kind, account: crate::accounts::Profile) -> Result<Value, String> {
    let binary = resolve(kind).ok_or_else(|| kind.unavailable_hint())?;
    let cwd = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or(std::env::current_dir().map_err(|e| e.to_string())?);
    run_operation(
        Request {
            kind,
            binary,
            cwd,
            prompt: String::new(),
            provider_id: None,
            model: None,
            settings: Settings {
                account,
                access: AccessMode::ReadOnly,
                ..Default::default()
            },
        },
        Arc::new(AtomicBool::new(false)),
        None,
        Operation::Models,
        |_| Ok(()),
    )?
    .ok_or_else(|| format!("{} returned no model catalog", kind.label()))
}

enum Operation {
    Turn {
        checkpoint_writer: Option<crate::checkpoint::CheckpointWriter>,
        tracker: Option<Arc<dyn SendTracker>>,
    },
    Models,
    Compact,
    Commands,
}

/// The arguments a new chat session of `kind` starts its CLI with, for the launch preview
/// in Settings → Agents. Pi, Omp and the ACP agents run the launch's own `configure`, so the
/// preview cannot drift from it; Claude lists the flags `run_operation` passes for these
/// settings (its other flags depend on the session), and Codex and OpenCode start a
/// transport that takes model, effort and permission over its protocol.
pub fn chat_launch_args(
    kind: Kind,
    model: Option<&str>,
    effort: Option<&str>,
    access: AccessMode,
    user_args: &[String],
) -> Vec<String> {
    let user_args = &crate::launch_args::chat_user_args(kind, user_args);
    let lead = crate::launch_args::args_lead(kind);
    let mut args: Vec<String> = Vec::new();
    if lead {
        args.extend(user_args.iter().cloned());
    }
    match kind {
        Kind::Claude => args.extend(crate::launch_args::structured_flags(
            kind, false, model, effort, access,
        )),
        Kind::Codex => args.push("app-server".into()),
        Kind::OpenCode => args.push("serve".into()),
        _ => {
            let request = Request {
                kind,
                binary: PathBuf::new(),
                cwd: PathBuf::new(),
                prompt: String::new(),
                provider_id: None,
                model: model.map(str::to_owned),
                settings: Settings {
                    access,
                    effort: effort.map(str::to_owned),
                    ..Settings::default()
                },
            };
            let mut command = Command::new("");
            if kind.is_pi() {
                pi::configure(&mut command, &request, false);
            } else if kind == Kind::Devin && access == AccessMode::Supervised {
                // The real launch writes Devin's ask-before-edits config and passes its
                // path; a preview must not write files.
                command.args(["--config", "<ask-before-edits config>", "acp"]);
            } else {
                // Only Devin's supervised config can fail, handled above.
                let _ = acp::configure(&mut command, &request);
            }
            args.extend(
                command
                    .get_args()
                    .map(|arg| arg.to_string_lossy().into_owned()),
            );
        }
    }
    if !lead {
        args.extend(user_args.iter().cloned());
    }
    args
}

/// The start of every chat launch of a local CLI. Env order, later wins: the GUI env, the
/// app's session env, the user's Settings → Agents env, then the account, so the account
/// wins a collision. The user's arguments go in front of a transport subcommand
/// (`launch_args::args_lead`); the caller appends them last for the other agents.
pub(crate) fn launch_command(
    request: &Request,
    launch: &crate::launch_args::Launch,
) -> Result<Command, String> {
    let mut command = Command::new(&request.binary);
    crate::scm::shell::apply_gui_env(&mut command);
    command.envs(&request.settings.environment);
    crate::launch_args::apply_env(&mut command, &launch.env);
    request.settings.account.apply(request.kind, &mut command)?;
    if crate::launch_args::args_lead(request.kind) {
        command.args(crate::launch_args::chat_user_args(
            request.kind,
            &launch.args,
        ));
    }
    Ok(command)
}

fn run_operation(
    request: Request,
    cancel: Arc<AtomicBool>,
    controls: Option<mpsc::Receiver<Control>>,
    operation: Operation,
    mut emit: impl FnMut(Vec<Event>) -> Result<(), String>,
) -> Result<Option<Value>, String> {
    // Before the cancel check and any spawn: see `process::begin_turn`.
    let _turn = process::begin_turn();
    if cancel.load(Ordering::Relaxed) {
        return Err("Stopped".into());
    }
    let probe = matches!(operation, Operation::Models);
    let compact = matches!(operation, Operation::Compact);
    let command_probe = matches!(operation, Operation::Commands);
    let (checkpoint_writer, send_tracker) = match operation {
        Operation::Turn {
            checkpoint_writer,
            tracker,
        } => (checkpoint_writer, tracker),
        _ => (None, None),
    };
    if request.kind == Kind::OpenCode {
        if let Some(writer) = &checkpoint_writer {
            writer.start_writing()?;
        }
        return opencode::run(request, cancel, controls, probe, compact, emit);
    }
    let trace = TurnTrace::current();
    if let Some(trace) = &trace {
        trace.record(Phase::ProcessLookup);
    }
    let claude_new_session = (request.kind == Kind::Claude
        && request.provider_id.is_none()
        && !request.settings.text_only)
        .then(lifecycle::claude_session_id);
    #[cfg(unix)]
    if std::env::var_os("MONOCODE_NATIVE_TRACE").is_some() {
        unsafe {
            let mut signals = std::mem::zeroed();
            libc::pthread_sigmask(libc::SIG_SETMASK, std::ptr::null(), &mut signals);
            eprintln!(
                "provider-launch sigchld_blocked={}",
                libc::sigismember(&signals, libc::SIGCHLD)
            );
        }
    }
    let launch = crate::cli::launch(request.kind);
    let mut command = launch_command(&request, &launch)?;
    match request.kind {
        Kind::Codex => {
            command.arg("app-server");
            crate::visual_bridge::configure_codex(&mut command, &request.settings.environment);
            crate::mono::bridge::configure_codex(
                &mut command,
                request.settings.mono.as_ref(),
                &request.settings.environment,
            );
            if let Some(mono) = &request.settings.mono {
                if let Some(home) =
                    crate::mono::codex_home(&mono.root, &request.settings.account.id)?
                {
                    let sqlite_home = serde_json::to_string(&home).map_err(|e| e.to_string())?;
                    command
                        .env("CODEX_HOME", &home)
                        .env("CODEX_SQLITE_HOME", &home)
                        .args(["-c", &format!("sqlite_home={sqlite_home}")]);
                }
            }
        }
        Kind::Claude => {
            command.args([
                "--verbose",
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
                "--include-partial-messages",
                "--replay-user-messages",
                "--permission-prompt-tool",
                "stdio",
            ]);
            let settings = &request.settings;
            let mode = if settings.plan {
                Some("plan")
            } else {
                settings.access.claude()
            };
            if let Some(mode) = mode {
                command.args(["--permission-mode", mode]);
            }
            if settings.text_only {
                command.args([
                    "--tools",
                    "",
                    "--max-turns",
                    "1",
                    "--no-session-persistence",
                    "--strict-mcp-config",
                    "--mcp-config",
                    "{\"mcpServers\":{}}",
                ]);
            }
            let visual_server = (!settings.text_only)
                .then(|| crate::visual_bridge::mcp_server(&settings.environment))
                .flatten();
            let mut allowed = Vec::new();
            if !settings.text_only && settings.access == AccessMode::ReadOnly {
                command.args(["--tools", "Read,Glob,Grep,Bash"]);
                allowed.push("Read,Glob,Grep,Bash(git status *),Bash(git diff *),Bash(git log *),Bash(git show *),Bash(pwd),Bash(ls *),Bash(rg *)");
            }
            let app_server = (!settings.text_only)
                .then(|| {
                    crate::mono::bridge::mcp_server(settings.mono.as_ref(), &settings.environment)
                })
                .flatten();
            let mut servers = serde_json::Map::new();
            if let Some(server) = app_server {
                servers.insert(crate::mono::bridge::MCP_SERVER.into(), server);
                allowed.push(crate::mono::bridge::CLAUDE_ALLOWED_TOOLS);
            }
            let mut system = Vec::new();
            if let Some(mono) = settings.mono.as_ref().filter(|_| !settings.text_only) {
                system.push(crate::mono::instructions(&mono.mono, &mono.executable));
            }
            if let Some(server) = visual_server {
                servers.insert("monocode_visual".into(), server);
                allowed.push(crate::visual_bridge::CLAUDE_ALLOWED_TOOLS);
                if let Some(instructions) =
                    crate::visual_bridge::instructions(&settings.environment, true)
                {
                    system.push(instructions);
                }
            }
            if !system.is_empty() {
                command.args(["--append-system-prompt", &system.join("\n\n")]);
            }
            if !servers.is_empty() {
                command.args(["--mcp-config", &json!({"mcpServers":servers}).to_string()]);
            }
            if !allowed.is_empty() {
                command.args(["--allowedTools", &allowed.join(",")]);
            }
            if mode == Some("bypassPermissions") {
                command.arg("--allow-dangerously-skip-permissions");
            }
            let mut config = json!({});
            if settings.disable_claude_hooks || settings.text_only {
                config["disableAllHooks"] = true.into();
            }
            if settings.fast {
                config["fastMode"] = true.into();
            }
            if settings.thinking == Some(true) {
                config["alwaysThinkingEnabled"] = true.into();
            }
            if let Some(effort) = settings.effort.as_deref().and_then(|effort| {
                crate::launch_args::claude_chat_effort(effort, request.model.as_deref())
            }) {
                if settings.effort.as_deref() == Some("ultracode") {
                    config["ultracode"] = true.into();
                }
                command.args(["--effort", effort]);
            }
            command.args(["--settings", &config.to_string()]);
            if !settings.text_only {
                command.arg("--setting-sources=user,project,local");
            }
            if let Some(id) = &request.provider_id {
                command.args(["--resume", id]);
            } else if let Some(id) = &claude_new_session {
                command.args(["--session-id", id]);
            }
            if let Some(model) = &request.model {
                let model = if settings
                    .model_settings
                    .get("context")
                    .is_some_and(|value| value == "1m")
                    && !model.ends_with("[1m]")
                {
                    format!("{model}[1m]")
                } else {
                    model.clone()
                };
                command.args(["--model", &model]);
            }
        }
        kind if kind.is_pi() => pi::configure(&mut command, &request, probe || command_probe),
        _ => acp::configure(&mut command, &request)?,
    }
    if !crate::launch_args::args_lead(request.kind) {
        command.args(crate::launch_args::chat_user_args(
            request.kind,
            &launch.args,
        ));
    }
    command
        .current_dir(if request.kind == Kind::Antigravity {
            request.binary.parent().unwrap_or(&request.cwd)
        } else {
            &request.cwd
        })
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    process::isolate(&mut command);
    if cancel.load(Ordering::Relaxed) {
        return Err("Stopped".into());
    }
    let eligible = !probe && !command_probe && !request.settings.text_only;
    if let Some(writer) = &checkpoint_writer {
        writer.start_writing()?;
    }
    let cached = eligible
        .then(|| parked::take(&parked::key_for(&request, &launch)))
        .flatten();
    let (mut wire, mut protocol, warm) = if let Some(mut cached) = cached {
        cached.wire.reuse_for_turn(trace.clone());
        let mut protocol = Protocol::new(request);
        protocol.acp = cached.protocol.acp;
        protocol.pi = cached.protocol.pi;
        protocol.previous_turn = cached.protocol.active_turn;
        (cached.wire, protocol, true)
    } else {
        if eligible {
            // A new process supersedes older warm launch configurations and
            // any cancelled process still draining for this provider binding.
            parked::discard_session(&request);
        }
        (
            parked::Wire::spawn(&mut command, &request)?,
            Protocol::new(request),
            false,
        )
    };
    wire.checkpoint_writer = checkpoint_writer;
    let rx = &wire.rx;
    let tail = &wire.tail;
    let mut stdin = &mut wire.stdin;
    protocol.launch = launch;
    protocol.send_tracker = send_tracker;
    let mut pending = Vec::new();
    if let Some(id) = claude_new_session {
        protocol.request.provider_id = Some(id.clone());
        pending.push(Event::SessionId(id));
    }
    let mut stop_confirmed = false;
    let result = (|| {
        protocol.probe = probe;
        protocol.compact = compact;
        protocol.command_probe = command_probe;
        if warm {
            if protocol.request.kind.is_acp() {
                protocol.acp_resume_warm(&mut stdin)?;
            } else if protocol.request.kind.is_pi() {
                protocol.pi_start(&mut stdin)?;
            } else if protocol.request.kind == Kind::Codex {
                protocol.initialized = true;
                protocol.frame(json!({"id":1,"result":{}}), &mut stdin)?;
            } else {
                protocol.follow_up_ready = true;
                protocol.frame(
                    json!({"type":"control_response","response":{"request_id":"native-init"}}),
                    &mut stdin,
                )?;
            }
        } else if protocol.request.kind.is_acp() {
            protocol.acp_start(&mut stdin)?;
        } else if protocol.request.kind.is_pi() {
            protocol.pi_start(&mut stdin)?;
        } else if protocol.request.kind == Kind::Codex {
            write_json(
                &mut stdin,
                json!({"id":1,"method":"initialize","params":{"clientInfo":{"name":"monocode_native","title":"Monoptah Native","version":env!("CARGO_PKG_VERSION")},"capabilities":{"experimentalApi":true}}}),
            )?;
        } else {
            write_json(
                &mut stdin,
                json!({"type":"control_request","request_id":"native-init","request":{"subtype":"initialize"}}),
            )?;
        }
        let mut pending_bytes = 0;
        let mut last_emit = Instant::now();
        let started = Instant::now();
        let mut ready_emitted = false;
        let mut interrupted = false;
        let mut first_frame = trace.as_ref();
        let mut first_response = trace.as_ref();
        let mut early_codex_output = None;
        let mut exit = exit_drain::ExitDrain::new(started);
        // A protocol frame read ahead while skipping ignored output.
        let mut requeued: Option<Vec<u8>> = None;
        loop {
            let mut activity_changed = false;
            if cancel.load(Ordering::Relaxed) && !interrupted {
                if protocol.request.kind == Kind::Codex {
                    return Err("Stopped".into());
                }
                interrupted = true;
                if !protocol.interrupt(&mut stdin)? {
                    return Err("Stopped".into());
                }
                if protocol.request.kind == Kind::Claude {
                    return Err("Stopped".into());
                }
            }
            if !interrupted {
                if let Some(controls) = &controls {
                    while let Ok(control) = controls.try_recv() {
                        if let Decision::Steer(message) = control.decision {
                            let id = message.id.clone();
                            match protocol.steer(message, &mut stdin) {
                                Ok(events) => pending.extend(events),
                                Err(error) => pending.push(Event::FollowUpFailed { id, error }),
                            }
                        } else {
                            protocol.respond(control, &mut stdin)?;
                        }
                    }
                }
                pending.extend(protocol.expire_steering());
                let lifecycle = protocol.lifecycle_tick(started, &mut stdin)?;
                activity_changed = lifecycle
                    .iter()
                    .any(|event| matches!(event, Event::TurnActivity(_)));
                pending.extend(lifecycle);
                if protocol.ready() && !ready_emitted {
                    ready_emitted = true;
                    pending.push(Event::Ready);
                }
            }
            if interrupted && protocol.request.kind.is_pi() {
                let _ = protocol.pi_tick(&mut stdin);
            }
            if interrupted && protocol.done {
                stop_confirmed = true;
                return Err("Stopped".into());
            }
            // An activity edge must reach the runtime before the next frame
            // can replace it (for example, a shell result followed by a wake).
            if !pending.is_empty() && (protocol.done || activity_changed) {
                emit(std::mem::take(&mut pending))?;
                pending_bytes = 0;
                last_emit = Instant::now();
                activity_changed = false;
            }
            if protocol.done {
                return Ok(protocol.catalog_result.take());
            }
            if protocol.request.settings.text_only && started.elapsed() >= Duration::from_secs(45) {
                return Err("Background text request timed out".into());
            }
            // On Windows an inherited stdout pipe can outlive the CLI, so EOF
            // never comes. The pinned process handle still reports the exit.
            let now = Instant::now();
            if let Some(_status) = exit.poll(&mut wire.child, now) {
                #[cfg(windows)]
                parked::record_end(
                    wire.trace.take(),
                    wire.child.id(),
                    ProcessEnd::Exited,
                    _status.code(),
                    tail,
                );
            }
            // Non-JSON lines `continue` below, so the poll comes first.
            let received = match requeued.take() {
                Some(line) => Ok(Ok(line)),
                None => rx.recv_timeout(TICK),
            };
            match received {
                Ok(Ok(line)) => {
                    let value: Value = match serde_json::from_slice(&line) {
                        Ok(value) => value,
                        // Some CLIs print startup banners before their NDJSON stream.
                        Err(_) if !exit_drain::looks_like_json(&line) => {
                            // A process left holding the pipe may print forever;
                            // that alone must not keep an exited turn open.
                            if let Some(code) = exit.expired(Instant::now()) {
                                requeued = exit_drain::next_frame(rx);
                                if requeued.is_none() {
                                    return end_after_exit(
                                        &mut protocol,
                                        &mut pending,
                                        interrupted,
                                        code,
                                        tail,
                                    );
                                }
                            }
                            continue;
                        }
                        Err(e) => return Err(format!("Invalid provider JSON: {e}")),
                    };
                    exit.frame(Instant::now());
                    // Only real stdout reaches this point. Warm Claude startup
                    // feeds a synthetic initialize acknowledgment to the parser.
                    if let Some(trace) = first_frame.take() {
                        trace.record(Phase::FirstFrame);
                    }
                    let claude_reply = first_response.is_some()
                        && protocol.request.kind == Kind::Claude
                        && protocol.claude_prompt_sent
                        && value["parent_tool_use_id"].is_null()
                        && value["isReplay"] != true
                        && value["message"]["model"] != "<synthetic>"
                        && (matches!(value["type"].as_str(), Some("assistant" | "stream_event"))
                            || (value["type"] == "control_request"
                                && value["request"]["subtype"] == "can_use_tool")
                            || claude_turn_result(&value));
                    let codex_reply =
                        if first_response.is_some() && protocol.request.kind == Kind::Codex {
                            protocol.codex_reply_candidate(&value).map(str::to_owned)
                        } else {
                            None
                        };
                    if std::env::var_os("MONOCODE_NATIVE_TRACE").is_some() {
                        let method = value["method"].as_str().unwrap_or("");
                        let item = &value["params"]["item"];
                        if !method.is_empty()
                            && !method.ends_with("Delta")
                            && !method.ends_with("/delta")
                        {
                            eprintln!(
                                "provider-frame method={method} type={} status={} id={} output_bytes={} keys={:?} legacy={}",
                                item["type"],
                                item["status"],
                                item["id"],
                                item["aggregatedOutput"].as_str().map_or(0, str::len),
                                value["params"]
                                    .as_object()
                                    .map(|o| o.keys().collect::<Vec<_>>()),
                                value["params"]["msg"]["type"]
                            );
                        }
                    }
                    pending.extend(protocol.codex_terminal_steers(&value));
                    let events = protocol.frame(value, &mut stdin);
                    let late_start = if protocol.done
                        && protocol.request.kind == Kind::Codex
                        && protocol.initial_send.is_some()
                    {
                        protocol.drain_codex_start_response(rx, &mut stdin)
                    } else {
                        Vec::new()
                    };
                    let useful_output = (claude_reply || codex_reply.is_some())
                        && events
                            .as_deref()
                            .unwrap_or_default()
                            .iter()
                            .any(|event| match event {
                                Event::Text(s) | Event::Reasoning(s) => !s.is_empty(),
                                Event::Tool(_) | Event::Approval(_) | Event::Question(_) => true,
                                _ => false,
                            });
                    if useful_output && codex_reply.is_some() {
                        early_codex_output = codex_reply;
                    }
                    let codex_response = early_codex_output.is_some()
                        && early_codex_output == protocol.codex_turn_accepted;
                    if let Some(trace) = first_response
                        .take_if(|_| (claude_reply && useful_output) || codex_response)
                    {
                        trace.record(Phase::FirstResponse);
                    }
                    let events = match events {
                        Ok(events) => events,
                        Err(_) if interrupted => return Err("Stopped".into()),
                        Err(error) => return Err(error),
                    };
                    for event in late_start.into_iter().chain(events) {
                        if controls.is_none() || interrupted {
                            if let Event::Approval(approval) = &event {
                                protocol.respond(
                                    Control {
                                        id: approval.id.clone(),
                                        decision: Decision::Deny,
                                    },
                                    &mut stdin,
                                )?;
                            }
                            if let Event::Question(question) = &event {
                                protocol.respond(
                                    Control {
                                        id: question.id.clone(),
                                        decision: Decision::Deny,
                                    },
                                    &mut stdin,
                                )?;
                            }
                        }
                        if interrupted {
                            continue;
                        }
                        if matches!(event, Event::TurnActivity(_)) {
                            if activity_changed {
                                emit(std::mem::take(&mut pending))?;
                                pending_bytes = 0;
                                last_emit = Instant::now();
                            }
                            activity_changed = true;
                        }
                        pending_bytes += match &event {
                            Event::Text(text) | Event::Reasoning(text) | Event::Status(text) => {
                                text.len()
                            }
                            Event::Tool(tool) => tool.input.len() + tool.output.len(),
                            Event::Approval(approval) => approval.detail.len(),
                            Event::Question(question) => {
                                question.items.iter().map(|q| q.prompt.len()).sum()
                            }
                            _ => 64,
                        };
                        if let Event::SessionId(id) = &event {
                            protocol.request.provider_id = Some(id.clone());
                        }
                        pending.push(event);
                    }
                }
                Ok(Err(error)) => return Err(error),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    let code = wire.child.try_wait().ok().flatten().and_then(|s| s.code());
                    return end_after_exit(&mut protocol, &mut pending, interrupted, code, tail);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    // Only with nothing queued: frames read late (a slow
                    // `emit`) must still be handled before the turn ends.
                    if let Some(code) = exit.expired(Instant::now()) {
                        return end_after_exit(
                            &mut protocol,
                            &mut pending,
                            interrupted,
                            code,
                            tail,
                        );
                    }
                }
            }
            if !pending.is_empty()
                && (last_emit.elapsed() >= TICK
                    || pending_bytes >= BATCH_BYTES
                    || protocol.done
                    || activity_changed)
            {
                emit(std::mem::take(&mut pending))?;
                pending_bytes = 0;
                last_emit = Instant::now();
            }
            // A visual publication may arrive while the provider is waiting
            // for its tool result and therefore emits no stream events.
            if crate::visual_bridge::configured(&protocol.request.settings.environment) {
                emit(Vec::new())?;
            }
            if protocol.done {
                if interrupted {
                    stop_confirmed = true;
                    return Err("Stopped".into());
                }
                return Ok(protocol.catalog_result.take());
            }
            if command_probe && started.elapsed() > Duration::from_secs(45) {
                return Err("Command discovery timed out".into());
            }
            let discovery_timeout = match protocol.request.kind {
                Kind::Cursor | Kind::Grok => Some(15),
                Kind::Hermes => Some(30),
                Kind::Pi | Kind::Omp => Some(45),
                Kind::Antigravity => None,
                _ => Some(60),
            };
            if probe
                && discovery_timeout
                    .is_some_and(|seconds| started.elapsed() > Duration::from_secs(seconds))
            {
                return Err("Model discovery timed out".into());
            }
        }
    })();
    let cancelled = cancel.load(Ordering::Relaxed);
    if cancelled {
        wire.end_reason = ProcessEnd::Stopped;
    }
    let codex_stop = cancelled && protocol.request.kind == Kind::Codex;
    // A cancellation can arrive while the caller is publishing a batch.
    // Settle it here as well as when the receive loop sees it directly.
    if codex_stop {
        stop_confirmed = protocol.done || protocol.settle_codex_stop(&mut wire, &mut pending);
    } else if cancelled {
        if protocol.interrupt_id.is_none() {
            let _ = protocol.interrupt(&mut wire.stdin);
        }
        stop_confirmed |= protocol.done;
    }
    if result.is_err() && !cancelled {
        if let Some(limit) = protocol.claude_usage_limit.take() {
            pending.push(Event::UsageLimited(limit));
        }
    }
    pending.extend(protocol.unconfirmed_steering(true));
    if !pending.is_empty() {
        let _ = emit(std::mem::take(&mut pending));
    }
    // An exited process can never serve another turn.
    let alive = matches!(wire.child.try_wait(), Ok(None));
    // A late turn/start reply would use the same RPC ID as the next turn.
    let parkable = eligible
        && alive
        && (protocol.request.kind != Kind::Codex || protocol.initial_send.is_none());
    if codex_stop && !stop_confirmed {
        wire.terminate_and_wait();
    } else if eligible
        && alive
        && cancelled
        && !codex_stop
        && !protocol.done
        && protocol.request.kind != Kind::Antigravity
        && protocol.interrupt_id.is_some()
    {
        parked::settle_cancelled(wire, protocol);
    } else if parkable
        && ((result.is_ok() && !cancelled)
            || (stop_confirmed && protocol.request.kind != Kind::Antigravity))
    {
        parked::put(wire, protocol);
    }
    if codex_stop {
        Err("Stopped".into())
    } else {
        result
    }
}

/// How a turn ends once its provider process is gone: stdout reached EOF,
/// or the process exited and its output stopped (see `exit_drain`).
fn end_after_exit(
    protocol: &mut Protocol,
    pending: &mut Vec<Event>,
    interrupted: bool,
    code: Option<i32>,
    tail: &Mutex<Vec<u8>>,
) -> Result<Option<Value>, String> {
    if interrupted {
        return Err("Stopped".into());
    }
    if protocol.request.kind == Kind::Claude
        && protocol.claude_turn_activity == TurnActivity::Completed
    {
        pending.push(Event::Background(Vec::new()));
        pending.push(Event::Done);
        protocol.done = true;
        return Ok(None);
    }
    Err(exit_drain::exit_message(
        protocol.request.kind,
        code,
        &tail.lock().unwrap(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn env_of(command: &Command, key: &str) -> Option<Option<String>> {
        command
            .get_envs()
            .find(|(name, _)| *name == std::ffi::OsStr::new(key))
            .map(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()))
    }
    #[test]
    fn the_chat_launch_preview_places_arguments_as_the_launch_does() {
        let user = vec!["--verbose".to_string()];
        let args =
            |kind, model, effort, access| chat_launch_args(kind, model, effort, access, &user);
        // Grok: the user's arguments lead the `agent … stdio` transport and its flags.
        assert_eq!(
            args(
                Kind::Grok,
                Some("grok-4"),
                Some("high"),
                AccessMode::FullAccess
            ),
            [
                "--verbose",
                "--no-auto-update",
                "agent",
                "--no-leader",
                "--model",
                "grok-4",
                "--reasoning-effort",
                "high",
                "--always-approve",
                "stdio"
            ]
        );
        // Fx: before `acp`, with the model after it.
        assert_eq!(
            args(Kind::Fx, Some("fx-1"), None, AccessMode::AgentDefault),
            ["--verbose", "acp", "--model", "fx-1"]
        );
        // Pi and Omp pass a `provider/id` model on the command line; arguments come last.
        assert_eq!(
            args(
                Kind::Pi,
                Some("openai/gpt-5"),
                None,
                AccessMode::AgentDefault
            ),
            ["--mode", "rpc", "--model", "openai/gpt-5", "--verbose"]
        );
        assert_eq!(
            args(Kind::Omp, Some("plain"), None, AccessMode::AgentDefault),
            ["--mode", "rpc", "--verbose"]
        );
        // Codex and OpenCode start a transport; their settings travel over it.
        assert_eq!(
            args(Kind::Codex, Some("gpt-5"), Some("high"), AccessMode::Auto),
            ["--verbose", "app-server"]
        );
        assert_eq!(
            args(Kind::OpenCode, None, None, AccessMode::AgentDefault),
            ["--verbose", "serve"]
        );
        // Claude takes its flags, then the user's arguments.
        assert_eq!(
            args(
                Kind::Claude,
                Some("opus"),
                None,
                AccessMode::AutoAcceptEdits
            ),
            [
                "--permission-mode",
                "acceptEdits",
                "--model",
                "opus",
                "--verbose"
            ]
        );
        // Devin's supervised config is named, not written.
        assert_eq!(
            args(Kind::Devin, None, None, AccessMode::Supervised),
            ["--verbose", "--config", "<ask-before-edits config>", "acp"]
        );
    }

    #[test]
    fn agent_env_sits_between_the_session_env_and_the_account() {
        let tmp = tempfile::tempdir().unwrap();
        let mut request = protocol(Kind::Codex).request;
        request.settings.environment =
            HashMap::from([("SHARED".to_string(), "session".to_string())]);
        request.settings.account = crate::accounts::Profile::new("work", tmp.path());
        let launch = crate::launch_args::Launch {
            args: vec!["--enable".into(), "x".into()],
            env: vec![
                ("SHARED".into(), "user".into()),
                ("CODEX_HOME".into(), "/user/home".into()),
                ("OPENAI_API_KEY".into(), "not-a-real-key".into()),
                ("HTTP_PROXY".into(), "http://127.0.0.1:9".into()),
            ],
        };
        let command = launch_command(&request, &launch).unwrap();
        assert_eq!(env_of(&command, "SHARED"), Some(Some("user".into())));
        assert_eq!(
            env_of(&command, "HTTP_PROXY"),
            Some(Some("http://127.0.0.1:9".into()))
        );
        // The account sets and removes these after the user's values: it wins.
        let home = env_of(&command, "CODEX_HOME").flatten().unwrap();
        assert_ne!(home, "/user/home");
        assert_eq!(env_of(&command, "OPENAI_API_KEY"), Some(None));
        // Codex starts a transport subcommand, so the arguments lead it.
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args, ["--enable", "x"]);
        // Claude takes them after its own flags instead.
        request.kind = Kind::Claude;
        request.settings.account = Default::default();
        assert_eq!(
            launch_command(&request, &launch)
                .unwrap()
                .get_args()
                .count(),
            0
        );
    }
    #[test]
    fn codex_with_its_own_settings_gets_no_approval_or_sandbox_parameters() {
        let mut p = protocol(Kind::Codex);
        p.request.settings.access = AccessMode::AgentDefault;
        let mut out = Vec::new();
        p.frame(json!({"id":1,"result":{}}), &mut out).unwrap();
        p.frame(
            json!({"id":2,"result":{"thread":{"id":"t1"},"model":"gpt-5"}}),
            &mut out,
        )
        .unwrap();
        let sent: Vec<Value> = String::from_utf8_lossy(&out)
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .collect();
        for method in ["thread/start", "turn/start"] {
            let params = &sent.iter().find(|m| m["method"] == method).unwrap()["params"];
            for key in [
                "approvalPolicy",
                "sandbox",
                "sandboxPolicy",
                "approvalsReviewer",
            ] {
                assert!(params.get(key).is_none(), "{method} sent {key}");
            }
        }
        // Every other level still sends them.
        let mut p = protocol(Kind::Codex);
        p.request.settings.access = AccessMode::Supervised;
        let mut out = Vec::new();
        p.frame(json!({"id":1,"result":{}}), &mut out).unwrap();
        let started: Value = String::from_utf8_lossy(&out)
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .find(|m| m["method"] == "thread/start")
            .unwrap();
        assert_eq!(started["params"]["approvalPolicy"], "untrusted");
        assert_eq!(started["params"]["sandbox"], "read-only");
    }
    #[test]
    fn access_levels_map_to_claude_and_codex_values() {
        assert_eq!(AccessMode::AgentDefault.claude(), None);
        assert_eq!(AccessMode::AgentDefault.codex(), None);
        assert_eq!(AccessMode::Supervised.claude(), Some("default"));
        assert_eq!(AccessMode::FullAccess.claude(), Some("bypassPermissions"));
        assert_eq!(AccessMode::from_id("own"), AccessMode::AgentDefault);
        assert_eq!(AccessMode::AgentDefault.id(), "own");
        assert_eq!(AccessMode::AgentDefault.peer_id(), "supervised");
        assert_eq!(
            serde_json::to_string(&AccessMode::AgentDefault).unwrap(),
            "\"own\""
        );
        assert_eq!(
            serde_json::from_str::<AccessMode>("\"own\"").unwrap(),
            AccessMode::AgentDefault
        );
    }
    fn protocol(kind: Kind) -> Protocol {
        Protocol::new(Request {
            kind,
            binary: "unused".into(),
            cwd: "/tmp".into(),
            prompt: "Hello".into(),
            provider_id: None,
            model: None,
            settings: Default::default(),
        })
    }
    #[test]
    fn synthetic_goal_rows_become_goal_events() {
        let mut out = Vec::new();
        let mut p = protocol(Kind::Claude);
        let events = p
            .frame(
                json!({"type":"assistant","message":{"role":"assistant","model":"<synthetic>",
                    "content":[{"type":"text","text":"Goal set: reply with ok"}]}}),
                &mut out,
            )
            .unwrap();
        let Event::Goal(notice) = events.iter().find(|e| matches!(e, Event::Goal(_))).unwrap()
        else {
            panic!("no goal event")
        };
        assert_eq!(notice.phase, crate::transcript::GoalPhase::Set);
        assert_eq!(notice.condition.as_deref(), Some("reply with ok"));
        assert!(!events.iter().any(|e| matches!(e, Event::Text(_))));

        let mut p = protocol(Kind::Claude);
        let events = p
            .frame(
                json!({"type":"assistant","message":{"role":"assistant","model":"group/never-stuck",
                    "content":[{"type":"text","text":"Goal set: reply with ok"}]}}),
                &mut out,
            )
            .unwrap();
        assert!(events.iter().any(|e| matches!(e, Event::Text(_))));
        assert!(!events.iter().any(|e| matches!(e, Event::Goal(_))));
    }
    #[test]
    fn codex_file_changes_retain_every_edited_path() {
        let mut protocol = protocol(Kind::Codex);
        let mut events = Vec::new();
        protocol.codex_tool(&json!({
            "type":"fileChange", "id":"edit", "status":"completed",
            "changes":[{"path":"/repo/a.rs", "diff":"first"}, {"path":"/repo/b.rs", "diff":"second"}]
        }), true, &mut events);
        let Event::Tool(tool) = &events[0] else {
            panic!("missing edit tool")
        };
        let input: Value = serde_json::from_str(&tool.input).unwrap();
        assert_eq!(tool.state, ToolState::Completed);
        assert_eq!(input["path"], "/repo/a.rs");
        assert_eq!(input["paths"], json!(["/repo/a.rs", "/repo/b.rs"]));
    }
    #[test]
    fn a_monos_rules_reach_codex_as_developer_instructions() {
        let mut p = protocol(Kind::Codex);
        p.request.settings.mono = Some(crate::agent::MonoContext {
            mono: crate::mono::Mono {
                projects: vec!["/repo".into()],
                ..Default::default()
            },
            root: "/monos".into(),
            executable: "/bin/monocode-gpui".into(),
        });
        let mut out = Vec::new();
        p.frame(json!({"id":1,"result":{}}), &mut out).unwrap();
        let started: Value = String::from_utf8_lossy(&out)
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .find(|message| message["method"] == "thread/start")
            .unwrap();
        let instructions = started["params"]["developerInstructions"].as_str().unwrap();
        assert!(instructions.starts_with("You are the coding agent in Monoptah."));
        assert!(instructions.contains("## Be quick"));
        assert!(instructions.contains("- /repo"));
    }
    #[test]
    fn operator_thread_access_keeps_the_codex_app_bridge_reachable_on_later_turns() {
        for plan in [false, true] {
            let mut p = protocol(Kind::Codex);
            p.request.settings.operator_enabled = true;
            p.request.settings.plan = plan;
            assert!(!p.request.settings.operator);
            assert_eq!(p.codex_access().unwrap().2["networkAccess"], true);
            let mut out = Vec::new();
            p.frame(json!({"id":1,"result":{}}), &mut out).unwrap();
            p.frame(json!({"id":2,"result":{"thread":{"id":"saved"}}}), &mut out)
                .unwrap();
            let started: Value = String::from_utf8_lossy(&out)
                .lines()
                .map(|line| serde_json::from_str::<Value>(line).unwrap())
                .find(|message| message["method"] == "turn/start")
                .unwrap();
            assert_eq!(started["params"]["sandboxPolicy"]["networkAccess"], true);
            if plan {
                assert_eq!(started["params"]["sandboxPolicy"]["type"], "readOnly");
            }
        }
    }
    #[test]
    fn context_reports_use_the_latest_request_and_include_cached_tokens() {
        let mut codex = protocol(Kind::Codex);
        let events = codex.frame(json!({"method":"thread/tokenUsage/updated","params":{"tokenUsage":{"last":{"totalTokens":4200},"total":{"totalTokens":99000},"modelContextWindow":272000}}}),&mut Vec::new()).unwrap();
        assert_eq!(
            events,
            vec![Event::Context {
                used: Some(4200),
                window: Some(272000)
            }]
        );
        let mut claude = protocol(Kind::Claude);
        let events = claude.frame(json!({"type":"assistant","message":{"content":[],"usage":{"input_tokens":100,"cache_read_input_tokens":9000,"cache_creation_input_tokens":500,"output_tokens":25}}}),&mut Vec::new()).unwrap();
        assert_eq!(
            events,
            vec![Event::Context {
                used: Some(9625),
                window: None
            }]
        );
        assert!(claude.frame(json!({"type":"assistant","parent_tool_use_id":"subagent","message":{"content":[],"usage":{"input_tokens":999999}}}),&mut Vec::new()).unwrap().is_empty());
        let events = claude.frame(json!({"type":"result","usage":{"input_tokens":90000,"iterations":[{"input_tokens":1000},{"input_tokens":2000,"output_tokens":50}]},"modelUsage":{"model":{"contextWindow":200000}}}),&mut Vec::new()).unwrap();
        assert!(events.contains(&Event::Context {
            used: Some(2050),
            window: Some(200000)
        }));
    }
    #[test]
    fn claude_context_uses_late_stream_usage_when_the_assistant_snapshot_is_empty() {
        let mut claude = protocol(Kind::Claude);
        let mut context = crate::context::Usage::default();
        for frame in [
            json!({"type":"stream_event","event":{"type":"message_start","message":{"usage":{"input_tokens":0,"output_tokens":0}}}}),
            json!({"type":"assistant","message":{"content":[],"usage":{"input_tokens":0,"output_tokens":0}}}),
            json!({"type":"stream_event","event":{"type":"message_delta","usage":{"input_tokens":2211,"cache_read_input_tokens":4000,"output_tokens":8}}}),
            json!({"type":"stream_event","event":{"type":"message_stop"}}),
            json!({"type":"result","usage":{"input_tokens":90000,"iterations":[]},"modelUsage":{"model":{"contextWindow":272000}}}),
        ] {
            for event in claude.frame(frame, &mut Vec::new()).unwrap() {
                if let Event::Context { used, window } = event {
                    context.merge(used, window);
                }
            }
        }
        assert_eq!(context.window, Some(272000));
        assert_eq!(context.used, 6219);
    }

    #[test]
    fn claude_context_merges_partial_counts_only_within_the_current_main_message() {
        let mut claude = protocol(Kind::Claude);
        let stream = |event| json!({"type":"stream_event","event":event});
        let mut used = None;
        for (frame, expected) in [
            (
                stream(
                    json!({"type":"message_start","message":{"usage":{"input_tokens":120,"cache_creation_input_tokens":800,"output_tokens":1}}}),
                ),
                921,
            ),
            (
                stream(json!({"type":"message_delta","usage":{"output_tokens":20}})),
                940,
            ),
            (
                json!({"type":"stream_event","parent_tool_use_id":"child","event":{"type":"message_start","message":{"usage":{"input_tokens":99999}}}}),
                940,
            ),
            (
                stream(json!({"type":"message_delta","usage":{"output_tokens":25}})),
                945,
            ),
            (stream(json!({"type":"message_stop"})), 945),
            (
                stream(
                    json!({"type":"message_start","message":{"id":"first","usage":{"input_tokens":50}}}),
                ),
                50,
            ),
            (
                stream(json!({"type":"message_delta","usage":{"output_tokens":7}})),
                57,
            ),
            (stream(json!({"type":"message_stop"})), 57),
            // A snapshot for the stopped message still carries start-of-stream counts.
            (
                json!({"type":"assistant","message":{"id":"first","usage":{"input_tokens":50,"output_tokens":1}}}),
                57,
            ),
            // A retry can start with an identified snapshot before its stream_start.
            (
                json!({"type":"assistant","message":{"id":"retry","usage":{"cache_read_input_tokens":4000}}}),
                4000,
            ),
            (
                stream(json!({"type":"message_delta","usage":{"output_tokens":8}})),
                4008,
            ),
            (
                stream(
                    json!({"type":"message_delta","usage":{"input_tokens":90000,"iterations":[{"input_tokens":60000},{"input_tokens":30000}]}}),
                ),
                30000,
            ),
            (stream(json!({"type":"message_stop"})), 30000),
            (
                json!({"type":"assistant","message":{"id":"retry","usage":{"iterations":[{"input_tokens":60000}]}}}),
                30000,
            ),
        ] {
            for event in claude.frame(frame, &mut Vec::new()).unwrap() {
                if let Event::Context {
                    used: Some(count), ..
                } = event
                {
                    used = Some(count);
                }
            }
            assert_eq!(used, Some(expected));
        }
    }

    #[test]
    fn claude_context_after_compact_uses_post_tokens_not_summarization_usage() {
        let mut claude = protocol(Kind::Claude);
        claude.compact = true;
        let mut context = crate::context::Usage {
            used: 52_966,
            window: Some(272_000),
            ..Default::default()
        };
        for (frame, expected) in [
            (
                json!({"type":"system","subtype":"compact_boundary","parent_tool_use_id":"child","compact_metadata":{"post_tokens":42}}),
                52_966,
            ),
            (
                json!({"type":"system","subtype":"compact_boundary","compact_metadata":{"pre_tokens":52_966}}),
                52_966,
            ),
            (
                json!({"type":"system","subtype":"compact_boundary","compact_metadata":{"trigger":"manual","pre_tokens":52_966,"post_tokens":12_022,"cumulative_dropped_tokens":259_361}}),
                12_022,
            ),
            (
                json!({"type":"result","usage":{"iterations":[{"input_tokens":52_966}]},"modelUsage":{"model":{"contextWindow":272_000}}}),
                12_022,
            ),
        ] {
            for event in claude.frame(frame, &mut Vec::new()).unwrap() {
                if let Event::Context { used, window } = event {
                    context.merge(used, window);
                }
            }
            assert_eq!(context.used, expected);
            assert_eq!(context.window, Some(272_000));
        }
    }

    #[test]
    fn claude_context_after_compact_without_a_reading_does_not_use_summary_metrics() {
        let mut claude = protocol(Kind::Claude);
        claude.compact = true;
        claude.frame(json!({"type":"system","subtype":"compact_boundary","compact_metadata":{"pre_tokens":52966}}), &mut Vec::new()).unwrap();
        let events = claude.frame(json!({"type":"result","usage":{"iterations":[{"input_tokens":54000}]},"modelUsage":{"model":{"contextWindow":272000}}}), &mut Vec::new()).unwrap();
        assert!(events.contains(&Event::Context {
            used: None,
            window: Some(272000)
        }));
    }

    #[test]
    fn claude_context_after_compact_yields_to_a_later_main_request() {
        let mut claude = protocol(Kind::Claude);
        claude.frame(json!({"type":"system","subtype":"compact_boundary","compact_metadata":{"trigger":"auto","post_tokens":12022}}), &mut Vec::new()).unwrap();
        claude.frame(json!({"type":"stream_event","event":{"type":"message_start","message":{"usage":{"input_tokens":13000}}}}), &mut Vec::new()).unwrap();
        let events = claude.frame(json!({"type":"result","usage":{"iterations":[{"input_tokens":13000,"output_tokens":80}]}}), &mut Vec::new()).unwrap();
        assert!(events.contains(&Event::Context {
            used: Some(13080),
            window: None
        }));
    }

    #[test]
    fn claude_context_reports_preserve_latest_request_when_result_has_only_totals() {
        for iterations in [None, Some(json!([]))] {
            let mut claude = protocol(Kind::Claude);
            let mut context = crate::context::Usage {
                used: 300_000,
                window: Some(500_000),
                ..Default::default()
            };
            let events = claude
                .frame(
                    json!({"type":"assistant","message":{"content":[],"usage":{
                        "input_tokens":2_000,
                        "cache_creation_input_tokens":8_000,
                        "cache_read_input_tokens":200_000,
                        "output_tokens":500
                    }}}),
                    &mut Vec::new(),
                )
                .unwrap();
            for event in events {
                if let Event::Context { used, window } = event {
                    context.merge(used, window);
                }
            }
            assert_eq!(context.used, 210_500);
            let observed_at_ms = context.observed_at_ms;
            assert!(observed_at_ms.is_some());
            let mut result = json!({
                "type":"result",
                "usage":{"input_tokens":1_800_000,"output_tokens":125},
                "modelUsage":{"model":{"contextWindow":500_000}}
            });
            if let Some(iterations) = iterations {
                result["usage"]["iterations"] = iterations;
            }
            let events = claude.frame(result, &mut Vec::new()).unwrap();
            assert!(events.contains(&Event::Context {
                used: None,
                window: Some(500_000),
            }));
            assert!(events.contains(&Event::Metrics(TurnMetrics {
                input_tokens: 1_800_000,
                output_tokens: 125,
                ..Default::default()
            })));
            for event in events {
                if let Event::Context { used, window } = event {
                    context.merge(used, window);
                }
            }
            assert_eq!(
                context,
                crate::context::Usage {
                    used: 210_500,
                    window: Some(500_000),
                    current: true,
                    observed_at_ms,
                }
            );
        }
    }
    #[test]
    fn claude_context_reports_do_not_infer_a_reading_from_result_totals() {
        let mut claude = protocol(Kind::Claude);
        let events = claude
            .frame(
                json!({"type":"result","usage":{"input_tokens":1_800_000},
                    "modelUsage":{"model":{"contextWindow":500_000}}}),
                &mut Vec::new(),
            )
            .unwrap();
        assert!(events.contains(&Event::Context {
            used: None,
            window: Some(500_000),
        }));
        let mut claude = protocol(Kind::Claude);
        let events = claude
            .frame(
                json!({"type":"result","usage":{"input_tokens":1_800_000}}),
                &mut Vec::new(),
            )
            .unwrap();
        assert!(!events
            .iter()
            .any(|event| matches!(event, Event::Context { .. })));
    }
    #[test]
    fn claude_replayed_task_notification_result_does_not_end_the_turn() {
        let mut claude = protocol(Kind::Claude);
        let replayed = json!({"type":"result","subtype":"success","is_error":false,"num_turns":0,"result":"","origin":{"kind":"task-notification"}});
        assert!(!claude_turn_result(&replayed));
        let events = claude.frame(replayed, &mut Vec::new()).unwrap();
        assert!(!events.contains(&Event::Done));
        assert!(!claude.done);
        // A task that finishes during the session wakes a real turn, which ends.
        let woken = json!({"type":"result","num_turns":1,"result":"Done.","origin":{"kind":"task-notification"}});
        assert!(claude
            .frame(woken, &mut Vec::new())
            .unwrap()
            .contains(&Event::Done));
    }
    #[test]
    fn claude_replayed_task_notification_result_drops_its_usage_limit() {
        let mut claude = protocol(Kind::Claude);
        claude.frame(json!({"type":"rate_limit_event","rate_limit_info":{"status":"rejected","resetsAt":1}}), &mut Vec::new()).unwrap();
        assert!(claude.claude_usage_limit.is_some());
        claude.frame(json!({"type":"result","num_turns":0,"result":"","origin":{"kind":"task-notification"}}), &mut Vec::new()).unwrap();
        assert!(claude.claude_usage_limit.is_none());
        let error = claude.frame(json!({"type":"result","is_error":true,"num_turns":1,"result":"Something else went wrong"}), &mut Vec::new()).unwrap_err();
        assert_eq!(error, "Something else went wrong");
    }
    #[test]
    fn claude_failed_hook_surfaces_as_an_interjection() {
        let mut claude = protocol(Kind::Claude);
        let mut out = Vec::new();
        let events = claude
            .frame(
                json!({"type":"system","subtype":"hook_response","hook_name":"SessionStart:startup","outcome":"error","exit_code":3,"stderr":"boom\n"}),
                &mut out,
            )
            .unwrap();
        assert_eq!(
            events,
            vec![Event::Interjection {
                text: "SessionStart:startup hook failed (exit code 3)\nboom".into(),
                custom_type: "hook".into(),
                severity: Some("concern".into()),
            }]
        );
        // A successful hook's output is context for the model, not a notice.
        assert!(claude
            .frame(
                json!({"type":"system","subtype":"hook_response","hook_name":"SessionStart:startup","outcome":"success","exit_code":0,"output":"{}"}),
                &mut out,
            )
            .unwrap()
            .is_empty());
    }
    #[test]
    fn codex_handshake_stream_snapshot_and_resume() {
        let mut p = protocol(Kind::Codex);
        p.request.provider_id = Some("saved".into());
        let mut out = Vec::new();
        p.frame(json!({"id":1,"result":{}}), &mut out).unwrap();
        assert!(String::from_utf8_lossy(&out).contains("thread/resume"));
        let resumed: Value = String::from_utf8_lossy(&out)
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .find(|message| message["method"] == "thread/resume")
            .unwrap();
        assert_eq!(resumed["params"]["threadId"], "saved");
        assert_eq!(resumed["params"]["excludeTurns"], true);
        p.frame(json!({"id":2,"result":{"thread":{"id":"saved"}}}), &mut out)
            .unwrap();
        let e = p
            .frame(
                json!({"method":"item/agentMessage/delta","params":{"itemId":"a","delta":"Hi\n"}}),
                &mut out,
            )
            .unwrap();
        assert_eq!(e, vec![Event::BeginAssistant, Event::Text("Hi\n".into())]);
        assert_eq!(p.frame(json!({"method":"item/completed","params":{"item":{"type":"agentMessage","id":"a","text":"Hi\n\n"}}}), &mut out).unwrap(),vec![Event::Text("\n".into())]);
        assert_eq!(
            p.frame(
                json!({"method":"turn/completed","params":{"turn":{"status":"completed"}}}),
                &mut out
            )
            .unwrap(),
            vec![Event::Done]
        );
    }
    #[test]
    fn claude_stream_and_completed_snapshot_do_not_duplicate() {
        let mut p = protocol(Kind::Claude);
        let mut out = Vec::new();
        p.frame(
            json!({"type":"stream_event","event":{"type":"message_start"}}),
            &mut out,
        )
        .unwrap();
        p.frame(json!({"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Hello 🙂"}}}), &mut out).unwrap();
        assert!(p.frame(json!({"type":"assistant","message":{"content":[{"type":"text","text":"Hello 🙂"}]}}), &mut out).unwrap().is_empty());
        assert!(p
            .frame(
                json!({"type":"result","is_error":true,"result":"Login required"}),
                &mut out
            )
            .unwrap_err()
            .contains("Login"));
    }
    #[test]
    fn unknown_server_requests_are_resolved_and_errors_surface() {
        let mut p = protocol(Kind::Codex);
        let mut out = Vec::new();
        p.frame(
            json!({"id":"req-1","method":"unsupported/request","params":{}}),
            &mut out,
        )
        .unwrap();
        assert!(String::from_utf8_lossy(&out).contains("req-1"));
        assert!(p
            .frame(
                json!({"id":2,"error":{"message":"Resume failed"}}),
                &mut out
            )
            .unwrap_err()
            .contains("Resume failed"));
    }
    #[test]
    fn approvals_wait_for_a_decision_and_keep_the_requested_input() {
        let mut codex = protocol(Kind::Codex);
        let mut out = Vec::new();
        let events = codex.frame(json!({"id":"permission-1","method":"item/commandExecution/requestApproval","params":{"command":"cargo build","itemId":"c1"}}), &mut out).unwrap();
        let Event::Approval(approval) = &events[0] else {
            panic!("expected an approval")
        };
        assert!(
            out.is_empty(),
            "never answer an approval before a native decision"
        );
        codex
            .respond(
                Control {
                    id: approval.id.clone(),
                    decision: Decision::Deny,
                },
                &mut out,
            )
            .unwrap();
        let response: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(response["id"], "permission-1");
        assert_eq!(response["result"]["decision"], "decline");
        let mut claude = protocol(Kind::Claude);
        out.clear();
        let input = json!({"file_path":"/work/example.rs","content":"approved"});
        let events = claude.frame(json!({"type":"control_request","request_id":"permission-2","request":{"subtype":"can_use_tool","tool_name":"Write","input":input}}), &mut out).unwrap();
        let Event::Approval(approval) = &events[0] else {
            panic!("expected an approval")
        };
        assert!(out.is_empty());
        claude
            .respond(
                Control {
                    id: approval.id.clone(),
                    decision: Decision::Allow,
                },
                &mut out,
            )
            .unwrap();
        let response: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(response["response"]["request_id"], "permission-2");
        assert_eq!(response["response"]["response"]["behavior"], "allow");
        assert_eq!(response["response"]["response"]["updatedInput"], input);
    }

    #[test]
    fn claude_rejection_sends_an_optional_message_to_the_provider() {
        let reason = "Keep the original fixture unchanged.";
        for (decision, message) in [
            (Decision::DenyWith(reason.into()), reason),
            (Decision::Deny, "Denied by the user"),
            (Decision::DenyWith("  ".into()), "Denied by the user"),
        ] {
            let mut claude = protocol(Kind::Claude);
            let mut out = Vec::new();
            let events = claude
                .frame(
                    json!({"type":"control_request","request_id":"approval","request":{"subtype":"can_use_tool","tool_name":"Write","input":{"file_path":"fixture.txt","content":"example"}}}),
                    &mut out,
                )
                .unwrap();
            let [Event::Approval(approval)] = events.as_slice() else {
                panic!("expected a Claude approval");
            };
            claude
                .respond(
                    Control {
                        id: approval.id.clone(),
                        decision,
                    },
                    &mut out,
                )
                .unwrap();
            let response: Value = serde_json::from_slice(&out).unwrap();
            assert_eq!(response["response"]["request_id"], "approval");
            assert_eq!(
                response["response"]["response"],
                json!({"behavior":"deny","message":message}),
            );
            assert!(approval.can_deny_with_message);
        }
    }

    #[test]
    fn codex_rejection_keeps_the_original_wire_response() {
        let mut codex = protocol(Kind::Codex);
        let mut out = Vec::new();
        let events = codex
            .frame(
                json!({"id":"approval","method":"item/commandExecution/requestApproval","params":{"command":"cargo test","itemId":"tool"}}),
                &mut out,
            )
            .unwrap();
        let [Event::Approval(approval)] = events.as_slice() else {
            panic!("expected a Codex approval");
        };
        assert!(!approval.can_deny_with_message);
        codex
            .respond(
                Control {
                    id: approval.id.clone(),
                    decision: Decision::DenyWith("Local note".into()),
                },
                &mut out,
            )
            .unwrap();
        let response: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(
            response,
            json!({"id":"approval","result":{"decision":"decline"}})
        );
    }

    #[test]
    fn selected_model_effort_and_access_reach_the_codex_turn() {
        let mut p = protocol(Kind::Codex);
        p.request.model = Some("selected-model".into());
        p.request.settings.effort = Some("high".into());
        p.request.settings.access = AccessMode::AutoAcceptEdits;
        let mut out = Vec::new();
        p.frame(json!({"id":1,"result":{}}), &mut out).unwrap();
        let rows: Vec<Value> = String::from_utf8_lossy(&out)
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(rows[1]["params"]["sandbox"], "workspace-write");
        out.clear();
        p.frame(
            json!({"id":2,"result":{"thread":{"id":"thread"},"model":"selected-model"}}),
            &mut out,
        )
        .unwrap();
        let row: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(row["params"]["model"], "selected-model");
        assert_eq!(row["params"]["effort"], "high");
        assert_eq!(row["params"]["sandboxPolicy"]["type"], "workspaceWrite");
        assert_eq!(row["params"]["approvalsReviewer"], "user");
    }
    #[test]
    fn codex_tool_deltas_settle_to_one_completed_snapshot() {
        let mut p = protocol(Kind::Codex);
        let mut out = Vec::new();
        let started = p.frame(json!({"method":"item/started","params":{"item":{"id":"cmd-1","type":"commandExecution","command":"cargo check","status":"inProgress"}}}), &mut out).unwrap();
        assert!(
            matches!(&started[0], Event::Tool(t) if t.state == ToolState::Running && t.summary() == ("Run".into(), "cargo check".into()))
        );
        p.frame(json!({"method":"item/commandExecution/outputDelta","params":{"itemId":"cmd-1","delta":"Checking 🙂"}}), &mut out).unwrap();
        let completed = p.frame(json!({"method":"item/completed","params":{"item":{"id":"cmd-1","type":"commandExecution","command":"cargo check","status":"completed","aggregatedOutput":"Checking 🙂\nFinished"}}}), &mut out).unwrap();
        assert!(
            matches!(&completed[0], Event::Tool(t) if t.id == "cmd-1" && t.state == ToolState::Completed && t.output == "Checking 🙂\nFinished")
        );
        assert_eq!(p.tools.len(), 1);
    }
    #[test]
    fn codex_live_tool_preserves_argv_and_semantic_rollout_metadata() {
        let mut protocol = protocol(Kind::Codex);
        let mut out = Vec::new();
        let command = json!(["/bin/zsh", "-lc", "sed -n '8,20p' 'src/my file.rs'"]);
        let events = protocol.frame(json!({"method":"item/started","params":{"item":{"id":"read","type":"commandExecution","command":command,"parsed_cmd":[{"type":"read","path":"/repo/src/my file.rs"}],"cwd":"/repo","status":"inProgress"}}}), &mut out).unwrap();
        let Event::Tool(call) = &events[0] else {
            panic!()
        };
        assert_eq!(call.summary(), ("Read".into(), "src/my file.rs".into()));
        assert_eq!(
            call.presentation().command.as_deref(),
            Some("sed -n '8,20p' 'src/my file.rs'")
        );
        assert_eq!(
            serde_json::from_str::<Value>(&call.input).unwrap()["command"],
            command
        );
        let events = protocol.frame(json!({"method":"item/completed","params":{"item":{"id":"read","type":"commandExecution","status":"failed","aggregatedOutput":"permission denied","exitCode":1}}}), &mut out).unwrap();
        let Event::Tool(call) = &events[0] else {
            panic!()
        };
        assert_eq!(call.summary().0, "Read");
        assert_eq!(call.output, "permission denied");
        assert_eq!(call.state, ToolState::Failed);
        assert_eq!(
            serde_json::from_str::<Value>(&call.input).unwrap()["command"],
            command
        );
    }
    #[test]
    fn claude_tool_input_and_result_keep_identity_and_failure() {
        let mut p = protocol(Kind::Claude);
        let mut out = Vec::new();
        p.frame(json!({"type":"stream_event","event":{"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"read-1","name":"Read"}}}), &mut out).unwrap();
        p.frame(json!({"type":"stream_event","event":{"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{\"file_path\":\"src/main.rs\"}"}}}), &mut out).unwrap();
        let input = p.tools["read-1"].summary();
        assert_eq!(input, ("Read".into(), "src/main.rs".into()));
        p.frame(json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"read-1","name":"Read","input":{"file_path":"src/main.rs"}}]}}), &mut out).unwrap();
        let events = p.frame(json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"read-1","is_error":true,"content":[{"type":"text","text":"File missing"}]}]}}), &mut out).unwrap();
        assert!(
            matches!(&events[0], Event::Tool(t) if t.id == "read-1" && t.state == ToolState::Failed && t.output == "File missing")
        );
        assert_eq!(p.tools.len(), 1);
    }
    #[test]
    fn claude_partial_tool_input_waits_until_it_parses() {
        let mut p = protocol(Kind::Claude);
        let mut out = Vec::new();
        p.frame(json!({"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"sh","name":"Bash"}}}), &mut out).unwrap();
        let events = p.frame(json!({"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"command\": \"git status"}}}), &mut out).unwrap();
        assert!(events.is_empty());
        assert_eq!(p.tools["sh"].input, "");
        let events = p.frame(json!({"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":" --short\"}"}}}), &mut out).unwrap();
        let Event::Tool(call) = &events[0] else {
            panic!()
        };
        assert_eq!(call.input, r#"{"command": "git status --short"}"#);
    }
}

#[cfg(all(test, unix))]
mod process_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    fn fixture(script: &str) -> (tempfile::TempDir, Request) {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("provider");
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        let request = Request {
            kind: Kind::Codex,
            binary: path,
            cwd: tmp.path().into(),
            prompt: "hello".into(),
            provider_id: None,
            model: None,
            settings: Default::default(),
        };
        (tmp, request)
    }
    #[test]
    fn cancellation_reaps_child_and_descendant_promptly() {
        for kind in Kind::ALL {
            let (_tmp, mut request) =
                fixture("#!/bin/sh\nsleep 30 &\nprintf ready > ready\nwait\n");
            request.kind = kind;
            request.settings.access = AccessMode::ReadOnly;
            let ready = request.cwd.join("ready");
            let cancel = Arc::new(AtomicBool::new(false));
            let stop = cancel.clone();
            let timer = thread::spawn(move || {
                // Wait until the descendant exists, then measure cancellation
                // independently of provider startup and test-runner load.
                let deadline = Instant::now() + Duration::from_secs(10);
                while !ready.exists() && Instant::now() < deadline {
                    thread::sleep(Duration::from_millis(5));
                }
                let started = ready.exists();
                let stopped_at = Instant::now();
                stop.store(true, Ordering::Relaxed);
                (started, stopped_at)
            });
            assert_eq!(run(request, cancel, |_| Ok(())).unwrap_err(), "Stopped");
            let (started, stopped_at) = timer.join().unwrap();
            assert!(started, "{} fixture did not start", kind.label());
            assert!(
                stopped_at.elapsed() < Duration::from_secs(2),
                "{} cancellation must not wait on provider output",
                kind.label()
            );
        }
    }
    #[test]
    fn perf_replay_streams_a_whole_claude_turn() {
        // scripts/perf/fake-claude-stream.py stands in for `claude` when
        // profiling; it has to keep speaking the protocol this parser reads.
        if std::process::Command::new("python3")
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../scripts/perf/fake-claude-stream.py");
        let tmp = tempfile::tempdir().unwrap();
        let mut request = Request {
            kind: Kind::Claude,
            binary: script,
            cwd: tmp.path().into(),
            prompt: "stream".into(),
            provider_id: None,
            model: None,
            settings: Default::default(),
        };
        request
            .settings
            .environment
            .insert("REPLAY_SECONDS".into(), "0.4".into());
        request
            .settings
            .environment
            .insert("REPLAY_INTERVAL_MS".into(), "10".into());
        let (mut text, mut done) = (String::new(), false);
        run(request, Arc::new(AtomicBool::new(false)), |events| {
            for event in events {
                match event {
                    Event::Text(t) => text.push_str(&t),
                    Event::Done => done = true,
                    _ => {}
                }
            }
            Ok(())
        })
        .unwrap();
        assert!(done, "the replay's result must end the turn");
        assert_eq!(text.chars().count(), 40 * 16);
        assert!(text.starts_with("## Step 1: tighten the frame loop"));
    }
    #[test]
    fn crash_preserves_coalesced_partial_text() {
        // Read initialization before exiting so startup cannot race a closed stdin.
        let (_tmp, request) = fixture(
            "#!/bin/sh\nIFS= read -r init\nprintf '%s\\n' '{\"method\":\"item/agentMessage/delta\",\"params\":{\"itemId\":\"a\",\"delta\":\"partial\"}}'\n",
        );
        let mut text = String::new();
        let result = run(request, Arc::new(AtomicBool::new(false)), |events| {
            for event in events {
                if let Event::Text(t) = event {
                    text.push_str(&t);
                }
            }
            Ok(())
        });
        assert!(result.unwrap_err().contains("exited"));
        assert_eq!(text, "partial");
    }
    #[test]
    fn large_history_and_tool_frames_complete_the_turn() {
        let (_tmp, mut request) = fixture(
            r#"#!/usr/bin/env python3
import json, sys
payload = 'x' * (3 * 1024 * 1024) + 'end'
def send(value):
    print(json.dumps(value), flush=True)
for line in sys.stdin:
    value = json.loads(line)
    if value.get('id') == 1:
        send({'id': 1, 'result': {}})
    elif value.get('id') == 2:
        assert value['method'] == 'thread/resume'
        send({'id': 2, 'result': {'thread': {'id': 'large-thread', 'turns': [
            {'items': [{'id': 'history', 'type': 'agentMessage', 'text': payload}]}
        ]}}})
    elif value.get('id') == 3:
        send({'method': 'item/started', 'params': {'item': {
            'id': 'large-tool', 'type': 'commandExecution', 'command': 'large output', 'status': 'inProgress'
        }}})
        send({'method': 'item/completed', 'params': {'item': {
            'id': 'large-tool', 'type': 'commandExecution', 'status': 'completed', 'aggregatedOutput': payload
        }}})
        send({'method': 'item/agentMessage/delta', 'params': {'itemId': 'answer', 'delta': 'Complete'}})
        send({'method': 'turn/completed', 'params': {'turn': {'status': 'completed'}}})
"#,
        );
        request.provider_id = Some("large-thread".into());
        let mut text = String::new();
        let mut output = String::new();
        let mut done = false;
        run(request, Arc::new(AtomicBool::new(false)), |events| {
            for event in events {
                match event {
                    Event::Text(delta) => text.push_str(&delta),
                    Event::Tool(tool)
                        if tool.id == "large-tool" && tool.state == ToolState::Completed =>
                    {
                        output = tool.output;
                    }
                    Event::Done => done = true,
                    _ => {}
                }
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(text, "Complete");
        assert!(output.ends_with("end"));
        assert!(done);
    }

    #[test]
    fn malformed_provider_json_fails() {
        // Exercise JSON parsing after startup, rather than a broken initialization pipe.
        let (_tmp, request) = fixture("#!/bin/sh\nIFS= read -r init\nprintf '{invalid json\\n'\n");
        let error = run(request, Arc::new(AtomicBool::new(false)), |_| Ok(())).unwrap_err();
        assert!(error.starts_with("Invalid provider JSON:"), "{error}");
    }
}
