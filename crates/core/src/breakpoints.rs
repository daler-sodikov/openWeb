//! Breakpoints of the open project (`docs/ARCHITECTURE.md`, 4.10.3 and
//! 4.10.5): the store and its file in Ferrule's data folder, following
//! edits, the commands over IPC, and the part that sets them in Node's
//! inspector, through source maps for TypeScript.
//!
//! The pure model is [`ferrule_run_debug::BreakpointStore`]; this module does
//! the IO, sends `BreakpointsChanged` and pushes changes to running sessions.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use ferrule_buffer::LspChange;
use ferrule_cdp_client::CdpClient;
use ferrule_cdp_client::protocol::{self as cdp};
use ferrule_ipc::{self as ipc, IpcError, IpcErrorKind};
use ferrule_run_debug::{
    self as rd, Breakpoint, BreakpointEdit, BreakpointState, BreakpointStore, SourceMap, Toggled,
    logpoint_condition, paths,
};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::events::{EventSink, SessionEvent};
use crate::session::{Session, blocking, lock};

/// A source map file larger than this is not read.
const MAX_MAP_BYTES: u64 = 50 * 1024 * 1024;

/// The project's breakpoints: the store, its file and the event stream.
pub(crate) struct Breakpoints {
    store: Mutex<BreakpointStore>,
    file: PathBuf,
    root: PathBuf,
    sink: Arc<dyn EventSink>,
    /// `seq` of the project's own `debug-event` stream (session 0).
    seq: AtomicU32,
    /// Debug sessions that have not ended; states are session data and go
    /// back to "no session" when the last one ends.
    sessions: AtomicU32,
}

fn to_info(bp: &Breakpoint) -> ipc::BreakpointInfo {
    ipc::BreakpointInfo {
        id: u32::try_from(bp.id).unwrap_or(u32::MAX),
        path: bp.path.clone(),
        line: bp.line,
        condition: bp.condition.clone(),
        log_message: bp.log_message.clone(),
        enabled: bp.enabled,
        status: match &bp.state {
            BreakpointState::Unverified { reason } => ipc::BreakpointStatus::Unverified {
                reason: reason.clone(),
            },
            BreakpointState::Verified { line } => ipc::BreakpointStatus::Verified { line: *line },
        },
    }
}

fn not_found(id: u32) -> IpcError {
    IpcError::new(
        IpcErrorKind::NotFound,
        format!("no breakpoint with id {id}"),
    )
}

impl Breakpoints {
    /// Reads the stored breakpoints (none if the file is missing or not
    /// ours; a broken file is reported in the log and replaced by the next
    /// change).
    pub fn load(file: PathBuf, root: PathBuf, sink: Arc<dyn EventSink>) -> Arc<Self> {
        let store = match std::fs::read_to_string(&file) {
            Ok(text) => BreakpointStore::from_json(&text).unwrap_or_else(|err| {
                tracing::warn!(%err, ?file, "the stored breakpoints could not be read");
                BreakpointStore::new()
            }),
            Err(_) => BreakpointStore::new(),
        };
        Arc::new(Self {
            store: Mutex::new(store),
            file,
            root,
            sink,
            seq: AtomicU32::new(0),
            sessions: AtomicU32::new(0),
        })
    }

    /// A path as the store keeps it: relative to the project with `/` when
    /// inside it, else absolute.
    pub fn store_path(&self, path: &str) -> String {
        let path = paths::normalize(path);
        paths::relative_to(&path, &self.root).unwrap_or(path)
    }

    /// Every breakpoint.
    pub fn infos(&self) -> Result<Vec<ipc::BreakpointInfo>, IpcError> {
        Ok(lock(&self.store)?.all().iter().map(to_info).collect())
    }

    /// The breakpoints of one file.
    pub fn for_path(&self, path: &str) -> Vec<Breakpoint> {
        self.store
            .lock()
            .map(|s| s.for_path(path).cloned().collect())
            .unwrap_or_default()
    }

    /// The files that have breakpoints.
    pub fn paths(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .store
            .lock()
            .map(|s| s.all().iter().map(|b| b.path.clone()).collect())
            .unwrap_or_default();
        out.dedup();
        out
    }

