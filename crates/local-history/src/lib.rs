//! Local history: snapshots of project files that do not depend on Git.
//!
//! # Layout of a store
//!
//! ```text
//! <dir>/objects/ab/cdef...   a file's content, named by its SHA-256 (deduplicated)
//! <dir>/index.jsonl          one JSON line per revision, appended
//! <dir>/tmp/                 writes in progress (emptied when the store opens)
//! ```
//!
//! # Crash safety
//!
//! A blob is written to `tmp/`, flushed, and renamed into `objects/`, so a
//! blob is either complete or absent. Only then is the revision's line
//! appended to the index and flushed. A crash can therefore leave
//!
//! - an unreferenced blob (removed by the next [`Store::cleanup`]),
//! - a half-written last index line (dropped when the store opens), or
//! - a leftover temporary file (removed when the store opens);
//!
//! never a revision whose content is missing or half written. Retention
//! rewrites the index to a temporary file and renames it over the old one,
//! then deletes the blobs nobody refers to any more.
//!
//! # Concurrency
//!
//! One [`Store`] serialises its writers with a mutex, so concurrent saves
//! are safe and each gets its own revision. The store assumes it is the only
//! process writing to its directory. [`Worker`] runs the slow work (hashing,
//! writing, retention) on its own thread so that saving never waits for it.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

/// What caused a snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Trigger {
    /// The file was saved.
    Save,
    /// The buffer was replaced by a newer version from disk.
    ExternalReload,
    /// A refactoring or code action rewrote the file.
    Refactor,
    /// A change was rolled back (or a revision restored).
    Rollback,
    /// The user asked for it, usually with a label.
    Manual,
}

/// One saved version of a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revision {
    /// Unique and increasing within a store.
    pub id: u64,
    /// Project-relative path with `/` separators.
    pub path: String,
    /// Unix time in milliseconds.
    #[serde(rename = "t")]
    pub time_ms: u64,
    /// SHA-256 of the content, in lower-case hex.
    #[serde(rename = "h")]
    pub hash: String,
    /// Size of the content in bytes.
    #[serde(rename = "n")]
    pub size: u64,
    /// Why it was taken.
    #[serde(rename = "k")]
    pub trigger: Trigger,
    /// The user's label of a manual snapshot.
    #[serde(rename = "l", default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// Limits of a store. Zero means "no limit" for the three sizes and ages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    /// Revisions older than this are removed by [`Store::cleanup`].
    pub max_age: Duration,
    /// Cleanup removes the oldest revisions until the distinct contents
    /// take at most this many bytes.
    pub max_total_bytes: u64,
    /// Files bigger than this are not snapshotted.
    pub max_file_bytes: u64,
}

impl Default for Config {
    /// 30 days, 256 MiB in total, 8 MiB per file.
    fn default() -> Self {
        Self {
            max_age: Duration::from_secs(30 * 24 * 60 * 60),
            max_total_bytes: 256 * 1024 * 1024,
            max_file_bytes: 8 * 1024 * 1024,
        }
    }
}

/// What [`Store::snapshot`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// A new revision.
    Created(Revision),
    /// The file's latest revision already has this content (and no label
    /// was given), so nothing was added.
    Unchanged(Revision),
    /// The file is bigger than [`Config::max_file_bytes`].
    TooLarge,
}

/// What [`Store::cleanup`] removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CleanupReport {
    /// Revisions removed (too old, over the size limit, or without content).
    pub revisions: usize,
    /// Content files deleted (including unreferenced ones).
    pub blobs: usize,
    /// Bytes those files held.
    pub bytes: u64,
    /// The pass was cancelled before it finished (the store is consistent).
    pub cancelled: bool,
}

/// Errors of the store.
#[derive(Debug, thiserror::Error)]
pub enum HistoryError {
    /// A file operation failed.
    #[error("{what}: {source}")]
    Io {
        /// What was being done.
        what: String,
        /// The cause.
        #[source]
        source: std::io::Error,
    },
    /// There is no such revision (it may have been removed by retention).
    #[error("no revision {0}")]
    NotFound(u64),
    /// The content of a revision does not match its hash.
    #[error("revision {0} is damaged")]
    Corrupt(u64),
}

fn io(what: impl Into<String>) -> impl FnOnce(std::io::Error) -> HistoryError {
    let what = what.into();
    move |source| HistoryError::Io { what, source }
}

#[derive(Default)]
struct Index {
    /// In id order.
    revisions: Vec<Revision>,
    /// Size and number of revisions per content hash.
    blobs: HashMap<String, (u64, usize)>,
    next_id: u64,
    /// Lines that could not be read; the index is rewritten at the next
    /// cleanup when this is not zero.
    damaged: bool,
}

