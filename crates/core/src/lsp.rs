//! One language server of a project (`docs/ARCHITECTURE.md`, 4.7): finding
//! the program a definition in `languages/servers/` names, checking its
//! start condition, starting it lazily, mirroring documents from the Rust
//! buffer, storing its diagnostics and reporting its status. The servers of
//! a project together are [`crate::lsp_servers::LspServers`].
//!
//! Lock order: a document's lock may be held while calling into this service
//! (and the supervisor); this service never takes a document lock while
//! holding its own locks.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use ferrule_buffer::LspChange;
use ferrule_ipc::{self as ipc, IpcError, IpcErrorKind};
use ferrule_lsp_client::lsp_types::notification::DidChangeWatchedFiles;
use ferrule_lsp_client::lsp_types::{
    self as lsp, DiagnosticSeverity, DiagnosticTag, DidChangeWatchedFilesParams, FileChangeType,
    FileEvent, NumberOrString, Position, PublishDiagnosticsParams, Range,
    TextDocumentContentChangeEvent,
};
use ferrule_lsp_client::{
    ClientHooks, LspError, ResponseError, ServerCommand, ServerConfig, ServerState, Supervisor,
    find_in_dir, find_on_path, is_executable, is_node_script, path_to_uri, uri_to_path,
};
use ferrule_project::{Project, Workspace};
use serde_json::{Value, json};

use crate::convert::to_u32;
use crate::events::{EventSink, SessionEvent};
use crate::lsp_servers::Shared;
use crate::server_defs::{ServerDef, configured_program};
use crate::session::{DocHandle, DocState, Session};

/// Identifies one server run: our supervisor instance and its generation.
pub(crate) type SyncKey = (u64, u64);

pub(crate) struct LanguageService {
    /// Position among the project's servers (also the key of its sync state
    /// in [`DocState`] and of its diagnostics).
    pub index: usize,
    pub def: &'static ServerDef,
    project: Arc<Project>,
    sink: Arc<dyn EventSink>,
    settings_file: PathBuf,
    session: Weak<Session>,
    shared: Arc<Shared>,
    inner: Mutex<Inner>,
}

struct Inner {
    supervisor: Option<(u64, Supervisor)>,
    /// The project was closed: no server may start any more.
    closed: bool,
    next_instance: u64,
    status: ipc::ServerStatus,
    program: Option<PathBuf>,
    workspace: Option<Workspace>,
    ts_version: Option<String>,
    /// The start condition's last answer (`None`: not checked yet, or a
    /// file it depends on changed since).
    applicable: Option<bool>,
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Plain data; a panic elsewhere does not leave it inconsistent.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Maps a language server error to an IPC error.
pub(crate) fn lsp_error(err: LspError) -> IpcError {
    match err {
        LspError::Cancelled => IpcError::new(IpcErrorKind::Cancelled, "cancelled"),
        LspError::NotRunning | LspError::Closed => {
            IpcError::new(IpcErrorKind::Conflict, "the language server is not running")
        }
        LspError::Spawn(message) => IpcError::new(IpcErrorKind::Io, message),
        other => IpcError::new(IpcErrorKind::Internal, other.to_string()),
    }
}

/// The LSP version of a document version.
pub(crate) fn lsp_version(version: u32) -> i32 {
    i32::try_from(version).unwrap_or(i32::MAX)
}

fn to_lsp_change(change: &LspChange) -> TextDocumentContentChangeEvent {
    let pos = |p: ferrule_buffer::LinePos| Position::new(to_u32(p.line), to_u32(p.character));
    TextDocumentContentChangeEvent {
        range: Some(Range::new(pos(change.start), pos(change.end))),
        range_length: None,
        text: change.text.clone(),
    }
}

impl LanguageService {
    pub fn new(
        index: usize,
        def: &'static ServerDef,
        project: Arc<Project>,
        sink: Arc<dyn EventSink>,
        settings_file: PathBuf,
        session: Weak<Session>,
        shared: Arc<Shared>,
    ) -> Self {
        Self {
            index,
            def,
            project,
            sink,
            settings_file,
            session,
            shared,
            inner: Mutex::new(Inner {
                supervisor: None,
                closed: false,
                next_instance: 0,
                status: ipc::ServerStatus {
                    name: def.name.clone(),
                    state: ipc::ServerStateKind::NotStarted,
                    message: String::new(),
                    detail: String::new(),
                },
                program: None,
                workspace: None,
                ts_version: None,
                applicable: None,
            }),
        }
    }

