//! Debug sessions of the open project (`docs/ARCHITECTURE.md`, 4.10.4 and
//! 4.10.7): the [`DebugBackend`] a session talks to, the driver task that
//! turns its events into `debug-event`s, and the commands over IPC.
//!
//! A debug run is an M5a run (a PTY, trust, Stop, the process-tree cleanup)
//! started with `--inspect-brk=127.0.0.1:<port>`; a [`DebugConnector`] then
//! attaches to that port. The connector is injected, so tests and the
//! headless binary use a scripted one and the app a real one.

use std::collections::HashMap;
use std::future::Future;
use std::path::{Component, Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ferrule_ipc::{self as ipc, IpcError, IpcErrorKind};
use ferrule_run_debug::{self as rd, DebugCommand, DebugError, DebugState, RunConfig, RunKind};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::breakpoints::Breakpoints;
use crate::events::{EventSink, SessionEvent};
use crate::runs::Runs;
use crate::session::{Session, lock};

/// How long attaching may take before the session and its run are ended: a
/// program started with `--inspect-brk` waits for a debugger forever.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long closing the debugger's connection may take.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(1);
/// How long Stop waits for a session's task to end.
const TASK_TIMEOUT: Duration = Duration::from_secs(3);
/// How long giving the debugger one file's breakpoints may take.
const PUSH_TIMEOUT: Duration = Duration::from_secs(10);

/// A boxed future, so the backend traits can be used as `dyn`.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What a session sends to the debugger.
pub trait DebugBackend: Send + Sync {
    /// Resume, a step or pause. Stop is not sent: the session ends by
    /// cancelling its task, which calls [`DebugBackend::close`].
    fn command(&self, command: DebugCommand) -> BoxFuture<'_, Result<(), DebugError>>;

    /// Makes `breakpoints` the breakpoints of the file `path` (project
    /// relative), replacing what was set for it. What the debugger made of
    /// each comes back as [`rd::DebugEvent::BreakpointState`] events, also
    /// later (a script that loads late).
    fn set_breakpoints(
        &self,
        path: &str,
        breakpoints: &[rd::Breakpoint],
    ) -> BoxFuture<'_, Result<(), DebugError>>;

    /// A page of the children of a scope or variable: `count` (at most
    /// [`rd::PAGE_SIZE`]) from `start`. Only while paused.
    fn variables(
        &self,
        reference: &str,
        start: usize,
        count: usize,
    ) -> BoxFuture<'_, Result<rd::VariablesPage, DebugError>>;

    /// Evaluates `expression` in a frame of the current stop. An error the
    /// expression throws is [`Evaluation::Thrown`]; `Err` is for a failure of
    /// the debugger itself.
    fn evaluate(
        &self,
        frame: &str,
        expression: &str,
    ) -> BoxFuture<'_, Result<Evaluation, DebugError>>;

    /// Detaches from the debuggee (best effort) and closes the connection.
    fn close(&self) -> BoxFuture<'_, ()>;
}

/// The outcome of an evaluation in the debuggee.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Evaluation {
    /// The value.
    Value(rd::Variable),
    /// The expression threw; this is the error's text.
    Thrown(String),
}

/// A live connection to a debuggee.
pub struct Connection {
    /// For commands.
    pub backend: Arc<dyn DebugBackend>,
    /// What the debuggee does, in order. A closed channel means the
    /// connection ended.
    pub events: mpsc::Receiver<rd::DebugEvent>,
    /// Why the connection ended when the debugger itself gave up (an event
    /// it cannot work without could not be read). The driver shows it with
    /// the final `Ended` and stops the program.
    pub failure: FailureSlot,
}

/// A reason a session was ended by the debugger, set by the backend before
/// its closing [`rd::DebugEvent::Ended`].
pub type FailureSlot = Arc<Mutex<Option<String>>>;

/// Attaches to a debuggee that waits on `127.0.0.1:<port>`.
pub trait DebugConnector: Send + Sync {
    /// Connects, or fails. Must give up when `cancel` fires. `root` is the
    /// project folder (source maps and breakpoint paths are relative to it).
    fn connect(
        &self,
        port: u16,
        root: PathBuf,
        cancel: CancellationToken,
    ) -> BoxFuture<'_, Result<Connection, DebugError>>;
}

/// The backend, once the task has attached.
type Slot = Arc<Mutex<Option<Arc<dyn DebugBackend>>>>;

/// What a command needs of an attached session: the backend and the state.
type Attached = (Arc<dyn DebugBackend>, Arc<Mutex<DebugState>>);

/// A session in progress.
struct Live {
    run: u32,
    state: Arc<Mutex<DebugState>>,
    backend: Slot,
    cancel: CancellationToken,
    task: Option<JoinHandle<()>>,
}

/// The project's debug sessions.
pub(crate) struct Debugs {
    live: Mutex<HashMap<u32, Live>>,
    next: AtomicU32,
    sink: Arc<dyn EventSink>,
    connector: Option<Arc<dyn DebugConnector>>,
    /// The project's breakpoints (they exist without a session too).
    pub(crate) breakpoints: Arc<Breakpoints>,
    /// The project's watch expressions with their last values.
    watches: Arc<Mutex<Vec<Watch>>>,
}

/// A watch expression and its value at the last stop.
struct Watch {
    expression: String,
    result: Option<ipc::DebugEvaluation>,
}

impl Debugs {
    pub fn new(
        sink: Arc<dyn EventSink>,
        connector: Option<Arc<dyn DebugConnector>>,
        breakpoints: Arc<Breakpoints>,
    ) -> Arc<Self> {
        Arc::new(Self {
            live: Mutex::new(HashMap::new()),
            next: AtomicU32::new(1),
            sink,
            connector,
            breakpoints,
            watches: Arc::new(Mutex::new(Vec::new())),
        })
    }

    /// The debuggers of the sessions that are attached and not over.
    pub(crate) fn backends(&self) -> Vec<Arc<dyn DebugBackend>> {
        let Ok(live) = self.live.lock() else {
            return Vec::new();
        };
        live.values()
            .filter(|entry| {
                entry
                    .state
                    .lock()
                    .is_ok_and(|s| !matches!(*s, DebugState::Ended { .. }))
            })
            .filter_map(|entry| entry.backend.lock().ok().and_then(|b| b.clone()))
            .collect()
    }

    /// Ends every session and waits for its task. Called before the runs
    /// are closed, so `Ended` events go out while the runtime is alive.
    pub async fn shut_down(&self) {
        let ids: Vec<u32> = match self.live.lock() {
            Ok(live) => live.keys().copied().collect(),
            Err(_) => return,
        };
        for id in ids {
            self.end(id).await;
        }
    }

    /// Cancels a session and waits until its task has sent `Ended` and
    /// closed the connection. Returns the run it debugged.
    async fn end(&self, id: u32) -> Option<u32> {
        let (run, cancel, task) = {
            let mut live = self.live.lock().ok()?;
            let entry = live.get_mut(&id)?;
            (entry.run, entry.cancel.clone(), entry.task.take())
        };
        cancel.cancel();
        if let Some(mut task) = task
            && tokio::time::timeout(TASK_TIMEOUT, &mut task).await.is_err()
        {
            tracing::warn!(session = id, "debug task did not end in time; aborting it");
            task.abort();
        }
        if let Ok(mut live) = self.live.lock() {
            live.remove(&id);
        }
        Some(run)
    }

    /// Sessions that have not been ended (the cleanup tests look at this).
    #[cfg(any(test, feature = "testing"))]
    pub fn count(&self) -> usize {
        self.live.lock().map(|l| l.len()).unwrap_or(0)
    }

    fn get(&self, id: u32) -> Result<Attached, IpcError> {
        let live = lock(&self.live)?;
        let entry = live.get(&id).ok_or_else(|| {
            IpcError::new(
                IpcErrorKind::NotFound,
                format!("debug session {id} is not running"),
            )
        })?;
        let backend = lock(&entry.backend)?.clone().ok_or_else(|| {
            IpcError::new(
                IpcErrorKind::Conflict,
                "the debugger is not attached yet".to_owned(),
            )
        })?;
        Ok((backend, entry.state.clone()))
    }

    /// The backend and the selected frame's id of a session that is paused
    /// now, if there is one (watches belong to the project, not a session).
    fn paused(&self) -> Option<(Arc<dyn DebugBackend>, String)> {
        let live = self.live.lock().ok()?;
        live.values().find_map(|entry| {
            let frame = match &*entry.state.lock().ok()? {
                DebugState::Paused(info) => info.selected()?.id.clone(),
                _ => return None,
            };
            let backend = entry.backend.lock().ok()?.clone()?;
            Some((backend, frame))
        })
    }

    fn watch_list(&self) -> Result<Vec<ipc::DebugWatch>, IpcError> {
        Ok(lock(&self.watches)?.iter().map(Watch::view).collect())
    }
}

impl Watch {
    fn view(&self) -> ipc::DebugWatch {
        ipc::DebugWatch {
            expression: self.expression.clone(),
            result: self.result.clone(),
        }
    }
}

/// Evaluates every watch in `frame` and stores the values. The lock is not
/// held while the debugger answers.
async fn refresh_watches(
    watches: &Mutex<Vec<Watch>>,
    backend: &dyn DebugBackend,
    frame: &str,
) -> Vec<ipc::DebugWatch> {
    let expressions: Vec<String> = match watches.lock() {
        Ok(list) => list.iter().map(|w| w.expression.clone()).collect(),
        Err(_) => return Vec::new(),
    };
    let mut results = Vec::with_capacity(expressions.len());
    for expression in &expressions {
        results.push(evaluation_view(
            backend.evaluate(frame, expression).await,
            expression,
        ));
    }
    let Ok(mut list) = watches.lock() else {
        return Vec::new();
    };
    // The list may have changed while the debugger answered: a value goes
    // only to the watch that still has the expression it was computed for.
    for (expression, result) in expressions.iter().zip(results) {
        if let Some(watch) = list.iter_mut().find(|w| w.expression == *expression) {
            watch.result = Some(result);
        }
    }
    list.iter().map(Watch::view).collect()
}

/// An evaluation as the view sees it; a failure of the debugger itself is
/// shown as text too (a watch must show why it has no value).
fn evaluation_view(
    outcome: Result<Evaluation, DebugError>,
    expression: &str,
) -> ipc::DebugEvaluation {
    match outcome {
        Ok(Evaluation::Value(mut variable)) => {
            variable.name = expression.to_owned();
            ipc::DebugEvaluation::Value {
                variable: variable_view(variable),
            }
        }
        Ok(Evaluation::Thrown(message)) => ipc::DebugEvaluation::Error { message },
        Err(err) => ipc::DebugEvaluation::Error {
            message: err.to_string(),
        },
    }
}

fn variable_view(v: rd::Variable) -> ipc::DebugVariable {
    ipc::DebugVariable {
        name: v.name,
        value: v.value,
        type_name: v.type_name,
        variables_ref: v.variables_ref,
        evaluate_name: v.evaluate_name,
    }
}