impl Index {
    fn add(&mut self, revision: Revision) {
        let entry = self
            .blobs
            .entry(revision.hash.clone())
            .or_insert((revision.size, 0));
        entry.1 += 1;
        self.next_id = self.next_id.max(revision.id + 1);
        self.revisions.push(revision);
    }

    fn total_bytes(&self) -> u64 {
        self.blobs.values().map(|(size, _)| *size).sum()
    }

    fn latest(&self, path: &str) -> Option<&Revision> {
        self.revisions.iter().rev().find(|r| r.path == path)
    }
}

/// A store of revisions in one directory.
pub struct Store {
    dir: PathBuf,
    config: Config,
    index: Mutex<Index>,
}

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Store").field("dir", &self.dir).finish()
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic in another thread cannot leave the index half updated: every
    // change to it happens after the file operation it mirrors succeeded.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(64), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

fn hash_of(content: &[u8]) -> String {
    hex(&Sha256::digest(content))
}

fn blob_path(dir: &Path, hash: &str) -> PathBuf {
    dir.join("objects").join(&hash[..2]).join(&hash[2..])
}

/// Makes a rename or a new file in `dir` durable (a no-op where directories
/// cannot be opened).
fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    if let Ok(handle) = fs::File::open(dir) {
        let _ = handle.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

impl Store {
    /// Opens (or creates) the store in `dir`: removes leftovers of an
    /// interrupted write, drops a half-written last index line and forgets
    /// revisions whose content is missing.
    pub fn open(dir: impl Into<PathBuf>, config: Config) -> Result<Self, HistoryError> {
        let dir = dir.into();
        fs::create_dir_all(dir.join("objects")).map_err(io("create the history folder"))?;
        let tmp = dir.join("tmp");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).map_err(io("create the history folder"))?;

        let mut index = Index::default();
        let index_path = dir.join("index.jsonl");
        let bytes = match fs::read(&index_path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(io("read the history index")(error)),
        };
        let complete = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        if complete < bytes.len() {
            // A line the crashed writer did not finish.
            let file = fs::OpenOptions::new()
                .write(true)
                .open(&index_path)
                .map_err(io("repair the history index"))?;
            file.set_len(complete as u64)
                .map_err(io("repair the history index"))?;
            file.sync_all().map_err(io("repair the history index"))?;
        }
        let mut present: HashMap<String, bool> = HashMap::new();
        for line in bytes[..complete].split(|b| *b == b'\n') {
            if line.is_empty() {
                continue;
            }
            match serde_json::from_slice::<Revision>(line) {
                Ok(revision) if revision.hash.len() == 64 => {
                    let exists = *present
                        .entry(revision.hash.clone())
                        .or_insert_with_key(|hash| blob_path(&dir, hash).is_file());
                    if exists {
                        index.add(revision);
                    } else {
                        index.damaged = true;
                    }
                }
                _ => index.damaged = true,
            }
        }
        Ok(Self {
            dir,
            config,
            index: Mutex::new(index),
        })
    }

    /// The limits this store was opened with.
    pub fn config(&self) -> Config {
        self.config
    }

    /// Saves `content` as a new revision of `path` (project-relative, `/`
    /// separators) unless the file's latest revision has the same content
    /// and no `label` is given. Content that another file or revision
    /// already has is stored once.
    pub fn snapshot(
        &self,
        path: &str,
        content: &[u8],
        trigger: Trigger,
        label: Option<&str>,
        now_ms: u64,
    ) -> Result<Outcome, HistoryError> {
        if self.config.max_file_bytes != 0 && content.len() as u64 > self.config.max_file_bytes {
            return Ok(Outcome::TooLarge);
        }
        let hash = hash_of(content);
        let mut index = locked(&self.index);
        if label.is_none()
            && let Some(latest) = index.latest(path)
            && latest.hash == hash
        {
            return Ok(Outcome::Unchanged(latest.clone()));
        }
        if !index.blobs.contains_key(&hash) {
            self.write_blob(&hash, content)?;
        }
        let revision = Revision {
            id: index.next_id,
            path: path.to_owned(),
            time_ms: now_ms,
            hash,
            size: content.len() as u64,
            trigger,
            label: label.map(str::to_owned),
        };
        let mut line = serde_json::to_vec(&revision)
            .map_err(|e| io("encode a revision")(std::io::Error::other(e)))?;
        line.push(b'\n');
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("index.jsonl"))
            .map_err(io("open the history index"))?;
        file.write_all(&line)
            .and_then(|()| file.sync_data())
            .map_err(io("append to the history index"))?;
        index.add(revision.clone());
        Ok(Outcome::Created(revision))
    }

    fn write_blob(&self, hash: &str, content: &[u8]) -> Result<(), HistoryError> {
        let target = blob_path(&self.dir, hash);
        if target.is_file() {
            // Left behind by a crash after the rename: already complete.
            return Ok(());
        }
        let parent = target
            .parent()
            .ok_or_else(|| io("locate a blob")(std::io::Error::other("no parent")))?;
        fs::create_dir_all(parent).map_err(io("create a blob folder"))?;
        let temporary = self.dir.join("tmp").join(format!("{hash}.part"));
        let mut file = fs::File::create(&temporary).map_err(io("write a blob"))?;
        file.write_all(content)
            .and_then(|()| file.sync_all())
            .map_err(io("write a blob"))?;
        drop(file);
        fs::rename(&temporary, &target).map_err(io("store a blob"))?;
        sync_dir(parent);
        Ok(())
    }

    /// The revisions of one file, newest first.
    pub fn list_file(&self, path: &str) -> Vec<Revision> {
        let index = locked(&self.index);
        index
            .revisions
            .iter()
            .rev()
            .filter(|r| r.path == path)
            .cloned()
            .collect()
    }

    /// The revisions of every file under `folder` (`""` for the whole
    /// project), newest first.
    pub fn list_folder(&self, folder: &str) -> Vec<Revision> {
        let folder = folder.trim_matches('/');
        let index = locked(&self.index);
        index
            .revisions
            .iter()
            .rev()
            .filter(|r| {
                folder.is_empty()
                    || r.path
                        .strip_prefix(folder)
                        .is_some_and(|rest| rest.starts_with('/'))
            })
            .cloned()
            .collect()
    }

    /// One revision's record.
    pub fn revision(&self, id: u64) -> Option<Revision> {
        let index = locked(&self.index);
        index.revisions.iter().find(|r| r.id == id).cloned()
    }

    /// The content of a revision, checked against its hash.
    pub fn read(&self, id: u64) -> Result<Vec<u8>, HistoryError> {
        let revision = self.revision(id).ok_or(HistoryError::NotFound(id))?;
        let content = match fs::read(blob_path(&self.dir, &revision.hash)) {
            Ok(content) => content,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(HistoryError::NotFound(id));
            }
            Err(error) => return Err(io("read a revision")(error)),
        };
        if hash_of(&content) != revision.hash {
            return Err(HistoryError::Corrupt(id));
        }
        Ok(content)
    }

    /// Bytes the distinct contents take.
    pub fn total_bytes(&self) -> u64 {
        locked(&self.index).total_bytes()
    }

    /// Applies the retention policy: revisions older than the maximum age
    /// go, then the oldest revisions go until the contents fit the size
    /// limit; contents nobody refers to any more are deleted, including
    /// those a crash left behind. Checks `cancel` between steps; stopping
    /// early leaves a consistent store.
    pub fn cleanup(&self, now_ms: u64, cancel: &CancellationToken) -> CleanupReport {
        let mut report = CleanupReport::default();
        let mut index = locked(&self.index);
        let cutoff = (self.config.max_age != Duration::ZERO).then(|| {
            now_ms
                .saturating_sub(u64::try_from(self.config.max_age.as_millis()).unwrap_or(u64::MAX))
        });
        let mut keep: Vec<bool> = index
            .revisions
            .iter()
            .map(|r| cutoff.is_none_or(|cutoff| r.time_ms >= cutoff))
            .collect();
        if self.config.max_total_bytes != 0 {
            let mut refs: HashMap<&str, (u64, usize)> = HashMap::new();
            for (r, kept) in index.revisions.iter().zip(&keep) {
                if *kept {
                    refs.entry(&r.hash).or_insert((r.size, 0)).1 += 1;
                }
            }
            let mut total: u64 = refs.values().map(|(size, _)| *size).sum();
            for (position, r) in index.revisions.iter().enumerate() {
                if total <= self.config.max_total_bytes {
                    break;
                }
                if !keep[position] {
                    continue;
                }
                keep[position] = false;
                if let Some(entry) = refs.get_mut(r.hash.as_str()) {
                    entry.1 -= 1;
                    if entry.1 == 0 {
                        total -= entry.0;
                    }
                }
            }
        }
        if cancel.is_cancelled() {
            report.cancelled = true;
            return report;
        }
        let removed = keep.iter().filter(|k| !**k).count();
        if removed > 0 || index.damaged {
            let kept: Vec<Revision> = index
                .revisions
                .iter()
                .zip(&keep)
                .filter(|(_, k)| **k)
                .map(|(r, _)| r.clone())
                .collect();
            if let Err(error) = self.rewrite_index(&kept) {
                tracing::warn!(%error, "local history: cannot rewrite the index");
                return report;
            }
            let next_id = index.next_id;
            *index = Index::default();
            index.next_id = next_id;
            for revision in kept {
                index.add(revision);
            }
            report.revisions = removed;
        }
        // Contents without a revision: just dropped ones and crash leftovers.
        let referenced: HashSet<String> = index.blobs.keys().cloned().collect();
        let Ok(prefixes) = fs::read_dir(self.dir.join("objects")) else {
            return report;
        };
        for prefix in prefixes.flatten() {
            let Ok(files) = fs::read_dir(prefix.path()) else {
                continue;
            };
            let prefix_name = prefix.file_name().to_string_lossy().into_owned();
            for file in files.flatten() {
                if cancel.is_cancelled() {
                    report.cancelled = true;
                    return report;
                }
                let hash = format!("{prefix_name}{}", file.file_name().to_string_lossy());
                if referenced.contains(&hash) {
                    continue;
                }
                let size = file.metadata().map_or(0, |m| m.len());
                if fs::remove_file(file.path()).is_ok() {
                    report.blobs += 1;
                    report.bytes += size;
                }
            }
            let _ = fs::remove_dir(prefix.path());
        }
        report
    }

    fn rewrite_index(&self, revisions: &[Revision]) -> Result<(), HistoryError> {
        let temporary = self.dir.join("tmp").join("index.jsonl.part");
        let mut file = fs::File::create(&temporary).map_err(io("rewrite the history index"))?;
        let mut buffer = Vec::new();
        for revision in revisions {
            serde_json::to_writer(&mut buffer, revision)
                .map_err(|e| io("encode a revision")(std::io::Error::other(e)))?;
            buffer.push(b'\n');
        }
        file.write_all(&buffer)
            .and_then(|()| file.sync_all())
            .map_err(io("rewrite the history index"))?;
        drop(file);
        fs::rename(&temporary, self.dir.join("index.jsonl"))
            .map_err(io("replace the history index"))?;
        sync_dir(&self.dir);
        Ok(())
    }
}

