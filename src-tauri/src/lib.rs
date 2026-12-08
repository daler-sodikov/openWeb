//! Ferrule desktop shell.
//!
//! This crate only wires Tauri to `ferrule-core`: it declares the typed IPC
//! commands, sets up the window and exports the TypeScript bindings. It holds
//! no business logic (see `docs/ARCHITECTURE.md`, section 1). Commands are
//! generic over the Tauri runtime so the headless test backend runs exactly
//! the same handler (section 7).

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

mod events;

pub use events::PackagesChangedEvent;
pub use events::{
    BookmarksChangedEvent, DebugEventMessage, FsChanged, GitRemoteFinishedEvent,
    GitRemoteProgressEvent, GitStatusEvent, HttpFinishedEvent, IndexStatus, ProblemsChanged,
    RunFinishedEvent, ServerStatusChanged, TauriSink, TerminalExitedEvent, TerminalFrameEvent,
    TodoChangedEvent, encode as encode_event,
};

use ferrule_core::{Session, SessionConfig};
use ferrule_ipc::{
    AppInfo, BookmarkInfo, BookmarkToggled, BreakpointInfo, CaretDirection, CaretInfo,
    ChangeTransaction, CodeActionView, CompletionDetails, CompletionList, DebugEvaluation,
    DebugScope, DebugVariablesPage, DebugWatch, DirEntry, DocDiagnostics, DocId, DocStatus,
    DocumentEdit, DocumentReload, DocumentReplace, EditorSelection, FileProblems, FindResults,
    FoldRanges, FrontendReadyReport, GitBlame, GitBranch, GitCommit, GitDeleteResult, GitDiff,
    GitDiffMode, GitFetchRequest, GitGraphPage, GitGraphRequest, GitLineChanges, GitOutgoing,
    GitPullRequest, GitPushRequest, GitRemoteStarted, GitStash, GitStashFile, GitStatus,
    Highlights, HistoryContent, HistoryDiffAgainst, HistoryRevision, HistorySnapshot, HoverResult,
    HttpBody, HttpEnvironments, HttpRequestMark, HttpRunRequest, HttpRunStarted, IpcError,
    KeyBinding, NavKind, NavTarget, OpenedDocument, PROTOCOL_VERSION, ProjectCloseReport,
    ProjectInfo, RUN_ID_BASE, RefactoringPreview, RemoteUpdate, RenameTarget, ReplaceResult,
    RunConfig, RunConfigurations, RunInfo, SaveResult, SearchResults, SearchTab, ServerStatus,
    SignatureView, StartDebug, StartRun, StartupTarget, TERMINAL_FLAGS, TerminalCell, TerminalInfo,
    TerminalKey, TerminalLink, TerminalList, TerminalSelectionKind, TerminalSize, TestBlocks,
    TestTarget, TextSearch, TodoPage, TodoQuery, TraceSample, UsageResults, WorkspaceEditResult,
};
use ferrule_ipc::{OutdatedReport, PackageModel, PackageOperation, PackageScriptMark};
use specta_typescript::Typescript;
use tauri::{Manager, Runtime, State};
use tracing_subscriber::EnvFilter;

/// Environment variable that enables end-to-end smoke mode. When set to `1`,
/// the app exits with code 0 after the frontend reports a correct render,
/// with code 1 if the report is wrong, and with code 2 if no report arrives
/// within [`SMOKE_TIMEOUT`].
pub const SMOKE_ENV: &str = "FERRULE_E2E_SMOKE";

/// How long smoke mode waits for the frontend before giving up.
pub const SMOKE_TIMEOUT: Duration = Duration::from_secs(60);

const SMOKE_TIMEOUT_EXIT_CODE: i32 = 2;

type ExitFn = Box<dyn Fn(i32) + Send + Sync>;

/// End-to-end smoke mode state. `exit` is installed by the real app during
/// setup (the headless backend never enables smoke mode).
pub struct SmokeMode {
    enabled: bool,
    exit: OnceLock<ExitFn>,
}

impl SmokeMode {
    /// Creates the state; `enabled` comes from [`SMOKE_ENV`].
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            exit: OnceLock::new(),
        }
    }

    fn finish(&self, code: i32) {
        if self.enabled {
            match self.exit.get() {
                Some(exit) => exit(code),
                None => tracing::error!("smoke mode: no exit handler installed"),
            }
        }
    }
}

/// Folder (and optional file) passed on the command line, if any.
#[derive(Debug, Clone, Default)]
pub struct InitialProject(pub Option<StartupTarget>);

type SessionState<'a> = State<'a, Arc<Session>>;

/// Returns static information about the running application.
#[tauri::command]
#[specta::specta]
async fn app_info() -> AppInfo {
    ferrule_core::app_info()
}

/// Called once by the frontend after it has mounted.
#[tauri::command]
#[specta::specta]
async fn report_frontend_ready(
    smoke: State<'_, SmokeMode>,
    report: FrontendReadyReport,
) -> Result<(), IpcError> {
    let result = ferrule_core::check_frontend_ready(&report);
    match &result {
        Ok(()) => tracing::info!(?report, "frontend ready"),
        Err(err) => tracing::error!(%err, ?report, "frontend reported an unexpected state"),
    }
    smoke.finish(if result.is_ok() { 0 } else { 1 });
    result
}

/// Folder and file passed on the command line (`ferrule <folder> [file]`).
#[tauri::command]
#[specta::specta]
async fn initial_project(
    initial: State<'_, InitialProject>,
) -> Result<Option<StartupTarget>, IpcError> {
    Ok(initial.0.clone())
}

/// IntelliJ-style key bindings for this OS.
#[tauri::command]
#[specta::specta]
async fn keymap() -> Vec<KeyBinding> {
    ferrule_core::keymap()
}

/// Opens a folder as the project.
#[tauri::command]
#[specta::specta]
async fn open_project(session: SessionState<'_>, path: String) -> Result<ProjectInfo, IpcError> {
    session.open_project(path).await
}

/// Closes the project and waits until its terminals, language server,
/// indexing, watcher and Git refresh have stopped.
#[tauri::command]
#[specta::specta]
async fn close_project(session: SessionState<'_>) -> Result<ProjectCloseReport, IpcError> {
    session.close_project().await
}

/// Lists a project directory (`""` is the root).
#[tauri::command]
#[specta::specta]
async fn list_dir(session: SessionState<'_>, path: String) -> Result<Vec<DirEntry>, IpcError> {
    session.list_dir(path).await
}

/// Opens a document by project-relative path.
#[tauri::command]
#[specta::specta]
async fn open_document(
    session: SessionState<'_>,
    path: String,
) -> Result<OpenedDocument, IpcError> {
    session.open_document(path).await
}

/// Opens a file outside the project read-only, by absolute path.
#[tauri::command]
#[specta::specta]
async fn open_external(
    session: SessionState<'_>,
    path: String,
) -> Result<OpenedDocument, IpcError> {
    session.open_external(path).await
}

