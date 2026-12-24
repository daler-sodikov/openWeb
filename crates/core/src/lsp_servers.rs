//! The language servers of a project (`docs/ARCHITECTURE.md`, 4.7): one
//! [`LanguageService`] per definition in `languages/servers/`, several per
//! document (TypeScript and Tailwind CSS on a `.tsx` file, for example).
//!
//! - Document sync (open, change, save, close) and watched files go to
//!   every server that serves the document's language.
//! - Requests with one answer (navigation, rename, formatting, signature
//!   help) go to the first server of the document, by priority, that offers
//!   the feature; requests whose answers add up (completion, hover, code
//!   actions) go to all of them and are merged by the features.
//! - Diagnostics are kept per server and merged per file, duplicates
//!   dropped. When several servers contributed, items of a server after the
//!   first are labelled with its name.
//!
//! State that outlives one request (completion sessions, code actions,
//! previews, cancellation tokens) lives here, shared by all servers.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

use ferrule_ipc::{self as ipc, DocId, IpcError, IpcErrorKind};
use ferrule_lsp_client::lsp_types::{self as lsp, ServerCapabilities};
use ferrule_lsp_client::{LspError, PendingRequest, ResponseError, Supervisor};
use ferrule_project::Project;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::completion::CompletionSession;
use crate::edits::{Expect, FileEdits};
use crate::events::EventSink;
use crate::lsp::{LanguageService, file_problems, lock, lsp_error};
use crate::server_defs::{self, server_defs};
use crate::session::{DocHandle, DocState, Session};

pub(crate) struct Refactoring {
    pub files: Vec<FileEdits>,
    pub expected: HashMap<PathBuf, Expect>,
    pub skipped: Vec<ipc::SkippedFile>,
}

#[derive(Default)]
struct FeatureState {
    next_id: u32,
    request_tokens: HashMap<(String, DocId), CancellationToken>,
    completions: HashMap<u32, CompletionSession>,
    refactorings: HashMap<u32, Refactoring>,
    /// Listed code actions and the server (index) that offered each.
    code_actions: HashMap<u32, (usize, lsp::CodeActionOrCommand)>,
    apply_edit_capture: Option<Vec<lsp::WorkspaceEdit>>,
}

/// What every server of the project writes to: diagnostics and the edits a
/// running command sends back.
pub(crate) struct Shared {
    /// Server display names by index.
    names: Vec<&'static str>,
    /// Last published diagnostics per project-relative path, per server.
    diagnostics: Mutex<BTreeMap<String, BTreeMap<usize, Vec<lsp::Diagnostic>>>>,
    features: Mutex<FeatureState>,
    hover_tokens: Mutex<HashMap<DocId, CancellationToken>>,
    nav_token: Mutex<Option<CancellationToken>>,
}

impl Shared {
    fn new(names: Vec<&'static str>) -> Self {
        Self {
            names,
            diagnostics: Mutex::new(BTreeMap::new()),
            features: Mutex::new(FeatureState::default()),
            hover_tokens: Mutex::new(HashMap::new()),
            nav_token: Mutex::new(None),
        }
    }

    /// Stores what `server` published for `path`; returns the merged
    /// diagnostics of the file.
    pub fn set_diagnostics(
        &self,
        path: &str,
        server: usize,
        diagnostics: Vec<lsp::Diagnostic>,
    ) -> Vec<lsp::Diagnostic> {
        let mut store = lock(&self.diagnostics);
        let entry = store.entry(path.to_owned()).or_default();
        if diagnostics.is_empty() {
            entry.remove(&server);
        } else {
            entry.insert(server, diagnostics);
        }
        let merged = self.merge(entry);
        if entry.is_empty() {
            store.remove(path);
        }
        merged
    }