/// How many snapshots between two retention passes.
const CLEANUP_EVERY: usize = 200;
/// Jobs waiting for the worker before callers wait for room.
const QUEUE: usize = 256;
/// How long a caller waits for room in a full queue before a warning is logged
/// (it keeps waiting).
const STALL_WARNING: Duration = Duration::from_secs(10);

enum Job {
    Snapshot {
        path: String,
        content: Vec<u8>,
        trigger: Trigger,
        label: Option<String>,
        now_ms: u64,
        reply: Option<mpsc::Sender<Result<Outcome, HistoryError>>>,
    },
    Cleanup {
        now_ms: u64,
    },
    Flush(mpsc::Sender<()>),
}

/// A thread that takes snapshots and runs retention for one [`Store`], so
/// callers never wait for disk. Snapshots are written in the order they were
/// submitted.
pub struct Worker {
    store: Arc<Store>,
    sender: Mutex<Option<SyncSender<Job>>>,
    thread: Mutex<Option<JoinHandle<()>>>,
    cancel: CancellationToken,
}

impl Worker {
    /// Starts the thread and a retention pass. `cancel` stops a pass that
    /// is running and ends the thread.
    pub fn start(store: Arc<Store>, cancel: CancellationToken, now_ms: u64) -> Self {
        let (sender, receiver) = mpsc::sync_channel(QUEUE);
        let thread = {
            let store = store.clone();
            let cancel = cancel.clone();
            std::thread::Builder::new()
                .name("local-history".into())
                .spawn(move || run(&store, &receiver, &cancel))
                .ok()
        };
        let worker = Self {
            store,
            sender: Mutex::new(Some(sender)),
            thread: Mutex::new(thread),
            cancel,
        };
        worker.cleanup(now_ms);
        worker
    }

