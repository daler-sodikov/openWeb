//! Serializable data types exchanged between the Rust backend and the
//! TypeScript frontend.
//!
//! Every type here derives [`specta::Type`] so that `ferrule-app` can export
//! TypeScript bindings for it. This crate holds no logic; see
//! `docs/ARCHITECTURE.md`, section 3, for the conventions.

use serde::{Deserialize, Serialize};
use specta::Type;

/// Version of the IPC protocol. Bump on any breaking change to a command,
/// event or DTO so that a mismatched frontend refuses to run.
pub const PROTOCOL_VERSION: u32 = 9;

/// Operating system the backend runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum Platform {
    /// Linux and other freedesktop systems.
    Linux,
    /// macOS.
    Macos,
    /// Windows.
    Windows,
    /// Any other target.
    Other,
}

/// Static information about the running application.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    /// Product name shown in the UI.
    pub name: String,
    /// Application version (semver).
    pub version: String,
    /// IPC protocol version the backend speaks; see [`PROTOCOL_VERSION`].
    pub protocol_version: u32,
    /// Operating system the backend runs on.
    pub platform: Platform,
}

/// What the frontend rendered after mounting. Sent once at startup; the
/// backend uses it to verify that the window, the bundled frontend and the
/// IPC round trip all work (the e2e smoke test depends on this).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FrontendReadyReport {
    /// Product name as rendered in the DOM.
    pub rendered_app_name: String,
    /// `document.title` after mounting.
    pub document_title: String,
    /// Protocol version the frontend bindings were generated for.
    pub protocol_version: u32,
}

/// Category of an [`IpcError`]. The frontend switches on this, never on the
/// message text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum IpcErrorKind {
    /// The referenced entity does not exist.
    NotFound,
    /// An argument was malformed or out of range.
    InvalidArgument,
    /// The request was superseded or cancelled.
    Cancelled,
    /// A file system or process error occurred.
    Io,
    /// The request conflicts with current state (e.g. stale version).
    Conflict,
    /// A bug or unexpected condition in the backend.
    Internal,
}

/// Error returned by every fallible IPC command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, thiserror::Error)]
#[serde(rename_all = "camelCase")]
#[error("{kind:?}: {message}")]
pub struct IpcError {
    /// Machine-readable category.
    pub kind: IpcErrorKind,
    /// Human-readable description, for logs and display only.
    pub message: String,
}

impl IpcError {
    /// Creates an error of the given kind.
    pub fn new(kind: IpcErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

/// Identifier of an open document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
pub struct DocId(pub u32);

/// What was still running when a project closed (empty when everything
/// stopped in time).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProjectCloseReport {
    /// Descriptions such as "terminal 3" or "the TypeScript language server".
    pub still_running: Vec<String>,
}

/// The opened project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProjectInfo {
    /// Folder name.
    pub name: String,
    /// Absolute root path, for display.
    pub root: String,
}

/// Kind of a directory entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum EntryKind {
    /// A directory.
    Directory,
    /// A file.
    File,
}

/// One entry of a directory listing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DirEntry {
    /// File name.
    pub name: String,
    /// Project-relative path with `/` separators.
    pub path: String,
    /// Directory or file.
    pub kind: EntryKind,
    /// Excluded by `.gitignore` (or inside `node_modules`); shown greyed.
    pub ignored: bool,
}

/// A document opened in the editor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct OpenedDocument {
    /// Document id.
    pub doc_id: DocId,
    /// Project-relative path.
    pub path: String,
    /// Full text (`\n` line endings).
    pub text: String,
    /// Current version; one step per transaction.
    pub version: u32,
    /// Language display name, if the file type is known.
    pub language: Option<String>,
    /// Whether there are unsaved changes.
    pub dirty: bool,
    /// Whether unsaved text was restored from a recovery file.
    pub restored: bool,
    /// Indentation unit (a tab or spaces), from EditorConfig or detected.
    pub indent_unit: String,
    /// Display width of a tab character.
    pub tab_width: u32,
    /// Pairs closed automatically when typing the opener (`"()"`, `"''"`).
    pub auto_close: Vec<String>,
    /// Library code (outside the project or in `node_modules`): view only.
    pub read_only: bool,
    /// The line separator the file is written back with (shown in the
    /// status bar). The text above always has `\n`.
    pub line_separator: LineSeparator,
}

/// The line separator of a file on disk. Detected in Rust, never in the view.
///
/// A file with both kinds reports the dominant one: `CrLf` only if it has
/// strictly more `\r\n` than lone `\n`, otherwise `Lf` (a tie is `Lf`). That
/// is also what a save writes, so the status bar says what will be on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum LineSeparator {
    /// `\n` (Unix, macOS).
    Lf,
    /// `\r\n` (Windows).
    CrLf,
    /// `\r` alone (classic Mac); not produced yet, see ROADMAP.md.
    Cr,
}

/// Replace the UTF-16 range `from..to` with `insert`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TextEdit {
    /// Start offset (UTF-16 code units).
    pub from: u32,
    /// End offset (UTF-16 code units).
    pub to: u32,
    /// Inserted text.
    pub insert: String,
}

/// One selection range; `anchor == head` is a caret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SelectionRange {
    /// Fixed end (UTF-16 offset).
    pub anchor: u32,
    /// Moving end (UTF-16 offset).
    pub head: u32,
}

/// A multi-range selection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EditorSelection {
    /// Ranges, sorted and non-overlapping.
    pub ranges: Vec<SelectionRange>,
    /// Index of the main range.
    pub main: u32,
}

/// Kind of user action behind a transaction (undo grouping).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum EditKind {
    /// Typing.
    Typing,
    /// Backspace/Delete.
    Deleting,
    /// Anything else (paste, cut, drop).
    Other,
}

/// One view transaction: edits relative to the text before it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ChangeTransaction {
    /// Sorted, non-overlapping edits.
    pub edits: Vec<TextEdit>,
    /// Kind of user action.
    pub kind: EditKind,
    /// Selection before the change.
    pub selection_before: EditorSelection,
    /// Selection after the change.
    pub selection_after: EditorSelection,
}

/// Version and modification state of a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DocStatus {
    /// Current version.
    pub version: u32,
    /// Whether there are unsaved changes.
    pub dirty: bool,
}

/// Edits computed by the backend (undo/redo), to apply in the view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteUpdate {
    /// One edit list per version step, each relative to the text before it.
    pub updates: Vec<Vec<TextEdit>>,
    /// Selection after the update.
    pub selection: EditorSelection,
    /// Status after the update.
    pub status: DocStatus,
}

/// Direction for cloning a caret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum CaretDirection {
    /// One line up.
    Up,
    /// One line down.
    Down,
}

/// Highlight category of a span.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum TokenClass {
    Keyword,
    String,
    StringSpecial,
    Escape,
    Number,
    Constant,
    Comment,
    Function,
    Type,
    VariableBuiltin,
    Parameter,
    Property,
    Operator,
    Punctuation,
    Tag,
    Attribute,
    Variable,
    Heading,
    Emphasis,
    Strong,
    Link,
}

/// A highlighted UTF-16 range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HighlightSpan {
    /// Start offset.
    pub from: u32,
    /// End offset.
    pub to: u32,
    /// Token class.
    pub class: TokenClass,
}

/// Highlights for a range of a document version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Highlights {
    /// Version the spans belong to.
    pub version: u32,
    /// Sorted, non-overlapping spans.
    pub spans: Vec<HighlightSpan>,
}

/// Actions that can be bound to keys or run from Search Everywhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum KeyAction {
    Save,
    Undo,
    Redo,
    AddCaretAbove,
    AddCaretBelow,
    SelectNextOccurrence,
    SelectAllOccurrences,
    CloseTab,
    SearchEverywhere,
    GotoFile,
    GotoSymbol,
    GotoAction,
    GotoLine,
    RecentFiles,
    FindInFiles,
    ReplaceInFiles,
    OpenFolder,
    SplitRight,
    FoldCollapse,
    FoldExpand,
    FoldCollapseAll,
    FoldExpandAll,
    GotoMatchingBrace,
    QuickDocumentation,
    GotoDeclaration,
    GotoTypeDeclaration,
    GotoImplementation,
    ToggleProblems,
    RestartTypeScriptServer,
    Completion,
    ParameterInfo,
    FindUsages,
    Rename,
    ShowIntentions,
    OptimizeImports,
    SortImports,
    ReformatCode,
    ToggleTerminal,
    ToggleCommit,
    ToggleGitLog,
    GitBranches,
    ShowDiff,
    ToggleBlame,
    RollbackHunk,
    ShowHistory,
    Run,
    RunContext,
    StopRun,
    Rerun,
    ChooseRunConfiguration,
    ToggleRunWindow,
    Debug,
    Resume,
    StepOver,
    StepInto,
    StepOut,
    Pause,
    ToggleBreakpoint,
    ToggleDebugWindow,
    RevokeProjectTrust,
}