/// Applies view transactions.
#[tauri::command]
#[specta::specta]
async fn apply_changes(
    session: SessionState<'_>,
    doc_id: DocId,
    base_version: u32,
    transactions: Vec<ChangeTransaction>,
) -> Result<DocStatus, IpcError> {
    session
        .apply_changes(doc_id, base_version, transactions)
        .await
}

/// Undoes the last edit group.
#[tauri::command]
#[specta::specta]
async fn undo(
    session: SessionState<'_>,
    doc_id: DocId,
    version: u32,
) -> Result<Option<RemoteUpdate>, IpcError> {
    session.undo(doc_id, version).await
}

/// Redoes the last undone group.
#[tauri::command]
#[specta::specta]
async fn redo(
    session: SessionState<'_>,
    doc_id: DocId,
    version: u32,
) -> Result<Option<RemoteUpdate>, IpcError> {
    session.redo(doc_id, version).await
}

/// Clones the caret one line up or down.
#[tauri::command]
#[specta::specta]
async fn add_caret(
    session: SessionState<'_>,
    doc_id: DocId,
    version: u32,
    selection: EditorSelection,
    direction: CaretDirection,
) -> Result<EditorSelection, IpcError> {
    session
        .add_caret(doc_id, version, selection, direction)
        .await
}

/// Adds the next occurrence of the selection.
#[tauri::command]
#[specta::specta]
async fn select_next_occurrence(
    session: SessionState<'_>,
    doc_id: DocId,
    version: u32,
    selection: EditorSelection,
) -> Result<EditorSelection, IpcError> {
    session
        .select_next_occurrence(doc_id, version, selection)
        .await
}

/// Selects all occurrences of the selection.
#[tauri::command]
#[specta::specta]
async fn select_all_occurrences(
    session: SessionState<'_>,
    doc_id: DocId,
    version: u32,
    selection: EditorSelection,
) -> Result<EditorSelection, IpcError> {
    session
        .select_all_occurrences(doc_id, version, selection)
        .await
}

/// Highlight spans for a UTF-16 range.
#[tauri::command]
#[specta::specta]
async fn highlights(
    session: SessionState<'_>,
    doc_id: DocId,
    from: u32,
    to: u32,
) -> Result<Highlights, IpcError> {
    session.highlights(doc_id, from, to).await
}

/// Saves a document.
#[tauri::command]
#[specta::specta]
async fn save_document(session: SessionState<'_>, doc_id: DocId) -> Result<SaveResult, IpcError> {
    session.save_document(doc_id).await
}

/// Closes a document (unsaved text stays recoverable).
#[tauri::command]
#[specta::specta]
async fn close_document(session: SessionState<'_>, doc_id: DocId) -> Result<(), IpcError> {
    session.close_document(doc_id).await
}

/// Enter: newline with language-aware indentation, computed in Rust.
#[tauri::command]
#[specta::specta]
async fn new_line(
    session: SessionState<'_>,
    doc_id: DocId,
    version: u32,
    selection: EditorSelection,
) -> Result<RemoteUpdate, IpcError> {
    session.new_line(doc_id, version, selection).await
}

/// Reloads a document from disk (one undoable step).
#[tauri::command]
#[specta::specta]
async fn reload_document(
    session: SessionState<'_>,
    doc_id: DocId,
    version: u32,
) -> Result<DocumentReload, IpcError> {
    session.reload_document(doc_id, version).await
}

/// Whether the file on disk differs from the last loaded/saved text.
#[tauri::command]
#[specta::specta]
async fn disk_changed(session: SessionState<'_>, doc_id: DocId) -> Result<bool, IpcError> {
    session.disk_changed(doc_id).await
}

/// Breadcrumbs and the bracket pair at a UTF-16 offset.
#[tauri::command]
#[specta::specta]
async fn caret_info(
    session: SessionState<'_>,
    doc_id: DocId,
    offset: u32,
) -> Result<CaretInfo, IpcError> {
    session.caret_info(doc_id, offset).await
}

/// Folding ranges of a document.
#[tauri::command]
#[specta::specta]
async fn folds(session: SessionState<'_>, doc_id: DocId) -> Result<FoldRanges, IpcError> {
    session.folds(doc_id).await
}

/// Search Everywhere.
#[tauri::command]
#[specta::specta]
async fn search_everywhere(
    session: SessionState<'_>,
    query: String,
    tab: SearchTab,
) -> Result<SearchResults, IpcError> {
    session.search_everywhere(query, tab).await
}

/// Recently opened files, most recent first.
#[tauri::command]
#[specta::specta]
async fn recent_files(session: SessionState<'_>) -> Result<Vec<String>, IpcError> {
    session.recent_files().await
}

/// Find in Files (with optional replacement preview).
#[tauri::command]
#[specta::specta]
async fn find_in_files(
    session: SessionState<'_>,
    search: TextSearch,
) -> Result<FindResults, IpcError> {
    session.find_in_files(search).await
}

/// Replace in Files.
#[tauri::command]
#[specta::specta]
async fn replace_in_files(
    session: SessionState<'_>,
    search: TextSearch,
    replacement: String,
) -> Result<ReplaceResult, IpcError> {
    session.replace_in_files(search, replacement).await
}

/// Hover / Quick Documentation at a UTF-16 offset.
#[tauri::command]
#[specta::specta]
async fn hover(
    session: SessionState<'_>,
    doc_id: DocId,
    version: u32,
    offset: u32,
) -> Result<Option<HoverResult>, IpcError> {
    session.hover(doc_id, version, offset).await
}

/// Go to Declaration / Type Declaration / Implementation.
#[tauri::command]
#[specta::specta]
async fn goto_definition(
    session: SessionState<'_>,
    doc_id: DocId,
    version: u32,
    offset: u32,
    kind: NavKind,
) -> Result<Vec<NavTarget>, IpcError> {
    session.goto_definition(doc_id, version, offset, kind).await
}

/// Completions at the caret.
#[tauri::command]
#[specta::specta]
async fn completion(
    session: SessionState<'_>,
    doc_id: DocId,
    version: u32,
    offset: u32,
    trigger: Option<String>,
) -> Result<Option<CompletionList>, IpcError> {
    session.completion(doc_id, version, offset, trigger).await
}

/// Filters the current completion session without another server request.
#[tauri::command]
#[specta::specta]
async fn filter_completion(
    session: SessionState<'_>,
    completion_session: u32,
    prefix: String,
) -> Result<Option<CompletionList>, IpcError> {
    session.filter_completion(completion_session, prefix).await
}

/// Loads completion documentation on demand.
#[tauri::command]
#[specta::specta]
async fn completion_details(
    session: SessionState<'_>,
    completion_session: u32,
    index: u32,
) -> Result<CompletionDetails, IpcError> {
    session.completion_details(completion_session, index).await
}