fn scope_view(s: &rd::Scope) -> ipc::DebugScope {
    ipc::DebugScope {
        kind: match s.kind {
            rd::ScopeKind::Local => ipc::DebugScopeKind::Local,
            rd::ScopeKind::Closure => ipc::DebugScopeKind::Closure,
            rd::ScopeKind::Block => ipc::DebugScopeKind::Block,
            rd::ScopeKind::Module => ipc::DebugScopeKind::Module,
            rd::ScopeKind::Global => ipc::DebugScopeKind::Global,
        },
        name: s.name.clone(),
        variables_ref: s.variables_ref.clone(),
    }
}

/// The IPC event for a session event, or `None` for the ones this slice
/// does not send (program output and breakpoint state come with the
/// breakpoint and console slices).
fn to_ipc(event: &rd::DebugEvent) -> Option<ipc::DebugEventKind> {
    Some(match event {
        rd::DebugEvent::Started => ipc::DebugEventKind::Started,
        rd::DebugEvent::Resumed => ipc::DebugEventKind::Resumed,
        rd::DebugEvent::Ended { exit_code, stopped } => ipc::DebugEventKind::Ended {
            exit_code: *exit_code,
            stopped: *stopped,
            message: None,
        },
        rd::DebugEvent::Paused(info) => ipc::DebugEventKind::Paused {
            reason: match &info.reason {
                rd::PauseReason::Breakpoint => ipc::DebugPauseReason::Breakpoint,
                rd::PauseReason::Step => ipc::DebugPauseReason::Step,
                rd::PauseReason::Pause => ipc::DebugPauseReason::Pause,
                rd::PauseReason::Exception { message } => ipc::DebugPauseReason::Exception {
                    message: message.clone(),
                },
                rd::PauseReason::Entry => ipc::DebugPauseReason::Entry,
            },
            frames: info
                .frames
                .iter()
                .map(|f| ipc::DebugFrame {
                    id: f.id.clone(),
                    name: f.name.clone(),
                    location: ipc::DebugLocation {
                        path_or_script: f.location.path_or_script.clone(),
                        line: f.location.line,
                        column: f.location.column,
                        generated: f.location.generated.map(|g| ipc::DebugPosition {
                            line: g.line,
                            column: g.column,
                        }),
                    },
                    is_library: f.is_library,
                })
                .collect(),
            selected: u32::try_from(info.selected_frame).unwrap_or(0),
            // The driver fills these in: they need the debugger.
            watches: Vec::new(),
        },
        rd::DebugEvent::BreakpointState { .. } | rd::DebugEvent::Output { .. } => return None,
    })
}

fn to_ipc_error(err: &DebugError) -> IpcError {
    match err {
        DebugError::NotAllowed { .. } => IpcError::new(IpcErrorKind::Conflict, err.to_string()),
        DebugError::Backend(_) => IpcError::new(IpcErrorKind::Io, err.to_string()),
    }
}

/// A debug run must not open a second inspector or move the port
/// (`docs/ARCHITECTURE.md`, 4.10.7), and only a Node file or a test is
/// debugged. Whether a test's framework and version can keep the tests in
/// the debugged process is decided when the command is built
/// (`ferrule_run_debug::debug_command_line`), before anything starts.
///
/// # Errors
/// [`IpcErrorKind::InvalidArgument`] saying what to change.
pub(crate) fn check_debuggable(config: &RunConfig) -> Result<(), IpcError> {
    let refuse = |message: String| Err(IpcError::new(IpcErrorKind::InvalidArgument, message));
    if matches!(config.kind, RunKind::NpmScript { .. }) {
        return refuse(
            "only a Node file or a single test can be debugged for now (npm scripts come later)"
                .into(),
        );
    }
    if let Some(arg) = config.args.iter().find(|a| a.starts_with("--inspect")) {
        return refuse(format!(
            "the argument {arg} opens an inspector; remove it, Ferrule starts the debugger itself"
        ));
    }
    let options = config
        .env
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("NODE_OPTIONS"))
        .map(|(_, v)| v.as_str());
    if options.is_some_and(|v| v.contains("--inspect")) {
        return refuse(
            "NODE_OPTIONS contains --inspect; remove it, Ferrule starts the debugger itself".into(),
        );
    }
    Ok(())
}

/// The frames of a stop name files inside the project by project-relative
/// path, like the open documents and breakpoints the frontend matches them
/// with. Node reports absolute paths. Library frames (`node_modules`, Node's
/// own, decided by the caller on the absolute path) and files outside the
/// project keep theirs: the frontend opens those read-only.
///
/// `root` must be canonical (see [`canonical_root`]). Blocking: it asks the
/// file system for each frame's canonical path.
fn project_relative(kind: &mut ipc::DebugEventKind, root: &Path) {
    let ipc::DebugEventKind::Paused { frames, .. } = kind else {
        return;
    };
    for frame in frames.iter_mut().filter(|f| !f.is_library) {
        if let Some(relative) = relative_to_root(root, &frame.location.path_or_script) {
            frame.location.path_or_script = relative;
        }
    }
}

/// The project root as the file system spells it: symlinks resolved (macOS
/// `/var` is `/private/var`), the drive letter in its real case and the
/// `\\?\` prefix on Windows, so that it compares with [`relative_to_root`]'s
/// canonical file paths. Falls back to the given path if it cannot be read.
/// Blocking.
fn canonical_root(root: &Path) -> PathBuf {
    std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf())
}