    fn emit(&self, breakpoints: Vec<ipc::BreakpointInfo>) {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed).saturating_add(1);
        self.sink.emit(SessionEvent::Debug(ipc::DebugEvent {
            session: 0,
            seq,
            event: ipc::DebugEventKind::BreakpointsChanged { breakpoints },
        }));
    }

    /// Runs `change` on the store, writes the file and tells the view.
    /// Blocking: the write is.
    fn change<T>(&self, change: impl FnOnce(&mut BreakpointStore) -> T) -> Result<T, IpcError> {
        let (out, infos) = {
            let mut store = lock(&self.store)?;
            let out = change(&mut store);
            self.save(&store);
            (out, store.all().iter().map(to_info).collect())
        };
        self.emit(infos);
        Ok(out)
    }

    fn save(&self, store: &BreakpointStore) {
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
            tracing::warn!(%err, "saving the breakpoints failed");
        }
    }

    /// Adds or removes the breakpoint on a line. The second value is the
    /// stored path, for pushing to the debugger.
    pub fn toggle(
        &self,
        path: &str,
        line: u32,
    ) -> Result<(Option<ipc::BreakpointInfo>, String), IpcError> {
        let path = self.store_path(path);
        let result = self.change(|store| match store.toggle(&path, line) {
            Toggled::Added(id) => store.get(id).map(to_info),
            Toggled::Removed(_) => None,
        })?;
        Ok((result, path))
    }

    /// Changes the condition, log message and enabled flag.
    pub fn update(
        &self,
        id: u32,
        edit: BreakpointEdit,
    ) -> Result<(ipc::BreakpointInfo, String), IpcError> {
        self.change(|store| {
            store
                .update(u64::from(id), edit)
                .map(|bp| (to_info(bp), bp.path.clone()))
        })?
        .map_err(|_| not_found(id))
    }

    /// Removes one breakpoint; returns its file.
    pub fn remove(&self, id: u32) -> Result<String, IpcError> {
        self.change(|store| store.remove(u64::from(id)).map(|bp| bp.path))?
            .ok_or_else(|| not_found(id))
    }

    /// Removes all breakpoints; returns the files that had some.
    pub fn remove_all(&self) -> Result<Vec<String>, IpcError> {
        let mut files: Vec<String> = self
            .change(BreakpointStore::clear)?
            .into_iter()
            .map(|bp| bp.path)
            .collect();
        files.dedup();
        Ok(files)
    }

    /// Follows the edits of an open document (one entry per applied edit,
    /// in order). Returns whether a breakpoint moved or went away, so the
    /// caller can push the file to the debugger. Blocking.
    pub fn on_edits(&self, path: &str, changes: &[LspChange]) -> bool {
        let mut touched = false;
        let infos = {
            let Ok(mut store) = self.store.lock() else {
                return false;
            };
            if store.for_path(path).next().is_none() {
                return false;
            }
            for change in changes {
                let (start, removed, inserted) = line_change(change);
                let shifted = store.shift_for_edit(path, start, removed, inserted);
                touched |= !shifted.moved.is_empty() || !shifted.removed.is_empty();
            }
            if !touched {
                return false;
            }
            self.save(&store);
            store.all().iter().map(to_info).collect()
        };
        self.emit(infos);
        true
    }

    /// Records what the debugger made of a breakpoint.
    pub fn set_state(&self, id: u64, state: BreakpointState) {
        let infos = {
            let Ok(mut store) = self.store.lock() else {
                return;
            };
            if store.get(id).is_none_or(|bp| bp.state == state) {
                return;
            }
            let _ = store.set_state(id, state);
            store.all().iter().map(to_info).collect()
        };
        self.emit(infos);
    }

    /// A session began: breakpoints are "being set" until it says more.
    pub fn session_started(&self) {
        self.sessions.fetch_add(1, Ordering::AcqRel);
    }

    /// A session ended; with none left the states go back to "no session".
    pub fn session_ended(&self) {
        let left = self
            .sessions
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                Some(n.saturating_sub(1))
            })
            .map_or(0, |before| before.saturating_sub(1));
        if left > 0 {
            return;
        }
        let infos = {
            let Ok(mut store) = self.store.lock() else {
                return;
            };
            let ids: Vec<u64> = store.all().iter().map(|b| b.id).collect();
            let mut changed = false;
            for id in ids {
                let none = BreakpointState::no_session();
                if store.get(id).is_some_and(|b| b.state != none) {
                    let _ = store.set_state(id, none);
                    changed = true;
                }
            }
            if !changed {
                return;
            }
            store.all().iter().map(to_info).collect()
        };
        self.emit(infos);
    }
}

/// The lines an edit touches, as `shift_for_edit` wants them: `(first line,
/// lines replaced, lines that replace them)`.
///
/// An edit that starts and ends at a line start and brings only whole lines
/// (or nothing) replaces exactly those lines: deleting a line deletes its
/// breakpoint, pasting lines above moves it down. Any other edit is inside
/// lines, so it replaces the lines it touches with the lines that result
/// (typing keeps the breakpoint, Enter keeps it on the first of the two
/// lines, joining two lines drops the second one's).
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

/// The changes `edits` make to `text`, as positions: `(from, to, insert)` in
/// UTF-16 offsets of the original text, sorted and not overlapping. They come
/// bottom-up, so each position is still valid when the changes before it
/// have been applied (what [`Breakpoints::on_edits`] expects).
pub(crate) fn changes_for_offset_edits(
    text: &str,
    edits: &[(usize, usize, &str)],
) -> Vec<LspChange> {
    let rope = ferrule_buffer::Rope::from_str(text);
    let position = |offset: usize| {
        let at = rope.utf16_cu_to_char(offset.min(rope.len_utf16_cu()));
        let line = rope.char_to_line(at);
        let start = rope.char_to_utf16_cu(rope.line_to_char(line));
        ferrule_buffer::LinePos::new(line, rope.char_to_utf16_cu(at) - start)
    };
    edits
        .iter()
        .rev()
        .map(|(from, to, insert)| LspChange {
            start: position(*from),
            end: position(*to),
            text: (*insert).to_owned(),
        })
        .collect()
}

