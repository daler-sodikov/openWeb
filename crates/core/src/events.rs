//! Events the session pushes to the frontend.

use ferrule_ipc::{
    BookmarksChanged, DebugEvent, FileProblems, FsChangeBatch, GitRemoteFinished,
    GitRemoteProgress, GitStatus, HttpRunFinished, IndexState, PackagesChanged, RunFinished,
    ServerStatus, SettingsChanged, TerminalExited, TerminalFrame, TodoChanged,
};

/// An event for the frontend.
#[derive(Debug, Clone, PartialEq)]
pub enum SessionEvent {
    /// Files or directories changed on disk.
    FsChanged(FsChangeBatch),
    /// Index progress.
    IndexStatus(IndexState),
    /// A language server's state changed.
    ServerStatus(ServerStatus),
    /// The problems of one file changed.
    ProblemsChanged(FileProblems),
    /// A terminal screen update.
    TerminalFrame(TerminalFrame),
    /// A terminal's shell exited.
    TerminalExited(TerminalExited),
    /// The repository status changed.
    GitStatus(GitStatus),
    /// A run ended.
    RunFinished(RunFinished),
    /// Something happened in a debug session (`debug-event`).
    Debug(DebugEvent),
    /// TODO markers changed (`todo-changed-event`).
    TodoChanged(TodoChanged),
    /// The package model changed (`packages-changed-event`).
    PackagesChanged(PackagesChanged),
    /// An HTTP request ended (`http-finished-event`).
    HttpFinished(HttpRunFinished),
    /// A fetch, pull or push reported progress (`git-remote-progress-event`).
    GitRemoteProgress(GitRemoteProgress),
    /// A fetch, pull or push ended (`git-remote-finished-event`).
    GitRemoteFinished(GitRemoteFinished),
    /// The bookmarks changed (`bookmarks-changed-event`).
    BookmarksChanged(BookmarksChanged),
    /// Effective settings changed (`settings-changed-event`).
    SettingsChanged(SettingsChanged),
}

/// Where session events go (Tauri events in the app, a queue in tests).
pub trait EventSink: Send + Sync + 'static {
    /// Delivers an event. Must not block for long.
    fn emit(&self, event: SessionEvent);
}

/// Discards events.
#[derive(Debug, Default)]
pub struct NoEvents;

impl EventSink for NoEvents {
    fn emit(&self, _event: SessionEvent) {}
}