/// Modifier used in double-tap gestures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum Modifier {
    /// Ctrl.
    Control,
    /// Alt / Option.
    Alt,
    /// Shift.
    Shift,
}

/// How a binding is triggered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum KeyStroke {
    /// A key chord in CodeMirror notation (`Mod-Shift-z`).
    Chord {
        /// The chord.
        keys: String,
    },
    /// Press `modifier` twice, keep it held, then press `key`.
    DoubleModifier {
        /// The modifier.
        modifier: Modifier,
        /// The key (`ArrowUp`).
        key: String,
    },
    /// Tap `modifier` twice quickly (double Shift).
    DoubleTap {
        /// The modifier.
        modifier: Modifier,
    },
}

/// A key binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct KeyBinding {
    /// The action.
    pub action: KeyAction,
    /// The key stroke.
    pub stroke: KeyStroke,
}

/// Search Everywhere tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum SearchTab {
    All,
    Files,
    Symbols,
    Actions,
}

/// One Search Everywhere result. `positions` are matched char indices (in
/// `path` for files, in `name` for symbols and actions).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", tag = "type")]
#[allow(missing_docs)]
pub enum SearchItem {
    #[serde(rename_all = "camelCase")]
    File { path: String, positions: Vec<u32> },
    #[serde(rename_all = "camelCase")]
    Symbol {
        name: String,
        kind: String,
        path: String,
        line: u32,
        column: u32,
        positions: Vec<u32>,
    },
    #[serde(rename_all = "camelCase")]
    Action {
        action: KeyAction,
        name: String,
        positions: Vec<u32>,
    },
}

/// Search Everywhere results.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchResults {
    /// Ranked items; for the All tab grouped as files, symbols, actions.
    pub items: Vec<SearchItem>,
    /// Whether the index is still being built (results may be incomplete).
    pub indexing: bool,
}

/// A Find/Replace in Files query.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TextSearch {
    /// Text or regex.
    pub pattern: String,
    /// Regex mode.
    pub regex: bool,
    /// Match case.
    pub case_sensitive: bool,
    /// Whole words only.
    pub whole_word: bool,
    /// Replacement for previews (`$1` expands in regex mode); `None` to only find.
    pub replacement: Option<String>,
}

/// One match of Find in Files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FindMatch {
    /// Project-relative path.
    pub path: String,
    /// Zero-based line.
    pub line: u32,
    /// Line text (truncated).
    pub line_text: String,
    /// Match start in the line (UTF-16).
    pub column_start: u32,
    /// Match end in the line (UTF-16).
    pub column_end: u32,
    /// Replacement preview, when a replacement was given.
    pub replacement: Option<String>,
}

/// Find in Files results.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FindResults {
    /// Matches, by path then position.
    pub matches: Vec<FindMatch>,
    /// Whether the match limit was reached.
    pub truncated: bool,
    /// Files searched.
    pub files_searched: u32,
    /// Whether the index is still being built.
    pub indexing: bool,
}

/// Replacement edits for an open document, applied by the view so that they
/// go through the normal edit path (and undo).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DocumentReplace {
    /// Document.
    pub doc_id: DocId,
    /// Version the edits are based on.
    pub version: u32,
    /// Sorted edits.
    pub edits: Vec<TextEdit>,
}

/// Result of Replace in Files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ReplaceResult {
    /// Closed files rewritten on disk.
    pub files_written: u32,
    /// Total replacements (files + open documents).
    pub replacements: u32,
    /// Edits for open documents.
    pub open_documents: Vec<DocumentReplace>,
}

/// Result of reloading a document from disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DocumentReload {
    /// Edits (one list per version step); empty if the text was unchanged.
    pub updates: Vec<Vec<TextEdit>>,
    /// Status afterwards.
    pub status: DocStatus,
}

/// What happened to a path on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum FsChangeKind {
    /// Created or modified (the path exists).
    Changed,
    /// Removed (the path no longer exists).
    Removed,
}

/// One changed path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FsChange {
    /// Project-relative path.
    pub path: String,
    /// What happened.
    pub kind: FsChangeKind,
}

/// Payload of the file-change event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FsChangeBatch {
    /// Changed paths.
    pub changes: Vec<FsChange>,
}

/// Payload of the index-status event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct IndexState {
    /// Whether indexing is in progress.
    pub indexing: bool,
    /// Indexed files.
    pub files: u32,
    /// Indexed symbols.
    pub symbols: u32,
}

/// One breadcrumb.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Crumb {
    /// Display label.
    pub label: String,
    /// Syntax node kind.
    pub kind: String,
    /// Where the node starts (UTF-16).
    pub offset: u32,
}

/// A matched bracket pair (UTF-16 ranges).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BracketMatch {
    /// Opening bracket start.
    pub open_from: u32,
    /// Opening bracket end.
    pub open_to: u32,
    /// Closing bracket start.
    pub close_from: u32,
    /// Closing bracket end.
    pub close_to: u32,
}

/// Structural information at the caret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CaretInfo {
    /// Version the information belongs to.
    pub version: u32,
    /// Breadcrumbs, outermost first.
    pub breadcrumbs: Vec<Crumb>,
    /// Bracket pair touching the caret.
    pub brackets: Option<BracketMatch>,
}

/// A foldable range; the text between `from` and `to` is hidden.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FoldSpan {
    /// Start (UTF-16).
    pub from: u32,
    /// End (UTF-16).
    pub to: u32,
}

/// Folding ranges of a document version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FoldRanges {
    /// Version the ranges belong to.
    pub version: u32,
    /// Ranges sorted by start, at most one per starting line.
    pub ranges: Vec<FoldSpan>,
}

/// Result of saving: edits applied on save (EditorConfig trimming and final
/// newline, one undoable step) and the status afterwards.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SaveResult {
    /// Edits (one list per version step); empty if nothing changed.
    pub updates: Vec<Vec<TextEdit>>,
    /// Status after saving.
    pub status: DocStatus,
}

/// What to open at startup (`ferrule <folder> [file]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct StartupTarget {
    /// Absolute folder path.
    pub folder: String,
    /// File to open, relative to the folder (`/` separators).
    pub file: Option<String>,
}

/// Lifecycle state of a language server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ServerStateKind {
    /// Not started yet (no file of its languages opened).
    NotStarted,
    /// Spawning and initializing.
    Starting,
    /// Running and reporting progress (loading the project).
    Indexing,
    /// Running and idle.
    Ready,
    /// Died; restarting with backoff.
    Restarting,
    /// Gave up after repeated failures, or refused to run.
    Error,
    /// The server (or Node.js) is not installed or not found.
    NotFound,
    /// Stopped (project closed).
    Stopped,
}

/// Status of a language server, for the status bar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ServerStatus {
    /// Server name ("TypeScript").
    pub name: String,
    /// State.
    pub state: ServerStateKind,
    /// Short status-bar text.
    pub message: String,
    /// Longer text for the tooltip: what was found where, or how to fix it.
    pub detail: String,
}

/// Severity of a problem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum Severity {
    /// An error.
    Error,
    /// A warning.
    Warning,
    /// Information.
    Information,
    /// A hint.
    Hint,
}

/// A problem reported by a language server, with a display location
/// (zero-based line, UTF-16 column).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    /// Severity.
    pub severity: Severity,
    /// Message.
    pub message: String,
    /// Reporting tool (`ts`, `eslint`).
    pub source: Option<String>,
    /// Code (`2304`).
    pub code: Option<String>,
    /// Start line.
    pub line: u32,
    /// Start column.
    pub column: u32,
    /// End line.
    pub end_line: u32,
    /// End column.
    pub end_column: u32,
}

/// All problems of one file (empty when the file has none left).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FileProblems {
    /// Project-relative path.
    pub path: String,
    /// Problems in server order.
    pub problems: Vec<Problem>,
}

/// A diagnostic of an open document as a UTF-16 range of a version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticSpan {
    /// Start offset.
    pub from: u32,
    /// End offset.
    pub to: u32,
    /// Severity.
    pub severity: Severity,
    /// Message.
    pub message: String,
    /// Reporting tool.
    pub source: Option<String>,
    /// Code.
    pub code: Option<String>,
    /// Unused code (shown faded).
    pub unnecessary: bool,
    /// Deprecated symbol (shown struck through).
    pub deprecated: bool,
}

/// Diagnostics of an open document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DocDiagnostics {
    /// Version the offsets refer to.
    pub version: u32,
    /// Sorted by start offset.
    pub items: Vec<DiagnosticSpan>,
}

/// Hover / Quick Documentation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HoverResult {
    /// Version the range refers to.
    pub version: u32,
    /// Start of the hovered symbol.
    pub from: u32,
    /// End of the hovered symbol.
    pub to: u32,
    /// The documentation as sanitized HTML rendered from Markdown in Rust
    /// (no scripts, no raw HTML, only http/https/mailto links).
    pub html: String,
}