/// The condition the debugger gets: the user's condition, the log point's
/// printing (which is never true), or both (print only when the condition
/// holds).
fn condition_for(bp: &Breakpoint) -> Option<String> {
    match (&bp.condition, &bp.log_message) {
        (condition, None) => condition.clone(),
        (None, Some(message)) => Some(logpoint_condition(message)),
        // The newline ends a `//` comment at the end of the condition.
        (Some(condition), Some(message)) => {
            Some(format!("({condition}\n)&&{}", logpoint_condition(message)))
        }
    }
}

// ---- Commands -------------------------------------------------------------

impl Session {
    fn breakpoint_store(&self) -> Result<Arc<Breakpoints>, IpcError> {
        Ok(self.runtime()?.debug.breakpoints.clone())
    }

    /// Sets a file's breakpoints in every running session.
    pub(crate) async fn push_breakpoints(&self, path: &str) {
        let Ok(runtime) = self.runtime() else {
            return;
        };
        let bps = runtime.debug.breakpoints.for_path(path);
        for backend in runtime.debug.backends() {
            if let Err(err) = backend.set_breakpoints(path, &bps).await {
                tracing::warn!(%err, path, "setting breakpoints in the debugger failed");
            }
        }
    }

    /// Every breakpoint of the project with its state. Works without a
    /// session.
    ///
    /// # Errors
    /// No project is open.
    pub async fn breakpoints(&self) -> Result<Vec<ipc::BreakpointInfo>, IpcError> {
        self.breakpoint_store()?.infos()
    }

    /// Adds a breakpoint on `path:line` (zero-based), or removes the one
    /// there. `None` means it was removed.
    ///
    /// # Errors
    /// No project is open.
    pub async fn toggle_breakpoint(
        &self,
        path: String,
        line: u32,
    ) -> Result<Option<ipc::BreakpointInfo>, IpcError> {
        let store = self.breakpoint_store()?;
        let (info, stored) = blocking(move || store.toggle(&path, line)).await?;
        self.push_breakpoints(&stored).await;
        Ok(info)
    }

    /// Changes a breakpoint's condition, log message and enabled flag
    /// (blank texts mean none).
    ///
    /// # Errors
    /// An unknown id.
    pub async fn update_breakpoint(
        &self,
        id: u32,
        condition: Option<String>,
        log_message: Option<String>,
        enabled: bool,
    ) -> Result<ipc::BreakpointInfo, IpcError> {
        let store = self.breakpoint_store()?;
        let edit = BreakpointEdit {
            condition,
            log_message,
            enabled,
        };
        let (info, stored) = blocking(move || store.update(id, edit)).await?;
        self.push_breakpoints(&stored).await;
        Ok(info)
    }

    /// Removes one breakpoint.
    ///
    /// # Errors
    /// An unknown id.
    pub async fn remove_breakpoint(&self, id: u32) -> Result<(), IpcError> {
        let store = self.breakpoint_store()?;
        let stored = blocking(move || store.remove(id)).await?;
        self.push_breakpoints(&stored).await;
        Ok(())
    }

    /// Removes every breakpoint, also those of files that no longer exist.
    ///
    /// # Errors
    /// No project is open.
    pub async fn remove_all_breakpoints(&self) -> Result<(), IpcError> {
        let store = self.breakpoint_store()?;
        let files = blocking(move || store.remove_all()).await?;
        for file in files {
            self.push_breakpoints(&file).await;
        }
        Ok(())
    }

    /// Follows the edits of an open document (see
    /// [`Breakpoints::on_edits`]); called where edits are applied, on a
    /// blocking thread. Returns whether the debugger needs the file again.
    pub(crate) fn breakpoints_follow_edits(&self, rel_path: &str, changes: &[LspChange]) -> bool {
        self.runtime()
            .is_ok_and(|r| r.debug.breakpoints.on_edits(rel_path, changes))
    }
}

// ---- Setting breakpoints in Node's inspector -----------------------------------

/// Work for the engine, which owns what is known about scripts. Run apart
/// from the event pump because it makes protocol calls, and a pump that
/// waits for an answer while the inspector's event queue is full would stop
/// the answer from arriving.
pub(crate) enum Job {
    /// A script became known.
    Script(Box<cdp::ScriptParsed>),
    /// The inspector found a script for a breakpoint set by URL.
    Resolved(cdp::BreakpointResolved),
    /// These are the file's breakpoints now (replacing the earlier ones).
    Set {
        path: String,
        breakpoints: Vec<Breakpoint>,
        done: oneshot::Sender<()>,
    },
}

/// Sends jobs to the engine task.
#[derive(Clone)]
pub(crate) struct EngineHandle(mpsc::UnboundedSender<Job>);

impl EngineHandle {
    /// Queues a job; `false` if the engine has ended.
    pub fn send(&self, job: Job) -> bool {
        self.0.send(job).is_ok()
    }
}