/// Prepares the edit for the selected completion.
#[tauri::command]
#[specta::specta]
async fn accept_completion(
    session: SessionState<'_>,
    doc_id: DocId,
    version: u32,
    completion_session: u32,
    index: u32,
    caret: u32,
) -> Result<DocumentEdit, IpcError> {
    session
        .accept_completion(doc_id, version, completion_session, index, caret)
        .await
}

/// Signature help at the caret.
#[tauri::command]
#[specta::specta]
async fn signature_help(
    session: SessionState<'_>,
    doc_id: DocId,
    version: u32,
    offset: u32,
    trigger: Option<String>,
) -> Result<Option<SignatureView>, IpcError> {
    session
        .signature_help(doc_id, version, offset, trigger)
        .await
}

/// Finds references to the symbol at the caret.
#[tauri::command]
#[specta::specta]
async fn find_usages(
    session: SessionState<'_>,
    doc_id: DocId,
    version: u32,
    offset: u32,
) -> Result<UsageResults, IpcError> {
    session.find_usages(doc_id, version, offset).await
}

/// Finds the renameable range under the caret.
#[tauri::command]
#[specta::specta]
async fn prepare_rename(
    session: SessionState<'_>,
    doc_id: DocId,
    version: u32,
    offset: u32,
) -> Result<Option<RenameTarget>, IpcError> {
    session.prepare_rename(doc_id, version, offset).await
}

/// Previews a rename without changing files.
#[tauri::command]
#[specta::specta]
async fn rename_preview(
    session: SessionState<'_>,
    doc_id: DocId,
    version: u32,
    offset: u32,
    new_name: String,
) -> Result<RefactoringPreview, IpcError> {
    session
        .rename_preview(doc_id, version, offset, new_name)
        .await
}

/// Applies a previously previewed rename or refactoring.
#[tauri::command]
#[specta::specta]
async fn apply_refactoring(
    session: SessionState<'_>,
    id: u32,
) -> Result<WorkspaceEditResult, IpcError> {
    session.apply_refactoring(id).await
}

/// Lists quick fixes and refactorings for a range.
#[tauri::command]
#[specta::specta]
async fn code_actions(
    session: SessionState<'_>,
    doc_id: DocId,
    version: u32,
    from: u32,
    to: u32,
) -> Result<Vec<CodeActionView>, IpcError> {
    session.code_actions(doc_id, version, from, to).await
}

/// Applies one quick fix or refactoring.
#[tauri::command]
#[specta::specta]
async fn apply_code_action(
    session: SessionState<'_>,
    id: u32,
) -> Result<WorkspaceEditResult, IpcError> {
    session.apply_code_action(id).await
}

/// Organizes imports through the TypeScript language server.
#[tauri::command]
#[specta::specta]
async fn organize_imports(
    session: SessionState<'_>,
    doc_id: DocId,
    version: u32,
) -> Result<WorkspaceEditResult, IpcError> {
    session.organize_imports(doc_id, version).await
}

/// Sorts import declarations in the open document.
#[tauri::command]
#[specta::specta]
async fn sort_imports(
    session: SessionState<'_>,
    doc_id: DocId,
    version: u32,
) -> Result<WorkspaceEditResult, IpcError> {
    session.sort_imports(doc_id, version).await
}

/// Formats the open document through its language server.
#[tauri::command]
#[specta::specta]
async fn format_document(
    session: SessionState<'_>,
    doc_id: DocId,
    version: u32,
) -> Result<WorkspaceEditResult, IpcError> {
    session.format_document(doc_id, version).await
}

/// Diagnostics of an open document (UTF-16 offsets of its current text).
#[tauri::command]
#[specta::specta]
async fn doc_diagnostics(
    session: SessionState<'_>,
    doc_id: DocId,
) -> Result<DocDiagnostics, IpcError> {
    session.doc_diagnostics(doc_id).await
}

/// Problems of every file.
#[tauri::command]
#[specta::specta]
async fn problems(session: SessionState<'_>) -> Result<Vec<FileProblems>, IpcError> {
    session.problems().await
}

/// Status of the project's language servers.
#[tauri::command]
#[specta::specta]
async fn language_servers(session: SessionState<'_>) -> Result<Vec<ServerStatus>, IpcError> {
    session.language_servers().await
}

/// Restarts the TypeScript language server.
#[tauri::command]
#[specta::specta]
async fn restart_language_server(session: SessionState<'_>) -> Result<(), IpcError> {
    session.restart_language_server().await
}

/// Whether typing-path timing is on (`FERRULE_TYPING_TRACE`).
#[tauri::command]
#[specta::specta]
async fn typing_trace_enabled(session: SessionState<'_>) -> Result<bool, IpcError> {
    Ok(session.typing_trace_enabled())
}

/// Appends typing-path timings from the view to the trace file.
#[tauri::command]
#[specta::specta]
async fn record_typing_trace(
    session: SessionState<'_>,
    samples: Vec<TraceSample>,
) -> Result<(), IpcError> {
    session.record_typing_trace(samples).await
}

/// The project's terminals, and why none can start if so.
#[tauri::command]
#[specta::specta]
async fn terminals(session: SessionState<'_>) -> Result<TerminalList, IpcError> {
    session.terminals().await
}

/// Starts a terminal in the project root.
#[tauri::command]
#[specta::specta]
async fn open_terminal(
    session: SessionState<'_>,
    size: TerminalSize,
) -> Result<TerminalInfo, IpcError> {
    session.open_terminal(size).await
}

/// Sends typed text to a terminal.
#[tauri::command]
#[specta::specta]
async fn terminal_input(session: SessionState<'_>, id: u32, text: String) -> Result<(), IpcError> {
    session.terminal_input(id, text).await
}

/// Sends a key (arrows, function keys, Ctrl/Alt combinations).
#[tauri::command]
#[specta::specta]
async fn terminal_key(
    session: SessionState<'_>,
    id: u32,
    key: TerminalKey,
) -> Result<(), IpcError> {
    session.terminal_key(id, key).await
}

/// Pastes text into a terminal.
#[tauri::command]
#[specta::specta]
async fn terminal_paste(session: SessionState<'_>, id: u32, text: String) -> Result<(), IpcError> {
    session.terminal_paste(id, text).await
}

/// Resizes a terminal.
#[tauri::command]
#[specta::specta]
async fn terminal_resize(
    session: SessionState<'_>,
    id: u32,
    size: TerminalSize,
) -> Result<(), IpcError> {
    session.terminal_resize(id, size).await
}

/// Scrolls a terminal (positive: back into the scrollback).
#[tauri::command]
#[specta::specta]
async fn terminal_scroll(session: SessionState<'_>, id: u32, lines: i32) -> Result<(), IpcError> {
    session.terminal_scroll(id, lines).await
}