/// What to navigate to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum NavKind {
    /// Go to Declaration (definition).
    Definition,
    /// Go to Type Declaration.
    TypeDefinition,
    /// Go to Implementation.
    Implementation,
}

/// A navigation target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct NavTarget {
    /// Project-relative path, or an absolute path when outside the project.
    pub path: String,
    /// Whether the target is inside the project (only those can be opened).
    pub in_project: bool,
    /// Zero-based line.
    pub line: u32,
    /// Zero-based UTF-16 column.
    pub column: u32,
    /// The target line's text, trimmed.
    pub preview: String,
}

/// One typing-path timing from the view (`FERRULE_TYPING_TRACE`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TraceSample {
    /// Stage name (`view.echo_frame`).
    pub stage: String,
    /// Milliseconds since the key event.
    pub ms: f64,
}

/// A UTF-16 range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TextRange {
    /// Start offset.
    pub from: u32,
    /// End offset.
    pub to: u32,
}

/// One completion item as shown in the popup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CompletionItemView {
    /// Index in the session (for details and accepting).
    pub index: u32,
    /// Label.
    pub label: String,
    /// Kind (`function`, `variable`, `class`, `keyword`, …).
    pub kind: String,
    /// Short detail or label description (`./utils/format`).
    pub detail: Option<String>,
    /// Character indices of the label that matched the typed prefix.
    pub matched: Vec<u32>,
    /// Deprecated symbol.
    pub deprecated: bool,
}

/// A ranked page of completion items.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CompletionList {
    /// Session id (filtering, details and accepting refer to it).
    pub session: u32,
    /// Start of the text the completion replaces (the typed prefix).
    pub from: u32,
    /// Items matching the prefix, best first (at most one page).
    pub items: Vec<CompletionItemView>,
    /// How many items matched in total.
    pub total: u32,
}

/// Details of one completion item, loaded lazily.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CompletionDetails {
    /// Detail (signature, "Auto import from …").
    pub detail: Option<String>,
    /// Documentation as sanitized HTML.
    pub html: Option<String>,
}

/// Edits for one document version plus, for snippets, the tab stops in the
/// text after the edits (each stop may have several linked ranges; the
/// last one is the final caret position).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DocumentEdit {
    /// The version the edits apply to.
    pub version: u32,
    /// Sorted, non-overlapping edits.
    pub edits: Vec<TextEdit>,
    /// Snippet tab stops, in order; empty for plain text.
    pub stops: Vec<Vec<TextRange>>,
    /// Caret after the edit when there are no stops.
    pub caret: Option<u32>,
}

/// Signature help at the caret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SignatureView {
    /// The signature, e.g. `formatPrice(value: number, currency?: string): string`.
    pub label: String,
    /// Each parameter's range in `label` (UTF-16).
    pub parameters: Vec<TextRange>,
    /// The parameter at the caret.
    pub active_parameter: Option<u32>,
    /// Which overload (0-based) of how many.
    pub active_signature: u32,
    /// Number of overloads.
    pub signatures: u32,
    /// Documentation of the signature or the active parameter (sanitized HTML).
    pub html: Option<String>,
}

/// One usage of a symbol.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    /// Zero-based line.
    pub line: u32,
    /// Zero-based UTF-16 column.
    pub column: u32,
    /// Length of the usage on its line (UTF-16).
    pub length: u32,
    /// The line's text, trimmed.
    pub preview: String,
}

/// Usages in one file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UsageGroup {
    /// Project-relative path, or absolute outside the project.
    pub path: String,
    /// Whether inside the project.
    pub in_project: bool,
    /// Usages in order.
    pub usages: Vec<Usage>,
}

/// Find Usages result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UsageResults {
    /// The symbol's name at the caret.
    pub symbol: String,
    /// Groups by file (project files first, sorted by path).
    pub groups: Vec<UsageGroup>,
}

/// What Rename would change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RenameTarget {
    /// Range of the symbol at the caret.
    pub from: u32,
    /// End of the range.
    pub to: u32,
    /// The current name.
    pub placeholder: String,
}

/// One file in a refactoring preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PreviewFile {
    /// Project-relative path, or absolute outside the project.
    pub path: String,
    /// Edits in the file.
    pub count: u32,
    /// Library code: it will not be changed.
    pub read_only: bool,
}

/// A computed refactoring, applied with `apply_refactoring(id)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RefactoringPreview {
    /// Id for applying it.
    pub id: u32,
    /// Files and edit counts.
    pub files: Vec<PreviewFile>,
    /// Total edits.
    pub total: u32,
}

/// A file a workspace edit did not change, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SkippedFile {
    /// Path.
    pub path: String,
    /// Reason.
    pub reason: String,
}

/// Result of applying a workspace edit (rename, code action, formatting).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceEditResult {
    /// Edits for open documents: the view applies each as one undo step.
    pub open_documents: Vec<DocumentReplace>,
    /// Closed files rewritten on disk.
    pub files_written: Vec<String>,
    /// Files left unchanged.
    pub skipped: Vec<SkippedFile>,
}

/// A code action at the caret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CodeActionView {
    /// Id for applying it.
    pub id: u32,
    /// Title.
    pub title: String,
    /// Kind (`quickfix`, `refactor.extract`, `source.organizeImports`).
    pub kind: String,
    /// The server's preferred fix.
    pub preferred: bool,
    /// Why it cannot be applied, if disabled.
    pub disabled: Option<String>,
}

// Terminal (docs/ARCHITECTURE.md, 4.9)

/// Size of a terminal grid in cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TerminalSize {
    /// Columns.
    pub cols: u32,
    /// Rows.
    pub rows: u32,
}

/// Bits of [`TerminalRun::flags`]. Exported to TypeScript as the constant
/// `TERMINAL_FLAGS`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub struct TerminalFlagBits {
    pub bold: u32,
    pub dim: u32,
    pub italic: u32,
    pub underline: u32,
    pub strike: u32,
    pub inverse: u32,
    pub hidden: u32,
    pub selected: u32,
    pub wide: u32,
}

/// The values of the [`TerminalRun::flags`] bits.
pub const TERMINAL_FLAGS: TerminalFlagBits = TerminalFlagBits {
    bold: 1,
    dim: 1 << 1,
    italic: 1 << 2,
    underline: 1 << 3,
    strike: 1 << 4,
    inverse: 1 << 5,
    hidden: 1 << 6,
    selected: 1 << 7,
    wide: 1 << 8,
};

/// Consecutive cells of one style.
///
/// Colors are numbers: `0` is the theme's default color, `1..=16` is one of
/// the 16 theme colors (index plus one), and `0x0100_0000 | 0xRRGGBB` is a
/// 24-bit color (the backend resolves the other xterm palette colors).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TerminalRun {
    /// Text, one character per cell (a wide character covers two cells).
    pub text: String,
    /// Foreground color.
    pub fg: u32,
    /// Background color.
    pub bg: u32,
    /// Attributes ([`TERMINAL_FLAGS`]).
    pub flags: u32,
}

/// One row of the viewport.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TerminalRow {
    /// Row in the viewport, 0 at the top.
    pub row: u32,
    /// Runs from the first column.
    pub runs: Vec<TerminalRun>,
}

/// A cell of the viewport.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TerminalCell {
    /// Row in the viewport.
    pub row: u32,
    /// Column.
    pub col: u32,
}

/// A screen update (`terminal-frame-event`). The view draws it, then calls
/// `terminal_ack` with `seq`; the next frame waits for that.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TerminalFrame {
    /// Terminal id.
    pub id: u32,
    /// Sequence number.
    pub seq: u32,
    /// Grid size.
    pub size: TerminalSize,
    /// Whether `rows` holds every row (else only the changed ones).
    pub full: bool,
    /// Changed rows.
    pub rows: Vec<TerminalRow>,
    /// Cursor, when shown and inside the viewport.
    pub cursor: Option<TerminalCell>,
    /// Lines scrolled back from the bottom (0 follows the output).
    pub display_offset: u32,
    /// Lines of scrollback.
    pub history: u32,
    /// Tab title.
    pub title: String,
}

/// A terminal's shell exited (`terminal-exited-event`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TerminalExited {
    /// Terminal id.
    pub id: u32,
    /// Exit code, if known.
    pub code: Option<i32>,
}

/// An open terminal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TerminalInfo {
    /// Id.
    pub id: u32,
    /// Tab title.
    pub title: String,
    /// Shell program.
    pub shell: String,
    /// Working directory it started in.
    pub cwd: String,
}

/// The project's terminals.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TerminalList {
    /// Why terminals cannot start in this build, if they cannot.
    pub unavailable: Option<String>,
    /// Open terminals, in opening order.
    pub terminals: Vec<TerminalInfo>,
}