/// Starts the engine for one connection. It ends with `link`.
pub(crate) fn spawn_engine(
    client: CdpClient,
    root: PathBuf,
    events: mpsc::WeakSender<rd::DebugEvent>,
    link: CancellationToken,
) -> EngineHandle {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let mut engine = Engine {
        client,
        root,
        events,
        scripts: HashMap::new(),
        wanted: HashMap::new(),
        placed: HashMap::new(),
        by_cdp: HashMap::new(),
        reported: HashMap::new(),
        map_files: None,
        discovered: HashMap::new(),
    };
    tokio::spawn(async move {
        loop {
            tokio::select! {
                () = link.cancelled() => break,
                job = rx.recv() => match job {
                    Some(job) => engine.run(job).await,
                    None => break,
                },
            }
        }
    });
    EngineHandle(tx)
}

/// What a script's source map says, with its sources as project paths.
pub(crate) struct Mapped {
    pub(crate) map: SourceMap,
    /// Each source as `map.sources()` has it, and as a project-relative (or
    /// absolute) path.
    pub(crate) sources: Vec<(String, String)>,
}

struct Script {
    url: String,
    mapped: Option<Mapped>,
}

/// A map found on disk before its script was loaded.
struct Discovered {
    /// The URL the generated script will have.
    url: String,
    mapped: Mapped,
}

/// A script a file's breakpoint can be set on.
struct Target<'a> {
    url: &'a str,
    mapped: &'a Mapped,
    /// Whether the debuggee has parsed it.
    loaded: bool,
}

/// One breakpoint set in the inspector.
struct Placed {
    ferrule: u64,
    cdp: String,
    /// The original line it stands for when a source map was used.
    original_line: Option<u32>,
}

struct Engine {
    client: CdpClient,
    root: PathBuf,
    /// Weak, so the engine alone does not keep the session's event channel
    /// open after the connection ended.
    events: mpsc::WeakSender<rd::DebugEvent>,
    scripts: HashMap<String, Script>,
    /// What each file's breakpoints should be.
    wanted: HashMap<String, Vec<Breakpoint>>,
    /// What is set, by file.
    placed: HashMap<String, Vec<Placed>>,
    by_cdp: HashMap<String, (u64, Option<u32>)>,
    /// The last state sent for each breakpoint.
    reported: HashMap<u64, BreakpointState>,
    /// The project's source map files, found once (`None` before that).
    map_files: Option<Vec<PathBuf>>,
    /// Maps read from those files, by file; `None` for one that is no use.
    discovered: HashMap<PathBuf, Option<Discovered>>,
}

impl Engine {
    async fn run(&mut self, job: Job) {
        match job {
            Job::Script(script) => self.script_parsed(*script).await,
            Job::Resolved(resolved) => {
                if let Some((id, original)) = self.by_cdp.get(&resolved.breakpoint_id).copied() {
                    let line = original.unwrap_or(resolved.location.line_number);
                    self.report(id, BreakpointState::Verified { line }).await;
                }
            }
            Job::Set {
                path,
                breakpoints,
                done,
            } => {
                self.wanted.insert(path.clone(), breakpoints);
                self.apply(&path).await;
                // The caller may have stopped waiting.
                let _ = done.send(());
            }
        }
    }

    async fn report(&mut self, id: u64, state: BreakpointState) {
        if self.reported.get(&id) == Some(&state) {
            return;
        }
        self.reported.insert(id, state.clone());
        if let Some(events) = self.events.upgrade() {
            let _ = events
                .send(rd::DebugEvent::BreakpointState { id, state })
                .await;
        }
    }

    async fn script_parsed(&mut self, parsed: cdp::ScriptParsed) {
        let mapped = match parsed.source_map_url.as_deref().filter(|u| !u.is_empty()) {
            Some(url) => load_map(&self.root, &parsed.url, url).await,
            None => None,
        };
        // A script found on disk beforehand has its breakpoints already:
        // they were set by its URL and resolve as it parses.
        let covered = self
            .discovered
            .values()
            .flatten()
            .any(|found| found.url == parsed.url);
        let listed: Vec<String> = match &mapped {
            Some(m) if !covered => m.sources.iter().map(|(_, path)| path.clone()).collect(),
            _ => Vec::new(),
        };
        self.scripts.insert(
            parsed.script_id,
            Script {
                url: parsed.url,
                mapped,
            },
        );
        // Files this script's map lists may have been waiting for it.
        let affected: Vec<String> = self
            .wanted
            .keys()
            .filter(|path| listed.iter().any(|s| same_path(s, path)))
            .cloned()
            .collect();
        for path in affected {
            self.apply(&path).await;
        }
    }

    /// Sets a file's wanted breakpoints again from scratch.
    async fn apply(&mut self, path: &str) {
        if !is_plain_script(path) {
            self.discover(path).await;
        }
        for old in self.placed.remove(path).unwrap_or_default() {
            self.by_cdp.remove(&old.cdp);
            let _ = self
                .client
                .send(cdp::RemoveBreakpoint {
                    breakpoint_id: old.cdp,
                })
                .await;
        }
        let wanted = self.wanted.get(path).cloned().unwrap_or_default();
        let mut placed = Vec::new();
        for bp in &wanted {
            let state = self.place(path, bp, &mut placed).await;
            self.report(bp.id, state).await;
        }
        for p in &placed {
            self.by_cdp
                .insert(p.cdp.clone(), (p.ferrule, p.original_line));
        }
        self.placed.insert(path.to_owned(), placed);
    }