    /// Display name ("TypeScript").
    pub fn name(&self) -> &'static str {
        let def: &'static ServerDef = self.def;
        &def.name
    }

    /// Whether this server serves documents of `language_id`.
    pub fn serves(&self, language_id: &str) -> bool {
        self.def.serves(language_id)
    }

    pub fn status(&self) -> ipc::ServerStatus {
        lock(&self.inner).status.clone()
    }

    /// Whether the status belongs in the list the UI shows: a server the
    /// project always needs, or one that was started (or tried to).
    pub fn listed(&self) -> bool {
        let inner = lock(&self.inner);
        self.def.start_when.is_none()
            || inner.supervisor.is_some()
            || inner.status.state != ipc::ServerStateKind::NotStarted
    }

    pub fn capabilities(&self) -> Option<Arc<lsp::ServerCapabilities>> {
        self.supervisor()?.1.capabilities()
    }

    pub fn running(&self) -> Option<Supervisor> {
        self.supervisor().map(|(_, supervisor)| supervisor)
    }

    fn supervisor(&self) -> Option<(u64, Supervisor)> {
        lock(&self.inner).supervisor.clone()
    }

    fn set_status(
        &self,
        inner: &mut Inner,
        state: ipc::ServerStateKind,
        message: String,
        extra: &str,
    ) -> ipc::ServerStatus {
        inner.status = ipc::ServerStatus {
            name: self.def.name.clone(),
            state,
            message,
            detail: self.detail(inner, extra),
        };
        inner.status.clone()
    }

    fn detail(&self, inner: &Inner, extra: &str) -> String {
        let mut lines: Vec<String> = Vec::new();
        if !extra.is_empty() {
            lines.push(extra.to_owned());
        }
        if let Some(program) = &inner.program {
            let info = inner
                .supervisor
                .as_ref()
                .and_then(|(_, s)| s.server_info())
                .map(|i| format!(" ({i})"))
                .unwrap_or_default();
            lines.push(format!("Server: {}{info}", program.display()));
        }
        if let Some(version) = &inner.ts_version {
            lines.push(format!("TypeScript {version}"));
        }
        // tsconfig files and workspace packages are what the TypeScript
        // server's answers depend on; other servers do not report them.
        if self.def.id == "typescript"
            && let Some(ws) = &inner.workspace
        {
            let list = |items: &[String]| {
                let mut text = items.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
                if items.len() > 5 {
                    text.push_str(&format!(", … ({} in total)", items.len()));
                }
                text
            };
            if ws.config_files.is_empty() {
                lines.push("No tsconfig.json or jsconfig.json found".into());
            } else {
                lines.push(format!("Config files: {}", list(&ws.config_files)));
            }
            let manager = ws
                .package_manager
                .map(|m| format!(" ({})", m.name()))
                .unwrap_or_default();
            if ws.packages.is_empty() {
                lines.push(format!("No workspace packages{manager}"));
            } else {
                lines.push(format!(
                    "Workspace packages{manager}: {}",
                    list(&ws.packages)
                ));
            }
        }
        lines.join("\n")
    }