    /// Forgets everything `server` published; returns each file it had
    /// diagnostics for with the file's merged diagnostics afterwards.
    pub fn clear_diagnostics(&self, server: usize) -> Vec<(String, Vec<lsp::Diagnostic>)> {
        let mut store = lock(&self.diagnostics);
        let mut changed = Vec::new();
        for (path, by_server) in store.iter_mut() {
            if by_server.remove(&server).is_some() {
                changed.push((path.clone(), self.merge(by_server)));
            }
        }
        store.retain(|_, by_server| !by_server.is_empty());
        changed
    }

    /// The diagnostics of one file, by server priority, without the ones a
    /// server before already reported (same range, message and severity).
    /// With one server they are as it published them; with several, a
    /// server after the first that leaves `source` empty gets its name
    /// there, so the list says where each problem comes from.
    fn merge(&self, by_server: &BTreeMap<usize, Vec<lsp::Diagnostic>>) -> Vec<lsp::Diagnostic> {
        if by_server.len() <= 1 {
            return by_server.values().next().cloned().unwrap_or_default();
        }
        let mut merged: Vec<lsp::Diagnostic> = Vec::new();
        for (rank, (server, list)) in by_server.iter().enumerate() {
            let before = merged.len();
            for diagnostic in list {
                let duplicate = merged[..before].iter().any(|kept| {
                    kept.range == diagnostic.range
                        && kept.message == diagnostic.message
                        && kept.severity == diagnostic.severity
                });
                if duplicate {
                    continue;
                }
                let mut diagnostic = diagnostic.clone();
                if rank > 0 && diagnostic.source.is_none() {
                    diagnostic.source = self.names.get(*server).map(|n| (*n).to_owned());
                }
                merged.push(diagnostic);
            }
        }
        merged
    }

    fn merged(&self, path: &str) -> Vec<lsp::Diagnostic> {
        lock(&self.diagnostics)
            .get(path)
            .map(|by_server| self.merge(by_server))
            .unwrap_or_default()
    }

    fn of_server(&self, path: &str, server: usize) -> Vec<lsp::Diagnostic> {
        lock(&self.diagnostics)
            .get(path)
            .and_then(|by_server| by_server.get(&server))
            .cloned()
            .unwrap_or_default()
    }

    /// `workspace/applyEdit` from a server: kept while a command runs.
    pub fn capture_workspace_edit(&self, params: &Value) -> Result<Value, ResponseError> {
        let edit = params
            .get("edit")
            .cloned()
            .and_then(|value| serde_json::from_value::<lsp::WorkspaceEdit>(value).ok());
        let Some(edit) = edit else {
            return Ok(json!({
                "applied": false,
                "failureReason": "the server sent an invalid workspace edit"
            }));
        };
        let mut features = lock(&self.features);
        let Some(capture) = &mut features.apply_edit_capture else {
            return Ok(json!({
                "applied": false,
                "failureReason": "the editor did not expect a workspace edit now"
            }));
        };
        capture.push(edit);
        Ok(json!({ "applied": true }))
    }
}

/// A server a request goes to, with the document synced and flushed.
pub(crate) struct Target {
    pub service: Arc<LanguageService>,
    pub supervisor: Supervisor,
}

pub(crate) struct LspServers {
    /// By priority: the first serving a document is its main server.
    services: Vec<Arc<LanguageService>>,
    shared: Arc<Shared>,
    session: Weak<Session>,
    /// The runtime the project was opened on: watched-file changes arrive
    /// on the watcher's own thread, outside it.
    runtime: Option<tokio::runtime::Handle>,
    /// Held while a server runs a command (its `workspace/applyEdit`
    /// requests are captured, one command at a time).
    pub command_lock: tokio::sync::Mutex<()>,
}

impl LspServers {
    pub fn new(
        project: &Arc<Project>,
        sink: &Arc<dyn EventSink>,
        settings_file: &Path,
        session: Weak<Session>,
    ) -> Self {
        let defs = server_defs();
        let shared = Arc::new(Shared::new(
            defs.iter().map(|def| def.name.as_str()).collect(),
        ));
        let services = defs
            .iter()
            .enumerate()
            .map(|(index, def)| {
                Arc::new(LanguageService::new(
                    index,
                    def,
                    project.clone(),
                    sink.clone(),
                    settings_file.to_path_buf(),
                    session.clone(),
                    shared.clone(),
                ))
            })
            .collect();
        Self {
            services,
            shared,
            session,
            runtime: tokio::runtime::Handle::try_current().ok(),
            command_lock: tokio::sync::Mutex::new(()),
        }
    }