    /// Reads the project's source maps that list `path`, if they were not
    /// read yet, so a breakpoint can be set by the URL of a script that has
    /// not loaded: V8 puts it in as the script parses, before it runs
    /// (a breakpoint set only after `scriptParsed` would miss the code that
    /// runs when the module is first loaded).
    async fn discover(&mut self, path: &str) {
        if self.map_files.is_none() {
            let root = self.root.clone();
            let found = tokio::task::spawn_blocking(move || find_map_files(&root))
                .await
                .unwrap_or_default();
            self.map_files = Some(found);
        }
        let name = path.rsplit('/').next().unwrap_or(path).to_owned();
        for file in self.map_files.clone().unwrap_or_default() {
            if self.discovered.contains_key(&file) {
                continue;
            }
            // Cheap test before decoding: the source's file name appears in
            // the map's `sources`.
            let Ok(text) = tokio::fs::read_to_string(&file).await else {
                continue;
            };
            if !text.contains(&name) {
                continue;
            }
            let found = self.read_discovered(&file).await;
            self.discovered.insert(file, found);
        }
    }

    async fn read_discovered(&self, map_file: &Path) -> Option<Discovered> {
        let map_path = paths::normalize(&map_file.to_string_lossy());
        let script_path = map_path.strip_suffix(".map")?;
        let url = rd::path_to_file_url(script_path)?;
        let file_name = map_path.rsplit('/').next()?;
        let mapped = load_map(&self.root, &url, file_name).await?;
        Some(Discovered { url, mapped })
    }

    /// Sets one breakpoint everywhere it applies and says how it went.
    async fn place(
        &self,
        path: &str,
        bp: &Breakpoint,
        placed: &mut Vec<Placed>,
    ) -> BreakpointState {
        if !bp.enabled {
            return BreakpointState::Unverified {
                reason: "The breakpoint is disabled".to_owned(),
            };
        }
        let condition = condition_for(bp);
        let mut verified: Option<u32> = None;
        let mut failure: Option<String> = None;
        let mut waiting = false;
        let mut no_code = false;
        // Every script whose map lists the file: those the debuggee has
        // parsed, and those found on disk that it has not loaded yet.
        let loaded = self.scripts.values().filter_map(|script| {
            Some(Target {
                url: &script.url,
                mapped: script.mapped.as_ref()?,
                loaded: true,
            })
        });
        let found = self
            .discovered
            .values()
            .flatten()
            .filter(|d| self.scripts.values().all(|s| s.url != d.url))
            .map(|d| Target {
                url: &d.url,
                mapped: &d.mapped,
                loaded: false,
            });
        let mut mapped_any = false;
        for target in loaded.chain(found) {
            for (raw, resolved) in &target.mapped.sources {
                if !same_path(resolved, path) {
                    continue;
                }
                mapped_any = true;
                let Some(at) = target.mapped.map.generated_for(raw, bp.line, 0) else {
                    no_code |= target.loaded;
                    continue;
                };
                let request = cdp::SetBreakpointByUrl {
                    line_number: at.position.line,
                    column_number: Some(at.position.column),
                    url: Some(target.url.to_owned()),
                    condition: condition.clone(),
                    ..cdp::SetBreakpointByUrl::default()
                };
                match self.client.send(request).await {
                    Ok(result) => {
                        let original = Some(at.original_line);
                        placed.push(Placed {
                            ferrule: bp.id,
                            cdp: result.breakpoint_id,
                            original_line: original,
                        });
                        if result.locations.is_empty() {
                            waiting = true;
                        } else {
                            verified = verified.or(original);
                        }
                    }
                    Err(err) => failure = Some(err.to_string()),
                }
            }
        }
        if !mapped_any {
            // No loaded script maps this file: its own URL, which also
            // catches the script when it loads later.
            let absolute = if paths::is_absolute(path) {
                path.to_owned()
            } else {
                paths::join(&paths::normalize(&self.root.to_string_lossy()), path)
            };
            let Some(url) = rd::path_to_file_url(&absolute) else {
                return BreakpointState::Unverified {
                    reason: "The file has no address".to_owned(),
                };
            };
            let request = cdp::SetBreakpointByUrl {
                line_number: bp.line,
                url: Some(url),
                condition,
                ..cdp::SetBreakpointByUrl::default()
            };
            match self.client.send(request).await {
                Ok(result) => {
                    if let Some(at) = result.locations.first() {
                        verified = Some(at.line_number);
                    }
                    placed.push(Placed {
                        ferrule: bp.id,
                        cdp: result.breakpoint_id,
                        original_line: None,
                    });
                }
                Err(err) => failure = Some(err.to_string()),
            }
        }
        match (verified, failure) {
            (Some(line), _) => BreakpointState::Verified { line },
            (None, Some(reason)) => BreakpointState::Unverified { reason },
            (None, None) => BreakpointState::Unverified {
                reason: if no_code && !waiting {
                    "There is no code at that line".to_owned()
                } else {
                    "The script is not loaded yet".to_owned()
                },
            },
        }
    }
}

/// A file V8 runs as it is, so a breakpoint by its own URL is enough.
fn is_plain_script(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [".js", ".mjs", ".cjs"].iter().any(|e| lower.ends_with(e))
}