/// `file` relative to the canonical project `root`, joined with `/`, or
/// `None` if it is not a file inside it (a library, Node's `node:vm` or
/// `script 12`, a file that does not exist, a symlink that leads out). Both
/// sides are canonical and compared component by component: a string prefix
/// would take `/work/app-extra` for a file of `/work/app`, and would miss a
/// root and a file that spell the same folder differently. Blocking.
fn relative_to_root(root: &Path, file: &str) -> Option<String> {
    let file = std::fs::canonicalize(file).ok()?;
    let relative = file.strip_prefix(root).ok()?;
    let parts: Vec<_> = relative
        .components()
        .filter_map(|c| match c {
            Component::Normal(part) => Some(part.to_string_lossy()),
            _ => None,
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// A free loopback port. The window between closing it and Node binding it
/// is tiny; if it is lost, attaching fails and the session ends.
pub(crate) fn free_port() -> Result<u16, IpcError> {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .map_err(|e| IpcError::new(IpcErrorKind::Io, format!("no free local port: {e}")))
}

/// Everything a session's task needs.
struct Drive {
    id: u32,
    connector: Arc<dyn DebugConnector>,
    port: u16,
    cancel: CancellationToken,
    state: Arc<Mutex<DebugState>>,
    slot: Slot,
    sink: Arc<dyn EventSink>,
    runs: Arc<Runs>,
    run: u32,
    root: PathBuf,
    breakpoints: Arc<Breakpoints>,
    watches: Arc<Mutex<Vec<Watch>>>,
}

/// Counts a session as active for the breakpoints until it is dropped.
struct Active(Arc<Breakpoints>);

impl Active {
    fn begin(breakpoints: Arc<Breakpoints>) -> Self {
        breakpoints.session_started();
        Self(breakpoints)
    }
}

impl Drop for Active {
    fn drop(&mut self) {
        self.0.session_ended();
    }
}

/// Gives the debugger every file's breakpoints. Each file takes its own
/// time; a debugger that does not answer is not waited for beyond this.
async fn push_all(backend: Arc<dyn DebugBackend>, breakpoints: Arc<Breakpoints>) {
    for path in breakpoints.paths() {
        let wanted = breakpoints.for_path(&path);
        let sent = tokio::time::timeout(PUSH_TIMEOUT, backend.set_breakpoints(&path, &wanted));
        match sent.await {
            Ok(Ok(())) => {}
            Ok(Err(err)) => tracing::warn!(%err, path, "setting breakpoints failed"),
            Err(_) => tracing::warn!(path, "setting breakpoints timed out"),
        }
    }
}

/// What a session's task does: attaches, forwards events with a sequence
/// number, and on the way out always sends `Ended` once and closes the
/// connection.
async fn drive(d: Drive) {
    let _active = Active::begin(d.breakpoints.clone());
    // Once: the root as the file system spells it, to compare stops with.
    let root = {
        let given = d.root.clone();
        let canonical = tokio::task::spawn_blocking(move || canonical_root(&given)).await;
        Arc::new(canonical.unwrap_or_else(|_| d.root.clone()))
    };
    let mut seq = 0_u32;
    let mut emit = |kind: ipc::DebugEventKind| {
        seq = seq.saturating_add(1);
        d.sink.emit(SessionEvent::Debug(ipc::DebugEvent {
            session: d.id,
            seq,
            event: kind,
        }));
    };
    // `Err(None)`: the user stopped it while attaching; `Err(Some(text))`:
    // attaching failed, and the view is told why.
    let attached: Result<Connection, Option<String>> = tokio::select! {
        () = d.cancel.cancelled() => Err(None),
        r = tokio::time::timeout(CONNECT_TIMEOUT, d.connector.connect(d.port, d.root.clone(), d.cancel.clone())) => match r {
            Ok(Ok(connection)) => Ok(connection),
            Ok(Err(err)) => {
                tracing::warn!(session = d.id, %err, "attaching the debugger failed");
                Err(Some(format!("The debugger could not attach: {err}")))
            }
            Err(_) => {
                tracing::warn!(session = d.id, "attaching the debugger timed out");
                Err(Some(format!(
                    "The debugger did not attach within {} seconds",
                    CONNECT_TIMEOUT.as_secs()
                )))
            }
        },
    };
    let Connection {
        backend,
        mut events,
        failure,
    } = match attached {
        Ok(connection) => connection,
        Err(message) => {
            // Never attached: the program waits for a debugger, so end it.
            if let Ok(terminal) = d.runs.terminals.get(d.run) {
                terminal.stop();
            }
            emit(ipc::DebugEventKind::Ended {
                exit_code: None,
                stopped: d.cancel.is_cancelled(),
                message,
            });
            return;
        }
    };
    if let Ok(mut slot) = d.slot.lock() {
        *slot = Some(backend.clone());
    }
    let mut ended = false;
    // Alongside the events: the debugger answers by events, and a queue
    // nobody reads would hold the answers back.
    let initial = push_all(backend.clone(), d.breakpoints.clone());
    tokio::pin!(initial);
    let mut pushed = false;
    loop {
        tokio::select! {
            () = d.cancel.cancelled() => break,
            () = &mut initial, if !pushed => pushed = true,
            next = events.recv() => {
                let Some(event) = next else { break };
                if let Ok(mut state) = d.state.lock() {
                    *state = state.after(&event);
                }
                if let rd::DebugEvent::BreakpointState { id, state } = &event {
                    d.breakpoints.set_state(*id, state.clone());
                }
                if let Some(mut kind) = to_ipc(&event) {
                    if matches!(kind, ipc::DebugEventKind::Paused { .. }) {
                        // Asks the file system for each frame's real path,
                        // so not on this task.
                        let (shown, root) = (kind.clone(), root.clone());
                        let relative = tokio::task::spawn_blocking(move || {
                            let mut shown = shown;
                            project_relative(&mut shown, &root);
                            shown
                        })
                        .await;
                        match relative {
                            Ok(shown) => kind = shown,
                            // The frames keep the absolute paths Node reported.
                            Err(err) => tracing::warn!(
                                ?err,
                                "could not show the stop's files by project path"
                            ),
                        }
                    }
                    if let ipc::DebugEventKind::Ended { message, .. } = &mut kind {
                        *message = failure.lock().ok().and_then(|mut f| f.take());
                        if message.is_some()
                            && let Ok(terminal) = d.runs.terminals.get(d.run)
                        {
                            // Closing the socket would let a paused program
                            // run on unattended.
                            terminal.stop();
                        }
                    }
                    if let (
                        ipc::DebugEventKind::Paused { watches, .. },
                        rd::DebugEvent::Paused(info),
                    ) = (&mut kind, &event)
                    {
                        // Evaluated by Rust at each stop, in the innermost frame.
                        if let Some(frame) = info.selected() {
                            *watches = refresh_watches(&d.watches, &*backend, &frame.id).await;
                        }
                    }
                    emit(kind);
                }
                if matches!(event, rd::DebugEvent::Ended { .. }) {
                    ended = true;
                    break;
                }
            }
        }
    }
    if !ended {
        emit(ipc::DebugEventKind::Ended {
            exit_code: None,
            stopped: d.cancel.is_cancelled(),
            message: None,
        });
    }
    let _ = tokio::time::timeout(CLOSE_TIMEOUT, backend.close()).await;
}

impl Session {
    /// Starts debugging a Node configuration: applies trust, starts the run
    /// with the inspector on a random loopback port and attaches. Documents
    /// are saved by the caller, as for a run.
    ///
    /// # Errors
    /// An inspector flag in the configuration, a configuration that cannot
    /// be debugged, no debugger in this build, or a run that cannot start.
    pub async fn start_debug(
        &self,
        config: ipc::RunConfig,
        size: ipc::TerminalSize,
    ) -> Result<ipc::StartDebug, IpcError> {
        let runtime = self.runtime()?;
        let Some(connector) = runtime.debug.connector.clone() else {
            return Err(IpcError::new(
                IpcErrorKind::Internal,
                "this build has no debugger",
            ));
        };
        let port = free_port()?;
        let run = match self.start_run_inspected(config, size, port).await? {
            ipc::StartRun::NeedsTrust { command, cwd } => {
                return Ok(ipc::StartDebug::NeedsTrust { command, cwd });
            }
            ipc::StartRun::Started { run } => run,
        };
        let debugs = runtime.debug.clone();
        let id = debugs.next.fetch_add(1, Ordering::Relaxed);
        let cancel = CancellationToken::new();
        let state = Arc::new(Mutex::new(DebugState::Starting));
        let slot: Slot = Arc::new(Mutex::new(None));
        // Registered before the task can end, so the end finds it.
        let mut live = lock(&debugs.live)?;
        let task = tokio::spawn(drive(Drive {
            id,
            connector,
            port,
            cancel: cancel.clone(),
            state: state.clone(),
            slot: slot.clone(),
            sink: debugs.sink.clone(),
            runs: runtime.runs.clone(),
            run: run.id,
            root: runtime.project.root().to_path_buf(),
            breakpoints: debugs.breakpoints.clone(),
            watches: debugs.watches.clone(),
        }));
        live.insert(
            id,
            Live {
                run: run.id,
                state,
                backend: slot,
                cancel,
                task: Some(task),
            },
        );
        drop(live);
        Ok(ipc::StartDebug::Started { session: id, run })
    }

    /// How many debug sessions exist (tests of the cleanup).
    ///
    /// # Errors
    /// No project is open.
    #[cfg(feature = "testing")]
    pub fn debug_session_count(&self) -> Result<usize, IpcError> {
        Ok(self.runtime()?.debug.count())
    }

    /// Sends one command to a session.
    async fn debug_command(&self, session: u32, command: DebugCommand) -> Result<(), IpcError> {
        let runtime = self.runtime()?;
        let (backend, state) = runtime.debug.get(session)?;
        lock(&state)?.check(command).map_err(|e| to_ipc_error(&e))?;
        backend.command(command).await.map_err(|e| to_ipc_error(&e))
    }

    /// Continues a paused program.
    ///
    /// # Errors
    /// Not paused, or the session is not running.
    pub async fn debug_resume(&self, session: u32) -> Result<(), IpcError> {
        self.debug_command(session, DebugCommand::Resume).await
    }

    /// Steps over the current line.
    ///
    /// # Errors
    /// Not paused, or the session is not running.
    pub async fn debug_step_over(&self, session: u32) -> Result<(), IpcError> {
        self.debug_command(session, DebugCommand::StepOver).await
    }

    /// Steps into the call on the current line.
    ///
    /// # Errors
    /// Not paused, or the session is not running.
    pub async fn debug_step_into(&self, session: u32) -> Result<(), IpcError> {
        self.debug_command(session, DebugCommand::StepInto).await
    }

    /// Steps out of the current function.
    ///
    /// # Errors
    /// Not paused, or the session is not running.
    pub async fn debug_step_out(&self, session: u32) -> Result<(), IpcError> {
        self.debug_command(session, DebugCommand::StepOut).await
    }

    /// Pauses a running program.
    ///
    /// # Errors
    /// Not running, or the session is not running.
    pub async fn debug_pause(&self, session: u32) -> Result<(), IpcError> {
        self.debug_command(session, DebugCommand::Pause).await
    }

    /// Selects a frame of the current stop and returns its scopes (names and
    /// handles; the variables are read lazily with
    /// [`Session::debug_variables`]).
    ///
    /// # Errors
    /// Not paused, no such session, or no such frame.
    pub async fn debug_select_frame(
        &self,
        session: u32,
        frame: String,
    ) -> Result<Vec<ipc::DebugScope>, IpcError> {
        let runtime = self.runtime()?;
        let (_, state) = runtime.debug.get(session)?;
        let mut state = lock(&state)?;
        state
            .check(DebugCommand::Variables)
            .map_err(|e| to_ipc_error(&e))?;
        let DebugState::Paused(info) = &mut *state else {
            return Err(IpcError::new(
                IpcErrorKind::Conflict,
                "the program is not paused",
            ));
        };
        let Some(index) = info.frames.iter().position(|f| f.id == frame) else {
            return Err(IpcError::new(
                IpcErrorKind::NotFound,
                format!("no frame {frame} in this stop"),
            ));
        };
        info.selected_frame = index;
        Ok(info.frames[index].scopes.iter().map(scope_view).collect())
    }

    /// Children of a scope or variable, at most 100 from `start`. A page
    /// says how many there are in all; nothing is expanded recursively, so
    /// a cyclic object is only as deep as the view asks.
    ///
    /// # Errors
    /// Not paused, no such session, or a reference from an older stop.
    pub async fn debug_variables(
        &self,
        session: u32,
        variables_ref: String,
        start: u32,
        count: u32,
    ) -> Result<ipc::DebugVariablesPage, IpcError> {
        let runtime = self.runtime()?;
        let (backend, state) = runtime.debug.get(session)?;
        lock(&state)?
            .check(DebugCommand::Variables)
            .map_err(|e| to_ipc_error(&e))?;
        let count = usize::try_from(count)
            .unwrap_or(usize::MAX)
            .min(rd::PAGE_SIZE);
        let page = backend
            .variables(
                &variables_ref,
                usize::try_from(start).unwrap_or(usize::MAX),
                count,
            )
            .await
            .map_err(|e| to_ipc_error(&e))?;
        Ok(ipc::DebugVariablesPage {
            variables: page.variables.into_iter().map(variable_view).collect(),
            total: u32::try_from(page.total).unwrap_or(u32::MAX),
        })
    }

    /// Evaluates an expression in a frame of the current stop. This runs
    /// project code. An error the expression throws comes back as
    /// [`ipc::DebugEvaluation::Error`], not as an IPC error.
    ///
    /// # Errors
    /// Not paused, no such session, or the debugger failed.
    pub async fn debug_evaluate(
        &self,
        session: u32,
        frame: String,
        expression: String,
    ) -> Result<ipc::DebugEvaluation, IpcError> {
        let runtime = self.runtime()?;
        let (backend, state) = runtime.debug.get(session)?;
        lock(&state)?
            .check(DebugCommand::Evaluate)
            .map_err(|e| to_ipc_error(&e))?;
        let outcome = backend
            .evaluate(&frame, &expression)
            .await
            .map_err(|e| to_ipc_error(&e))?;
        Ok(evaluation_view(Ok(outcome), &expression))
    }

    /// The watch expressions. While a session is paused they are evaluated
    /// again in its selected frame; otherwise the last values are returned.
    ///
    /// # Errors
    /// No project is open.
    pub async fn watches(&self) -> Result<Vec<ipc::DebugWatch>, IpcError> {
        let debug = self.runtime()?.debug.clone();
        match debug.paused() {
            Some((backend, frame)) => Ok(refresh_watches(&debug.watches, &*backend, &frame).await),
            None => debug.watch_list(),
        }
    }

    /// Adds a watch expression (evaluated at once when paused).
    ///
    /// # Errors
    /// An empty expression, or no project is open.
    pub async fn add_watch(&self, expression: String) -> Result<Vec<ipc::DebugWatch>, IpcError> {
        let expression = expression.trim().to_owned();
        if expression.is_empty() {
            return Err(IpcError::new(
                IpcErrorKind::InvalidArgument,
                "a watch needs an expression",
            ));
        }
        let debug = self.runtime()?.debug.clone();
        lock(&debug.watches)?.push(Watch {
            expression,
            result: None,
        });
        self.watches().await
    }

    /// Removes the watch at `index`.
    ///
    /// # Errors
    /// No such watch, or no project is open.
    pub async fn remove_watch(&self, index: u32) -> Result<Vec<ipc::DebugWatch>, IpcError> {
        let debug = self.runtime()?.debug.clone();
        {
            let mut list = lock(&debug.watches)?;
            let index = usize::try_from(index).unwrap_or(usize::MAX);
            if index >= list.len() {
                return Err(IpcError::new(
                    IpcErrorKind::NotFound,
                    format!("there is no watch {index}"),
                ));
            }
            list.remove(index);
        }
        debug.watch_list()
    }

    /// Ends a session and its process tree (the run tab and its output
    /// stay). A paused program is killed, never resumed first.
    ///
    /// # Errors
    /// The session is not running.
    pub async fn stop_debug(&self, session: u32) -> Result<(), IpcError> {
        let runtime = self.runtime()?;
        let Some(run) = runtime.debug.end(session).await else {
            return Err(IpcError::new(
                IpcErrorKind::NotFound,
                format!("debug session {session} is not running"),
            ));
        };
        self.stop_run(run).await
    }
}

pub use cdp_backend::CdpConnector;

/// The real debugger: Node's inspector over the Chrome DevTools Protocol
/// (`ferrule-cdp-client`).
mod cdp_backend {
    use super::FailureSlot;
    use std::collections::{HashMap, HashSet};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use ferrule_cdp_client::protocol::{self as cdp, Event};
    use ferrule_cdp_client::{CdpClient, CdpError, CdpEvent, CdpEvents, discover};
    use ferrule_run_debug::{self as rd, DebugCommand, DebugError};
    use tokio::sync::mpsc;
    use tokio_util::sync::CancellationToken;

    use std::path::{Path, PathBuf};
    use tokio::sync::oneshot;

    use super::{BoxFuture, Connection, DebugBackend, DebugConnector, Evaluation};

    use crate::breakpoints::{EngineHandle, Job, Mapped, load_map, spawn_engine};

    /// How long setting one file's breakpoints may take.
    const SET_TIMEOUT: Duration = Duration::from_secs(10);
    /// How long discovering the inspector's URL may take.
    const DISCOVER_TIMEOUT: Duration = Duration::from_secs(10);
    /// How long `Debugger.disable` may take when closing.
    const DISABLE_TIMEOUT: Duration = Duration::from_millis(800);
    /// Events queued between the inspector and the session task.
    const QUEUE: usize = 256;
    /// How long reading the source maps of one stop may take; past it the
    /// stop shows the generated positions.
    const MAP_TIMEOUT: Duration = Duration::from_secs(5);
    /// Source map URLs kept per session: one per script, so a project with
    /// thousands of modules cannot grow the table without bound.
    const MAX_MAP_URLS: usize = 20_000;
    /// A `data:` map URL longer than this is not kept (the map is in the URL).
    const MAX_INLINE_URL: usize = 4 * 1024 * 1024;
    /// Decoded maps kept; the table is emptied when it is full.
    const MAX_LOADED_MAPS: usize = 32;
    /// The object group of evaluation results; released when the program runs.
    const GROUP: &str = "ferrule-stop";
    /// How long an expression may run before the debugger aborts it.
    const EVALUATE_TIMEOUT_MS: f64 = 5000.0;
    /// Sent when the program has run to its end and Node waits for the
    /// debugger to disconnect (after `NodeRuntime.notifyWhenWaitingForDisconnect`).
    const WAITING_FOR_DISCONNECT: &str = "NodeRuntime.waitingForDisconnect";

    /// Attaches to Node's inspector.
    #[derive(Debug, Default, Clone, Copy)]
    pub struct CdpConnector;

    /// What the next `Debugger.paused` caused: V8 reports a step end and a
    /// user pause both as `other`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Cause {
        Unknown,
        Step,
        Pause,
    }

    fn backend_error(err: &CdpError) -> DebugError {
        DebugError::Backend(err.to_string())
    }

    struct CdpBackend {
        client: CdpClient,
        /// Owned by the backend, not the session: cancelling the session
        /// must leave the socket open until `Debugger.disable` was sent.
        link: CancellationToken,
        cause: Arc<Mutex<Cause>>,
        /// Sets breakpoints and follows scripts (and their source maps).
        engine: EngineHandle,
        /// The scope objects of the current stop: their variables can be
        /// read again by name, so they get an `evaluate_name`.
        scope_refs: Arc<Mutex<HashSet<String>>>,
    }

    impl CdpBackend {
        fn expect(&self, cause: Cause) {
            if let Ok(mut c) = self.cause.lock() {
                *c = cause;
            }
        }

        fn is_scope(&self, reference: &str) -> bool {
            self.scope_refs
                .lock()
                .is_ok_and(|refs| refs.contains(reference))
        }

        /// The values of the stop that ends are not needed any more.
        async fn release(&self) {
            let release = cdp::ReleaseObjectGroup {
                object_group: GROUP.to_owned(),
            };
            let _ = tokio::time::timeout(DISABLE_TIMEOUT, self.client.send(release)).await;
        }
    }

    impl DebugBackend for CdpBackend {
        fn command(&self, command: DebugCommand) -> BoxFuture<'_, Result<(), DebugError>> {
            Box::pin(async move {
                if matches!(
                    command,
                    DebugCommand::Resume
                        | DebugCommand::StepOver
                        | DebugCommand::StepInto
                        | DebugCommand::StepOut
                ) {
                    self.release().await;
                }
                let sent = match command {
                    DebugCommand::Resume => {
                        self.client.send(cdp::Resume::default()).await.map(|_| ())
                    }
                    DebugCommand::StepOver => {
                        self.expect(Cause::Step);
                        self.client.send(cdp::StepOver).await.map(|_| ())
                    }
                    DebugCommand::StepInto => {
                        self.expect(Cause::Step);
                        self.client.send(cdp::StepInto).await.map(|_| ())
                    }
                    DebugCommand::StepOut => {
                        self.expect(Cause::Step);
                        self.client.send(cdp::StepOut).await.map(|_| ())
                    }
                    DebugCommand::Pause => {
                        self.expect(Cause::Pause);
                        self.client.send(cdp::Pause).await.map(|_| ())
                    }
                    // The session ends by cancelling its task, which closes.
                    DebugCommand::Stop => Ok(()),
                    DebugCommand::Variables | DebugCommand::Evaluate => {
                        return Err(DebugError::Backend(
                            "variables and evaluation are not available yet".into(),
                        ));
                    }
                };
                sent.map_err(|e| backend_error(&e))
            })
        }

        fn set_breakpoints(
            &self,
            path: &str,
            breakpoints: &[rd::Breakpoint],
        ) -> BoxFuture<'_, Result<(), DebugError>> {
            let (done, answered) = oneshot::channel();
            let queued = self.engine.send(Job::Set {
                path: path.to_owned(),
                breakpoints: breakpoints.to_vec(),
                done,
            });
            Box::pin(async move {
                if !queued {
                    return Err(DebugError::Backend("the debugger has ended".into()));
                }
                match tokio::time::timeout(SET_TIMEOUT, answered).await {
                    Ok(Ok(())) => Ok(()),
                    Ok(Err(_)) => Err(DebugError::Backend("the debugger has ended".into())),
                    Err(_) => Err(DebugError::Backend(
                        "the debugger did not answer in time".into(),
                    )),
                }
            })
        }

        fn variables(
            &self,
            reference: &str,
            start: usize,
            count: usize,
        ) -> BoxFuture<'_, Result<rd::VariablesPage, DebugError>> {
            let reference = reference.to_owned();
            Box::pin(async move {
                let is_scope = self.is_scope(&reference);
                let got = self
                    .client
                    .send(cdp::GetProperties {
                        object_id: reference,
                        own_properties: Some(true),
                        accessor_properties_only: None,
                        generate_preview: Some(true),
                    })
                    .await
                    .map_err(|e| backend_error(&e))?;
                if let Some(details) = got.exception_details {
                    return Err(DebugError::Backend(details.text));
                }
                // `__proto__` is noise next to the object's own data.
                let all: Vec<&cdp::PropertyDescriptor> = got
                    .result
                    .iter()
                    .filter(|p| p.name != "__proto__")
                    .collect();
                let variables = all
                    .iter()
                    .skip(start)
                    .take(count.min(rd::PAGE_SIZE))
                    .map(|p| property_variable(p, is_scope))
                    .collect();
                Ok(rd::VariablesPage {
                    variables,
                    total: all.len(),
                })
            })
        }

        fn evaluate(
            &self,
            frame: &str,
            expression: &str,
        ) -> BoxFuture<'_, Result<Evaluation, DebugError>> {
            let request = cdp::EvaluateOnCallFrame {
                call_frame_id: frame.to_owned(),
                expression: expression.to_owned(),
                object_group: Some(GROUP.to_owned()),
                generate_preview: Some(true),
                timeout: Some(EVALUATE_TIMEOUT_MS),
                ..cdp::EvaluateOnCallFrame::default()
            };
            Box::pin(async move {
                let got = self
                    .client
                    .send(request)
                    .await
                    .map_err(|e| backend_error(&e))?;
                if let Some(details) = got.exception_details {
                    let text = got
                        .result
                        .description
                        .clone()
                        .filter(|d| !d.is_empty())
                        .unwrap_or(details.text);
                    return Ok(Evaluation::Thrown(rd::cut_preview(&text)));
                }
                Ok(Evaluation::Value(remote_variable(
                    &got.result,
                    String::new(),
                    None,
                )))
            })
        }

        fn close(&self) -> BoxFuture<'_, ()> {
            Box::pin(async move {
                // Best effort: detach cleanly, then drop the socket.
                let _ =
                    tokio::time::timeout(DISABLE_TIMEOUT, self.client.send(cdp::DebuggerDisable))
                        .await;
                self.client.close().await;
                self.link.cancel();
            })
        }
    }

    impl DebugConnector for CdpConnector {
        fn connect(
            &self,
            port: u16,
            root: PathBuf,
            cancel: CancellationToken,
        ) -> BoxFuture<'_, Result<Connection, DebugError>> {
            Box::pin(async move {
                let url = discover(port, DISCOVER_TIMEOUT, &cancel)
                    .await
                    .map_err(|e| backend_error(&e))?;
                let link = CancellationToken::new();
                let (client, events) = CdpClient::connect(&url, link.clone())
                    .await
                    .map_err(|e| backend_error(&e))?;
                match start(&client, events, root, link.clone()).await {
                    Ok((events, cause, scope_refs, engine, failure)) => Ok(Connection {
                        backend: Arc::new(CdpBackend {
                            client,
                            link,
                            cause,
                            engine,
                            scope_refs,
                        }),
                        events,
                        failure,
                    }),
                    Err(err) => {
                        client.close().await;
                        link.cancel();
                        Err(err)
                    }
                }
            })
        }
    }

    /// What [`start`] hands to the backend.
    type Started = (
        mpsc::Receiver<rd::DebugEvent>,
        Arc<Mutex<Cause>>,
        Arc<Mutex<HashSet<String>>>,
        EngineHandle,
        FailureSlot,
    );

    /// Enables the debugger, lets the waiting program run and starts the task
    /// that turns inspector events into session events.
    async fn start(
        client: &CdpClient,
        inspector: CdpEvents,
        root: PathBuf,
        link: CancellationToken,
    ) -> Result<Started, DebugError> {
        let backend_failed = |e: CdpError| backend_error(&e);
        client
            .send(cdp::DebuggerEnable::default())
            .await
            .map_err(backend_failed)?;
        // Without this Node would wait for a disconnect after the program
        // ended, and we could not tell. Older Nodes may refuse it: then the
        // end is seen when the process closes the socket.
        if let Err(err) = client
            .call::<_, serde_json::Value>(
                "NodeRuntime.notifyWhenWaitingForDisconnect",
                serde_json::json!({ "enabled": true }),
            )
            .await
        {
            tracing::debug!(%err, "NodeRuntime.notifyWhenWaitingForDisconnect refused");
        }
        let (tx, rx) = mpsc::channel(QUEUE);
        // `Started` first, so it precedes the stop at the first line.
        tx.send(rd::DebugEvent::Started)
            .await
            .map_err(|_| DebugError::Backend("the session ended while attaching".into()))?;
        let cause = Arc::new(Mutex::new(Cause::Unknown));
        let scope_refs = Arc::new(Mutex::new(HashSet::new()));
        let root_for_stops = root.clone();
        let engine = spawn_engine(client.clone(), root, tx.downgrade(), link);
        let failure = FailureSlot::default();
        tokio::spawn(pump(
            inspector,
            tx,
            cause.clone(),
            scope_refs.clone(),
            engine.clone(),
            root_for_stops,
            failure.clone(),
        ));
        client
            .send(cdp::RunIfWaitingForDebugger)
            .await
            .map_err(backend_failed)?;
        Ok((rx, cause, scope_refs, engine, failure))
    }

    /// Events without which a session cannot go on: a stop that is not
    /// understood leaves the program paused with nobody told.
    fn is_essential(method: &str) -> bool {
        method == "Debugger.paused"
    }

    /// Reads the inspector's events until the connection ends; the end of the
    /// channel tells the session task.
    async fn pump(
        mut inspector: CdpEvents,
        tx: mpsc::Sender<rd::DebugEvent>,
        cause: Arc<Mutex<Cause>>,
        scope_refs: Arc<Mutex<HashSet<String>>>,
        engine: EngineHandle,
        root: PathBuf,
        failure: FailureSlot,
    ) {
        // Script id -> URL, for the file of a frame.
        let mut scripts: HashMap<String, String> = HashMap::new();
        let mut maps = StopMaps::default();
        while let Some(event) = inspector.recv().await {
            if matches!(&event, CdpEvent::Closed { .. }) {
                break;
            }
            if matches!(&event, CdpEvent::Event { method, .. } if method == WAITING_FOR_DISCONNECT)
            {
                // The program ended; the session task closes the socket,
                // and Node then exits.
                let _ = tx
                    .send(rd::DebugEvent::Ended {
                        exit_code: None,
                        stopped: false,
                    })
                    .await;
                break;
            }
            let session_event = match event.typed() {
                Ok(Some(Event::ScriptParsed(script))) => {
                    scripts.insert(script.script_id.clone(), script.url.clone());
                    maps.note(&script);
                    // Breakpoints and source maps are the engine's.
                    engine.send(Job::Script(Box::new(script)));
                    None
                }
                Ok(Some(Event::BreakpointResolved(resolved))) => {
                    engine.send(Job::Resolved(resolved));
                    None
                }
                Ok(Some(Event::Paused(paused))) => {
                    let taken = cause
                        .lock()
                        .map(|mut c| std::mem::replace(&mut *c, Cause::Unknown))
                        .unwrap_or(Cause::Unknown);
                    let frames_maps = tokio::select! {
                        loaded = maps.for_stop(&paused, &scripts, &root) => loaded,
                        () = tx.closed() => break,
                    };
                    let info = pause_info(&paused, &scripts, &frames_maps, taken, &root);
                    if let Ok(mut refs) = scope_refs.lock() {
                        refs.clear();
                        refs.extend(
                            info.frames
                                .iter()
                                .flat_map(|f| f.scopes.iter().map(|s| s.variables_ref.clone())),
                        );
                    }
                    Some(rd::DebugEvent::Paused(info))
                }
                Ok(Some(Event::Resumed)) => Some(rd::DebugEvent::Resumed),
                Ok(_) => None,
                Err(err) => {
                    if let CdpEvent::Event { method, .. } = &event
                        && is_essential(method)
                    {
                        // Dropping it would leave the program paused and the
                        // view waiting for a stop it never hears about.
                        tracing::error!(%err, method, "an inspector event the session needs could not be decoded");
                        if let Ok(mut slot) = failure.lock() {
                            *slot = Some(format!(
                                "The debugger could not read a {method} event ({err}) and ended the session."
                            ));
                        }
                        let _ = tx
                            .send(rd::DebugEvent::Ended {
                                exit_code: None,
                                stopped: false,
                            })
                            .await;
                        break;
                    }
                    tracing::warn!(%err, "an inspector event could not be decoded");
                    None
                }
            };
            if let Some(event) = session_event
                && tx.send(event).await.is_err()
            {
                break;
            }
        }
    }

    /// A scope of a frame; one without an object handle cannot be read.
    fn scope(scope: &cdp::Scope) -> Option<rd::Scope> {
        let (kind, name) = match scope.kind.as_str() {
            "local" => (rd::ScopeKind::Local, "Local"),
            "closure" => (rd::ScopeKind::Closure, "Closure"),
            "module" => (rd::ScopeKind::Module, "Module"),
            "global" => (rd::ScopeKind::Global, "Global"),
            "catch" => (rd::ScopeKind::Block, "Catch"),
            _ => (rd::ScopeKind::Block, "Block"),
        };
        Some(rd::Scope {
            kind,
            name: scope
                .name
                .clone()
                .filter(|n| !n.is_empty() && kind == rd::ScopeKind::Closure)
                .map_or_else(|| name.to_owned(), |n| format!("{name}: {n}")),
            variables_ref: scope.object.object_id.clone()?,
        })
    }

    fn property_variable(property: &cdp::PropertyDescriptor, is_scope: bool) -> rd::Variable {
        let evaluate_name = is_scope.then(|| property.name.clone());
        match (&property.value, &property.get) {
            (Some(value), _) => remote_variable(value, property.name.clone(), evaluate_name),
            (None, getter) => rd::Variable {
                name: property.name.clone(),
                value: if getter.is_some() {
                    "(...)"
                } else {
                    "undefined"
                }
                .to_owned(),
                type_name: "accessor".to_owned(),
                variables_ref: None,
                evaluate_name,
            },
        }
    }

    /// A value as a variable: a short preview, a type, and a handle when it
    /// can be expanded.
    fn remote_variable(
        object: &cdp::RemoteObject,
        name: String,
        evaluate_name: Option<String>,
    ) -> rd::Variable {
        rd::Variable {
            name,
            value: rd::cut_preview(&preview(object)),
            type_name: type_name(object),
            variables_ref: object.object_id.clone(),
            evaluate_name,
        }
    }

    fn type_name(object: &cdp::RemoteObject) -> String {
        match (&object.subtype, &object.class_name) {
            (Some(subtype), _) => subtype.clone(),
            (None, Some(class)) if object.kind == "object" => class.clone(),
            _ => object.kind.clone(),
        }
    }

    fn preview(object: &cdp::RemoteObject) -> String {
        if let Some(text) = &object.unserializable_value {
            return text.clone();
        }
        match (object.kind.as_str(), &object.value) {
            ("undefined", _) => return "undefined".to_owned(),
            ("string", Some(serde_json::Value::String(text))) => {
                return serde_json::to_string(text).unwrap_or_else(|_| text.clone());
            }
            (_, Some(value)) if object.kind != "object" => return value.to_string(),
            _ => {}
        }
        if object.subtype.as_deref() == Some("null") {
            return "null".to_owned();
        }
        let plain = object.subtype.is_none() && object.class_name.as_deref() == Some("Object");
        if let (true, Some(p)) = (plain, &object.preview) {
            let mut parts: Vec<String> = p
                .properties
                .iter()
                .map(|prop| {
                    let value = prop.value.clone().unwrap_or_default();
                    if prop.kind == "string" {
                        format!("{}: \"{value}\"", prop.name)
                    } else {
                        format!("{}: {value}", prop.name)
                    }
                })
                .collect();
            if p.overflow {
                parts.push("…".to_owned());
            }
            return format!("{{{}}}", parts.join(", "));
        }
        object
            .description
            .clone()
            .or_else(|| object.class_name.clone())
            .unwrap_or_else(|| object.kind.clone())
    }

    /// A column for the session model, which has none below 0. CDP columns
    /// are negative on the first line of a module that a wrapper shifts
    /// (Vitest's vite-node: -196 and -209 were recorded). Only the column is
    /// clamped: the line next to it is exact, and nothing here maps a
    /// position back to a source line by column.
    fn column_of(raw: Option<i32>) -> u32 {
        raw.map_or(0, |column| u32::try_from(column).unwrap_or(0))
    }

    /// Each script's source map, by script id: what a stop is mapped with.
    type FrameMaps = HashMap<String, Arc<Mapped>>;

    /// The source maps of a session: the URL each script names, and the maps
    /// read so far. A map is read when a stop first needs it.
    #[derive(Default)]
    struct StopMaps {
        /// Script id -> `sourceMapURL`.
        urls: HashMap<String, String>,
        /// Script id -> its map; `None` for one that is no use, so it is not
        /// read again at every stop.
        loaded: HashMap<String, Option<Arc<Mapped>>>,
    }

    impl StopMaps {
        fn note(&mut self, script: &cdp::ScriptParsed) {
            let Some(url) = script.source_map_url.as_deref().filter(|u| !u.is_empty()) else {
                return;
            };
            if self.urls.len() >= MAX_MAP_URLS || url.len() > MAX_INLINE_URL {
                tracing::debug!(script = %script.url, "a source map URL is not kept");
                return;
            }
            self.urls.insert(script.script_id.clone(), url.to_owned());
        }

        /// The maps for the frames of `paused`, reading those not read yet.
        /// A map that cannot be read gives no entry: its frames keep the
        /// generated position.
        async fn for_stop(
            &mut self,
            paused: &cdp::Paused,
            scripts: &HashMap<String, String>,
            root: &Path,
        ) -> FrameMaps {
            self.for_stop_with(paused, scripts, MAP_TIMEOUT, |script_url, map_url| {
                let root = root.to_path_buf();
                async move { load_map(&root, &script_url, &map_url).await }
            })
            .await
        }

        /// [`StopMaps::for_stop`] with the way a map is read and the time
        /// all of the stop's maps may take given.
        async fn for_stop_with<F, Fut>(
            &mut self,
            paused: &cdp::Paused,
            scripts: &HashMap<String, String>,
            budget: Duration,
            read: F,
        ) -> FrameMaps
        where
            F: Fn(String, String) -> Fut,
            Fut: Future<Output = Option<Mapped>>,
        {
            // The frames' scripts, innermost first, once each. Library
            // frames are never mapped, so their maps are not read.
            let mut in_stop: Vec<&str> = Vec::new();
            for frame in &paused.call_frames {
                let id = frame.location.script_id.as_str();
                let user_code = scripts.get(id).is_some_and(|url| !is_library_url(url));
                if user_code && self.urls.contains_key(id) && !in_stop.contains(&id) {
                    in_stop.push(id);
                }
            }
            let mut wanted: Vec<&str> = in_stop
                .iter()
                .copied()
                .filter(|id| !self.loaded.contains_key(*id))
                .collect();
            // Make room once, before reading, so a map this stop reads is
            // not dropped by a later one. Maps of this stop's frames stay.
            if self.loaded.len() + wanted.len() > MAX_LOADED_MAPS {
                self.loaded.retain(|id, _| in_stop.contains(&id.as_str()));
            }
            // A stop with more scripts than the table holds maps its
            // innermost frames; the outer ones keep the generated position.
            wanted.truncate(MAX_LOADED_MAPS.saturating_sub(self.loaded.len()));
            let started = tokio::time::Instant::now();
            for id in wanted {
                let (Some(script_url), Some(map_url)) = (scripts.get(id), self.urls.get(id)) else {
                    continue;
                };
                // The stop has a budget of its own, so a slow disk cannot
                // hold it for long.
                let left = budget.saturating_sub(started.elapsed());
                let result =
                    tokio::time::timeout(left, read(script_url.clone(), map_url.clone())).await;
                match result {
                    Ok(map) => {
                        self.loaded.insert(id.to_owned(), map.map(Arc::new));
                    }
                    // Not remembered: a later stop may do better.
                    Err(_) => tracing::warn!(script_url, "reading the source map took too long"),
                }
            }
            paused
                .call_frames
                .iter()
                .filter_map(|f| {
                    let id = &f.location.script_id;
                    let map = self.loaded.get(id)?.clone()?;
                    Some((id.clone(), map))
                })
                .collect()
        }
    }

    /// Whether a script is a library: Node's own or under `node_modules`.
    /// Its frames are shown as Node reports them.
    fn is_library_url(url: &str) -> bool {
        let path = rd::file_url_to_path(url).unwrap_or_else(|| url.to_owned());
        path.starts_with("node:") || path.contains("/node_modules/")
    }

    /// The original file, line and column for a generated position, or
    /// `None` when the map has nothing for it. The file is absolute, so the
    /// session turns it into a project path like any other frame's.
    fn original_position(
        mapped: &Mapped,
        root: &Path,
        line: u32,
        column: u32,
    ) -> Option<(String, u32, u32)> {
        let original = mapped.map.original_for(line, column)?;
        let (_, shown) = mapped
            .sources
            .iter()
            .find(|(raw, _)| raw == original.source)?;
        let absolute = if rd::paths::is_absolute(shown) {
            shown.clone()
        } else {
            rd::paths::join_native(root, shown)
                .to_string_lossy()
                .into_owned()
        };
        Some((absolute, original.position.line, original.position.column))
    }

    fn pause_info(
        paused: &cdp::Paused,
        scripts: &HashMap<String, String>,
        maps: &FrameMaps,
        cause: Cause,
        root: &Path,
    ) -> rd::PauseInfo {
        let reason = match paused.reason.as_str() {
            "Break on start" => rd::PauseReason::Entry,
            "exception" | "promiseRejection" => rd::PauseReason::Exception {
                message: paused
                    .data
                    .as_ref()
                    .and_then(|d| d.get("description"))
                    .and_then(|d| d.as_str())
                    .unwrap_or("exception")
                    .to_owned(),
            },
            _ if !paused.hit_breakpoints.is_empty() => rd::PauseReason::Breakpoint,
            "debugCommand" => rd::PauseReason::Breakpoint,
            _ => match cause {
                Cause::Step => rd::PauseReason::Step,
                Cause::Pause => rd::PauseReason::Pause,
                // A `debugger;` statement is reported as `other`.
                Cause::Unknown => rd::PauseReason::Breakpoint,
            },
        };
        let frames = paused
            .call_frames
            .iter()
            .map(|frame| {
                let url = scripts.get(&frame.location.script_id);
                let path = url
                    .and_then(|u| rd::file_url_to_path(u))
                    .or_else(|| url.cloned())
                    .unwrap_or_else(|| format!("script {}", frame.location.script_id));
                let is_library = is_library_url(&path);
                let line = frame.location.line_number;
                let column = column_of(frame.location.column_number);
                let mut location = rd::Location {
                    path_or_script: path,
                    line,
                    column,
                    generated: None,
                };
                // Library frames stay as Node reports them.
                if !is_library
                    && let Some(mapped) = maps.get(&frame.location.script_id)
                    && let Some((file, l, c)) = original_position(mapped, root, line, column)
                {
                    location = rd::Location {
                        path_or_script: file,
                        line: l,
                        column: c,
                        generated: Some(rd::Position { line, column }),
                    };
                }
                rd::Frame {
                    id: frame.call_frame_id.clone(),
                    name: frame.function_name.clone(),
                    location,
                    is_library,
                    scopes: frame.scope_chain.iter().filter_map(scope).collect(),
                }
            })
            .collect();
        rd::PauseInfo::new(reason, frames)
    }

    #[cfg(test)]
    mod stop_map_tests {
        use super::*;

        /// Generated line 3 is original line 1 of `src/math.ts`.
        const MAP: &str = r#"{"version":3,"sources":["math.ts"],"mappings":";;;AACA"}"#;

        fn script(id: &str, url: &str, map_url: Option<&str>) -> cdp::ScriptParsed {
            serde_json::from_value(serde_json::json!({
                "scriptId": id, "url": url, "startLine": 0, "startColumn": 0,
                "endLine": 9, "endColumn": 0, "sourceMapURL": map_url,
            }))
            .unwrap_or_else(|e| panic!("script: {e}"))
        }

        fn paused(frames: &[(&str, u32)]) -> cdp::Paused {
            let frames: Vec<_> = frames
                .iter()
                .enumerate()
                .map(|(i, (script_id, line))| {
                    serde_json::json!({
                        "callFrameId": format!("f{i}"), "functionName": "f",
                        "location": {"scriptId": script_id, "lineNumber": line, "columnNumber": 0},
                        "scopeChain": [], "this": {"type": "undefined"},
                    })
                })
                .collect();
            serde_json::from_value(serde_json::json!({
                "callFrames": frames, "reason": "other", "hitBreakpoints": ["b1"],
            }))
            .unwrap_or_else(|e| panic!("paused: {e}"))
        }

        /// The frames of a stop at `frames` (script id, line) as the session
        /// would show them, for the given scripts.
        async fn shown(
            root: &Path,
            scripts: &[cdp::ScriptParsed],
            frames: &[(&str, u32)],
        ) -> Vec<(String, u32, bool)> {
            let urls = scripts
                .iter()
                .map(|s| (s.script_id.clone(), s.url.clone()))
                .collect();
            let mut maps = StopMaps::default();
            for s in scripts {
                maps.note(s);
            }
            let stop = paused(frames);
            let loaded = maps.for_stop(&stop, &urls, root).await;
            pause_info(&stop, &urls, &loaded, Cause::Unknown, root)
                .frames
                .into_iter()
                .map(|f| {
                    (
                        f.location.path_or_script,
                        f.location.line,
                        f.location.generated.is_some(),
                    )
                })
                .collect()
        }

        fn file_url(path: &Path) -> String {
            rd::path_to_file_url(&path.to_string_lossy()).unwrap_or_else(|| panic!("no url"))
        }

        fn project() -> (tempfile::TempDir, PathBuf) {
            let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("tempdir: {e}"));
            let root = dir.path().join("app");
            std::fs::create_dir_all(root.join("src")).unwrap_or_else(|e| panic!("mkdir: {e}"));
            (dir, root)
        }

        #[tokio::test]
        async fn an_inline_map_maps_the_stop_to_the_original_line() {
            let (_keep, root) = project();
            let url = file_url(&root.join("src/math.js"));
            // MAP, base64 encoded.
            let inline = "data:application/json;base64,eyJ2ZXJzaW9uIjozLCJzb3VyY2VzIjpbIm1hdGgudHMiXSwibWFwcGluZ3MiOiI7OztBQUNBIn0=".to_owned();
            let got = shown(&root, &[script("1", &url, Some(&inline))], &[("1", 3)]).await;
            let expected = root.join("src").join("math.ts");
            assert_eq!(got, [(expected.to_string_lossy().into_owned(), 1, true)]);
        }

        #[tokio::test]
        async fn a_map_file_next_to_the_script_maps_every_frame_of_the_stack() {
            let (_keep, root) = project();
            std::fs::write(root.join("src/math.js.map"), MAP).unwrap_or_else(|e| panic!("{e}"));
            let math = file_url(&root.join("src/math.js"));
            let plain = file_url(&root.join("src/plain.js"));
            let got = shown(
                &root,
                &[
                    script("1", &math, Some("math.js.map")),
                    script("2", &plain, None),
                ],
                &[("1", 3), ("2", 7), ("1", 3)],
            )
            .await;
            let ts = root
                .join("src")
                .join("math.ts")
                .to_string_lossy()
                .into_owned();
            assert_eq!(got[0], (ts.clone(), 1, true));
            // No map: the position Node reported.
            assert_eq!(
                got[1],
                (rd::file_url_to_path(&plain).unwrap_or_default(), 7, false)
            );
            assert_eq!(got[2], (ts, 1, true));
        }

        #[tokio::test]
        async fn a_missing_or_broken_map_keeps_the_generated_position() {
            let (_keep, root) = project();
            std::fs::write(root.join("src/bad.js.map"), "{not json")
                .unwrap_or_else(|e| panic!("{e}"));
            let missing = file_url(&root.join("src/missing.js"));
            let bad = file_url(&root.join("src/bad.js"));
            let got = shown(
                &root,
                &[
                    script("1", &missing, Some("missing.js.map")),
                    script("2", &bad, Some("bad.js.map")),
                    script("3", &bad, Some("data:application/json;base64,!!!")),
                    script("4", &bad, Some("https://example.com/x.map")),
                ],
                &[("1", 3), ("2", 3), ("3", 3), ("4", 3)],
            )
            .await;
            assert_eq!(got.len(), 4, "{got:?}");
            assert!(
                got.iter().all(|(_, line, mapped)| *line == 3 && !mapped),
                "{got:?}"
            );
        }

        #[tokio::test]
        async fn a_library_frame_is_not_mapped() {
            let (_keep, root) = project();
            let lib = root.join("node_modules/pkg/index.js");
            std::fs::create_dir_all(lib.parent().unwrap_or(&root))
                .unwrap_or_else(|e| panic!("{e}"));
            std::fs::write(lib.with_extension("js.map"), MAP).unwrap_or_else(|e| panic!("{e}"));
            let got = shown(
                &root,
                &[script("1", &file_url(&lib), Some("index.js.map"))],
                &[("1", 3)],
            )
            .await;
            assert_eq!(got[0].1, 3);
            assert!(!got[0].2);
        }

        const INLINE: &str = "data:application/json;base64,eyJ2ZXJzaW9uIjozLCJzb3VyY2VzIjpbIm1hdGgudHMiXSwibWFwcGluZ3MiOiI7OztBQUNBIn0=";

        #[tokio::test]
        async fn a_stop_with_more_scripts_than_the_table_holds_keeps_its_inner_maps() {
            let (_keep, root) = project();
            // The innermost frame, then 40 more distinct scripts, library
            // frames among them: more maps than the table holds.
            let mut scripts = Vec::new();
            let mut frames = Vec::new();
            for i in 0..41 {
                let id = i.to_string();
                let url = if i % 5 == 4 {
                    file_url(&root.join("node_modules").join(format!("lib{i}.js")))
                } else {
                    file_url(&root.join("src").join(format!("m{i}.js")))
                };
                scripts.push(script(&id, &url, Some(INLINE)));
                frames.push(id);
            }
            let frame_refs: Vec<(&str, u32)> = frames.iter().map(|f| (f.as_str(), 3)).collect();
            let got = shown(&root, &scripts, &frame_refs).await;
            assert_eq!(got.len(), 41);
            assert!(got[0].2, "the innermost frame is mapped: {:?}", got[0]);
            assert!(
                got.iter().enumerate().all(|(i, f)| i % 5 != 4 || !f.2),
                "library frames are not mapped"
            );
            let mapped = got.iter().filter(|f| f.2).count();
            assert_eq!(mapped, MAX_LOADED_MAPS, "the table is full, not emptied");
        }

        #[tokio::test]
        async fn a_later_stop_makes_room_without_dropping_what_it_needs() {
            let (_keep, root) = project();
            let urls: Vec<String> = (0..40)
                .map(|i| file_url(&root.join("src").join(format!("m{i}.js"))))
                .collect();
            let scripts: Vec<_> = urls
                .iter()
                .enumerate()
                .map(|(i, url)| script(&i.to_string(), url, Some(INLINE)))
                .collect();
            let table: HashMap<String, String> = scripts
                .iter()
                .map(|s| (s.script_id.clone(), s.url.clone()))
                .collect();
            let mut maps = StopMaps::default();
            for s in &scripts {
                maps.note(s);
            }
            let first: Vec<(String, u32)> = (0..30).map(|i| (i.to_string(), 3)).collect();
            let first_refs: Vec<(&str, u32)> =
                first.iter().map(|(i, l)| (i.as_str(), *l)).collect();
            maps.for_stop(&paused(&first_refs), &table, &root).await;
            assert_eq!(maps.loaded.len(), 30);
            // Scripts 25..40 and the 30 held do not fit together: the maps this
            // stop does not use go, the ones it does use (25..30) stay.
            let second: Vec<(String, u32)> = (25..40).map(|i: u32| (i.to_string(), 3)).collect();
            let second_refs: Vec<(&str, u32)> =
                second.iter().map(|(i, l)| (i.as_str(), *l)).collect();
            let loaded = maps.for_stop(&paused(&second_refs), &table, &root).await;
            assert_eq!(loaded.len(), 15, "every frame of the stop is mapped");
            assert!(maps.loaded.len() <= MAX_LOADED_MAPS);
        }

        #[tokio::test]
        async fn a_position_the_map_has_nothing_for_keeps_the_generated_one() {
            let (_keep, root) = project();
            let url = file_url(&root.join("src").join("math.js"));
            // MAP has a segment on generated line 3 only.
            let got = shown(
                &root,
                &[script("1", &url, Some(INLINE))],
                &[("1", 3), ("1", 5), ("1", 0)],
            )
            .await;
            assert_eq!(got.len(), 3);
            assert!(got[0].2 && got[0].1 == 1, "{got:?}");
            assert_eq!((got[1].1, got[1].2), (5, false), "{got:?}");
            assert_eq!((got[2].1, got[2].2), (0, false), "{got:?}");
        }

        #[tokio::test]
        async fn a_map_that_takes_too_long_is_given_up_and_tried_again_later() {
            let (_keep, root) = project();
            let url = file_url(&root.join("src").join("math.js"));
            let s = script("1", &url, Some(INLINE));
            let urls: HashMap<String, String> = HashMap::from([("1".to_owned(), s.url.clone())]);
            let mut maps = StopMaps::default();
            maps.note(&s);
            let stop = paused(&[("1", 3)]);
            let started = std::time::Instant::now();
            let got = maps
                .for_stop_with(&stop, &urls, Duration::from_millis(50), |_, _| {
                    std::future::pending::<Option<Mapped>>()
                })
                .await;
            assert!(got.is_empty(), "no map: the generated position stays");
            assert!(started.elapsed() < Duration::from_secs(5));
            assert!(maps.loaded.is_empty(), "a timeout is not remembered");
            // The next stop reads it.
            let got = maps.for_stop(&stop, &urls, &root).await;
            assert_eq!(got.len(), 1);
        }

        #[test]
        fn the_tables_stay_bounded() {
            let mut maps = StopMaps::default();
            for i in 0..MAX_MAP_URLS + 10 {
                maps.note(&script(&i.to_string(), "file:///a.js", Some("a.js.map")));
            }
            assert_eq!(maps.urls.len(), MAX_MAP_URLS);
            let huge = format!("data:{}", "x".repeat(MAX_INLINE_URL + 1));
            let mut maps = StopMaps::default();
            maps.note(&script("1", "file:///a.js", Some(&huge)));
            assert!(maps.urls.is_empty());
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn object(json: serde_json::Value) -> cdp::RemoteObject {
            serde_json::from_value(json).unwrap_or_else(|e| panic!("bad test data: {e}"))
        }

        #[test]
        fn values_are_shown_the_way_a_debugger_shows_them() {
            let text = |j| preview(&object(j));
            assert_eq!(
                text(serde_json::json!({"type": "string", "value": "a\"b"})),
                "\"a\\\"b\""
            );
            assert_eq!(text(serde_json::json!({"type": "number", "value": 4})), "4");
            assert_eq!(
                text(serde_json::json!({"type": "number", "unserializableValue": "NaN"})),
                "NaN"
            );
            assert_eq!(text(serde_json::json!({"type": "undefined"})), "undefined");
            assert_eq!(
                text(serde_json::json!({"type": "object", "subtype": "null", "value": null})),
                "null"
            );
            assert_eq!(
                text(serde_json::json!({
                    "type": "object", "subtype": "array", "className": "Array",
                    "description": "Array(3)", "objectId": "1"
                })),
                "Array(3)"
            );
            assert_eq!(
                text(serde_json::json!({
                    "type": "object", "className": "Object", "description": "Object",
                    "objectId": "2",
                    "preview": {"type": "object", "overflow": true, "properties": [
                        {"name": "a", "type": "number", "value": "1"},
                        {"name": "s", "type": "string", "value": "x"}
                    ]}
                })),
                "{a: 1, s: \"x\", …}"
            );
        }

        /// `params` of the first recorded event named `method` (see
        /// `crates/cdp-client/tests/data/vitest-session.json`: the real Vitest
        /// worker, whose vite-node wrapper makes columns negative).
        fn recorded(method: &str) -> serde_json::Value {
            let doc: serde_json::Value = serde_json::from_str(include_str!(
                "../../cdp-client/tests/data/vitest-session.json"
            ))
            .unwrap_or_else(|e| panic!("bad recording: {e}"));
            doc["messages"]
                .as_array()
                .and_then(|all| all.iter().find(|m| m["msg"]["method"] == method))
                .map(|m| m["msg"]["params"].clone())
                .unwrap_or_else(|| panic!("no recorded {method}"))
        }

        fn script_urls(parsed: &cdp::ScriptParsed) -> HashMap<String, String> {
            HashMap::from([(parsed.script_id.clone(), parsed.url.clone())])
        }

        #[test]
        fn a_vitest_stop_decodes_and_keeps_its_lines() {
            let parsed: cdp::ScriptParsed =
                serde_json::from_value(recorded("Debugger.scriptParsed"))
                    .unwrap_or_else(|e| panic!("scriptParsed: {e}"));
            assert_eq!(parsed.start_column, -209);
            let raw = recorded("Debugger.paused");
            let paused: cdp::Paused =
                serde_json::from_value(raw.clone()).unwrap_or_else(|e| panic!("paused: {e}"));
            // The negative columns of the function and of the scopes decoded.
            assert_eq!(
                paused.call_frames[0]
                    .function_location
                    .as_ref()
                    .and_then(|l| l.column_number),
                Some(-196)
            );
            let info = pause_info(
                &paused,
                &script_urls(&parsed),
                &FrameMaps::new(),
                Cause::Unknown,
                Path::new(""),
            );
            let lines: Vec<u32> = raw["callFrames"]
                .as_array()
                .unwrap_or_else(|| panic!("no frames"))
                .iter()
                .map(|f| {
                    f["location"]["lineNumber"]
                        .as_u64()
                        .and_then(|l| u32::try_from(l).ok())
                        .unwrap_or_else(|| panic!("no line"))
                })
                .collect();
            assert!(!lines.is_empty());
            assert_eq!(
                info.frames
                    .iter()
                    .map(|f| f.location.line)
                    .collect::<Vec<_>>(),
                lines,
                "lines are exact"
            );
        }

        #[test]
        fn a_negative_column_is_clamped_to_zero_and_the_line_stays() {
            let parsed: cdp::ScriptParsed =
                serde_json::from_value(recorded("Debugger.scriptParsed"))
                    .unwrap_or_else(|e| panic!("scriptParsed: {e}"));
            // A stop on the first line of a wrapped module reports the
            // wrapper's offset as the column (-196 was recorded).
            let mut raw = recorded("Debugger.paused");
            raw["callFrames"][0]["location"] = serde_json::json!({
                "scriptId": parsed.script_id, "lineNumber": 0, "columnNumber": -196
            });
            let paused: cdp::Paused =
                serde_json::from_value(raw).unwrap_or_else(|e| panic!("paused: {e}"));
            let info = pause_info(
                &paused,
                &script_urls(&parsed),
                &FrameMaps::new(),
                Cause::Unknown,
                Path::new(""),
            );
            assert_eq!(info.frames[0].location.line, 0);
            assert_eq!(info.frames[0].location.column, 0);
            assert_eq!(column_of(None), 0);
            assert_eq!(column_of(Some(7)), 7);
            assert_eq!(column_of(Some(i32::MIN)), 0);
        }

        #[test]
        fn only_scopes_with_a_handle_are_listed_and_closures_are_named() {
            let scope = |kind: &str, name: Option<&str>, id: Option<&str>| cdp::Scope {
                kind: kind.to_owned(),
                object: object(serde_json::json!({"type": "object", "objectId": id})),
                name: name.map(str::to_owned),
                start_location: None,
                end_location: None,
            };
            assert!(super::scope(&scope("local", None, None)).is_none());
            let closure = super::scope(&scope("closure", Some("make"), Some("7")));
            assert_eq!(
                closure.as_ref().map(|s| s.name.as_str()),
                Some("Closure: make")
            );
            assert_eq!(closure.map(|s| s.kind), Some(rd::ScopeKind::Closure));
            let with = super::scope(&scope("with", None, Some("8")));
            assert_eq!(with.map(|s| s.kind), Some(rd::ScopeKind::Block));
        }
    }
}