    /// Finds the server: project `node_modules/.bin`, then the user setting,
    /// then `PATH`. A Node script also needs `node` on `PATH`.
    fn locate(&self) -> Result<PathBuf, String> {
        let program = self.def.program.as_str();
        let local_bin = self.project.root().join("node_modules").join(".bin");
        let found = match find_in_dir(&local_bin, program) {
            Some(path) => path,
            None => {
                let configured = match &self.def.setting {
                    Some(setting) => configured_program(&self.settings_file, setting)?
                        .map(|path| (setting, path)),
                    None => None,
                };
                match configured {
                    Some((_, path)) if is_executable(&path) => path,
                    Some((setting, path)) => {
                        return Err(format!(
                            "{setting} is set to {}, which is not an executable file",
                            path.display()
                        ));
                    }
                    None => find_on_path(program).ok_or_else(|| {
                        format!(
                            "{program} was not found in the project's node_modules/.bin or on PATH; {}",
                            self.def.install_hint
                        )
                    })?,
                }
            }
        };
        if is_node_script(&found) && find_on_path("node").is_none() {
            return Err(format!(
                "Node.js was not found on PATH; it is needed to run {}. Install Node.js 22 or newer",
                found.display()
            ));
        }
        Ok(found)
    }

    /// Starts the server if the project needs it and it is not running yet.
    /// Blocking (file system checks, workspace detection): call from a
    /// blocking task inside the runtime.
    pub fn ensure_started(self: &Arc<Self>) {
        let status = {
            let mut inner = lock(&self.inner);
            if inner.supervisor.is_some() || inner.closed {
                return;
            }
            let workspace = self.project.detect_workspace();
            if let Some(when) = &self.def.start_when {
                let root = self.project.root();
                let applicable = *inner
                    .applicable
                    .get_or_insert_with(|| when.holds(root, &workspace.packages));
                if !applicable {
                    return;
                }
            }
            match self.locate() {
                Err(problem) => {
                    let message = format!("{}: not available", self.def.name);
                    let status = self.set_status(
                        &mut inner,
                        ipc::ServerStateKind::NotFound,
                        message,
                        &problem,
                    );
                    tracing::warn!(server = %self.def.name, "{problem}");
                    status
                }
                Ok(program) => {
                    let root = self.project.root().to_path_buf();
                    let mut config = ServerConfig::new(
                        self.def.name.clone(),
                        ServerCommand {
                            program: program.clone(),
                            args: self.def.args.clone(),
                            cwd: root.clone(),
                            env: Vec::new(),
                        },
                        root.clone(),
                    );
                    config.workspace_folders =
                        workspace.packages.iter().map(|p| root.join(p)).collect();
                    config.initialization_options = self.def.initialization_options.clone();
                    inner.next_instance += 1;
                    let instance = inner.next_instance;
                    let hooks = Arc::new(Hooks {
                        service: Arc::downgrade(self),
                        instance,
                    });
                    tracing::info!(server = %self.def.name, program = ?program, "starting language server");
                    inner.program = Some(program);
                    inner.workspace = Some(workspace);
                    inner.ts_version = None;
                    inner.supervisor = Some((instance, Supervisor::start(config, hooks)));
                    let message = format!("{}: starting", self.def.name);
                    self.set_status(&mut inner, ipc::ServerStateKind::Starting, message, "")
                }
            }
        };
        self.sink.emit(SessionEvent::ServerStatus(status));
    }

    /// Mirrors a document to the server: `didOpen` (full text) if the running
    /// server has not seen it, else the queued changes. Call with the
    /// document lock held, right after applying `changes`.
    pub fn sync(&self, doc: &DocHandle, state: &mut DocState, changes: &[LspChange]) {
        let (Some(language), Some(uri)) = (doc.lsp_language, &doc.uri) else {
            return;
        };
        if !self.serves(language) {
            return;
        }
        let Some((instance, supervisor)) = self.supervisor() else {
            return;
        };
        let Some(generation) = supervisor.generation() else {
            // Not running: `started` opens every document later.
            return;
        };
        let key = (instance, generation);
        let version = lsp_version(state.doc.version());
        if state.lsp_keys.get(&self.index) == Some(&key) {
            if !changes.is_empty() {
                let changes = changes.iter().map(to_lsp_change).collect();
                supervisor.did_change(generation, uri, version, changes, || state.doc.text());
            }
        } else if supervisor.did_open(generation, uri.clone(), language, version, state.doc.text())
        {
            state.lsp_keys.insert(self.index, key);
        }
    }