/// A key the view sends as a key rather than text (arrows, function keys,
/// Ctrl/Alt combinations).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TerminalKey {
    /// `KeyboardEvent.key`.
    pub key: String,
    /// Ctrl held.
    pub ctrl: bool,
    /// Alt (Option) held.
    pub alt: bool,
    /// Shift held.
    pub shift: bool,
}

/// A file link in terminal output.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TerminalLink {
    /// Where it points.
    pub target: NavTarget,
    /// First column of the link on its row.
    pub start: u32,
    /// One past its last column.
    pub end: u32,
}

/// How a mouse selection grows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum TerminalSelectionKind {
    /// By character (drag).
    Simple,
    /// By word (double click).
    Word,
    /// By line (triple click).
    Line,
}

// Git (docs/ARCHITECTURE.md, 4.9)

/// How a file shows in the tree and the commit window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum GitFileKind {
    Conflicted,
    Modified,
    Added,
    Deleted,
    Renamed,
    Untracked,
    Ignored,
}

/// A changed, untracked or ignored file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitFile {
    /// Project-relative path.
    pub path: String,
    /// Path before a rename.
    pub orig_path: Option<String>,
    /// Kind.
    pub kind: GitFileKind,
    /// Has changes staged in the index.
    pub staged: bool,
    /// Has changes not staged (untracked files count as unstaged).
    pub unstaged: bool,
}

/// The repository state (`git-status-event`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitStatus {
    /// Why Git features are off (no repository, git not installed), if so.
    pub unavailable: Option<String>,
    /// Current branch; `None` when detached or unavailable.
    pub branch: Option<String>,
    /// Abbreviated HEAD commit; `None` before the first commit.
    pub head: Option<String>,
    /// Upstream branch.
    pub upstream: Option<String>,
    /// Commits ahead of the upstream.
    pub ahead: u32,
    /// Commits behind it.
    pub behind: u32,
    /// Changed, untracked and ignored files inside the project.
    pub files: Vec<GitFile>,
    /// Folders containing changed or untracked files.
    pub changed_dirs: Vec<String>,
    /// Ignored folders (everything below is ignored).
    pub ignored_dirs: Vec<String>,
    /// Increases with every status, across projects: the newest wins.
    pub generation: u32,
}

/// A gutter hunk: lines of the document that differ from the index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitHunk {
    /// Added, modified or deleted.
    pub kind: GitHunkKind,
    /// First document line (zero-based; for a deletion, the line after it).
    pub line: u32,
    /// Number of document lines (0 for a deletion).
    pub lines: u32,
    /// The index text of the lines it replaces.
    pub old_text: String,
}

/// Kind of a [`GitHunk`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum GitHunkKind {
    Added,
    Modified,
    Deleted,
}

/// Gutter hunks of a document version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitLineChanges {
    /// Document version they belong to.
    pub version: u32,
    /// Whether the file is tracked (untracked files have no markers).
    pub tracked: bool,
    /// Hunks in document order.
    pub hunks: Vec<GitHunk>,
}

/// Unified or side-by-side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum GitDiffMode {
    Unified,
    SideBySide,
}

/// Kind of a diff line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum GitLineKind {
    Context,
    Added,
    Deleted,
}

/// One line of a diff.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitDiffLine {
    /// One-based line in the old version.
    pub old_line: Option<u32>,
    /// One-based line in the new version.
    pub new_line: Option<u32>,
    /// Kind.
    pub kind: GitLineKind,
    /// Text.
    pub text: String,
    /// Changed words: `[from, to]` UTF-16 pairs, flattened.
    pub words: Vec<u32>,
}

/// A row of the side-by-side view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitSplitRow {
    /// Old side.
    pub left: Option<GitDiffLine>,
    /// New side.
    pub right: Option<GitDiffLine>,
}

/// A file's changes against HEAD, ready to draw.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitDiff {
    /// Project-relative path.
    pub path: String,
    /// Label of the old side (`HEAD (abc123)`).
    pub old_label: String,
    /// Label of the new side.
    pub new_label: String,
    /// Rows for the unified mode (empty in side-by-side mode).
    pub unified: Vec<GitDiffLine>,
    /// Rows for the side-by-side mode (empty in unified mode).
    pub split: Vec<GitSplitRow>,
    /// Number of changed regions.
    pub hunks: u32,
}

/// A stash (`git stash`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitStash {
    /// The stash commit's id. Every stash command takes it, not a position:
    /// positions shift when another stash is made or dropped.
    pub id: String,
    /// The position now, newest first (only for showing).
    pub index: u32,
    /// The branch it was made on, when known.
    pub branch: String,
    /// The message, or git's own text naming the commit it was made on.
    pub message: String,
    /// When it was made, seconds since the epoch.
    pub time: u32,
}

/// A project file in a stash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitStashFile {
    /// Project-relative path.
    pub path: String,
    /// `modified`, `added`, `deleted` or `untracked`.
    pub kind: GitFileKind,
}

/// Which history the commit graph lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum GitGraphRev {
    /// The history of the checked-out commit.
    Current,
    /// Every branch, remote branch and tag.
    All,
    /// One local or remote-tracking branch.
    #[serde(rename_all = "camelCase")]
    Branch {
        /// The branch's short name (`main`, `origin/main`).
        name: String,
    },
}

/// Where the next page of the graph starts. Opaque to the view: it is
/// handed back as it came. It carries the lanes the previous page ended with,
/// so the server keeps nothing between requests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitGraphCursor {
    /// Commits listed so far.
    pub skip: u32,
    /// The last commit listed, to notice that the history changed.
    pub last_id: String,
    /// What each lane waits for (`null`: a free lane).
    pub lanes: Vec<Option<String>>,
}

/// A page of the commit graph.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitGraphRequest {
    /// Which history.
    pub rev: GitGraphRev,
    /// Only commits whose author contains this text (not a pattern, case
    /// does not matter). With a filter the list has no graph lines: commits
    /// are not next to their parents any more.
    pub author: Option<String>,
    /// `None` for the first page, else the `next` of the page before.
    pub cursor: Option<GitGraphCursor>,
    /// Rows wanted (1 to 1000).
    pub limit: u32,
}

/// What a name on a commit is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum GitRefKind {
    /// The checked-out commit.
    Head,
    /// A local branch.
    Branch,
    /// A remote-tracking branch.
    Remote,
    /// A tag.
    Tag,
}

/// A branch, tag or HEAD on a commit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitRefLabel {
    /// The short name.
    pub name: String,
    /// What it is.
    pub kind: GitRefKind,
}

/// A commit of the graph with the lines to draw beside it. A row is drawn in
/// two halves, the top (from the row above) and the bottom (to the row below).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitGraphRow {
    /// Full id.
    pub id: String,
    /// Abbreviated id.
    pub short_id: String,
    /// Author name.
    pub author: String,
    /// Author email.
    pub email: String,
    /// Commit time, seconds since the epoch.
    pub time: u32,
    /// First line of the message.
    pub subject: String,
    /// Number of parents (more than one: a merge).
    pub parents: u32,
    /// Branches, tags and HEAD on it.
    pub refs: Vec<GitRefLabel>,
    /// Column of the commit's dot.
    pub lane: u32,
    /// Columns whose line goes straight through the row.
    pub passing: Vec<u32>,
    /// Columns at the top whose lines end at the commit.
    pub incoming: Vec<u32>,
    /// Columns at the bottom that start at the commit (its parents).
    pub outgoing: Vec<u32>,
    /// Columns the row needs.
    pub width: u32,
}

/// A page of the commit graph (`git_graph_page`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitGraphPage {
    /// The commits of the page, newest first.
    pub rows: Vec<GitGraphRow>,
    /// Where the next page starts; `None` at the end of the history.
    pub next: Option<GitGraphCursor>,
    /// The history changed since the cursor was made: start again from the
    /// first page. `rows` is empty.
    pub stale: bool,
    /// Whether the rows carry graph lines (not with an author filter).
    pub graph: bool,
}

/// Who last changed a line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitBlameLine {
    /// Abbreviated commit (empty for uncommitted lines).
    pub commit: String,
    /// Author.
    pub author: String,
    /// Author email.
    pub email: String,
    /// Author time, seconds since the epoch.
    pub time: u32,
    /// Commit subject.
    pub summary: String,
    /// Whether the line is committed.
    pub committed: bool,
}

/// Blame of a document version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitBlame {
    /// Document version.
    pub version: u32,
    /// One entry per document line.
    pub lines: Vec<GitBlameLine>,
}

/// A commit in a history list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitCommit {
    /// Full id.
    pub id: String,
    /// Abbreviated id.
    pub short_id: String,
    /// Author.
    pub author: String,
    /// Author email.
    pub email: String,
    /// Author time, seconds since the epoch.
    pub time: u32,
    /// Subject.
    pub subject: String,
    /// Number of parents (2+ for merges).
    pub parents: u32,
}

