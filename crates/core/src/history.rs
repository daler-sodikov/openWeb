//! Local history in the session (`ferrule-local-history`): automatic
//! snapshots on save, before an external reload, before a refactoring or a
//! rollback, manual snapshots with a label, and reading revisions. Taking a
//! snapshot never waits for the disk: bytes are handed to the store's worker
//! thread. Restoring a revision is `Session::local_history_restore`.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ferrule_ipc::{self as ipc, DocId, IpcError, IpcErrorKind};
use ferrule_local_history::{Config, Outcome, Revision, Store, Trigger, Worker};
use ferrule_settings::LocalHistorySettings;
use tokio_util::sync::CancellationToken;

use crate::session::{Session, blocking};

/// How long closing a project waits for queued snapshots.
const CLOSE_WAIT: Duration = Duration::from_secs(3);

/// The project's history; without a worker when it is turned off in the
/// settings or its folder cannot be used.
pub(crate) struct LocalHistory {
    worker: Option<Worker>,
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn config(settings: &LocalHistorySettings) -> Config {
    const MB: u64 = 1024 * 1024;
    Config {
        max_age: Duration::from_secs(u64::from(settings.max_age_days) * 24 * 60 * 60),
        max_total_bytes: u64::from(settings.max_total_mb) * MB,
        max_file_bytes: u64::from(settings.max_file_mb) * MB,
    }
}

impl LocalHistory {
    /// Opens the store in `dir`. Never fails: problems are logged and the
    /// project simply has no history.
    pub fn open(
        dir: std::path::PathBuf,
        settings: &LocalHistorySettings,
        cancel: CancellationToken,
    ) -> Self {
        if !settings.enabled {
            return Self { worker: None };
        }
        match Store::open(dir, config(settings)) {
            Ok(store) => Self {
                worker: Some(Worker::start(Arc::new(store), cancel, now_ms())),
            },
            Err(error) => {
                tracing::warn!(%error, "local history is not available");
                Self { worker: None }
            }
        }
    }

    pub fn worker(&self) -> Option<&Worker> {
        self.worker.as_ref()
    }

    pub fn store(&self) -> Option<&Arc<Store>> {
        self.worker.as_ref().map(Worker::store)
    }

    /// Whether a project-relative path (as a document reports it) is inside
    /// the project: files elsewhere are not tracked.
    pub fn tracked(rel_path: &str) -> bool {
        let path = std::path::Path::new(rel_path);
        !rel_path.is_empty()
            && !path.is_absolute()
            && !path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
    }

    /// Queues a snapshot of `bytes` (a file's content as it is or was on
    /// disk); returns at once unless the queue is full, then it waits for room.
    pub fn record(&self, rel_path: &str, bytes: Vec<u8>, trigger: Trigger) {
        if let Some(worker) = &self.worker
            && Self::tracked(rel_path)
            && !worker.snapshot(rel_path, bytes, trigger, None, now_ms())
        {
            tracing::error!(path = rel_path, "local history: a snapshot was not taken");
        }
    }

    /// Stops the worker; returns whether it ended in time.
    pub fn shut_down(&self) -> bool {
        self.worker
            .as_ref()
            .is_none_or(|worker| worker.shut_down(CLOSE_WAIT))
    }
}

pub(crate) fn revision_to_ipc(revision: &Revision) -> ipc::HistoryRevision {
    ipc::HistoryRevision {
        id: u32::try_from(revision.id).unwrap_or(u32::MAX),
        path: revision.path.clone(),
        // Milliseconds since 1970 and sizes below 2^53: exact in an f64.
        time_ms: revision.time_ms as f64,
        size: revision.size as f64,
        trigger: match revision.trigger {
            Trigger::Save => ipc::HistoryTrigger::Save,
            Trigger::ExternalReload => ipc::HistoryTrigger::ExternalReload,
            Trigger::Refactor => ipc::HistoryTrigger::Refactor,
            Trigger::Rollback => ipc::HistoryTrigger::Rollback,
            Trigger::Manual => ipc::HistoryTrigger::Manual,
        },
        label: revision.label.clone(),
    }
}

fn history_error(error: &ferrule_local_history::HistoryError) -> IpcError {
    use ferrule_local_history::HistoryError as E;
    let kind = match error {
        E::NotFound(_) => IpcErrorKind::NotFound,
        E::Io { .. } | E::Corrupt(_) => IpcErrorKind::Io,
    };
    IpcError::new(kind, error.to_string())
}

impl Session {
    fn history_store(&self) -> Result<Arc<Store>, IpcError> {
        self.runtime()?
            .history
            .store()
            .cloned()
            .ok_or_else(|| IpcError::new(IpcErrorKind::Conflict, "local history is turned off"))
    }