    /// Makes sure the server has the document's current text and returns the
    /// supervisor to send a request to, or `None` if it is not running.
    pub fn prepare_request(&self, doc: &DocHandle, state: &mut DocState) -> Option<Supervisor> {
        self.sync(doc, state, &[]);
        let (instance, supervisor) = self.supervisor()?;
        let generation = supervisor.generation()?;
        if state.lsp_keys.get(&self.index) != Some(&(instance, generation)) {
            return None;
        }
        if let Some(uri) = &doc.uri {
            supervisor.flush(uri);
        }
        Some(supervisor)
    }

    /// `didSave` after the document was written.
    pub fn saved(&self, doc: &DocHandle, state: &DocState) {
        if let (Some(uri), Some((instance, supervisor))) = (&doc.uri, self.supervisor())
            && let Some(generation) = supervisor.generation()
            && state.lsp_keys.get(&self.index) == Some(&(instance, generation))
        {
            supervisor.did_save(generation, uri);
        }
    }

    /// `didClose` when the document was closed.
    pub fn closed(&self, doc: &DocHandle, state: &mut DocState) {
        if let (Some(uri), Some((instance, supervisor))) = (&doc.uri, self.supervisor())
            && let Some(generation) = supervisor.generation()
            && state.lsp_keys.get(&self.index) == Some(&(instance, generation))
        {
            supervisor.did_close(generation, uri);
        }
        state.lsp_keys.remove(&self.index);
    }

    /// Forwards files changed on disk (`workspace/didChangeWatchedFiles`).
    /// Returns whether the start condition must be checked again (a file it
    /// depends on changed while the server is not running).
    pub fn files_changed(&self, paths: &[(PathBuf, bool)]) -> bool {
        let recheck = {
            let mut inner = lock(&self.inner);
            let affected = self
                .def
                .start_when
                .as_ref()
                .is_some_and(|when| paths.iter().any(|(path, _)| when.affected_by(path)));
            if affected {
                inner.applicable = None;
            }
            affected && inner.supervisor.is_none()
        };
        let Some((_, supervisor)) = self.supervisor() else {
            return recheck;
        };
        let changes: Vec<FileEvent> = paths
            .iter()
            .filter(|(path, _)| {
                let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
                self.def.watches(ext)
            })
            .filter_map(|(path, exists)| {
                Some(FileEvent {
                    uri: path_to_uri(path)?,
                    typ: if *exists {
                        FileChangeType::CHANGED
                    } else {
                        FileChangeType::DELETED
                    },
                })
            })
            .collect();
        if !changes.is_empty()
            && let Err(err) =
                supervisor.notify::<DidChangeWatchedFiles>(DidChangeWatchedFilesParams { changes })
        {
            tracing::debug!(%err, "watched-file changes not sent");
        }
        recheck
    }

