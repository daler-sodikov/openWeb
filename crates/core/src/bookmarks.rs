//! Bookmarks of the open project: the store and its file in Ferrule's data
//! folder (per-project state, never in the project), following edits, and the
//! commands over IPC.
//!
//! The pure model is [`ferrule_project::BookmarkStore`]; this module does the
//! IO, sends `BookmarksChanged` after every change, and decides when the model
//! is told what happened to a file:
//!
//! - an edit made in the editor (typing, Enter, paste, undo and redo,
//!   several carets, a refactoring) moves the bookmarks exactly, through the
//!   same hook as breakpoints (`Session::bookmarks_follow_edits`);
//! - a change made outside Ferrule, or a file opened after it changed while it
//!   was closed, re-anchors them by the text of their lines
//!   (`Session::bookmarks_reanchor`), marking a bookmark stale when its line
//!   is gone.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use ferrule_buffer::LspChange;
use ferrule_ipc::{self as ipc, IpcError, IpcErrorKind};
use ferrule_project::{Bookmark, BookmarkError, BookmarkStore, BookmarkToggled};

use crate::events::{EventSink, SessionEvent};
use crate::session::{Session, blocking, lock};

/// The project's bookmarks: the store, its file and the event stream.
pub(crate) struct Bookmarks {
    store: Mutex<BookmarkStore>,
    file: PathBuf,
    root: PathBuf,
    sink: Arc<dyn EventSink>,
}

fn to_info(b: &Bookmark) -> ipc::BookmarkInfo {
    ipc::BookmarkInfo {
        id: u32::try_from(b.id).unwrap_or(u32::MAX),
        path: b.path.clone(),
        line: b.line,
        mnemonic: b.mnemonic.map(u32::from),
        description: b.description.clone(),
        stale: b.stale,
    }
}

fn error(err: BookmarkError) -> IpcError {
    let kind = match err {
        BookmarkError::NotFound(_) => IpcErrorKind::NotFound,
        BookmarkError::BadMnemonic(_) => IpcErrorKind::InvalidArgument,
        BookmarkError::Invalid(_) | BookmarkError::UnsupportedVersion(_) => IpcErrorKind::Internal,
    };
    IpcError::new(kind, err.to_string())
}

/// The lines an edit touches, as `shift_for_edit` wants them: `(first line,
/// lines replaced, lines that replace them)`. An edit that starts and ends at
/// a line start and brings only whole lines (or nothing) replaces exactly
/// those lines; any other edit is inside lines, so it replaces the lines it
/// touches with the lines that result (typing keeps the bookmark, Enter keeps
/// it on the first of the two lines, joining two lines drops the second one's).
fn line_change(change: &LspChange) -> (u32, u32, u32) {
    let first = u32::try_from(change.start.line).unwrap_or(u32::MAX);
    let last = u32::try_from(change.end.line).unwrap_or(u32::MAX);
    let newlines = u32::try_from(change.text.matches('\n').count()).unwrap_or(u32::MAX);
    let whole_lines = change.start.character == 0
        && change.end.character == 0
        && (change.text.is_empty() || change.text.ends_with('\n'));
    if whole_lines {
        (first, last.saturating_sub(first), newlines)
    } else {
        (
            first,
            last.saturating_sub(first).saturating_add(1),
            newlines.saturating_add(1),
        )
    }
}

impl Bookmarks {
    /// Reads the stored bookmarks (none if the file is missing or not ours; a
    /// broken file is reported in the log and replaced by the next change).
    pub fn load(file: PathBuf, root: PathBuf, sink: Arc<dyn EventSink>) -> Arc<Self> {
        let store = match std::fs::read_to_string(&file) {
            Ok(text) => BookmarkStore::from_json(&text).unwrap_or_else(|err| {
                tracing::warn!(%err, ?file, "the stored bookmarks could not be read");
                BookmarkStore::new()
            }),
            Err(_) => BookmarkStore::new(),
        };
        Arc::new(Self {
            store: Mutex::new(store),
            file,
            root,
            sink,
        })
    }

    fn save(&self, store: &BookmarkStore) {
        let result = store
            .to_json()
            .map_err(std::io::Error::other)
            .and_then(|json| {
                if let Some(dir) = self.file.parent() {
                    std::fs::create_dir_all(dir)?;
                }
                ferrule_vfs::write_atomic(&self.file, json.as_bytes())
            });
        if let Err(err) = result {
            tracing::warn!(%err, "saving the bookmarks failed");
        }
    }