/// Selects terminal text from `anchor` to `head`.
#[tauri::command]
#[specta::specta]
async fn terminal_select(
    session: SessionState<'_>,
    id: u32,
    anchor: TerminalCell,
    head: TerminalCell,
    kind: TerminalSelectionKind,
) -> Result<(), IpcError> {
    session.terminal_select(id, anchor, head, kind).await
}

/// Clears a terminal's selection.
#[tauri::command]
#[specta::specta]
async fn terminal_clear_selection(session: SessionState<'_>, id: u32) -> Result<(), IpcError> {
    session.terminal_clear_selection(id).await
}

/// A terminal's selected text.
#[tauri::command]
#[specta::specta]
async fn terminal_selection_text(
    session: SessionState<'_>,
    id: u32,
) -> Result<Option<String>, IpcError> {
    session.terminal_selection_text(id).await
}

/// The file link under a terminal cell, if any.
#[tauri::command]
#[specta::specta]
async fn terminal_link_at(
    session: SessionState<'_>,
    id: u32,
    cell: TerminalCell,
) -> Result<Option<TerminalLink>, IpcError> {
    session.terminal_link_at(id, cell).await
}

/// Renames a terminal tab.
#[tauri::command]
#[specta::specta]
async fn rename_terminal(
    session: SessionState<'_>,
    id: u32,
    title: String,
) -> Result<TerminalInfo, IpcError> {
    session.rename_terminal(id, title).await
}

/// Closes a terminal and ends its processes.
#[tauri::command]
#[specta::specta]
async fn close_terminal(session: SessionState<'_>, id: u32) -> Result<(), IpcError> {
    session.close_terminal(id).await
}

/// The view drew a terminal frame.
#[tauri::command]
#[specta::specta]
async fn terminal_ack(session: SessionState<'_>, id: u32, seq: u32) -> Result<(), IpcError> {
    session.terminal_ack(id, seq).await
}

/// The latest Git status of the project.
#[tauri::command]
#[specta::specta]
async fn git_status(session: SessionState<'_>) -> Result<GitStatus, IpcError> {
    session.git_status().await
}

/// Asks for a Git status refresh (the result arrives as an event).
#[tauri::command]
#[specta::specta]
async fn git_refresh(session: SessionState<'_>) -> Result<(), IpcError> {
    session.git_refresh().await
}

/// Lines of a document that differ from the Git index.
#[tauri::command]
#[specta::specta]
async fn git_line_changes(
    session: SessionState<'_>,
    doc_id: DocId,
) -> Result<GitLineChanges, IpcError> {
    session.git_line_changes(doc_id).await
}

/// The edit that rolls a changed region back to the index text.
#[tauri::command]
#[specta::specta]
async fn git_rollback_hunk(
    session: SessionState<'_>,
    doc_id: DocId,
    version: u32,
    line: u32,
    lines: u32,
) -> Result<DocumentReplace, IpcError> {
    session
        .git_rollback_hunk(doc_id, version, line, lines)
        .await
}

/// A project file against HEAD.
#[tauri::command]
#[specta::specta]
async fn git_diff(
    session: SessionState<'_>,
    path: String,
    mode: GitDiffMode,
) -> Result<GitDiff, IpcError> {
    session.git_diff(path, mode).await
}

/// Who last changed each line of a document.
#[tauri::command]
#[specta::specta]
async fn git_blame(session: SessionState<'_>, doc_id: DocId) -> Result<GitBlame, IpcError> {
    session.git_blame(doc_id).await
}

/// Commits of the current branch, or of one file.
#[tauri::command]
#[specta::specta]
async fn git_log(
    session: SessionState<'_>,
    path: Option<String>,
) -> Result<Vec<GitCommit>, IpcError> {
    session.git_log(path).await
}

/// Local and remote branches.
#[tauri::command]
#[specta::specta]
async fn git_branches(session: SessionState<'_>) -> Result<Vec<GitBranch>, IpcError> {
    session.git_branches().await
}

/// Checks out a branch.
#[tauri::command]
#[specta::specta]
async fn git_checkout(
    session: SessionState<'_>,
    name: String,
    remote: bool,
) -> Result<(), IpcError> {
    session.git_checkout(name, remote).await
}

/// Creates a branch.
#[tauri::command]
#[specta::specta]
async fn git_create_branch(
    session: SessionState<'_>,
    name: String,
    checkout: bool,
) -> Result<(), IpcError> {
    session.git_create_branch(name, checkout).await
}

/// Deletes a local branch.
#[tauri::command]
#[specta::specta]
async fn git_delete_branch(
    session: SessionState<'_>,
    name: String,
    force: bool,
) -> Result<GitDeleteResult, IpcError> {
    session.git_delete_branch(name, force).await
}

/// Stages files.
#[tauri::command]
#[specta::specta]
async fn git_stage(session: SessionState<'_>, paths: Vec<String>) -> Result<(), IpcError> {
    session.git_stage(paths).await
}

/// Unstages files.
#[tauri::command]
#[specta::specta]
async fn git_unstage(session: SessionState<'_>, paths: Vec<String>) -> Result<(), IpcError> {
    session.git_unstage(paths).await
}

/// Saves, stages the checked files and commits.
#[tauri::command]
#[specta::specta]
async fn git_commit(
    session: SessionState<'_>,
    message: String,
    amend: bool,
    paths: Vec<String>,
) -> Result<String, IpcError> {
    session.git_commit(message, amend, paths).await
}

/// One page of TODO markers (files with their markers, in path order).
#[tauri::command]
#[specta::specta]
async fn todo_list(session: SessionState<'_>, query: TodoQuery) -> Result<TodoPage, IpcError> {
    session.todo_list(query).await
}

/// The local-history revisions of a file, or of a folder, newest first.
#[tauri::command]
#[specta::specta]
async fn local_history_list(
    session: SessionState<'_>,
    path: String,
    folder: bool,
) -> Result<Vec<HistoryRevision>, IpcError> {
    session.local_history_list(path, folder).await
}

/// The text of a local-history revision.
#[tauri::command]
#[specta::specta]
async fn local_history_read(
    session: SessionState<'_>,
    id: u32,
) -> Result<HistoryContent, IpcError> {
    session.local_history_read(id).await
}

/// A revision against the current text or the previous revision.
#[tauri::command]
#[specta::specta]
async fn local_history_diff(
    session: SessionState<'_>,
    doc_id: DocId,
    revision_id: u32,
    against: HistoryDiffAgainst,
    mode: GitDiffMode,
) -> Result<GitDiff, IpcError> {
    session
        .local_history_diff(doc_id, revision_id, against, mode)
        .await
}

/// Takes a labelled snapshot of an open document.
#[tauri::command]
#[specta::specta]
async fn local_history_snapshot(
    session: SessionState<'_>,
    doc_id: DocId,
    label: Option<String>,
) -> Result<HistorySnapshot, IpcError> {
    session.local_history_snapshot(doc_id, label).await
}