/// A branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitBranch {
    /// Short name.
    pub name: String,
    /// Remote-tracking branch.
    pub remote: bool,
    /// Checked out.
    pub current: bool,
    /// Upstream of a local branch.
    pub upstream: Option<String>,
    /// Subject of its commit.
    pub subject: String,
}

/// Result of deleting a branch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum GitDeleteResult {
    /// Deleted.
    Deleted,
    /// Not deleted: not merged into the current branch (delete with force
    /// to drop its commits).
    NotMerged,
}

/// Kind of a conflicted file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum GitConflictKind {
    Text,
    AddAdd,
    DeleteModify,
    BothDeleted,
    Binary,
}

/// Why a conflict must be resolved by hand (nothing is guessed).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum GitConflictManual {
    AddAdd,
    DeleteModify,
    BothDeleted,
    Binary,
    MalformedMarkers,
}

/// One conflict of a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitConflictHunk {
    /// Our text.
    pub ours: String,
    /// Their text.
    pub theirs: String,
    /// The base text, when the file has diff3 markers.
    pub base: Option<String>,
    /// Label after `<<<<<<<`.
    pub ours_label: String,
    /// Label after `>>>>>>>`.
    pub theirs_label: String,
    /// Zero-based line of the `<<<<<<<` marker in the file.
    pub start_line: u32,
    /// Zero-based line of the `>>>>>>>` marker.
    pub end_line: u32,
}

/// A piece of a conflicted file: exactly one of `text` and `hunk` is set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitConflictPart {
    /// Plain text between conflicts.
    pub text: Option<String>,
    /// A conflict.
    pub hunk: Option<GitConflictHunk>,
}

/// A conflicted file with its three sides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitConflictFile {
    /// Project-relative path.
    pub path: String,
    /// Kind of conflict.
    pub kind: GitConflictKind,
    /// Set when the file must be resolved manually.
    pub manual: Option<GitConflictManual>,
    /// Common ancestor text (`None`: no such side, or binary).
    pub base: Option<String>,
    /// Our side's text.
    pub ours: Option<String>,
    /// Their side's text.
    pub theirs: Option<String>,
    /// The working file split into text and hunks (empty when `manual`).
    pub parts: Vec<GitConflictPart>,
}

/// What to put in place of a hunk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum GitResolveChoice {
    Ours,
    Theirs,
    OursThenTheirs,
    TheirsThenOurs,
    Edited,
}

/// The resolution of one hunk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitConflictResolution {
    /// The choice.
    pub choice: GitResolveChoice,
    /// The text for [`GitResolveChoice::Edited`]; ignored otherwise.
    pub text: Option<String>,
}

// Run configurations and tests (docs/ARCHITECTURE.md, 4.10)

/// Ids of runs start here (lower ids are terminals); a run's output is a
/// terminal with that id.
pub const RUN_ID_BASE: u32 = 1_000_000;

/// A package manager.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum PackageManager {
    Bun,
    Pnpm,
    Yarn,
    Npm,
}

/// A test framework.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum TestFramework {
    Vitest,
    Jest,
    Playwright,
}

/// One test or suite to run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TestRef {
    /// File relative to the working directory.
    pub file: String,
    /// Titles from the outermost suite.
    pub name: Vec<String>,
    /// One-based line.
    pub line: Option<u32>,
}

/// A file, suite or test of a finished run, to run again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TestTarget {
    /// File relative to the project root.
    pub path: String,
    /// Titles from the outermost suite (empty: the whole file).
    pub name: Vec<String>,
}

/// Which tests a test configuration runs (all if both lists are empty).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TestScope {
    /// Whole files.
    pub files: Vec<String>,
    /// Single tests or suites.
    pub tests: Vec<TestRef>,
}

/// What a configuration runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum RunKind {
    /// `node <file>`.
    Node {
        /// File relative to the working directory.
        file: String,
    },
    /// A `package.json` script.
    NpmScript {
        /// Script name.
        script: String,
    },
    /// Tests.
    Test {
        /// Framework.
        framework: TestFramework,
        /// Which tests.
        scope: TestScope,
    },
}

/// A run configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RunConfig {
    /// Id (`detected:...` until saved).
    pub id: String,
    /// Name.
    pub name: String,
    /// What runs.
    pub kind: RunKind,
    /// Working directory relative to the project root (`""` = root).
    pub cwd: String,
    /// Extra arguments.
    pub args: Vec<String>,
    /// Extra environment variables, `[name, value]`.
    pub env: Vec<(String, String)>,
    /// Package manager for scripts (`None`: detected).
    pub package_manager: Option<PackageManager>,
}

/// The project's configurations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RunConfigurations {
    /// Stored in `.ferrule/run.json`.
    pub stored: Vec<RunConfig>,
    /// Detected from `package.json` (not stored).
    pub detected: Vec<RunConfig>,
    /// Why `.ferrule/run.json` could not be read, if so.
    pub error: Option<String>,
    /// The project's detected package manager.
    pub package_manager: PackageManager,
    /// Whether the project is trusted to run commands.
    pub trusted: bool,
}

/// A run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RunInfo {
    /// Id (also the id of its output terminal).
    pub id: u32,
    /// Name (from the configuration).
    pub name: String,
    /// The command line, as shown before running.
    pub command: String,
    /// The configuration it ran.
    pub config: RunConfig,
    /// Whether it is a test run (it reports a test tree).
    pub tests: bool,
}

/// Result of asking to start a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum StartRun {
    /// Started.
    Started {
        /// The run.
        run: RunInfo,
    },
    /// The project must be trusted first: show this command and ask.
    NeedsTrust {
        /// The exact command line.
        command: String,
        /// Its working directory.
        cwd: String,
    },
}

/// Result of asking to start a debug session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum StartDebug {
    /// Started: the run tab exists and the debugger is attaching.
    Started {
        /// The session, for the debug commands and in every `debug-event`.
        session: u32,
        /// The run (its output is in the Run tab).
        run: RunInfo,
    },
    /// The project must be trusted first: show this command and ask. The
    /// command has `--inspect-brk=127.0.0.1:<port>`; the port is the only
    /// part that differs from a plain run.
    NeedsTrust {
        /// The exact command line.
        command: String,
        /// Its working directory.
        cwd: String,
    },
}

/// A zero-based position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DebugPosition {
    /// Line.
    pub line: u32,
    /// Column.
    pub column: u32,
}

/// Where a stack frame is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DebugLocation {
    /// The file (project-relative or absolute) or a script name such as
    /// `node:fs`.
    pub path_or_script: String,
    /// Zero-based line (in the original file when a source map applied).
    pub line: u32,
    /// Zero-based column.
    pub column: u32,
    /// The position in the generated code when it was mapped back.
    pub generated: Option<DebugPosition>,
}

/// One entry of the call stack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DebugFrame {
    /// An opaque id from the debugger.
    pub id: String,
    /// The function name (empty for anonymous).
    pub name: String,
    /// Where it is.
    pub location: DebugLocation,
    /// Under `node_modules` or a `node:` module; the view dims it.
    pub is_library: bool,
}

/// Why the program stopped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum DebugPauseReason {
    /// A breakpoint was hit.
    Breakpoint,
    /// A step finished.
    Step,
    /// The user asked to pause.
    Pause,
    /// An exception was thrown.
    Exception {
        /// The exception's text.
        message: String,
    },
    /// The stop at the first line of a program started under the debugger.
    Entry,
}

/// What happened in a debug session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum DebugEventKind {
    /// The debugger attached; the program runs.
    Started,
    /// The program stopped.
    #[serde(rename_all = "camelCase")]
    Paused {
        /// Why.
        reason: DebugPauseReason,
        /// The call stack, innermost first.
        frames: Vec<DebugFrame>,
        /// Index into `frames`.
        selected: u32,
        /// The watch expressions evaluated in the innermost frame.
        watches: Vec<DebugWatch>,
    },
    /// The program runs again (also after a step).
    Resumed,
    /// The session is over (the run tab stays).
    #[serde(rename_all = "camelCase")]
    Ended {
        /// The exit code, if the program ended by itself.
        exit_code: Option<i32>,
        /// True when the user stopped it.
        stopped: bool,
        /// Why the session ended without having run, e.g. the debugger could
        /// not attach; the view shows it. `None` for a normal end.
        message: Option<String>,
    },
    /// The project's breakpoints changed (added, edited, moved by an edit,
    /// or verified or refused by the debugger). Carries all of them, sorted
    /// by path then line. Sent with `session` 0 (the project's own stream,
    /// with its own `seq`), also when no session is running.
    #[serde(rename_all = "camelCase")]
    BreakpointsChanged {
        /// Every breakpoint with its current state.
        breakpoints: Vec<BreakpointInfo>,
    },
}