    fn emit(&self, store: &BookmarkStore) {
        self.sink
            .emit(SessionEvent::BookmarksChanged(ipc::BookmarksChanged {
                bookmarks: store.all().iter().map(to_info).collect(),
            }));
    }

    /// Runs `change` on the store; when it says something changed, writes the
    /// file and tells the view. Blocking: the write is.
    fn change<T>(
        &self,
        change: impl FnOnce(&mut BookmarkStore) -> (T, bool),
    ) -> Result<T, IpcError> {
        let mut store = lock(&self.store)?;
        let (out, changed) = change(&mut store);
        if changed {
            self.save(&store);
            self.emit(&store);
        }
        Ok(out)
    }

    /// Follows the edits of an open document (one entry per applied edit, in
    /// order); `line_text` reads the document's text after them, to remember
    /// the bookmarked lines. Blocking.
    pub fn on_edits(
        &self,
        path: &str,
        changes: &[LspChange],
        line_text: &dyn Fn(u32) -> Option<String>,
    ) {
        let Ok(mut store) = self.store.lock() else {
            return;
        };
        if store.for_path(path).next().is_none() {
            return;
        }
        let mut changed = false;
        for change in changes {
            let (start, removed, inserted) = line_change(change);
            changed |= !store
                .shift_for_edit(path, start, removed, inserted)
                .is_empty();
        }
        changed |= store.refresh_anchors(path, line_text);
        if changed {
            self.save(&store);
            self.emit(&store);
        }
    }

    /// `path` has this text now and it did not come from an edit of the
    /// editor: finds the bookmarks' lines again. Blocking.
    pub fn reanchor(&self, path: &str, text: &str) {
        let Ok(mut store) = self.store.lock() else {
            return;
        };
        if store.for_path(path).next().is_none() {
            return;
        }
        let lines: Vec<&str> = text.lines().collect();
        let shifted = store.reanchor(path, &lines);
        if !shifted.is_empty() {
            self.save(&store);
            self.emit(&store);
        }
    }

    /// Marks the bookmarks of files that no longer exist stale. Blocking.
    fn check_files(&self) {
        let Ok(mut store) = self.store.lock() else {
            return;
        };
        let mut paths: Vec<String> = store
            .all()
            .iter()
            .filter(|b| !b.stale)
            .map(|b| b.path.clone())
            .collect();
        paths.dedup();
        let mut changed = false;
        for path in paths {
            let abs = path
                .split('/')
                .fold(self.root.clone(), |dir, part| dir.join(part));
            if !abs.is_file() {
                changed |= !store.mark_file_missing(&path).is_empty();
            }
        }
        if changed {
            self.save(&store);
            self.emit(&store);
        }
    }
}

impl Session {
    fn bookmark_store(&self) -> Result<Arc<Bookmarks>, IpcError> {
        Ok(self.runtime()?.bookmarks.clone())
    }

    /// The project's bookmarks by path and line. Bookmarks of files that no
    /// longer exist are marked stale first.
    pub async fn bookmarks(&self) -> Result<Vec<ipc::BookmarkInfo>, IpcError> {
        let store = self.bookmark_store()?;
        blocking(move || {
            store.check_files();
            let guard = lock(&store.store)?;
            Ok(guard.all().iter().map(to_info).collect())
        })
        .await
    }

    /// Adds a bookmark at a line, or removes the one that is there. The
    /// document's current text (unsaved edits included) or the file's is
    /// read to remember the line.
    ///
    /// # Errors
    /// A path outside the project, a file that cannot be read, or a line the
    /// file does not have.
    pub async fn bookmark_toggle(
        &self,
        path: String,
        line: u32,
    ) -> Result<ipc::BookmarkToggled, IpcError> {
        let runtime = self.runtime()?;
        let abs = runtime
            .project
            .resolve(&path)
            .map_err(|e| IpcError::new(IpcErrorKind::InvalidArgument, e.to_string()))?;
        let open = self.doc_by_path(&abs)?;
        let store = runtime.bookmarks.clone();
        blocking(move || {
            let text = match open {
                Some(handle) => handle.lock()?.doc.text(),
                None => {
                    ferrule_vfs::read_text(&abs)
                        .map_err(|e| IpcError::new(IpcErrorKind::Io, e.to_string()))?
                        .text
                }
            };
            let line_text = text.lines().nth(line as usize).map(str::to_owned);
            // The empty line after a final newline is a line too.
            let line_text = line_text.or_else(|| {
                (text.ends_with('\n') && text.lines().count() == line as usize).then(String::new)
            });
            let Some(line_text) = line_text else {
                return Err(IpcError::new(
                    IpcErrorKind::InvalidArgument,
                    format!("{path} has no line {}", u64::from(line) + 1),
                ));
            };
            store.change(|s| {
                let (added, bookmark) = match s.toggle(&path, line, &line_text) {
                    BookmarkToggled::Added(b) => (true, b),
                    BookmarkToggled::Removed(b) => (false, b),
                };
                (
                    ipc::BookmarkToggled {
                        added,
                        bookmark: to_info(&bookmark),
                    },
                    true,
                )
            })
        })
        .await
    }