/// Puts a revision into the document as one undo step.
#[tauri::command]
#[specta::specta]
async fn local_history_restore(
    session: SessionState<'_>,
    doc_id: DocId,
    revision_id: u32,
    version: u32,
) -> Result<DocumentReload, IpcError> {
    session
        .local_history_restore(doc_id, revision_id, version)
        .await
}

/// Fetches from a remote; progress and the end arrive as events. Runs only
/// because the user asked.
#[tauri::command]
#[specta::specta]
async fn git_fetch(
    session: SessionState<'_>,
    request: GitFetchRequest,
) -> Result<GitRemoteStarted, IpcError> {
    session.git_fetch(request).await
}

/// Fetches and integrates the upstream of the current branch.
#[tauri::command]
#[specta::specta]
async fn git_pull(
    session: SessionState<'_>,
    request: GitPullRequest,
) -> Result<GitRemoteStarted, IpcError> {
    session.git_pull(request).await
}

/// Pushes the current branch (never forced).
#[tauri::command]
#[specta::specta]
async fn git_push(
    session: SessionState<'_>,
    request: GitPushRequest,
) -> Result<GitRemoteStarted, IpcError> {
    session.git_push(request).await
}

/// Cancels the running fetch, pull or push.
#[tauri::command]
#[specta::specta]
async fn git_remote_cancel(session: SessionState<'_>, id: u32) -> Result<(), IpcError> {
    session.git_remote_cancel(id).await
}

/// The project's bookmarks.
#[tauri::command]
#[specta::specta]
async fn bookmarks(session: SessionState<'_>) -> Result<Vec<BookmarkInfo>, IpcError> {
    session.bookmarks().await
}

/// Adds a bookmark at a line, or removes the one there.
#[tauri::command]
#[specta::specta]
async fn bookmark_toggle(
    session: SessionState<'_>,
    path: String,
    line: u32,
) -> Result<BookmarkToggled, IpcError> {
    session.bookmark_toggle(path, line).await
}

/// Gives a bookmark a mnemonic (0 to 9) or none.
#[tauri::command]
#[specta::specta]
async fn bookmark_set_mnemonic(
    session: SessionState<'_>,
    id: u32,
    mnemonic: Option<u32>,
) -> Result<BookmarkInfo, IpcError> {
    session.bookmark_set_mnemonic(id, mnemonic).await
}

/// Sets a bookmark's description.
#[tauri::command]
#[specta::specta]
async fn bookmark_set_description(
    session: SessionState<'_>,
    id: u32,
    description: String,
) -> Result<BookmarkInfo, IpcError> {
    session.bookmark_set_description(id, description).await
}

/// Deletes a bookmark.
#[tauri::command]
#[specta::specta]
async fn bookmark_remove(session: SessionState<'_>, id: u32) -> Result<(), IpcError> {
    session.bookmark_remove(id).await
}

/// The bookmark after a position, wrapping around.
#[tauri::command]
#[specta::specta]
async fn bookmark_next(
    session: SessionState<'_>,
    path: String,
    line: u32,
) -> Result<Option<BookmarkInfo>, IpcError> {
    session.bookmark_next(path, line).await
}

/// The bookmark before a position, wrapping around.
#[tauri::command]
#[specta::specta]
async fn bookmark_previous(
    session: SessionState<'_>,
    path: String,
    line: u32,
) -> Result<Option<BookmarkInfo>, IpcError> {
    session.bookmark_previous(path, line).await
}

/// The bookmark with mnemonic `n`.
#[tauri::command]
#[specta::specta]
async fn bookmark_by_mnemonic(
    session: SessionState<'_>,
    n: u32,
) -> Result<Option<BookmarkInfo>, IpcError> {
    session.bookmark_by_mnemonic(n).await
}

/// The environments next to an `.http` document.
#[tauri::command]
#[specta::specta]
async fn http_environments(
    session: SessionState<'_>,
    doc_id: DocId,
) -> Result<HttpEnvironments, IpcError> {
    session.http_environments(doc_id).await
}

/// Sends one request of an `.http` document (only on an explicit call).
#[tauri::command]
#[specta::specta]
async fn http_run(
    session: SessionState<'_>,
    request: HttpRunRequest,
) -> Result<HttpRunStarted, IpcError> {
    session.http_run(request).await
}

/// Cancels a request in flight.
#[tauri::command]
#[specta::specta]
async fn http_cancel(session: SessionState<'_>, id: u32) -> Result<(), IpcError> {
    session.http_cancel(id).await
}

/// Deletes the spill file of a large response body.
#[tauri::command]
#[specta::specta]
async fn http_discard(session: SessionState<'_>, id: u32) -> Result<(), IpcError> {
    session.http_discard(id).await
}

/// Chooses the environment `.http` analysis assumes.
#[tauri::command]
#[specta::specta]
fn set_http_environment(session: SessionState<'_>, name: Option<String>) -> Result<(), IpcError> {
    session.set_http_environment(name)
}

/// The environment `.http` analysis assumes.
#[tauri::command]
#[specta::specta]
fn http_environment(session: SessionState<'_>) -> Result<Option<String>, IpcError> {
    session.http_environment()
}

/// The requests of an `.http` document (gutter run icons).
#[tauri::command]
#[specta::specta]
fn http_requests(
    session: SessionState<'_>,
    doc_id: DocId,
) -> Result<Vec<HttpRequestMark>, IpcError> {
    session.http_requests(doc_id)
}

/// A response body as text, pretty-printed JSON on request.
#[tauri::command]
#[specta::specta]
async fn http_body(session: SessionState<'_>, id: u32, pretty: bool) -> Result<HttpBody, IpcError> {
    session.http_body(id, pretty).await
}

/// Writes a response body to a file.
#[tauri::command]
#[specta::specta]
async fn http_save_body(session: SessionState<'_>, id: u32, path: String) -> Result<(), IpcError> {
    session.http_save_body(id, path).await
}

/// The commits a push would send, from local data.
#[tauri::command]
#[specta::specta]
async fn git_outgoing(session: SessionState<'_>) -> Result<GitOutgoing, IpcError> {
    session.git_outgoing().await
}

/// Stashes the working changes (saving unsaved documents first).
#[tauri::command]
#[specta::specta]
async fn git_stash_push(
    session: SessionState<'_>,
    message: Option<String>,
    include_untracked: bool,
) -> Result<(), IpcError> {
    session.git_stash_push(message, include_untracked).await
}

/// The stashes, newest first.
#[tauri::command]
#[specta::specta]
async fn git_stash_list(session: SessionState<'_>) -> Result<Vec<GitStash>, IpcError> {
    session.git_stash_list().await
}

/// The project files a stash holds.
#[tauri::command]
#[specta::specta]
async fn git_stash_files(
    session: SessionState<'_>,
    id: String,
) -> Result<Vec<GitStashFile>, IpcError> {
    session.git_stash_files(id).await
}