    /// The store the worker writes to.
    pub fn store(&self) -> &Arc<Store> {
        &self.store
    }

    /// Queues `job`. A full queue is waited out (backpressure) for as long as
    /// the worker is alive: a snapshot is never dropped for being slow. Only a
    /// stopped worker (`shut_down`, or its thread gone) refuses the job, which
    /// is an error in the log, never silent. A wait longer than
    /// [`STALL_WARNING`] is logged once, so a stalled worker is visible.
    ///
    /// This blocks the calling thread. Every caller in `ferrule-core`
    /// (`Session` save, reload, rollback, refactoring, hunk rollback) runs
    /// inside `spawn_blocking`, never on the UI or the async executor; a
    /// caller on such a thread must go through `spawn_blocking` too. The
    /// worker takes no document lock, so a caller holding one cannot deadlock
    /// it.
    fn send(&self, mut job: Job) -> bool {
        let started = std::time::Instant::now();
        let mut warned = false;
        loop {
            {
                let guard = locked(&self.sender);
                let Some(sender) = guard.as_ref() else {
                    return false;
                };
                match sender.try_send(job) {
                    Ok(()) => return true,
                    Err(TrySendError::Disconnected(_)) => return false,
                    Err(TrySendError::Full(returned)) => job = returned,
                }
            }
            if !warned && started.elapsed() >= STALL_WARNING {
                warned = true;
                tracing::warn!(
                    "local history: the queue has been full for {STALL_WARNING:?}; \
                     the worker may be stalled (callers keep waiting, nothing is dropped)"
                );
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Queues a snapshot; returns at once unless the queue is full, when it
    /// waits for room (see `send`). `false`: it was not queued (the worker
    /// has stopped).
    pub fn snapshot(
        &self,
        path: &str,
        content: Vec<u8>,
        trigger: Trigger,
        label: Option<String>,
        now_ms: u64,
    ) -> bool {
        self.send(Job::Snapshot {
            path: path.to_owned(),
            content,
            trigger,
            label,
            now_ms,
            reply: None,
        })
    }

    /// Queues a snapshot and waits for its result. Blocks: call it from a
    /// blocking task.
    pub fn snapshot_wait(
        &self,
        path: &str,
        content: Vec<u8>,
        trigger: Trigger,
        label: Option<String>,
        now_ms: u64,
    ) -> Result<Outcome, HistoryError> {
        let (reply, answer) = mpsc::channel();
        let queued = self.send(Job::Snapshot {
            path: path.to_owned(),
            content,
            trigger,
            label,
            now_ms,
            reply: Some(reply),
        });
        if !queued {
            return Err(io("queue a snapshot")(std::io::Error::other(
                "the history worker is not accepting snapshots",
            )));
        }
        answer
            .recv()
            .map_err(|_| io("take a snapshot")(std::io::Error::other("the worker stopped")))?
    }

    /// Queues a retention pass.
    pub fn cleanup(&self, now_ms: u64) {
        self.send(Job::Cleanup { now_ms });
    }

    /// Waits until everything queued so far is on disk. Blocks.
    pub fn flush(&self) {
        let (reply, answer) = mpsc::channel();
        if self.send(Job::Flush(reply)) {
            let _ = answer.recv();
        }
    }

    /// Stops accepting snapshots, cancels a running pass, and waits up to
    /// `wait` for the thread (queued snapshots are still written unless
    /// cancelled). Returns whether the thread ended.
    pub fn shut_down(&self, wait: Duration) -> bool {
        // Dropping the sender ends the thread once the queue is empty.
        locked(&self.sender).take();
        let Some(thread) = locked(&self.thread).take() else {
            return true;
        };
        let deadline = std::time::Instant::now() + wait;
        while !thread.is_finished() {
            if std::time::Instant::now() >= deadline {
                self.cancel.cancel();
                // Put it back so a later call can wait again.
                *locked(&self.thread) = Some(thread);
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = thread.join();
        true
    }
}

fn run(store: &Store, receiver: &Receiver<Job>, cancel: &CancellationToken) {
    let mut since_cleanup = 0usize;
    while let Ok(job) = receiver.recv() {
        match job {
            Job::Snapshot {
                path,
                content,
                trigger,
                label,
                now_ms,
                reply,
            } => {
                let result = if cancel.is_cancelled() {
                    Err(io("take a snapshot")(std::io::Error::other("cancelled")))
                } else {
                    store.snapshot(&path, &content, trigger, label.as_deref(), now_ms)
                };
                if let Err(error) = &result {
                    tracing::warn!(%error, "local history: snapshot failed");
                }
                since_cleanup += 1;
                if since_cleanup >= CLEANUP_EVERY {
                    since_cleanup = 0;
                    store.cleanup(now_ms, cancel);
                }
                if let Some(reply) = reply {
                    let _ = reply.send(result);
                }
            }
            Job::Cleanup { now_ms } => {
                let report = store.cleanup(now_ms, cancel);
                tracing::debug!(?report, "local history cleanup");
            }
            Job::Flush(reply) => {
                let _ = reply.send(());
            }
        }
    }
}