/// The scripted debugger for tests and the headless binary (feature
/// `testing`): it wraps [`ferrule_run_debug::fake_debug::FakeDebug`], plays
/// the script to the next stop after every command, and has no process.
#[cfg(feature = "testing")]
pub mod fake {
    use super::{BoxFuture, Connection, DebugBackend, DebugConnector, Evaluation};
    use ferrule_run_debug::fake_debug::FakeDebug;
    use ferrule_run_debug::{DebugCommand, DebugError, DebugEvent};
    use std::sync::{Arc, Mutex};
    use tokio::sync::mpsc;
    use tokio_util::sync::CancellationToken;

    /// Builds a fresh scripted program for each session.
    pub struct FakeConnector {
        make: Box<dyn Fn() -> FakeDebug + Send + Sync>,
    }

    impl FakeConnector {
        /// A connector whose sessions play the program `make` returns.
        pub fn new(make: impl Fn() -> FakeDebug + Send + Sync + 'static) -> Self {
            Self {
                make: Box::new(make),
            }
        }
    }

    struct Fake {
        program: Mutex<FakeDebug>,
        events: mpsc::Sender<DebugEvent>,
    }

    impl Fake {
        fn send(&self, events: Vec<DebugEvent>) {
            for event in events {
                // A full queue means the driver is gone; nothing to tell.
                let _ = self.events.try_send(event);
            }
        }
    }