    /// The LSP language id of a file, if any server handles its extension.
    pub fn language_id(&self, path: &Path) -> Option<&'static str> {
        server_defs::language_id(path)
    }

    /// Whether `service` is one of these servers.
    pub fn contains(&self, service: &Arc<LanguageService>) -> bool {
        self.services.iter().any(|s| Arc::ptr_eq(s, service))
    }

    /// The server at `index`.
    pub fn service(&self, index: usize) -> Option<Arc<LanguageService>> {
        self.services.get(index).cloned()
    }

    /// The servers of a document's language, main server first.
    pub fn for_doc(&self, doc: &DocHandle) -> Vec<Arc<LanguageService>> {
        let Some(language) = doc.lsp_language else {
            return Vec::new();
        };
        self.services
            .iter()
            .filter(|s| s.serves(language))
            .cloned()
            .collect()
    }

    /// Starts the servers a document needs (each only if the project needs
    /// it) and opens the document on the running ones. Blocking.
    pub fn open(&self, doc: &DocHandle) {
        for service in self.for_doc(doc) {
            service.ensure_started();
            if let Ok(mut state) = doc.lock() {
                service.sync(doc, &mut state, &[]);
            }
        }
    }

    /// Mirrors a document to every server of its language (see
    /// [`LanguageService::sync`]).
    pub fn sync(
        &self,
        doc: &DocHandle,
        state: &mut DocState,
        changes: &[ferrule_buffer::LspChange],
    ) {
        for service in &self.services {
            service.sync(doc, state, changes);
        }
    }

    /// `didSave` to every server that has the document open.
    pub fn saved(&self, doc: &DocHandle, state: &DocState) {
        for service in &self.services {
            service.saved(doc, state);
        }
    }

    /// `didClose` to every server, and the document's pending requests are
    /// cancelled.
    pub fn closed(&self, doc: &DocHandle, state: &mut DocState) {
        lock(&self.shared.hover_tokens).remove(&doc.id);
        lock(&self.shared.features)
            .request_tokens
            .retain(|(_, id), token| {
                if *id == doc.id {
                    token.cancel();
                    false
                } else {
                    true
                }
            });
        for service in &self.services {
            service.closed(doc, state);
        }
    }

    /// The first server of `doc` whose capabilities pass `wants` (no
    /// document lock needed; `None` while none is running).
    pub fn first_offering(
        &self,
        doc: &DocHandle,
        wants: impl Fn(&ServerCapabilities) -> bool,
    ) -> Option<Arc<LanguageService>> {
        self.for_doc(doc)
            .into_iter()
            .find(|s| s.capabilities().is_some_and(|caps| wants(caps.as_ref())))
    }

    /// The running servers of `doc` that offer a feature (`wants`), main
    /// server first, with the document synced and flushed to each; only the
    /// first unless `all`. Call with the document lock held.
    pub fn targets(
        &self,
        doc: &DocHandle,
        state: &mut DocState,
        wants: impl Fn(&ServerCapabilities) -> bool,
        all: bool,
    ) -> Vec<Target> {
        let mut targets = Vec::new();
        for service in self.for_doc(doc) {
            if !service
                .capabilities()
                .is_some_and(|caps| wants(caps.as_ref()))
            {
                continue;
            }
            let Some(supervisor) = service.prepare_request(doc, state) else {
                continue;
            };
            targets.push(Target {
                service,
                supervisor,
            });
            if !all {
                break;
            }
        }
        targets
    }

    /// The error for an explicit action (`what`: "Rename") no server can
    /// answer now: the main server is not ready, or no running server of
    /// the document offers it.
    pub fn unavailable(&self, doc: &DocHandle, what: &str) -> IpcError {
        let servers = self.for_doc(doc);
        // A server the project does not need (Tailwind CSS without
        // Tailwind) does not count.
        let Some(main) = servers.iter().find(|s| s.listed()) else {
            return IpcError::new(
                IpcErrorKind::Conflict,
                "no language server handles this file",
            );
        };
        let main_running = main.running().is_some_and(|s| s.generation().is_some());
        if main_running {
            return IpcError::new(
                IpcErrorKind::Conflict,
                format!("no language server of this file offers {what}"),
            );
        }
        let status = main.status();
        IpcError::new(
            IpcErrorKind::Conflict,
            format!("{} is not ready ({})", status.name, status.message),
        )
    }

    /// The label for items of `service` in a merged list: its name unless
    /// it is the main server of the document.
    pub fn label(&self, doc: &DocHandle, service: &LanguageService) -> Option<&'static str> {
        let main = self.for_doc(doc).first().map(|s| s.index);
        (main != Some(service.index)).then(|| service.name())
    }

    // State shared by the features.

    pub fn token(&self, kind: &str, doc: DocId) -> CancellationToken {
        let token = CancellationToken::new();
        if let Some(previous) = lock(&self.shared.features)
            .request_tokens
            .insert((kind.to_owned(), doc), token.clone())
        {
            previous.cancel();
        }
        token
    }

    pub fn next_id(&self) -> u32 {
        let mut features = lock(&self.shared.features);
        features.next_id = features.next_id.wrapping_add(1).max(1);
        features.next_id
    }

    pub fn store_completion(&self, session: CompletionSession) {
        let mut features = lock(&self.shared.features);
        features.completions.retain(|_, old| old.doc != session.doc);
        features.completions.insert(session.id, session);
    }

    pub fn with_completion<T>(
        &self,
        id: u32,
        f: impl FnOnce(&mut CompletionSession) -> T,
    ) -> Option<T> {
        let mut features = lock(&self.shared.features);
        features.completions.get_mut(&id).map(f)
    }

    pub fn store_refactoring(&self, id: u32, refactoring: Refactoring) {
        lock(&self.shared.features)
            .refactorings
            .insert(id, refactoring);
    }

    pub fn take_refactoring(&self, id: u32) -> Option<Refactoring> {
        lock(&self.shared.features).refactorings.remove(&id)
    }

    pub fn store_code_action(&self, id: u32, server: usize, action: lsp::CodeActionOrCommand) {
        lock(&self.shared.features)
            .code_actions
            .insert(id, (server, action));
    }

    pub fn take_code_action(&self, id: u32) -> Option<(usize, lsp::CodeActionOrCommand)> {
        lock(&self.shared.features).code_actions.remove(&id)
    }

    pub fn begin_capture(&self) {
        lock(&self.shared.features).apply_edit_capture = Some(Vec::new());
    }

    pub fn end_capture(&self) -> Vec<lsp::WorkspaceEdit> {
        lock(&self.shared.features)
            .apply_edit_capture
            .take()
            .unwrap_or_default()
    }

    /// A fresh token for a hover in `doc`, cancelling the previous one.
    pub fn hover_token(&self, doc: DocId) -> CancellationToken {
        let token = CancellationToken::new();
        if let Some(previous) = lock(&self.shared.hover_tokens).insert(doc, token.clone()) {
            previous.cancel();
        }
        token
    }

    /// A fresh token for a navigation, cancelling the previous one.
    pub fn nav_token(&self) -> CancellationToken {
        let token = CancellationToken::new();
        if let Some(previous) = lock(&self.shared.nav_token).replace(token.clone()) {
            previous.cancel();
        }
        token
    }

    // Diagnostics and status.

    /// Merged diagnostics last published for a project-relative path.
    pub fn diagnostics_for(&self, path: &str) -> Vec<lsp::Diagnostic> {
        self.shared.merged(path)
    }

    /// What one server last published for a path (the context of its own
    /// code action requests).
    pub fn diagnostics_of(&self, path: &str, service: &LanguageService) -> Vec<lsp::Diagnostic> {
        self.shared.of_server(path, service.index)
    }

    /// Problems of every file, merged.
    pub fn problems(&self) -> Vec<ipc::FileProblems> {
        let store = lock(&self.shared.diagnostics);
        store
            .iter()
            .map(|(path, by_server)| file_problems(path, &self.shared.merge(by_server)))
            .collect()
    }

    /// Status of the servers the project uses (see
    /// [`LanguageService::listed`]).
    pub fn statuses(&self) -> Vec<ipc::ServerStatus> {
        self.services
            .iter()
            .filter(|s| s.listed())
            .map(|s| s.status())
            .collect()
    }

    /// Forwards files changed on disk. A server whose start condition
    /// depends on one of them (`package.json`, a config file) is checked
    /// again and started if an open document needs it.
    pub fn files_changed(&self, paths: &[(PathBuf, bool)]) {
        let recheck: Vec<Arc<LanguageService>> = self
            .services
            .iter()
            .filter(|s| s.files_changed(paths))
            .cloned()
            .collect();
        if recheck.is_empty() {
            return;
        }
        let (Some(session), Some(runtime)) = (self.session.upgrade(), &self.runtime) else {
            return;
        };
        runtime.spawn_blocking(move || {
            let docs = session.open_docs();
            for service in recheck {
                if docs
                    .iter()
                    .any(|d| d.lsp_language.is_some_and(|l| service.serves(l)))
                {
                    // Its `started` hook opens the documents.
                    service.ensure_started();
                }
            }
        });
    }

    /// Stops every server for good (the project is closing).
    pub fn shut_down(&self) -> impl Future<Output = ()> + Send + 'static {
        let stopping: Vec<_> = self.services.iter().map(|s| s.shut_down()).collect();
        async move {
            // Each stop is already under way; this waits for the slowest.
            for stop in stopping {
                stop.await;
            }
        }
    }

    /// Restarts the servers the project uses (and checks the start
    /// conditions of the others an open document needs).
    pub async fn restart(&self) {
        let open = self
            .session
            .upgrade()
            .map(|session| session.open_docs())
            .unwrap_or_default();
        for service in &self.services {
            let needed = service.listed()
                || open
                    .iter()
                    .any(|d| d.lsp_language.is_some_and(|l| service.serves(l)));
            if needed {
                service.restart().await;
            }
        }
    }
}