/// One file of a stash against the commit it was made on.
#[tauri::command]
#[specta::specta]
async fn git_stash_diff(
    session: SessionState<'_>,
    id: String,
    path: String,
    mode: GitDiffMode,
) -> Result<GitDiff, IpcError> {
    session.git_stash_diff(id, path, mode).await
}

/// Applies a stash and keeps it.
#[tauri::command]
#[specta::specta]
async fn git_stash_apply(session: SessionState<'_>, id: String) -> Result<(), IpcError> {
    session.git_stash_apply(id).await
}

/// Applies a stash and drops it.
#[tauri::command]
#[specta::specta]
async fn git_stash_pop(session: SessionState<'_>, id: String) -> Result<(), IpcError> {
    session.git_stash_pop(id).await
}

/// Drops a stash (the view has asked the user).
#[tauri::command]
#[specta::specta]
async fn git_stash_drop(session: SessionState<'_>, id: String) -> Result<(), IpcError> {
    session.git_stash_drop(id).await
}

/// One page of the commit graph: commits with the lanes to draw.
#[tauri::command]
#[specta::specta]
async fn git_graph_page(
    session: SessionState<'_>,
    request: GitGraphRequest,
) -> Result<GitGraphPage, IpcError> {
    session.git_graph_page(request).await
}

/// Project files in a merge conflict.
#[tauri::command]
#[specta::specta]
async fn git_conflicts(session: SessionState<'_>) -> Result<Vec<String>, IpcError> {
    session.git_conflicts().await
}

/// One conflicted file: its sides and hunks.
#[tauri::command]
#[specta::specta]
async fn git_conflict(
    session: SessionState<'_>,
    path: String,
) -> Result<ferrule_ipc::GitConflictFile, IpcError> {
    session.git_conflict(path).await
}

/// Writes a conflicted file with one resolution per hunk (not staged).
#[tauri::command]
#[specta::specta]
async fn git_resolve_conflict(
    session: SessionState<'_>,
    path: String,
    resolutions: Vec<ferrule_ipc::GitConflictResolution>,
) -> Result<(), IpcError> {
    session.git_resolve_conflict(path, resolutions).await
}

/// The last commit's message (for Amend).
#[tauri::command]
#[specta::specta]
async fn git_last_commit_message(session: SessionState<'_>) -> Result<Option<String>, IpcError> {
    session.git_last_commit_message().await
}

// ---- package manager (P3R-T14) ----

/// The packages of the project: scripts, dependencies and installed versions.
#[tauri::command]
#[specta::specta]
async fn package_model(session: SessionState<'_>) -> Result<PackageModel, IpcError> {
    session.package_model().await
}

/// Runs install, add, remove or update for the package in `dir` as a run.
#[tauri::command]
#[specta::specta]
async fn package_command(
    session: SessionState<'_>,
    operation: PackageOperation,
    dir: String,
    size: TerminalSize,
) -> Result<StartRun, IpcError> {
    session.package_command(operation, dir, size).await
}

/// Asks the package manager which packages of `dir` are outdated.
#[tauri::command]
#[specta::specta]
async fn package_outdated(
    session: SessionState<'_>,
    dir: String,
) -> Result<OutdatedReport, IpcError> {
    session.package_outdated(dir).await
}

/// The scripts of an open `package.json` and their lines (gutter run icons).
#[tauri::command]
#[specta::specta]
fn package_script_marks(
    session: SessionState<'_>,
    doc_id: DocId,
) -> Result<Vec<PackageScriptMark>, IpcError> {
    session.package_script_marks(doc_id)
}

/// Ends the outdated check in progress.
#[tauri::command]
#[specta::specta]
async fn cancel_package_outdated(session: SessionState<'_>) -> Result<(), IpcError> {
    session.cancel_package_outdated().await
}

/// Stored and detected run configurations.
#[tauri::command]
#[specta::specta]
async fn run_configurations(session: SessionState<'_>) -> Result<RunConfigurations, IpcError> {
    session.run_configurations().await
}

/// Stores a run configuration.
#[tauri::command]
#[specta::specta]
async fn save_run_configuration(
    session: SessionState<'_>,
    config: RunConfig,
) -> Result<RunConfig, IpcError> {
    session.save_run_configuration(config).await
}

/// Removes a stored run configuration.
#[tauri::command]
#[specta::specta]
async fn delete_run_configuration(session: SessionState<'_>, id: String) -> Result<(), IpcError> {
    session.delete_run_configuration(id).await
}

/// Trusts the project to run commands.
#[tauri::command]
#[specta::specta]
async fn trust_project(session: SessionState<'_>) -> Result<(), IpcError> {
    session.trust_project().await
}

/// Forgets the project's trust: the next run asks again.
#[tauri::command]
#[specta::specta]
async fn revoke_project_trust(session: SessionState<'_>) -> Result<(), IpcError> {
    session.revoke_project_trust().await
}

/// Starts a run (or says the project must be trusted first).
#[tauri::command]
#[specta::specta]
async fn start_run(
    session: SessionState<'_>,
    config: RunConfig,
    size: TerminalSize,
) -> Result<StartRun, IpcError> {
    session.start_run(config, size).await
}

/// Starts debugging a Node configuration (or says the project must be
/// trusted first).
#[tauri::command]
#[specta::specta]
async fn start_debug(
    session: SessionState<'_>,
    config: RunConfig,
    size: TerminalSize,
) -> Result<StartDebug, IpcError> {
    session.start_debug(config, size).await
}

/// Continues a paused program.
#[tauri::command]
#[specta::specta]
async fn debug_resume(session: SessionState<'_>, id: u32) -> Result<(), IpcError> {
    session.debug_resume(id).await
}

/// Steps over the current line.
#[tauri::command]
#[specta::specta]
async fn debug_step_over(session: SessionState<'_>, id: u32) -> Result<(), IpcError> {
    session.debug_step_over(id).await
}

/// Steps into the call on the current line.
#[tauri::command]
#[specta::specta]
async fn debug_step_into(session: SessionState<'_>, id: u32) -> Result<(), IpcError> {
    session.debug_step_into(id).await
}

/// Steps out of the current function.
#[tauri::command]
#[specta::specta]
async fn debug_step_out(session: SessionState<'_>, id: u32) -> Result<(), IpcError> {
    session.debug_step_out(id).await
}

/// Pauses a running program.
#[tauri::command]
#[specta::specta]
async fn debug_pause(session: SessionState<'_>, id: u32) -> Result<(), IpcError> {
    session.debug_pause(id).await
}

/// Selects a frame of the current stop and returns its scopes.
#[tauri::command]
#[specta::specta]
async fn debug_select_frame(
    session: SessionState<'_>,
    id: u32,
    frame: String,
) -> Result<Vec<DebugScope>, IpcError> {
    session.debug_select_frame(id, frame).await
}