/// What the debugger made of a breakpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum BreakpointStatus {
    /// Not set in a debugger: no session, the script is not loaded yet, or
    /// there is no code at that line.
    Unverified {
        /// Why, for the tooltip.
        reason: String,
    },
    /// Set; `line` is where the debugger put it, possibly later than asked.
    Verified {
        /// The resolved zero-based line.
        line: u32,
    },
}

/// A breakpoint of the project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BreakpointInfo {
    /// Ferrule's id, stable across sessions.
    pub id: u32,
    /// Project-relative with `/` when inside the project, else absolute.
    pub path: String,
    /// Zero-based line the breakpoint was set on.
    pub line: u32,
    /// Pause only when this expression is truthy.
    pub condition: Option<String>,
    /// Print this message (`text {expr} text`) instead of pausing.
    pub log_message: Option<String>,
    /// A disabled breakpoint is kept but not set.
    pub enabled: bool,
    /// What the debugger made of it.
    pub status: BreakpointStatus,
}

/// The kind of a scope of a stack frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum DebugScopeKind {
    /// Function locals.
    Local,
    /// Variables closed over.
    Closure,
    /// A block.
    Block,
    /// A module's top level.
    Module,
    /// The global object.
    Global,
}

/// A scope of a frame; its variables are read with `debug_variables`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DebugScope {
    /// The kind.
    pub kind: DebugScopeKind,
    /// A display name.
    pub name: String,
    /// The handle to pass to `debug_variables`.
    pub variables_ref: String,
}

/// A variable or a value, as a short preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DebugVariable {
    /// The name or index.
    pub name: String,
    /// A preview of the value (cut to a fixed length).
    pub value: String,
    /// The type, for display.
    pub type_name: String,
    /// Present when the value can be expanded: pass it to `debug_variables`.
    pub variables_ref: Option<String>,
    /// An expression that reads the value again, for "add to watches".
    pub evaluate_name: Option<String>,
}

/// One page of the children of a scope or variable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DebugVariablesPage {
    /// The children in the asked range (at most 100).
    pub variables: Vec<DebugVariable>,
    /// How many children there are in all.
    pub total: u32,
}

/// The result of evaluating an expression in the debuggee. An error thrown
/// by the expression is a result, not an IPC error.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum DebugEvaluation {
    /// The value.
    Value {
        /// The value as a variable (expandable when it is an object).
        variable: DebugVariable,
    },
    /// The expression threw, or could not be evaluated.
    Error {
        /// The error's text.
        message: String,
    },
}

/// A watch expression with its last value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DebugWatch {
    /// The expression.
    pub expression: String,
    /// Its value at the last stop; `None` before the first one.
    pub result: Option<DebugEvaluation>,
}

/// An event of a debug session (`debug-event`). `seq` grows by one per event
/// of a session, so the view can drop an event that arrives after a newer
/// one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DebugEvent {
    /// The session.
    pub session: u32,
    /// Starts at 1.
    pub seq: u32,
    /// What happened.
    pub event: DebugEventKind,
}

/// A test's status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum TestStatus {
    Passed,
    Failed,
    Skipped,
    Running,
}

/// A location in a failure's stack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TestLocation {
    /// Project-relative path, or absolute outside the project.
    pub path: String,
    /// Whether the file is in the project (only those open).
    pub in_project: bool,
    /// One-based line.
    pub line: u32,
    /// One-based column.
    pub column: u32,
}

/// A failure.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TestFailure {
    /// Message without terminal colors.
    pub message: String,
    /// Stack frames, innermost first.
    pub frames: Vec<TestLocation>,
}

/// Kind of a test tree node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum TestNodeKind {
    File,
    Suite,
    Test,
}

/// A file, suite or test of a run's results.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TestTreeNode {
    /// Kind.
    pub kind: TestNodeKind,
    /// Title (the project-relative path for files).
    pub name: String,
    /// Titles from the outermost suite (empty for files).
    pub full_name: Vec<String>,
    /// Status.
    pub status: TestStatus,
    /// Milliseconds.
    pub duration_ms: Option<f64>,
    /// Where it is (line when reported).
    pub location: TestLocation,
    /// Failures.
    pub failures: Vec<TestFailure>,
    /// Suites and tests inside.
    pub children: Vec<TestTreeNode>,
}

/// A run has ended (`run-finished-event`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RunFinished {
    /// Run id.
    pub id: u32,
    /// Exit code, if known.
    pub exit_code: Option<i32>,
    /// Whether it ended because the user stopped it (its exit code is then
    /// whatever the program chose on the signal).
    pub stopped: bool,
    /// Milliseconds from start to exit.
    pub duration_ms: f64,
    /// Test results (test runs whose report was read).
    pub tests: Option<Vec<TestTreeNode>>,
    /// Passed, failed and skipped test counts.
    pub counts: Option<(u32, u32, u32)>,
    /// Why there are no test results for a test run (no or a bad report).
    pub report_error: Option<String>,
    /// Why a package command (install, add, ...) failed, when the cause is
    /// known from its output (for example the registry was unreachable).
    pub failure: Option<String>,
}

/// Kind of a test block in the editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum TestBlockKind {
    Suite,
    Test,
}

/// A `describe`/`it`/`test` block, for the gutter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TestBlock {
    /// Zero-based line.
    pub line: u32,
    /// Suite or test.
    pub kind: TestBlockKind,
    /// Titles from the outermost suite.
    pub name: Vec<String>,
    /// Last status, if it ran.
    pub status: Option<TestStatus>,
}

/// The test blocks of a document version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TestBlocks {
    /// Document version.
    pub version: u32,
    /// Framework that runs this file, if one was found.
    pub framework: Option<TestFramework>,
    /// Blocks in order.
    pub blocks: Vec<TestBlock>,
}

/// Where the TODO view looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum TodoScope {
    /// Every indexed file of the project.
    Project,
    /// The open documents, with their unsaved text.
    OpenFiles,
    /// One open document.
    CurrentFile,
}

/// A page of the TODO list (`todo_list`). Pages are made of whole files, so
/// a file's markers are never split across pages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TodoQuery {
    /// Overrides `todo.scope` of the settings.
    pub scope: Option<TodoScope>,
    /// The document for [`TodoScope::CurrentFile`].
    pub doc_id: Option<DocId>,
    /// Files to skip (from `TodoPage::next_offset`).
    pub offset: u32,
    /// Files in the page; `0` means a default of 50.
    pub limit: u32,
}

/// A TODO-like marker in a comment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TodoItem {
    /// Zero-based line.
    pub line: u32,
    /// Zero-based UTF-16 column of the match.
    pub column: u32,
    /// What the pattern matched (`TODO`).
    pub tag: String,
    /// From the match to the end of the comment line.
    pub text: String,
    /// Index of the pattern in the settings' list.
    pub pattern: u32,
}

/// The markers of one file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TodoFile {
    /// Project-relative path (an absolute path for a file outside the project).
    pub path: String,
    /// Markers in line order.
    pub items: Vec<TodoItem>,
}

/// One page of files with markers, in path order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TodoPage {
    /// The scope used.
    pub scope: TodoScope,
    /// The files of this page.
    pub files: Vec<TodoFile>,
    /// Files with markers in all, and markers in all.
    pub total_files: u32,
    /// Markers in all files.
    pub total_items: u32,
    /// Where the next page starts; `None` on the last page.
    pub next_offset: Option<u32>,
    /// Patterns of the settings that are not valid regular expressions.
    pub invalid_patterns: Vec<String>,
    /// The project index is still being built, so a project-wide list is
    /// incomplete; a `TodoChanged` event follows when it is ready.
    pub indexing: bool,
}

/// Markers changed (`todo-changed-event`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TodoChanged {
    /// Project-relative files whose markers changed; empty means anything
    /// may have changed (the index became ready, or the patterns changed).
    pub paths: Vec<String>,
}

/// Why a local-history revision was taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum HistoryTrigger {
    /// The file was saved.
    Save,
    /// The buffer was replaced by a newer version from disk.
    ExternalReload,
    /// A refactoring or code action rewrote the file.
    Refactor,
    /// A change was rolled back, or a revision restored.
    Rollback,
    /// The user asked for it.
    Manual,
}

/// One saved version of a file in the local history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HistoryRevision {
    /// Id for `local_history_read` and `local_history_restore`.
    pub id: u32,
    /// Project-relative path, `/` separators.
    pub path: String,
    /// Unix time in milliseconds.
    pub time_ms: f64,
    /// Size in bytes.
    pub size: f64,
    /// Why it was taken.
    pub trigger: HistoryTrigger,
    /// The label of a manual snapshot.
    pub label: Option<String>,
}

/// The content of a revision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HistoryContent {
    /// The revision.
    pub revision: HistoryRevision,
    /// Its text (line endings as `\n`); `None` if it is not UTF-8 text.
    pub text: Option<String>,
}