/// Waits for requests sent to several servers. A server that fails is left
/// out (logged); the result is an error only if every one failed, or the
/// request was cancelled.
pub(crate) async fn wait_all<T: serde::de::DeserializeOwned>(
    pending: Vec<(Arc<LanguageService>, PendingRequest<T>)>,
    token: &CancellationToken,
) -> Result<Vec<(Arc<LanguageService>, T)>, IpcError> {
    let mut answers = Vec::new();
    let mut first_error: Option<LspError> = None;
    for (service, request) in pending {
        match request.wait(token).await {
            Ok(answer) => answers.push((service, answer)),
            Err(LspError::Cancelled) if token.is_cancelled() => {
                return Err(lsp_error(LspError::Cancelled));
            }
            Err(err) => {
                tracing::debug!(server = service.name(), %err, "request failed");
                first_error.get_or_insert(err);
            }
        }
    }
    match first_error {
        Some(err) if answers.is_empty() => Err(lsp_error(err)),
        _ => Ok(answers),
    }
}

/// Whether a `bool`-or-options capability is offered.
pub(crate) fn offered<T>(capability: Option<&lsp::OneOf<bool, T>>) -> bool {
    match capability {
        None => false,
        Some(lsp::OneOf::Left(enabled)) => *enabled,
        Some(lsp::OneOf::Right(_)) => true,
    }
}