/// Reads up to 100 children of a scope or variable.
#[tauri::command]
#[specta::specta]
async fn debug_variables(
    session: SessionState<'_>,
    id: u32,
    variables_ref: String,
    start: u32,
    count: u32,
) -> Result<DebugVariablesPage, IpcError> {
    session
        .debug_variables(id, variables_ref, start, count)
        .await
}

/// Evaluates an expression in a frame of the current stop (runs project
/// code; an error it throws is part of the result).
#[tauri::command]
#[specta::specta]
async fn debug_evaluate(
    session: SessionState<'_>,
    id: u32,
    frame: String,
    expression: String,
) -> Result<DebugEvaluation, IpcError> {
    session.debug_evaluate(id, frame, expression).await
}

/// The watch expressions with their values.
#[tauri::command]
#[specta::specta]
async fn watches(session: SessionState<'_>) -> Result<Vec<DebugWatch>, IpcError> {
    session.watches().await
}

/// Adds a watch expression.
#[tauri::command]
#[specta::specta]
async fn add_watch(
    session: SessionState<'_>,
    expression: String,
) -> Result<Vec<DebugWatch>, IpcError> {
    session.add_watch(expression).await
}

/// Removes the watch at an index.
#[tauri::command]
#[specta::specta]
async fn remove_watch(session: SessionState<'_>, index: u32) -> Result<Vec<DebugWatch>, IpcError> {
    session.remove_watch(index).await
}

/// Ends a debug session and its process tree (the run tab stays).
#[tauri::command]
#[specta::specta]
async fn stop_debug(session: SessionState<'_>, id: u32) -> Result<(), IpcError> {
    session.stop_debug(id).await
}

/// Every breakpoint of the project with its state (works without a
/// session).
#[tauri::command]
#[specta::specta]
async fn breakpoints(session: SessionState<'_>) -> Result<Vec<BreakpointInfo>, IpcError> {
    session.breakpoints().await
}

/// Adds a breakpoint on a line, or removes the one there (`None`).
#[tauri::command]
#[specta::specta]
async fn toggle_breakpoint(
    session: SessionState<'_>,
    path: String,
    line: u32,
) -> Result<Option<BreakpointInfo>, IpcError> {
    session.toggle_breakpoint(path, line).await
}

/// Changes a breakpoint's condition, log message and enabled flag.
#[tauri::command]
#[specta::specta]
async fn update_breakpoint(
    session: SessionState<'_>,
    id: u32,
    condition: Option<String>,
    log_message: Option<String>,
    enabled: bool,
) -> Result<BreakpointInfo, IpcError> {
    session
        .update_breakpoint(id, condition, log_message, enabled)
        .await
}

/// Removes one breakpoint.
#[tauri::command]
#[specta::specta]
async fn remove_breakpoint(session: SessionState<'_>, id: u32) -> Result<(), IpcError> {
    session.remove_breakpoint(id).await
}

/// Removes every breakpoint.
#[tauri::command]
#[specta::specta]
async fn remove_all_breakpoints(session: SessionState<'_>) -> Result<(), IpcError> {
    session.remove_all_breakpoints().await
}

/// Stops a run's processes (its output stays).
#[tauri::command]
#[specta::specta]
async fn stop_run(session: SessionState<'_>, id: u32) -> Result<(), IpcError> {
    session.stop_run(id).await
}

/// Closes a run's tab.
#[tauri::command]
#[specta::specta]
async fn close_run(session: SessionState<'_>, id: u32) -> Result<(), IpcError> {
    session.close_run(id).await
}

/// Runs a run's configuration again.
#[tauri::command]
#[specta::specta]
async fn rerun(
    session: SessionState<'_>,
    id: u32,
    size: TerminalSize,
) -> Result<StartRun, IpcError> {
    session.rerun(id, size).await
}

/// Runs the failed tests of a test run again.
#[tauri::command]
#[specta::specta]
async fn rerun_failed(
    session: SessionState<'_>,
    id: u32,
    size: TerminalSize,
) -> Result<StartRun, IpcError> {
    session.rerun_failed(id, size).await
}

/// Runs files, suites or tests of a test run again.
#[tauri::command]
#[specta::specta]
async fn rerun_tests(
    session: SessionState<'_>,
    id: u32,
    tests: Vec<TestTarget>,
    size: TerminalSize,
) -> Result<StartRun, IpcError> {
    session.rerun_tests(id, tests, size).await
}

/// Runs the test at a line, the test file, or the file with Node.
#[tauri::command]
#[specta::specta]
async fn run_at(
    session: SessionState<'_>,
    doc_id: DocId,
    line: Option<u32>,
    size: TerminalSize,
) -> Result<StartRun, IpcError> {
    session.run_at(doc_id, line, size).await
}

/// Debugs the test at a line, the test file, or the file with Node.
#[tauri::command]
#[specta::specta]
async fn debug_at(
    session: SessionState<'_>,
    doc_id: DocId,
    line: Option<u32>,
    size: TerminalSize,
) -> Result<StartDebug, IpcError> {
    session.debug_at(doc_id, line, size).await
}

/// Test blocks of a document, with their last statuses.
#[tauri::command]
#[specta::specta]
async fn test_blocks(session: SessionState<'_>, doc_id: DocId) -> Result<TestBlocks, IpcError> {
    session.test_blocks(doc_id).await
}

/// The project's runs.
#[tauri::command]
#[specta::specta]
async fn runs(session: SessionState<'_>) -> Result<Vec<RunInfo>, IpcError> {
    session.runs().await
}