    /// Gives a bookmark a mnemonic (0 to 9) or none. A mnemonic belongs to one
    /// bookmark: taking it from another one shows in the changed event.
    ///
    /// # Errors
    /// An unknown id or a mnemonic above 9.
    pub async fn bookmark_set_mnemonic(
        &self,
        id: u32,
        mnemonic: Option<u32>,
    ) -> Result<ipc::BookmarkInfo, IpcError> {
        let store = self.bookmark_store()?;
        blocking(move || {
            store
                .change(|s| match s.set_mnemonic(u64::from(id), mnemonic) {
                    Ok(_) => (
                        s.get(u64::from(id))
                            .map(to_info)
                            .ok_or(BookmarkError::NotFound(u64::from(id))),
                        true,
                    ),
                    Err(err) => (Err(err), false),
                })?
                .map_err(error)
        })
        .await
    }

    /// Sets a bookmark's description.
    ///
    /// # Errors
    /// An unknown id.
    pub async fn bookmark_set_description(
        &self,
        id: u32,
        description: String,
    ) -> Result<ipc::BookmarkInfo, IpcError> {
        let store = self.bookmark_store()?;
        blocking(move || {
            store
                .change(|s| match s.set_description(u64::from(id), &description) {
                    Ok(()) => (
                        s.get(u64::from(id))
                            .map(to_info)
                            .ok_or(BookmarkError::NotFound(u64::from(id))),
                        true,
                    ),
                    Err(err) => (Err(err), false),
                })?
                .map_err(error)
        })
        .await
    }

    /// Removes a bookmark.
    ///
    /// # Errors
    /// An unknown id.
    pub async fn bookmark_remove(&self, id: u32) -> Result<(), IpcError> {
        let store = self.bookmark_store()?;
        blocking(move || {
            store
                .change(|s| match s.remove(u64::from(id)) {
                    Ok(_) => (Ok(()), true),
                    Err(err) => (Err(err), false),
                })?
                .map_err(error)
        })
        .await
    }

    /// The bookmark after a position, wrapping around; `None` when the
    /// project has none.
    pub async fn bookmark_next(
        &self,
        path: String,
        line: u32,
    ) -> Result<Option<ipc::BookmarkInfo>, IpcError> {
        let store = self.bookmark_store()?;
        let guard = lock(&store.store)?;
        Ok(guard.next_after(&path, line).map(to_info))
    }

    /// The bookmark before a position, wrapping around; `None` when the
    /// project has none.
    pub async fn bookmark_previous(
        &self,
        path: String,
        line: u32,
    ) -> Result<Option<ipc::BookmarkInfo>, IpcError> {
        let store = self.bookmark_store()?;
        let guard = lock(&store.store)?;
        Ok(guard.previous_before(&path, line).map(to_info))
    }

    /// The bookmark with mnemonic `n` (to jump to it); `None` if no bookmark
    /// has it.
    ///
    /// # Errors
    /// A mnemonic above 9.
    pub async fn bookmark_by_mnemonic(
        &self,
        n: u32,
    ) -> Result<Option<ipc::BookmarkInfo>, IpcError> {
        let Some(digit) = u8::try_from(n)
            .ok()
            .filter(|d| *d <= ferrule_project::MAX_MNEMONIC)
        else {
            return Err(error(BookmarkError::BadMnemonic(n)));
        };
        let store = self.bookmark_store()?;
        let guard = lock(&store.store)?;
        Ok(guard.by_mnemonic(digit).map(to_info))
    }

    /// Follows the edits of an open document (see [`Bookmarks::on_edits`]);
    /// called where edits are applied, on a blocking thread. `line_text` reads
    /// the document after the edits.
    pub(crate) fn bookmarks_follow_edits(
        &self,
        rel_path: &str,
        changes: &[LspChange],
        line_text: &dyn Fn(u32) -> Option<String>,
    ) {
        if let Ok(runtime) = self.runtime() {
            runtime.bookmarks.on_edits(rel_path, changes, line_text);
        }
    }
}