/// What a local-history diff compares a revision with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum HistoryDiffAgainst {
    /// The text of the open document now: what changed since the revision.
    Current,
    /// The revision before it, of the same file: what the revision changed
    /// (a file's first revision is shown as all added).
    Previous,
}

/// What `local_history_snapshot` did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum HistorySnapshot {
    /// A revision was added.
    Created(HistoryRevision),
    /// The file is bigger than the size limit in the settings.
    TooLarge,
    /// Local history is turned off in the settings.
    Disabled,
}

/// How the package manager of a project was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum PackageManagerSource {
    /// The `packageManager` field of the root `package.json`.
    Field,
    /// A lock file in the project root (`PackageModel::lockfile`).
    Lockfile,
}

/// How the workspace packages are declared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum WorkspaceKind {
    /// No workspaces: one package.
    None,
    /// `workspaces` in the root `package.json`.
    PackageJson,
    /// `pnpm-workspace.yaml`.
    Pnpm,
    /// Both.
    Both,
}

/// The section of `package.json` a dependency is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum DependencyKind {
    /// `dependencies`.
    Dependencies,
    /// `devDependencies`.
    Dev,
    /// `peerDependencies`.
    Peer,
    /// `optionalDependencies`.
    Optional,
}

/// A declared dependency with its installed version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PackageDependency {
    /// Package name.
    pub name: String,
    /// Section.
    pub kind: DependencyKind,
    /// The declared range.
    pub range: String,
    /// The version in `node_modules` (nearest, as Node resolves it), or the
    /// workspace package's own version; `None` if not installed.
    pub installed: Option<String>,
    /// It is one of the project's workspace packages.
    pub workspace: bool,
}

/// A script of a package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PackageScript {
    /// Script name.
    pub name: String,
    /// Its command line.
    pub command: String,
}

/// One `package.json` of the project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PackageInfo {
    /// Project-relative folder; empty for the root.
    pub dir: String,
    /// `name`.
    pub name: Option<String>,
    /// `version`.
    pub version: Option<String>,
    /// `private`.
    pub private: bool,
    /// Scripts, sorted by name.
    pub scripts: Vec<PackageScript>,
    /// Dependencies by section, then name.
    pub dependencies: Vec<PackageDependency>,
    /// Why the file could not be read.
    pub error: Option<String>,
}

/// The package model of the open project (`package_model`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PackageModel {
    /// The package manager, if known (the `PackageManager` of run
    /// configurations).
    pub manager: Option<PackageManager>,
    /// How it was found.
    pub manager_source: Option<PackageManagerSource>,
    /// The lock file in the root.
    pub lockfile: Option<String>,
    /// How workspaces are declared.
    pub workspace_kind: WorkspaceKind,
    /// The root package.
    pub root: PackageInfo,
    /// The workspace packages, sorted by folder.
    pub packages: Vec<PackageInfo>,
}

/// The package model changed (`packages-changed-event`); ask for
/// `package_model` again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PackagesChanged {
    /// Folders (empty string for the root) of packages that changed.
    pub packages: Vec<String>,
    /// The package manager or the lock file changed.
    pub manager_changed: bool,
}

/// What a package command does (`install`, `add`, `remove`, `update`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum PackageOperation {
    /// Install what `package.json` and the lock file declare.
    Install,
    /// Add packages (`name` or `name@range`).
    Add {
        /// The packages.
        names: Vec<String>,
        /// The section they go to.
        kind: DependencyKind,
    },
    /// Remove packages.
    Remove {
        /// The packages.
        names: Vec<String>,
    },
    /// Update some packages, or all when empty.
    Update {
        /// The packages.
        names: Vec<String>,
    },
}

/// A package with a newer version (`package_outdated`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct OutdatedPackage {
    /// Package name.
    pub name: String,
    /// The installed version.
    pub current: Option<String>,
    /// The newest version the declared range allows.
    pub wanted: Option<String>,
    /// The newest version.
    pub latest: Option<String>,
    /// The section it is declared in, when the manager says.
    pub kind: Option<DependencyKind>,
}

/// The result of `package_outdated`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct OutdatedReport {
    /// The package manager that was asked.
    pub manager: PackageManager,
    /// The package's folder (empty for the root).
    pub dir: String,
    /// The packages with a newer version, by name.
    pub packages: Vec<OutdatedPackage>,
}

/// The environments an `.http` file can run in (`http_environments`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HttpEnvironments {
    /// Names from `http-client.env.json` and `http-client.private.env.json`
    /// next to the file, sorted. Values are never sent to the frontend.
    pub names: Vec<String>,
    /// Why an environment file could not be read, if so.
    pub error: Option<String>,
}

/// Sends one request of an open `.http` document. Nothing is ever sent
/// without this explicit command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HttpRunRequest {
    /// The `.http` document.
    pub doc_id: DocId,
    /// One-based line inside the request's block (the request line, a
    /// header, the body or its `###` title).
    pub line: u32,
    /// The environment to take variables from, if any.
    pub environment: Option<String>,
    /// Whole-exchange deadline in milliseconds (default 30000).
    pub timeout_ms: Option<u32>,
    /// Redirects to follow (default 10; 0 follows none).
    pub max_redirects: Option<u32>,
}

/// A request was started; its result arrives as an `HttpRunFinished` event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HttpRunStarted {
    /// Id for `http_cancel`, `http_discard` and the finished event.
    pub id: u32,
}

/// A header name and value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HttpHeader {
    /// Name, lower case.
    pub name: String,
    /// Value.
    pub value: String,
}

/// What a response body looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum HttpBodyKind {
    /// JSON.
    Json,
    /// Text.
    Text,
    /// Anything else.
    Binary,
}

/// A redirect that was followed (query strings removed).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HttpHop {
    /// The URL that redirected.
    pub from: String,
    /// Its status code.
    pub status: u16,
    /// Where it pointed.
    pub to: String,
}

/// How long a request took, in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HttpTimings {
    /// Start to the headers of the final answer.
    pub headers_ms: f64,
    /// Headers to the last body byte.
    pub body_ms: f64,
    /// All of it.
    pub total_ms: f64,
}

/// An answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HttpResponseInfo {
    /// Status code.
    pub status: u16,
    /// Reason phrase.
    pub reason: String,
    /// Headers in order.
    pub headers: Vec<HttpHeader>,
    /// Body size in bytes.
    pub size: f64,
    /// What the body looks like.
    pub kind: HttpBodyKind,
    /// The body as text, for JSON and text kept in memory.
    pub body_text: Option<String>,
    /// File holding a body that was too big for memory. It stays until
    /// `http_discard` (or the project closes).
    pub body_file: Option<String>,
    /// Redirects followed.
    pub redirects: Vec<HttpHop>,
    /// The URL that answered (query removed).
    pub final_url: String,
    /// Timings.
    pub timings: HttpTimings,
}

/// Why a request produced no response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum HttpErrorKind {
    /// The user cancelled.
    Cancelled,
    /// The deadline passed.
    Timeout,
    /// More redirects than allowed.
    TooManyRedirects,
    /// TLS handshake or certificate failure.
    Tls,
    /// Could not connect.
    Connect,
    /// The body was larger than the hard limit.
    TooLarge,
    /// The request itself is wrong (URL, method, header, body file).
    InvalidRequest,
    /// Anything else.
    Other,
}

/// A failed request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HttpRunError {
    /// Category.
    pub kind: HttpErrorKind,
    /// A sentence; never holds a variable's value or a query string.
    pub message: String,
    /// Redirects followed before a `TooManyRedirects`.
    pub redirects: Vec<HttpHop>,
}

/// A request ended (`http-finished-event`): exactly one of `response` and
/// `error` is set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HttpRunFinished {
    /// The id `http_run` returned.
    pub id: u32,
    /// The answer.
    pub response: Option<HttpResponseInfo>,
    /// Why there is none.
    pub error: Option<HttpRunError>,
}

/// Which remote operation a Git event is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum GitRemoteOperation {
    /// `git fetch`.
    Fetch,
    /// `git pull`.
    Pull,
    /// `git push`.
    Push,
}

/// Fetches from a remote. Nothing is ever fetched without this explicit
/// command: not on a timer, not at startup, not after a save.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitFetchRequest {
    /// The remote; `None` is the current branch's upstream remote, else
    /// `origin`, else the only remote, else all of them.
    pub remote: Option<String>,
    /// Delete remote-tracking branches that no longer exist on the remote.
    pub prune: bool,
}

/// How a pull combines the remote branch with the local one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum GitPullMode {
    /// Merge (a merge commit when the histories diverged).
    Merge,
    /// Replay the local commits on top of the remote ones.
    Rebase,
    /// Only fast-forward; refuse when the histories diverged.
    FastForwardOnly,
}

/// Fetches and integrates the upstream of the current branch. Explicit
/// command only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitPullRequest {
    /// How to integrate.
    pub mode: GitPullMode,
}