/// Builds the tauri-specta registry of every IPC command and constant.
///
/// The same builder serves the runtime invoke handler and the TypeScript
/// export, so the bindings cannot drift from what the app actually handles.
pub fn specta_builder<R: Runtime>() -> tauri_specta::Builder<R> {
    tauri_specta::Builder::<R>::new()
        .commands(tauri_specta::collect_commands![
            app_info,
            report_frontend_ready,
            initial_project,
            keymap,
            open_project,
            close_project,
            list_dir,
            open_document,
            open_external,
            apply_changes,
            undo,
            redo,
            add_caret,
            select_next_occurrence,
            select_all_occurrences,
            highlights,
            save_document,
            close_document,
            new_line,
            reload_document,
            disk_changed,
            caret_info,
            folds,
            search_everywhere,
            recent_files,
            find_in_files,
            replace_in_files,
            hover,
            goto_definition,
            completion,
            filter_completion,
            completion_details,
            accept_completion,
            signature_help,
            find_usages,
            prepare_rename,
            rename_preview,
            apply_refactoring,
            code_actions,
            apply_code_action,
            organize_imports,
            sort_imports,
            format_document,
            doc_diagnostics,
            problems,
            language_servers,
            restart_language_server,
            typing_trace_enabled,
            record_typing_trace,
            terminals,
            open_terminal,
            terminal_input,
            terminal_key,
            terminal_paste,
            terminal_resize,
            terminal_scroll,
            terminal_select,
            terminal_clear_selection,
            terminal_selection_text,
            terminal_link_at,
            rename_terminal,
            close_terminal,
            terminal_ack,
            git_status,
            git_refresh,
            git_line_changes,
            git_rollback_hunk,
            git_diff,
            git_blame,
            git_log,
            git_branches,
            git_checkout,
            git_create_branch,
            git_delete_branch,
            git_stage,
            git_unstage,
            git_commit,
            git_conflicts,
            git_conflict,
            git_resolve_conflict,
            git_last_commit_message,
            git_graph_page,
            git_fetch,
            git_pull,
            git_push,
            git_remote_cancel,
            git_outgoing,
            bookmarks,
            bookmark_toggle,
            bookmark_set_mnemonic,
            bookmark_set_description,
            bookmark_remove,
            bookmark_next,
            bookmark_previous,
            bookmark_by_mnemonic,
            http_environments,
            http_run,
            http_cancel,
            http_discard,
            set_http_environment,
            http_environment,
            http_requests,
            http_body,
            http_save_body,
            git_stash_push,
            git_stash_list,
            git_stash_files,
            git_stash_diff,
            git_stash_apply,
            git_stash_pop,
            git_stash_drop,
            todo_list,
            local_history_list,
            local_history_read,
            local_history_diff,
            local_history_snapshot,
            local_history_restore,
            package_model,
            package_command,
            package_outdated,
            cancel_package_outdated,
            package_script_marks,
            run_configurations,
            save_run_configuration,
            delete_run_configuration,
            trust_project,
            revoke_project_trust,
            start_run,
            start_debug,
            debug_resume,
            debug_step_over,
            debug_step_into,
            debug_step_out,
            debug_pause,
            stop_debug,
            breakpoints,
            toggle_breakpoint,
            update_breakpoint,
            remove_breakpoint,
            remove_all_breakpoints,
            debug_select_frame,
            debug_variables,
            debug_evaluate,
            watches,
            add_watch,
            remove_watch,
            stop_run,
            close_run,
            rerun,
            rerun_failed,
            rerun_tests,
            run_at,
            debug_at,
            test_blocks,
            runs,
        ])
        .events(tauri_specta::collect_events![
            FsChanged,
            IndexStatus,
            ServerStatusChanged,
            ProblemsChanged,
            TerminalFrameEvent,
            TerminalExitedEvent,
            GitStatusEvent,
            GitRemoteProgressEvent,
            GitRemoteFinishedEvent,
            PackagesChangedEvent,
            RunFinishedEvent,
            DebugEventMessage,
            TodoChangedEvent,
            BookmarksChangedEvent,
            HttpFinishedEvent,
        ])
        .constant("PROTOCOL_VERSION", PROTOCOL_VERSION)
        .constant("TERMINAL_FLAGS", TERMINAL_FLAGS)
        .constant("RUN_ID_BASE", RUN_ID_BASE)
}

/// Writes the generated TypeScript bindings to `path`.
pub fn export_bindings(path: &Path) -> anyhow::Result<()> {
    let header = "// Generated by `bun run gen:ipc` from the Rust IPC definitions. Do not edit.\n\
                  // This file is not committed; see docs/ARCHITECTURE.md, section 3.2.";
    specta_builder::<tauri::Wry>()
        .export(Typescript::default().header(header), path)
        .map_err(|err| anyhow::anyhow!("exporting TypeScript bindings failed: {err}"))
}

/// Registers shared state and the invoke handler. Used by the real app and
/// the headless test backend; each manages its own `Arc<Session>`.
/// (No typed events exist yet, so `mount_events` is not needed.)
pub fn configure<R: Runtime>(
    builder: tauri::Builder<R>,
    initial: InitialProject,
    smoke: SmokeMode,
) -> tauri::Builder<R> {
    builder
        .manage(initial)
        .manage(smoke)
        .invoke_handler(specta_builder::<R>().invoke_handler())
}

/// The PTY and terminal emulator built into this binary, if any.
pub fn terminal_backend() -> Option<Arc<dyn ferrule_terminal::Backend>> {
    #[cfg(feature = "native")]
    {
        Some(Arc::new(ferrule_terminal::native::NativeBackend))
    }
    #[cfg(not(feature = "native"))]
    {
        None
    }
}

/// Initializes logging (`RUST_LOG`, default `info`).
pub fn init_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    // `try_init` only fails if a global subscriber is already installed,
    // in which case the existing one is kept.
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
}

/// Starts the desktop application and blocks until it exits.
pub fn run() -> anyhow::Result<()> {
    init_tracing();
    let smoke_enabled = std::env::var(SMOKE_ENV).is_ok_and(|value| value == "1");
    let mut args = std::env::args_os().skip(1);
    let initial = InitialProject(args.next().map(|folder| {
        let path = PathBuf::from(folder);
        StartupTarget {
            folder: std::path::absolute(&path)
                .unwrap_or(path)
                .to_string_lossy()
                .into_owned(),
            file: args.next().map(|f| f.to_string_lossy().replace('\\', "/")),
        }
    }));

    configure(
        tauri::Builder::default(),
        initial,
        SmokeMode::new(smoke_enabled),
    )
    .plugin(tauri_plugin_dialog::init())
    .setup(move |app| {
        specta_builder::<tauri::Wry>().mount_events(app);
        let data_dir = app.path().app_data_dir()?;
        let settings_file = app.path().app_config_dir()?.join("settings.json");
        tracing::info!(?data_dir, ?settings_file, "data directory and settings");
        let sink = Arc::new(TauriSink(app.handle().clone()));
        let mut config = SessionConfig::new(data_dir);
        config.settings_file = settings_file;
        // Typing-path timing for ferrule-perf (docs/ARCHITECTURE.md, 4.8).
        config.typing_trace = std::env::var_os("FERRULE_TYPING_TRACE").map(PathBuf::from);
        config.terminal_backend = terminal_backend();
        app.manage(Session::with_config(config, sink)?);
        if smoke_enabled {
            tracing::info!("smoke mode enabled");
            let handle = app.handle().clone();
            let exit_handle = handle.clone();
            // `set` only fails if already set, which cannot happen here.
            let _ = app
                .state::<SmokeMode>()
                .exit
                .set(Box::new(move |code| exit_handle.exit(code)));
            std::thread::spawn(move || {
                std::thread::sleep(SMOKE_TIMEOUT);
                tracing::error!("smoke mode: frontend did not report within {SMOKE_TIMEOUT:?}");
                handle.exit(SMOKE_TIMEOUT_EXIT_CODE);
            });
        }
        Ok(())
    })
    .build(tauri::generate_context!())?
    .run(|app, event| {
        if let tauri::RunEvent::Exit = event {
            // Shells, runs and their children end with the app.
            if let Some(session) = app.try_state::<Arc<Session>>() {
                session.shutdown_terminals();
            }
        }
    });
    Ok(())
}
