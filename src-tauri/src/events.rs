//! Typed backend → frontend events (tauri-specta) and the Tauri event sink.

use ferrule_core::{EventSink, SessionEvent};
use ferrule_ipc::{
    BookmarksChanged, DebugEvent, FileProblems, FsChangeBatch, GitRemoteFinished,
    GitRemoteProgress, GitStatus, HttpRunFinished, IndexState, PackagesChanged, RunFinished,
    ServerStatus, SettingsChanged, TerminalExited, TerminalFrame, TodoChanged,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Runtime};
use tauri_specta::Event;

/// Files or directories changed on disk (`fs-changed`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct FsChanged(pub FsChangeBatch);

/// Index progress (`index-status`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct IndexStatus(pub IndexState);

/// A language server's state changed (`server-status-changed`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct ServerStatusChanged(pub ServerStatus);

/// The problems of one file changed (`problems-changed`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct ProblemsChanged(pub FileProblems);

/// A terminal screen update (`terminal-frame-event`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct TerminalFrameEvent(pub TerminalFrame);

/// A terminal's shell exited (`terminal-exited-event`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct TerminalExitedEvent(pub TerminalExited);

/// The repository status changed (`git-status-event`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct GitStatusEvent(pub GitStatus);

/// A run ended (`run-finished-event`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct RunFinishedEvent(pub RunFinished);

/// Something happened in a debug session (`debug-event`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[tauri_specta(event_name = "debug-event")]
pub struct DebugEventMessage(pub DebugEvent);

/// TODO markers changed (`todo-changed-event`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct TodoChangedEvent(pub TodoChanged);

/// The package model changed (`packages-changed-event`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct PackagesChangedEvent(pub PackagesChanged);

/// An HTTP request of an `.http` file ended (`http-finished-event`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct HttpFinishedEvent(pub HttpRunFinished);

/// A fetch, pull or push reported progress (`git-remote-progress-event`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct GitRemoteProgressEvent(pub GitRemoteProgress);

/// A fetch, pull or push ended (`git-remote-finished-event`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct GitRemoteFinishedEvent(pub GitRemoteFinished);

/// The bookmarks changed (`bookmarks-changed-event`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct BookmarksChangedEvent(pub BookmarksChanged);

/// Effective settings changed (`settings-changed-event`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct SettingsChangedEvent(pub SettingsChanged);

/// Event name and JSON payload of a session event, for transports other
/// than Tauri events (the headless test backend).
pub fn encode(event: &SessionEvent) -> (&'static str, serde_json::Value) {
    let (name, payload) = match event {
        SessionEvent::FsChanged(batch) => (FsChanged::NAME, serde_json::to_value(batch)),
        SessionEvent::IndexStatus(state) => (IndexStatus::NAME, serde_json::to_value(state)),
        SessionEvent::ServerStatus(status) => {
            (ServerStatusChanged::NAME, serde_json::to_value(status))
        }
        SessionEvent::ProblemsChanged(problems) => {
            (ProblemsChanged::NAME, serde_json::to_value(problems))
        }
        SessionEvent::TerminalFrame(frame) => {
            (TerminalFrameEvent::NAME, serde_json::to_value(frame))
        }
        SessionEvent::TerminalExited(exited) => {
            (TerminalExitedEvent::NAME, serde_json::to_value(exited))
        }
        SessionEvent::GitStatus(status) => (GitStatusEvent::NAME, serde_json::to_value(status)),
        SessionEvent::RunFinished(run) => (RunFinishedEvent::NAME, serde_json::to_value(run)),
        SessionEvent::Debug(event) => (DebugEventMessage::NAME, serde_json::to_value(event)),
        SessionEvent::TodoChanged(changed) => {
            (TodoChangedEvent::NAME, serde_json::to_value(changed))
        }
        SessionEvent::PackagesChanged(changed) => {
            (PackagesChangedEvent::NAME, serde_json::to_value(changed))
        }
        SessionEvent::HttpFinished(done) => (HttpFinishedEvent::NAME, serde_json::to_value(done)),
        SessionEvent::GitRemoteProgress(progress) => {
            (GitRemoteProgressEvent::NAME, serde_json::to_value(progress))
        }
        SessionEvent::GitRemoteFinished(done) => {
            (GitRemoteFinishedEvent::NAME, serde_json::to_value(done))
        }
        SessionEvent::BookmarksChanged(changed) => {
            (BookmarksChangedEvent::NAME, serde_json::to_value(changed))
        }
        SessionEvent::SettingsChanged(changed) => {
            (SettingsChangedEvent::NAME, serde_json::to_value(changed))
        }
    };
    (name, payload.unwrap_or(serde_json::Value::Null))
}

/// Emits session events as Tauri events.
pub struct TauriSink<R: Runtime>(pub AppHandle<R>);

impl<R: Runtime> EventSink for TauriSink<R> {
    fn emit(&self, event: SessionEvent) {
        let result = match event {
            SessionEvent::FsChanged(batch) => FsChanged(batch).emit(&self.0),
            SessionEvent::IndexStatus(state) => IndexStatus(state).emit(&self.0),
            SessionEvent::ServerStatus(status) => ServerStatusChanged(status).emit(&self.0),
            SessionEvent::ProblemsChanged(problems) => ProblemsChanged(problems).emit(&self.0),
            SessionEvent::TerminalFrame(frame) => TerminalFrameEvent(frame).emit(&self.0),
            SessionEvent::TerminalExited(exited) => TerminalExitedEvent(exited).emit(&self.0),
            SessionEvent::GitStatus(status) => GitStatusEvent(status).emit(&self.0),
            SessionEvent::RunFinished(run) => RunFinishedEvent(run).emit(&self.0),
            SessionEvent::Debug(event) => DebugEventMessage(event).emit(&self.0),
            SessionEvent::TodoChanged(changed) => TodoChangedEvent(changed).emit(&self.0),
            SessionEvent::PackagesChanged(changed) => PackagesChangedEvent(changed).emit(&self.0),
            SessionEvent::HttpFinished(done) => HttpFinishedEvent(done).emit(&self.0),
            SessionEvent::GitRemoteProgress(progress) => {
                GitRemoteProgressEvent(progress).emit(&self.0)
            }
            SessionEvent::GitRemoteFinished(done) => GitRemoteFinishedEvent(done).emit(&self.0),
            SessionEvent::BookmarksChanged(changed) => BookmarksChangedEvent(changed).emit(&self.0),
            SessionEvent::SettingsChanged(changed) => SettingsChangedEvent(changed).emit(&self.0),
        };
        if let Err(err) = result {
            tracing::warn!(%err, "emitting an event failed");
        }
    }
}