    /// The revisions of a file, or of every file under a folder, newest
    /// first (`path` is project-relative; `""` with `folder` is everything).
    /// Empty when local history is turned off.
    pub async fn local_history_list(
        &self,
        path: String,
        folder: bool,
    ) -> Result<Vec<ipc::HistoryRevision>, IpcError> {
        let Ok(store) = self.history_store() else {
            return Ok(Vec::new());
        };
        blocking(move || {
            let revisions = if folder {
                store.list_folder(&path)
            } else {
                store.list_file(&path)
            };
            Ok(revisions.iter().map(revision_to_ipc).collect())
        })
        .await
    }

    /// The text of a revision.
    pub async fn local_history_read(&self, id: u32) -> Result<ipc::HistoryContent, IpcError> {
        let store = self.history_store()?;
        blocking(move || {
            let revision = store.revision(u64::from(id)).ok_or_else(|| {
                IpcError::new(IpcErrorKind::NotFound, format!("no revision {id}"))
            })?;
            let bytes = store.read(u64::from(id)).map_err(|e| history_error(&e))?;
            let text = ferrule_vfs::decode(&bytes).ok().map(|file| file.text);
            Ok(ipc::HistoryContent {
                revision: revision_to_ipc(&revision),
                text,
            })
        })
        .await
    }

    /// A revision of an open document's file against the document's current
    /// text, or against the revision before it, as rows ready to draw. The
    /// first revision has no previous one and is shown as all added.
    pub async fn local_history_diff(
        &self,
        doc_id: DocId,
        revision_id: u32,
        against: ipc::HistoryDiffAgainst,
        mode: ipc::GitDiffMode,
    ) -> Result<ipc::GitDiff, IpcError> {
        let store = self.history_store()?;
        let handle = self.doc(doc_id)?;
        blocking(move || {
            let id = u64::from(revision_id);
            let revision = store.revision(id).ok_or_else(|| {
                IpcError::new(IpcErrorKind::NotFound, format!("no revision {revision_id}"))
            })?;
            if revision.path != handle.rel_path {
                return Err(IpcError::new(
                    IpcErrorKind::InvalidArgument,
                    "that revision belongs to another file",
                ));
            }
            let text_of = |revision: &Revision| -> Result<String, IpcError> {
                let bytes = store.read(revision.id).map_err(|e| history_error(&e))?;
                let decoded = ferrule_vfs::decode(&bytes)
                    .map_err(|e| IpcError::new(IpcErrorKind::InvalidArgument, e.to_string()))?;
                Ok(decoded.text.replace("\r\n", "\n"))
            };
            let name = |revision: &Revision| match &revision.label {
                Some(label) => format!("Revision {} ({label})", revision.id),
                None => format!("Revision {}", revision.id),
            };
            let this = text_of(&revision)?;
            let (old_label, old, new_label, new) = match against {
                ipc::HistoryDiffAgainst::Current => {
                    let current = handle.lock()?.doc.text().replace("\r\n", "\n");
                    (name(&revision), this, "Current text".to_owned(), current)
                }
                ipc::HistoryDiffAgainst::Previous => {
                    let previous = store
                        .list_file(&revision.path)
                        .into_iter()
                        .skip_while(|r| r.id != revision.id)
                        .nth(1);
                    match previous {
                        Some(previous) => {
                            (name(&previous), text_of(&previous)?, name(&revision), this)
                        }
                        None => (
                            "(no earlier revision)".to_owned(),
                            String::new(),
                            name(&revision),
                            this,
                        ),
                    }
                }
            };
            Ok(crate::git::diff_of_texts(
                revision.path.clone(),
                old_label,
                new_label,
                &old,
                &new,
                mode,
            ))
        })
        .await
    }

    /// Takes a snapshot of an open document's current text on request, with
    /// an optional label (kept even if the text equals the latest revision).
    pub async fn local_history_snapshot(
        &self,
        doc_id: DocId,
        label: Option<String>,
    ) -> Result<ipc::HistorySnapshot, IpcError> {
        let runtime = self.runtime()?;
        let handle = self.doc(doc_id)?;
        let label = label.map(|l| l.trim().to_owned()).filter(|l| !l.is_empty());
        blocking(move || {
            let Some(worker) = runtime.history.worker() else {
                return Ok(ipc::HistorySnapshot::Disabled);
            };
            let bytes = {
                let state = handle.lock()?;
                ferrule_vfs::encode(&state.doc.text(), state.line_ending(), state.bom())
            };
            match worker.snapshot_wait(&handle.rel_path, bytes, Trigger::Manual, label, now_ms()) {
                Ok(Outcome::Created(revision) | Outcome::Unchanged(revision)) => {
                    Ok(ipc::HistorySnapshot::Created(revision_to_ipc(&revision)))
                }
                Ok(Outcome::TooLarge) => Ok(ipc::HistorySnapshot::TooLarge),
                Err(error) => Err(history_error(&error)),
            }
        })
        .await
    }
}