/// How many folder entries and source map files the search for maps looks
/// at.
const MAX_WALK: usize = 200_000;
const MAX_MAP_FILES: usize = 2_000;

/// The generated JavaScript's source maps in the project (`*.js.map`,
/// `*.mjs.map`, `*.cjs.map`), outside `node_modules` and `.git`. Blocking.
fn find_map_files(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    let mut seen = 0_usize;
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if seen > MAX_WALK || found.len() >= MAX_MAP_FILES {
                return found;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            if kind.is_dir() {
                if name != "node_modules" && name != ".git" {
                    stack.push(entry.path());
                }
            } else if kind.is_file()
                && [".js.map", ".mjs.map", ".cjs.map"]
                    .iter()
                    .any(|e| name.ends_with(e))
            {
                found.push(entry.path());
            }
        }
    }
    found.sort();
    found
}

fn same_path(a: &str, b: &str) -> bool {
    rd::same_file(a, b, rd::Host::current())
}

/// Reads and decodes the map a script names, or `None` (with a log line)
/// when there is none to use. Never over the network; a file map must be
/// inside the project or next to the script, and at most 50 MB.
pub(crate) async fn load_map(root: &Path, script_url: &str, map_url: &str) -> Option<Mapped> {
    let script_path = rd::file_url_to_path(script_url)?;
    let script_dir = script_path.rsplit_once('/').map_or("", |(dir, _)| dir);
    let (map, map_dir) = if map_url.starts_with("data:") {
        (SourceMap::from_data_url(map_url), script_dir.to_owned())
    } else {
        let map_path = if let Some(path) = rd::file_url_to_path(map_url) {
            path
        } else if map_url.contains("://") {
            tracing::debug!(map_url, "a source map over the network is not read");
            return None;
        } else {
            resolve(script_dir, map_url)
        };
        let root_text = paths::normalize(&root.to_string_lossy());
        let allowed = paths::relative_to(&map_path, root).is_some()
            || map_path.starts_with(&format!("{script_dir}/"))
            || map_path.starts_with(&format!("{root_text}/"));
        if !allowed {
            tracing::warn!(map_path, "a source map outside the project is not read");
            return None;
        }
        let native = PathBuf::from(&map_path);
        match tokio::fs::metadata(&native).await {
            Ok(meta) if meta.len() <= MAX_MAP_BYTES => {}
            Ok(_) => {
                tracing::warn!(map_path, "the source map is too large and is not read");
                return None;
            }
            Err(err) => {
                tracing::warn!(map_path, %err, "the source map could not be read");
                return None;
            }
        }
        let text = tokio::fs::read_to_string(&native).await.ok()?;
        let dir = map_path.rsplit_once('/').map_or("", |(d, _)| d).to_owned();
        (SourceMap::parse(&text), dir)
    };
    let map = match map {
        Ok(map) => map,
        Err(err) => {
            tracing::warn!(%err, script_url, "the source map is not valid and is not used");
            return None;
        }
    };
    let sources = map
        .sources()
        .iter()
        .filter_map(|raw| {
            let absolute = match rd::file_url_to_path(raw) {
                Some(path) => path,
                None if raw.contains("://") => return None,
                None if paths::is_absolute(&paths::normalize(raw)) => paths::normalize(raw),
                None => resolve(&map_dir, raw),
            };
            let shown = paths::relative_to(&absolute, root).unwrap_or(absolute);
            Some((raw.clone(), shown))
        })
        .collect();
    Some(Mapped { map, sources })
}