/// Pushes the current branch. Never forces. Explicit command only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitPushRequest {
    /// The remote for a first push (`None`: `origin`, else the only one).
    /// Ignored when the branch has an upstream.
    pub remote: Option<String>,
    /// Make the branch track what it is pushed to. Set it only after the
    /// user confirmed: a branch without upstream is refused without it, with
    /// a `noUpstream` error that names the remote and branch to confirm.
    pub set_upstream: bool,
}

/// The commits a push would send (`git_outgoing`), from local data only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitOutgoing {
    /// Whether the branch has an upstream whose remote-tracking branch
    /// exists. Without one `commits` is empty and a push needs confirming.
    pub has_upstream: bool,
    /// Commits of `HEAD` the upstream lacks, newest first (at most 200).
    pub commits: Vec<GitCommit>,
}

/// A remote operation was started; progress and the end arrive as events.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitRemoteStarted {
    /// Id for `git_remote_cancel` and the events.
    pub id: u32,
}

/// A line of progress of a running remote operation
/// (`git-remote-progress-event`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitRemoteProgress {
    /// The id `git_fetch`, `git_pull` or `git_push` returned.
    pub id: u32,
    /// What runs.
    pub operation: GitRemoteOperation,
    /// What git is doing (`Receiving objects`), when it said.
    pub phase: Option<String>,
    /// How far, 0 to 100, when it said.
    pub percent: Option<u32>,
    /// The line git printed; URL credentials are removed.
    pub message: String,
}

/// Why a remote operation did not complete.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum GitRemoteErrorKind {
    /// The user cancelled.
    Cancelled,
    /// The remote refused the credentials, or none were available (Ferrule
    /// never asks for any: the credential helper and the ssh agent decide).
    AuthFailed,
    /// The remote could not be reached.
    Network,
    /// A push was rejected: the remote has commits the branch lacks.
    NonFastForward,
    /// The branch has no upstream. For a push, `remote` and `branch` say
    /// what to confirm before calling again with `setUpstream`.
    NoUpstream,
    /// No such remote, or none configured.
    NoRemote,
    /// HEAD is not on a branch.
    DetachedHead,
    /// A pull stopped on conflicts, left in the working tree.
    Conflicts,
    /// A pull would overwrite local changes.
    LocalChanges,
    /// A fast-forward-only pull found diverged histories.
    NotFastForward,
    /// `git` could not be started.
    GitMissing,
    /// Anything else; the message has what git said.
    Other,
}

/// A failed remote operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitRemoteError {
    /// Category.
    pub kind: GitRemoteErrorKind,
    /// A sentence, or what git said; URL credentials are removed.
    pub message: String,
    /// The remote involved, when known.
    pub remote: Option<String>,
    /// The branch involved, when known.
    pub branch: Option<String>,
}

/// A remote operation ended (`git-remote-finished-event`): exactly one of
/// `summary` and `error` is set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitRemoteFinished {
    /// The id the start call returned.
    pub id: u32,
    /// What ran.
    pub operation: GitRemoteOperation,
    /// What git reported (empty when it had nothing to say).
    pub summary: Option<String>,
    /// Why it did not complete.
    pub error: Option<GitRemoteError>,
}

/// A bookmark of the project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BookmarkInfo {
    /// Stable id, also across sessions.
    pub id: u32,
    /// Project-relative path with `/`.
    pub path: String,
    /// Zero-based line.
    pub line: u32,
    /// `0` to `9`, unique in the project.
    pub mnemonic: Option<u32>,
    /// The user's note; empty when there is none.
    pub description: String,
    /// The line it was on is gone (the file changed outside the editor, or
    /// was deleted): it sits on the nearest line that exists.
    pub stale: bool,
}

/// What `bookmark_toggle` did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BookmarkToggled {
    /// A bookmark was added; false: the line had one and it was removed.
    pub added: bool,
    /// The bookmark that was added or removed.
    pub bookmark: BookmarkInfo,
}

/// The bookmarks changed (`bookmarks-changed-event`): the whole list, by path
/// and line. Sent after every change, including the moves that follow edits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BookmarksChanged {
    /// Every bookmark of the project.
    pub bookmarks: Vec<BookmarkInfo>,
}

/// Where a setting's effective value comes from (`settings_values`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SettingLayer {
    /// The built-in default.
    Default,
    /// The user settings file (`settings.json` in the app config folder).
    User,
    /// The project settings file (`.ferrule/settings.json`).
    Project,
}

/// A settings file that can be written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SettingTarget {
    /// The user settings file.
    User,
    /// The open project's settings file.
    Project,
}

/// The files a setting may be set in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SettingScope {
    /// Only the user settings (everything that names a program to run).
    User,
    /// Only the project settings.
    Project,
    /// Either; the project value wins.
    Both,
}

/// A setting's value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum SettingValue {
    /// No value: the feature's own fallback applies.
    Unset,
    /// A boolean.
    Bool {
        /// The value.
        value: bool,
    },
    /// A whole number.
    Integer {
        /// The value.
        value: u32,
    },
    /// A string, a path or one of an enum's values.
    String {
        /// The value.
        value: String,
    },
    /// A list of strings.
    StringList {
        /// The value.
        value: Vec<String>,
    },
}

/// A setting's type, with its allowed values or range.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum SettingKind {
    /// `true` or `false`.
    Bool,
    /// A whole number in `min..=max`.
    Integer {
        /// Smallest allowed value.
        min: u32,
        /// Largest allowed value.
        max: u32,
    },
    /// Any string.
    String,
    /// A path to a file.
    Path,
    /// A list of strings.
    StringList,
    /// One of `values`.
    Enum {
        /// The allowed values.
        values: Vec<String>,
    },
}

/// The declaration of one setting (`settings_schema`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SettingDescriptor {
    /// Dotted key (`todo.scope`).
    pub key: String,
    /// Type and allowed values.
    pub kind: SettingKind,
    /// The built-in default.
    pub default: SettingValue,
    /// Where the settings UI lists it.
    pub category: String,
    /// One sentence for the settings UI.
    pub description: String,
    /// The files it may be set in.
    pub scope: SettingScope,
}

/// A setting's effective value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SettingEffective {
    /// Dotted key.
    pub key: String,
    /// The value that applies.
    pub value: SettingValue,
    /// The layer it comes from.
    pub source: SettingLayer,
    /// Values in the settings files that were ignored, and why (wrong type,
    /// out of range, or not allowed in that file).
    pub problems: Vec<String>,
}

/// A settings file whose values do not apply at all.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SettingsFileProblem {
    /// The file.
    pub layer: SettingTarget,
    /// Why (unreadable, not valid JSON, not an object).
    pub message: String,
}

/// Every setting's effective value (`settings_values`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SettingsValues {
    /// In schema order.
    pub values: Vec<SettingEffective>,
    /// Files that are ignored entirely.
    pub file_problems: Vec<SettingsFileProblem>,
    /// The user settings file, for display.
    pub user_file: String,
    /// The project settings file, for display; `None` without a project.
    pub project_file: Option<String>,
}

/// Sets one setting in one file (`settings_set`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SettingWrite {
    /// The file to write.
    pub target: SettingTarget,
    /// Dotted key.
    pub key: String,
    /// The new value; [`SettingValue::Unset`] is refused (use
    /// `settings_reset`).
    pub value: SettingValue,
}

/// Removes one setting from one file, so a lower layer applies again
/// (`settings_reset`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SettingReset {
    /// The file to change.
    pub target: SettingTarget,
    /// Dotted key.
    pub key: String,
}

/// Effective values changed (`settings-changed-event`): by a write through
/// IPC, by an edit of a settings file on disk, or because a project with
/// its own settings was opened or closed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SettingsChanged {
    /// The settings whose value, source or problems changed.
    pub values: Vec<SettingEffective>,
    /// Files that are ignored entirely, after the change.
    pub file_problems: Vec<SettingsFileProblem>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_info_serializes_camel_case() {
        let info = AppInfo {
            name: "Ferrule".into(),
            version: "0.1.0".into(),
            protocol_version: PROTOCOL_VERSION,
            platform: Platform::Macos,
        };
        let json = serde_json::to_value(&info).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "name": "Ferrule",
                "version": "0.1.0",
                "protocolVersion": PROTOCOL_VERSION,
                "platform": "macos",
            })
        );
    }

    #[test]
    fn ipc_error_round_trips() {
        let err = IpcError::new(IpcErrorKind::NotFound, "no such file");
        let json = serde_json::to_string(&err).unwrap();
        assert_eq!(json, r#"{"kind":"notFound","message":"no such file"}"#);
        let back: IpcError = serde_json::from_str(&json).unwrap();
        assert_eq!(back, err);
        assert_eq!(err.to_string(), "NotFound: no such file");
    }
}