    /// Stops the server; resolves when it is gone.
    pub fn stop(&self) -> impl Future<Output = ()> + Send + 'static {
        let supervisor = lock(&self.inner).supervisor.take();
        async move {
            if let Some((_, supervisor)) = supervisor {
                supervisor.stop().await;
            }
        }
    }

    /// Stops the server for good (the project is closing): like
    /// [`LanguageService::stop`], and a start that has not reached the
    /// server yet (`ensure_started` runs on a blocking task) will not spawn
    /// one afterwards, so nothing starts in the closed project's folder.
    pub fn shut_down(&self) -> impl Future<Output = ()> + Send + 'static {
        let supervisor = {
            let mut inner = lock(&self.inner);
            inner.closed = true;
            inner.supervisor.take()
        };
        async move {
            if let Some((_, supervisor)) = supervisor {
                supervisor.stop().await;
            }
        }
    }

    /// Stops the server, clears its diagnostics, checks its start condition
    /// again and starts it if the project needs it.
    pub async fn restart(self: &Arc<Self>) {
        self.stop().await;
        lock(&self.inner).applicable = None;
        for (path, problems) in self.shared.clear_diagnostics(self.index) {
            self.sink.emit(SessionEvent::ProblemsChanged(file_problems(
                &path, &problems,
            )));
        }
        let service = self.clone();
        if let Err(err) = tokio::task::spawn_blocking(move || service.ensure_started()).await {
            tracing::error!(%err, "restarting the language server failed");
        }
    }

    fn on_state(&self, instance: u64, state: &ServerState) {
        let name = &self.def.name;
        let status = {
            let mut inner = lock(&self.inner);
            if inner.supervisor.as_ref().map(|(i, _)| *i) != Some(instance) {
                // A stopped instance reporting late.
                return;
            }
            let (kind, message, extra) = match state {
                ServerState::Starting => (
                    ipc::ServerStateKind::Starting,
                    format!("{name}: starting"),
                    String::new(),
                ),
                ServerState::Busy(title) => (
                    ipc::ServerStateKind::Indexing,
                    format!("{name}: indexing"),
                    title.clone(),
                ),
                ServerState::Ready => (
                    ipc::ServerStateKind::Ready,
                    format!("{name}: ready"),
                    String::new(),
                ),
                ServerState::Restarting { attempt, delay } => (
                    ipc::ServerStateKind::Restarting,
                    format!("{name}: restarting"),
                    format!(
                        "The server stopped; restart attempt {attempt} in {:.1} s",
                        delay.as_secs_f32()
                    ),
                ),
                ServerState::Failed(problem) => (
                    ipc::ServerStateKind::Error,
                    format!("{name}: error"),
                    format!(
                        "{problem}. Run \"Restart TypeScript Server\" to restart the language servers."
                    ),
                ),
                ServerState::Stopped => (
                    ipc::ServerStateKind::Stopped,
                    format!("{name}: stopped"),
                    String::new(),
                ),
            };
            self.set_status(&mut inner, kind, message, &extra)
        };
        self.sink.emit(SessionEvent::ServerStatus(status));
    }

    fn on_diagnostics(&self, params: &Value) {
        let Ok(params) = serde_json::from_value::<PublishDiagnosticsParams>(params.clone()) else {
            tracing::warn!(server = %self.def.name, "ignoring malformed publishDiagnostics");
            return;
        };
        let Some(path) = uri_to_path(&params.uri).and_then(|p| self.project.relativize(&p)) else {
            return;
        };
        let merged = self
            .shared
            .set_diagnostics(&path, self.index, params.diagnostics);
        self.sink
            .emit(SessionEvent::ProblemsChanged(file_problems(&path, &merged)));
    }

    fn on_typescript_version(&self, params: &Value) {
        let Some(version) = params.get("version").and_then(Value::as_str) else {
            return;
        };
        let source = params
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let status = {
            let mut inner = lock(&self.inner);
            inner.ts_version = Some(format!("{version} ({source})"));
            let previous = inner.status.clone();
            let extra = previous
                .detail
                .lines()
                .next()
                .filter(|line| !line.starts_with("Server:"))
                .unwrap_or("")
                .to_owned();
            self.set_status(&mut inner, previous.state, previous.message, &extra)
        };
        self.sink.emit(SessionEvent::ServerStatus(status));
    }

    /// Sends every open document this server serves to a newly started
    /// server.
    fn replay_documents(self: &Arc<Self>) {
        let Some(session) = self.session.upgrade() else {
            return;
        };
        let service = self.clone();
        tokio::task::spawn_blocking(move || {
            for doc in session.open_docs() {
                if !session.is_current_service(&service) {
                    return;
                }
                if !doc.lsp_language.is_some_and(|l| service.serves(l)) {
                    continue;
                }
                match doc.lock() {
                    Ok(mut state) => service.sync(&doc, &mut state, &[]),
                    Err(err) => tracing::error!(%err, "cannot reopen a document on the server"),
                }
            }
        });
    }

    /// `workspace/configuration`: the definition's settings by section.
    fn configuration(&self, params: &Value) -> Value {
        let items = params
            .get("items")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default();
        Value::Array(
            items
                .iter()
                .map(|item| {
                    self.def
                        .setting_section(item.get("section").and_then(Value::as_str))
                })
                .collect(),
        )
    }
}