/// `relative` against the folder `dir` (both with `/`), without `.` and
/// `..` parts.
fn resolve(dir: &str, relative: &str) -> String {
    let joined = paths::join(dir, &paths::normalize(relative));
    let mut parts: Vec<&str> = Vec::new();
    for part in joined.split('/') {
        match part {
            "." => {}
            ".." if parts.last().is_some_and(|p| !p.is_empty() && *p != "..") => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrule_buffer::LinePos;

    fn change(from: (usize, usize), to: (usize, usize), text: &str) -> LspChange {
        LspChange {
            start: LinePos::new(from.0, from.1),
            end: LinePos::new(to.0, to.1),
            text: text.to_owned(),
        }
    }

    #[test]
    fn typing_in_a_line_keeps_the_breakpoint() {
        assert_eq!(line_change(&change((4, 2), (4, 2), "x")), (4, 1, 1));
        assert_eq!(line_change(&change((4, 2), (4, 5), "")), (4, 1, 1));
    }

    #[test]
    fn enter_in_a_line_adds_a_line_below_it() {
        assert_eq!(line_change(&change((4, 2), (4, 2), "\n  ")), (4, 1, 2));
        assert_eq!(line_change(&change((4, 9), (4, 9), "\n")), (4, 1, 2));
    }

    #[test]
    fn whole_lines_are_replaced_as_lines() {
        // Delete line 3 (from the start of line 3 to the start of line 4).
        assert_eq!(line_change(&change((3, 0), (4, 0), "")), (3, 1, 0));
        // Paste two lines above line 3.
        assert_eq!(line_change(&change((3, 0), (3, 0), "a\nb\n")), (3, 0, 2));
    }

    #[test]
    fn joining_lines_drops_the_second() {
        // Backspace at the start of line 5: from the end of line 4 to (5, 0).
        assert_eq!(line_change(&change((4, 7), (5, 0), "")), (4, 2, 1));
    }

    #[test]
    fn a_log_point_and_a_condition_print_only_when_the_condition_holds() {
        let mut bp = Breakpoint {
            id: 1,
            path: "a.ts".into(),
            line: 3,
            condition: None,
            log_message: None,
            enabled: true,
            state: BreakpointState::no_session(),
        };
        assert_eq!(condition_for(&bp), None);
        bp.condition = Some("x > 1".into());
        assert_eq!(condition_for(&bp).as_deref(), Some("x > 1"));
        bp.log_message = Some("x is {x}".into());
        let both = condition_for(&bp).unwrap();
        assert!(both.starts_with("(x > 1\n)&&("), "{both}");
        bp.condition = None;
        let only_log = condition_for(&bp).unwrap();
        assert!(only_log.contains("console.log"), "{only_log}");
        assert!(only_log.ends_with("return false})()"), "{only_log}");
    }

    #[test]
    fn offset_edits_become_bottom_up_changes() {
        let text = "a\nbb\nccc\n";
        let changes = changes_for_offset_edits(text, &[(0, 0, "x\ny\n"), (5, 7, "")]);
        assert_eq!(changes.len(), 2);
        // The later edit first: `cc` at line 2, columns 0..2.
        assert_eq!(
            (
                changes[0].start.line,
                changes[0].start.character,
                changes[0].end.character
            ),
            (2, 0, 2)
        );
        assert_eq!(
            (changes[1].start.line, changes[1].text.as_str()),
            (0, "x\ny\n")
        );
    }

    /// `(line, character)` of the start and the end of each change.
    fn spans(changes: &[LspChange]) -> Vec<((usize, usize), (usize, usize))> {
        changes
            .iter()
            .map(|c| {
                (
                    (c.start.line, c.start.character),
                    (c.end.line, c.end.character),
                )
            })
            .collect()
    }

    #[test]
    fn columns_count_utf16_units_after_an_astral_character() {
        // The emoji is two UTF-16 units (offsets 0 and 1); `a` is at 2.
        let text = "\u{1F600}a\nb\nc\n";
        let changes = changes_for_offset_edits(text, &[(2, 3, "zz"), (6, 7, "X\nY")]);
        assert_eq!(
            spans(&changes),
            [((2, 0), (2, 1)), ((0, 2), (0, 3))],
            "the later edit first; `a` is at column 2 of line 0, not 1"
        );
        assert_eq!(changes[0].text, "X\nY");
    }

    #[test]
    fn an_edit_at_the_end_of_the_text_stays_on_the_last_line() {
        // No final newline: offset 3 is the end of the text.
        let changes = changes_for_offset_edits("a\nb", &[(3, 3, "\nc")]);
        assert_eq!(spans(&changes), [((1, 1), (1, 1))]);
        // An offset past the end is clamped, never a panic.
        let changes = changes_for_offset_edits("a\nb", &[(99, 99, "!")]);
        assert_eq!(spans(&changes), [((1, 1), (1, 1))]);
        // An empty text.
        let changes = changes_for_offset_edits("", &[(0, 0, "x\n")]);
        assert_eq!(spans(&changes), [((0, 0), (0, 0))]);
    }

    #[test]
    fn an_edit_that_spans_lines_has_its_start_and_end_on_different_lines() {
        // a0 \n1 b2 \n3 c4 \n5 d6 \n7: from the start of `b` to just after `c`.
        let changes = changes_for_offset_edits("a\nb\nc\nd\n", &[(2, 5, "")]);
        assert_eq!(spans(&changes), [((1, 0), (2, 1))]);
        // Two edits on one line come back last first, so that applying them
        // in order leaves each position valid.
        let changes = changes_for_offset_edits("abcdef\n", &[(0, 1, "X"), (4, 5, "Y")]);
        assert_eq!(spans(&changes), [((0, 4), (0, 5)), ((0, 0), (0, 1))]);
    }

    #[test]
    fn dot_dot_parts_are_resolved_lexically() {
        assert_eq!(resolve("/p/dist", "../src/app.ts"), "/p/src/app.ts");
        assert_eq!(resolve("/p/dist", "./app.js.map"), "/p/dist/app.js.map");
        assert_eq!(resolve("C:/p/dist", "../src/a.ts"), "C:/p/src/a.ts");
    }

    fn fixture_root() -> PathBuf {
        // Without the `..` parts, as the debuggee reports paths.
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/debug-app")
            .canonicalize()
            .unwrap()
    }

    #[tokio::test]
    async fn the_fixtures_map_lists_its_source_as_a_project_path() {
        let root = fixture_root();
        let script = rd::path_to_file_url(&paths::normalize(
            &root.join("dist/app.js").to_string_lossy(),
        ))
        .unwrap();
        let mapped = load_map(&root, &script, "app.js.map").await.unwrap();
        assert_eq!(mapped.sources[0].1, "src/app.ts");
        // Line 9 of app.ts (`sum += item.price`) is generated line 4.
        let target = mapped.map.generated_for("../src/app.ts", 9, 0).unwrap();
        assert_eq!(target.position.line, 4);
        // The blank line 11 moves to `return sum;` on line 12.
        let moved = mapped.map.generated_for("../src/app.ts", 11, 0).unwrap();
        assert_eq!(moved.original_line, 12);
    }

    /// Standard base64, enough to build an inline map for a test.
    fn base64(bytes: &[u8]) -> String {
        const DIGITS: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let n = chunk
                .iter()
                .enumerate()
                .fold(0_u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
            for i in 0..4 {
                if i <= chunk.len() {
                    out.push(char::from(DIGITS[((n >> (18 - 6 * i)) & 63) as usize]));
                } else {
                    out.push('=');
                }
            }
        }
        out
    }

    #[tokio::test]
    async fn an_inline_map_resolves_its_sources_against_the_script() {
        let root = fixture_root();
        let script = rd::path_to_file_url(&paths::normalize(
            &root.join("dist/app.js").to_string_lossy(),
        ))
        .unwrap();
        let json = std::fs::read(root.join("dist/app.js.map")).unwrap();
        let url = format!("data:application/json;base64,{}", base64(&json));
        let mapped = load_map(&root, &script, &url).await.unwrap();
        assert_eq!(mapped.sources[0].1, "src/app.ts");
        assert_eq!(
            mapped
                .map
                .generated_for("../src/app.ts", 9, 0)
                .unwrap()
                .position
                .line,
            4
        );
    }

    #[test]
    fn source_map_files_are_found_outside_node_modules() {
        let dir = tempfile::tempdir().unwrap();
        for file in [
            "dist/app.js.map",
            "dist/x.mjs.map",
            "node_modules/pkg/index.js.map",
            "dist/styles.css.map",
            ".git/hooks/a.js.map",
        ] {
            let path = dir.path().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "{}").unwrap();
        }
        let found: Vec<String> = find_map_files(dir.path())
            .iter()
            .map(|p| {
                p.strip_prefix(dir.path())
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        assert_eq!(found, ["dist/app.js.map", "dist/x.mjs.map"]);
    }

    #[tokio::test]
    async fn maps_outside_the_project_or_over_the_network_are_not_read() {
        let root = fixture_root();
        let script = rd::path_to_file_url(&paths::normalize(
            &root.join("dist/app.js").to_string_lossy(),
        ))
        .unwrap();
        assert!(
            load_map(&root, &script, "https://example.com/a.map")
                .await
                .is_none()
        );
        assert!(
            load_map(&root, &script, "../../../../etc/passwd")
                .await
                .is_none()
        );
        assert!(load_map(&root, &script, "missing.map").await.is_none());
        assert!(
            load_map(&root, &script, "data:text/plain,x")
                .await
                .is_none()
        );
    }

    fn store_in(dir: &Path) -> Arc<Breakpoints> {
        Breakpoints::load(
            dir.join("data/b.json"),
            dir.join("project"),
            Arc::new(crate::events::NoEvents),
        )
    }

    #[test]
    fn breakpoints_survive_a_reload_and_shift() {
        let dir = tempfile::tempdir().unwrap();
        let first = store_in(dir.path());
        let (added, path) = first.toggle("src/app.ts", 9).unwrap();
        assert_eq!(path, "src/app.ts");
        assert_eq!(added.unwrap().line, 9);
        assert!(first.on_edits("src/app.ts", &[change((2, 0), (2, 0), "a\nb\n")]));

        let second = store_in(dir.path());
        let all = second.infos().unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].line, 11);
        assert!(matches!(
            all[0].status,
            ipc::BreakpointStatus::Unverified { .. }
        ));
        // A path inside the project is stored relative to it.
        let root = dir.path().join("project");
        let absolute = format!("{}/src/b.ts", paths::normalize(&root.to_string_lossy()));
        assert_eq!(second.toggle(&absolute, 1).unwrap().1, "src/b.ts");
    }

    #[test]
    fn a_broken_file_gives_no_breakpoints_and_is_replaced_by_the_next_change() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("data")).unwrap();
        std::fs::write(dir.path().join("data/b.json"), "not json").unwrap();
        let store = store_in(dir.path());
        assert!(store.infos().unwrap().is_empty());
        store.toggle("a.ts", 0).unwrap();
        assert_eq!(store_in(dir.path()).infos().unwrap().len(), 1);
    }

    #[test]
    fn edits_elsewhere_change_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path());
        store.toggle("a.ts", 5).unwrap();
        assert!(!store.on_edits("b.ts", &[change((0, 0), (0, 0), "\n")]));
        assert!(!store.on_edits("a.ts", &[change((7, 0), (7, 0), "x")]));
        assert!(store.on_edits("a.ts", &[change((0, 0), (0, 0), "\n")]));
        assert_eq!(store.infos().unwrap()[0].line, 6);
    }

    #[test]
    fn unknown_ids_are_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path());
        assert_eq!(store.remove(9).unwrap_err().kind, IpcErrorKind::NotFound);
        assert_eq!(
            store.update(9, BreakpointEdit::default()).unwrap_err().kind,
            IpcErrorKind::NotFound
        );
    }
}