    impl DebugBackend for Fake {
        fn command(&self, command: DebugCommand) -> BoxFuture<'_, Result<(), DebugError>> {
            Box::pin(async move {
                let events = {
                    let mut program = self
                        .program
                        .lock()
                        .map_err(|_| DebugError::Backend("fake debugger poisoned".into()))?;
                    let mut out = match command {
                        DebugCommand::Resume => program.resume()?,
                        DebugCommand::StepOver => program.step_over()?,
                        DebugCommand::StepInto => program.step_into()?,
                        DebugCommand::StepOut => program.step_out()?,
                        DebugCommand::Pause => program.pause()?,
                        DebugCommand::Stop => program.stop()?,
                        DebugCommand::Variables | DebugCommand::Evaluate => {
                            return Err(DebugError::Backend("not in this slice".into()));
                        }
                    };
                    if !matches!(command, DebugCommand::Stop | DebugCommand::Pause) {
                        out.extend(program.advance());
                    }
                    out
                };
                self.send(events);
                Ok(())
            })
        }

        fn set_breakpoints(
            &self,
            _path: &str,
            breakpoints: &[ferrule_run_debug::Breakpoint],
        ) -> BoxFuture<'_, Result<(), DebugError>> {
            // The scripted program has code on every line.
            let states = breakpoints
                .iter()
                .map(|bp| DebugEvent::BreakpointState {
                    id: bp.id,
                    state: if bp.enabled {
                        ferrule_run_debug::BreakpointState::Verified { line: bp.line }
                    } else {
                        ferrule_run_debug::BreakpointState::Unverified {
                            reason: "The breakpoint is disabled".to_owned(),
                        }
                    },
                })
                .collect();
            self.send(states);
            Box::pin(async { Ok(()) })
        }

        fn variables(
            &self,
            reference: &str,
            start: usize,
            count: usize,
        ) -> BoxFuture<'_, Result<ferrule_run_debug::VariablesPage, DebugError>> {
            let reference = reference.to_owned();
            Box::pin(async move {
                self.program
                    .lock()
                    .map_err(|_| DebugError::Backend("fake debugger poisoned".into()))?
                    .variables(&reference, start, count)
            })
        }

        /// The scripted program has no interpreter: an expression is a
        /// variable name that the script served as a child of any scope, a
        /// number literal, or `throw <text>`.
        fn evaluate(
            &self,
            _frame: &str,
            expression: &str,
        ) -> BoxFuture<'_, Result<Evaluation, DebugError>> {
            let expression = expression.trim().to_owned();
            Box::pin(async move {
                if let Some(text) = expression.strip_prefix("throw ") {
                    return Ok(Evaluation::Thrown(text.to_owned()));
                }
                if expression.parse::<f64>().is_ok() {
                    return Ok(Evaluation::Value(ferrule_run_debug::Variable {
                        name: String::new(),
                        value: expression,
                        type_name: "number".to_owned(),
                        variables_ref: None,
                        evaluate_name: None,
                    }));
                }
                Ok(Evaluation::Thrown(format!(
                    "ReferenceError: {expression} is not defined"
                )))
            })
        }

        fn close(&self) -> BoxFuture<'_, ()> {
            Box::pin(async {})
        }
    }

    impl DebugConnector for FakeConnector {
        fn connect(
            &self,
            _port: u16,
            _root: std::path::PathBuf,
            _cancel: CancellationToken,
        ) -> BoxFuture<'_, Result<Connection, DebugError>> {
            Box::pin(async move {
                let (tx, rx) = mpsc::channel(256);
                let fake = Arc::new(Fake {
                    program: Mutex::new((self.make)()),
                    events: tx,
                });
                let first = {
                    let mut program = fake
                        .program
                        .lock()
                        .map_err(|_| DebugError::Backend("fake debugger poisoned".into()))?;
                    let mut events = program.start()?;
                    events.extend(program.advance());
                    events
                };
                fake.send(first);
                Ok(Connection {
                    backend: fake,
                    events: rx,
                    failure: super::FailureSlot::default(),
                })
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn node(args: &[&str], env: &[(&str, &str)]) -> RunConfig {
        RunConfig {
            id: "c".into(),
            name: "c".into(),
            kind: RunKind::Node {
                file: "main.js".into(),
            },
            cwd: String::new(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            env: env
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect::<BTreeMap<_, _>>(),
            package_manager: None,
        }
    }

    #[test]
    fn inspector_flags_in_a_configuration_are_refused() {
        assert!(check_debuggable(&node(&[], &[])).is_ok());
        assert!(check_debuggable(&node(&["--verbose", "x"], &[("A", "b")])).is_ok());
        for arg in [
            "--inspect",
            "--inspect-brk=0.0.0.0:9229",
            "--inspect-port=1",
        ] {
            let err = check_debuggable(&node(&[arg], &[])).unwrap_err();
            assert_eq!(err.kind, IpcErrorKind::InvalidArgument, "{arg}");
        }
        for key in ["NODE_OPTIONS", "node_options"] {
            let err =
                check_debuggable(&node(&[], &[(key, "--max-old-space-size=1 --inspect-brk")]))
                    .unwrap_err();
            assert_eq!(err.kind, IpcErrorKind::InvalidArgument, "{key}");
        }
        assert!(
            check_debuggable(&node(&[], &[("NODE_OPTIONS", "--max-old-space-size=1")])).is_ok()
        );
    }

    #[test]
    fn only_node_files_are_debugged() {
        let mut config = node(&[], &[]);
        config.kind = RunKind::NpmScript {
            script: "dev".into(),
        };
        assert_eq!(
            check_debuggable(&config).unwrap_err().kind,
            IpcErrorKind::InvalidArgument
        );
    }

    #[test]
    fn a_free_port_is_a_loopback_port() {
        assert!(free_port().unwrap() > 0);
    }

    #[test]
    fn events_map_to_ipc() {
        let paused = rd::DebugEvent::Paused(rd::PauseInfo::new(
            rd::PauseReason::Exception {
                message: "boom".into(),
            },
            vec![rd::Frame {
                id: "1".into(),
                name: "f".into(),
                location: rd::Location {
                    path_or_script: "a.ts".into(),
                    line: 3,
                    column: 2,
                    generated: Some(rd::Position { line: 9, column: 1 }),
                },
                is_library: true,
                scopes: Vec::new(),
            }],
        ));
        let Some(ipc::DebugEventKind::Paused {
            reason,
            frames,
            selected,
            ..
        }) = to_ipc(&paused)
        else {
            panic!("expected paused");
        };
        assert_eq!(
            reason,
            ipc::DebugPauseReason::Exception {
                message: "boom".into()
            }
        );
        assert_eq!(selected, 0);
        assert_eq!(frames[0].location.generated.unwrap().line, 9);
        assert!(frames[0].is_library);
        assert!(to_ipc(&rd::DebugEvent::Output { text: "x".into() }).is_none());
    }

    /// A stop whose top frames are at `frames` (path, is_library), as `to_ipc`
    /// would hand them over, and what `project_relative` shows for them.
    fn shown_paths(root: &Path, frames: &[(String, bool)]) -> Vec<String> {
        let frames = frames
            .iter()
            .map(|(path, is_library)| rd::Frame {
                id: path.clone(),
                name: "f".into(),
                location: rd::Location {
                    path_or_script: path.clone(),
                    line: 6,
                    column: 4,
                    generated: None,
                },
                is_library: *is_library,
                scopes: Vec::new(),
            })
            .collect();
        let paused =
            rd::DebugEvent::Paused(rd::PauseInfo::new(rd::PauseReason::Breakpoint, frames));
        let Some(mut kind) = to_ipc(&paused) else {
            panic!("expected an event");
        };
        project_relative(&mut kind, &canonical_root(root));
        let ipc::DebugEventKind::Paused { frames, .. } = kind else {
            panic!("expected paused");
        };
        // Only the path may change: the line and column are as Node said.
        assert!(
            frames
                .iter()
                .all(|f| f.location.line == 6 && f.location.column == 4)
        );
        frames
            .into_iter()
            .map(|f| f.location.path_or_script)
            .collect()
    }

    fn touch(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "x\n").unwrap();
    }

    fn text(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn project_files_of_a_stop_are_shown_relative_and_the_rest_stay_as_they_are() {
        let base = tempfile::tempdir().unwrap();
        let root = base.path().join("app");
        let inside = root.join("src/math.test.ts");
        let library = root.join("node_modules/vitest/dist/run.js");
        let outside = base.path().join("elsewhere/lib.js");
        for file in [&inside, &library, &outside] {
            touch(file);
        }
        let gone = root.join("src/gone.ts");
        let shown = shown_paths(
            &root,
            &[
                (text(&inside), false),
                // The caller decided on the absolute path: a library frame.
                (text(&library), true),
                (text(&outside), false),
                ("node:vm".to_owned(), true),
                ("script 12".to_owned(), false),
                (text(&gone), false),
                // A path that goes round: the same file.
                (text(&root.join("src/../src/math.test.ts")), false),
            ],
        );
        assert_eq!(shown[0], "src/math.test.ts");
        assert_eq!(shown[1], text(&library), "library frames stay absolute");
        assert_eq!(shown[2], text(&outside), "files outside the root stay");
        assert_eq!(shown[3], "node:vm");
        assert_eq!(shown[4], "script 12");
        assert_eq!(shown[5], text(&gone), "a file that is not there stays");
        assert_eq!(shown[6], "src/math.test.ts");
    }

    #[test]
    fn a_folder_that_only_shares_a_name_prefix_is_not_inside_the_root() {
        let base = tempfile::tempdir().unwrap();
        let root = base.path().join("app");
        let mine = root.join("a.js");
        let sibling = base.path().join("app-extra/b.js");
        touch(&mine);
        touch(&sibling);
        let shown = shown_paths(&root, &[(text(&mine), false), (text(&sibling), false)]);
        // A string prefix would call `app-extra/b.js` a file of `app`.
        assert_eq!(shown, ["a.js".to_owned(), text(&sibling)]);
    }

    /// The same folder under two spellings, as on macOS (`/var` is
    /// `/private/var`): the root is given one way, Node reports the other.
    #[cfg(unix)]
    #[test]
    fn a_root_and_a_file_that_spell_the_folder_differently_match() {
        let base = tempfile::tempdir().unwrap();
        let real = base.path().join("real");
        touch(&real.join("src/a.js"));
        let link = base.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let via_real = text(&real.join("src/a.js"));
        let via_link = text(&link.join("src/a.js"));
        assert_eq!(shown_paths(&link, &[(via_real, false)]), ["src/a.js"]);
        assert_eq!(shown_paths(&real, &[(via_link, false)]), ["src/a.js"]);
    }

    /// Windows spells a folder several ways: drive letter in either case,
    /// `/` or `\`, a short 8.3 name in a temp folder, the `\\?\` prefix
    /// the file system returns. Not run on Linux or macOS.
    #[cfg(windows)]
    #[test]
    fn windows_spellings_of_one_folder_match() {
        let dir = tempfile::tempdir().unwrap();
        touch(&dir.path().join("src/a.js"));
        let plain = text(&dir.path().join("src").join("a.js"));
        let lower = format!("{}{}", plain[..1].to_lowercase(), &plain[1..]);
        let upper = format!("{}{}", plain[..1].to_uppercase(), &plain[1..]);
        let forward = plain.replace('\\', "/");
        let verbatim = format!(r"\\?\{upper}");
        for spelling in [plain, lower, upper, forward, verbatim] {
            assert_eq!(
                shown_paths(dir.path(), &[(spelling.clone(), false)]),
                ["src/a.js"],
                "{spelling}"
            );
        }
    }

    #[tokio::test]
    async fn an_empty_registry_shuts_down_at_once() {
        let sink: Arc<dyn EventSink> = Arc::new(crate::events::NoEvents);
        let breakpoints = Breakpoints::load(
            PathBuf::from("unused.json"),
            PathBuf::from("unused"),
            sink.clone(),
        );
        let debugs = Debugs::new(sink, None, breakpoints);
        debugs.shut_down().await;
        assert_eq!(debugs.count(), 0);
        assert!(debugs.get(1).is_err());
    }
}