fn severity(severity: Option<DiagnosticSeverity>) -> ipc::Severity {
    match severity {
        Some(DiagnosticSeverity::WARNING) => ipc::Severity::Warning,
        Some(DiagnosticSeverity::INFORMATION) => ipc::Severity::Information,
        Some(DiagnosticSeverity::HINT) => ipc::Severity::Hint,
        // Errors, and diagnostics without severity (the client decides).
        _ => ipc::Severity::Error,
    }
}

fn code(code: Option<&NumberOrString>) -> Option<String> {
    code.map(|c| match c {
        NumberOrString::Number(n) => n.to_string(),
        NumberOrString::String(s) => s.clone(),
    })
}

pub(crate) fn file_problems(path: &str, diagnostics: &[lsp::Diagnostic]) -> ipc::FileProblems {
    ipc::FileProblems {
        path: path.to_owned(),
        problems: diagnostics
            .iter()
            .map(|d| ipc::Problem {
                severity: severity(d.severity),
                message: d.message.clone(),
                source: d.source.clone(),
                code: code(d.code.as_ref()),
                line: d.range.start.line,
                column: d.range.start.character,
                end_line: d.range.end.line,
                end_column: d.range.end.character,
            })
            .collect(),
    }
}

/// Converts stored diagnostics to offsets in the current text.
pub(crate) fn diagnostic_spans(
    doc: &ferrule_buffer::Document,
    diagnostics: &[lsp::Diagnostic],
) -> Vec<ipc::DiagnosticSpan> {
    let offset = |p: Position| {
        to_u32(doc.offset_of(ferrule_buffer::LinePos::new(
            p.line as usize,
            p.character as usize,
        )))
    };
    let mut spans: Vec<ipc::DiagnosticSpan> = diagnostics
        .iter()
        .map(|d| {
            let tags = d.tags.as_deref().unwrap_or(&[]);
            ipc::DiagnosticSpan {
                from: offset(d.range.start),
                to: offset(d.range.end),
                severity: severity(d.severity),
                message: d.message.clone(),
                source: d.source.clone(),
                code: code(d.code.as_ref()),
                unnecessary: tags.contains(&DiagnosticTag::UNNECESSARY),
                deprecated: tags.contains(&DiagnosticTag::DEPRECATED),
            }
        })
        .collect();
    spans.sort_by_key(|s| (s.from, s.to));
    spans
}

/// Whether `path` is a file the oxc fast path understands (JavaScript or
/// TypeScript, with or without JSX).
pub(crate) fn is_script(path: &Path) -> bool {
    matches!(
        crate::server_defs::language_id(path),
        Some("typescript" | "typescriptreact" | "javascript" | "javascriptreact")
    )
}

struct Hooks {
    service: Weak<LanguageService>,
    instance: u64,
}

impl ClientHooks for Hooks {
    fn state_changed(&self, state: &ServerState) {
        if let Some(service) = self.service.upgrade() {
            service.on_state(self.instance, state);
        }
    }

    fn started(&self, _generation: u64) {
        if let Some(service) = self.service.upgrade() {
            service.replay_documents();
        }
    }

    fn notification(&self, method: &str, params: &Value) {
        let Some(service) = self.service.upgrade() else {
            return;
        };
        match method {
            "textDocument/publishDiagnostics" => service.on_diagnostics(params),
            // typescript-language-server: which TypeScript it loaded.
            "$/typescriptVersion" => service.on_typescript_version(params),
            "window/showMessage" => {
                let message = params.get("message").and_then(Value::as_str).unwrap_or("");
                tracing::info!(server = %service.def.name, "{message}");
            }
            _ => {}
        }
    }

    fn request(&self, method: &str, params: &Value) -> Option<Result<Value, ResponseError>> {
        match method {
            "workspace/applyEdit" => Some(self.service.upgrade().map_or_else(
                || {
                    Ok(json!({
                        "applied": false,
                        "failureReason": "the language server session has ended"
                    }))
                },
                |service| service.shared.capture_workspace_edit(params),
            )),
            // Settings from the definition; without any, the supervisor
            // answers every section with `null`.
            "workspace/configuration" => {
                let service = self.service.upgrade()?;
                service.def.settings.as_ref()?;
                Some(Ok(service.configuration(params)))
            }
            _ => None,
        }
    }
}
