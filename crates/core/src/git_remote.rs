//! Fetch, pull and push of the open project's repository
//! (`ferrule_git::Repo::run_remote`): one operation at a time, each started by
//! an explicit command (`git_fetch`, `git_pull`, `git_push`), reported as
//! progress and finished events, cancellable.
//!
//! Nothing here runs on its own: no timer, no start-up fetch, no fetch after a
//! save or a checkout. Credentials are the user's credential helper and ssh
//! agent only; Ferrule asks for none, keeps none and logs none (see
//! `ferrule_git::redact`).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ferrule_git::{
    PullMode, RemoteError, RemoteFailureKind, RemoteOp, RemoteProgress, RemoteSummary,
};
use ferrule_ipc::{self as ipc, IpcError, IpcErrorKind};
use tokio_util::sync::CancellationToken;

use crate::events::{EventSink, SessionEvent};
use crate::git::GitState;
use crate::session::{Session, lock};

/// How long closing the project waits for a running operation to stop.
const STOP_WAIT: Duration = Duration::from_secs(5);
/// Progress lines that are only a percentage are sent at most this often.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);

/// The push dialog lists at most this many commits.
const OUTGOING_LIMIT: usize = 200;

struct Active {
    id: u32,
    operation: ipc::GitRemoteOperation,
    token: CancellationToken,
}

#[derive(Default)]
struct State {
    next_id: u32,
    active: Option<Active>,
}

/// The project's running remote operation, if any.
pub(crate) struct GitRemotes {
    state: Mutex<State>,
    sink: Arc<dyn EventSink>,
    git: Arc<GitState>,
    cancel: CancellationToken,
}

fn operation_of(op: &RemoteOp) -> ipc::GitRemoteOperation {
    match op {
        RemoteOp::Fetch { .. } => ipc::GitRemoteOperation::Fetch,
        RemoteOp::Pull { .. } => ipc::GitRemoteOperation::Pull,
        RemoteOp::Push { .. } => ipc::GitRemoteOperation::Push,
    }
}

fn kind_to_ipc(kind: RemoteFailureKind) -> ipc::GitRemoteErrorKind {
    use ipc::GitRemoteErrorKind as Out;
    match kind {
        RemoteFailureKind::Cancelled => Out::Cancelled,
        RemoteFailureKind::AuthFailed => Out::AuthFailed,
        RemoteFailureKind::Network => Out::Network,
        RemoteFailureKind::NonFastForward => Out::NonFastForward,
        RemoteFailureKind::NoUpstream => Out::NoUpstream,
        RemoteFailureKind::NoRemote => Out::NoRemote,
        RemoteFailureKind::DetachedHead => Out::DetachedHead,
        RemoteFailureKind::Conflicts => Out::Conflicts,
        RemoteFailureKind::LocalChanges => Out::LocalChanges,
        RemoteFailureKind::NotFastForward => Out::NotFastForward,
        RemoteFailureKind::GitMissing => Out::GitMissing,
        RemoteFailureKind::Other => Out::Other,
    }
}

fn error_to_ipc(error: RemoteError) -> ipc::GitRemoteError {
    ipc::GitRemoteError {
        kind: kind_to_ipc(error.kind),
        message: error.message,
        remote: error.remote,
        branch: error.branch,
    }
}

impl GitRemotes {
    /// `cancel` is cancelled when the project closes.
    pub fn new(
        sink: Arc<dyn EventSink>,
        git: Arc<GitState>,
        cancel: CancellationToken,
    ) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State::default()),
            sink,
            git,
            cancel,
        })
    }

    /// Cancels what is running and waits briefly for it to end. Returns
    /// whether nothing runs any more.
    pub async fn shut_down(&self) -> bool {
        self.cancel.cancel();
        let deadline = tokio::time::Instant::now() + STOP_WAIT;
        loop {
            if self.state.lock().map_or(true, |s| s.active.is_none()) {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    fn start(
        &self,
        operation: ipc::GitRemoteOperation,
    ) -> Result<(u32, CancellationToken), IpcError> {
        let mut state = lock(&self.state)?;
        if let Some(active) = &state.active {
            let what = match active.operation {
                ipc::GitRemoteOperation::Fetch => "fetch",
                ipc::GitRemoteOperation::Pull => "pull",
                ipc::GitRemoteOperation::Push => "push",
            };
            return Err(IpcError::new(
                IpcErrorKind::Conflict,
                format!("A {what} is still running. Wait for it or cancel it."),
            ));
        }
        state.next_id += 1;
        let id = state.next_id;
        let token = self.cancel.child_token();
        state.active = Some(Active {
            id,
            operation,
            token: token.clone(),
        });
        Ok((id, token))
    }

    fn finish(
        &self,
        id: u32,
        operation: ipc::GitRemoteOperation,
        outcome: Result<RemoteSummary, RemoteError>,
    ) {
        let (summary, error) = match outcome {
            Ok(summary) => (Some(summary.text), None),
            Err(error) => (None, Some(error_to_ipc(error))),
        };
        // The operation changed refs, files or the index (even a failed pull
        // can leave conflicts): look at the status again, locally.
        self.git.request_refresh();
        if let Ok(mut state) = self.state.lock() {
            state.active = None;
        }
        // Last: whoever sees this event can start the next operation.
        self.sink
            .emit(SessionEvent::GitRemoteFinished(ipc::GitRemoteFinished {
                id,
                operation,
                summary,
                error,
            }));
    }
}

fn progress_event(
    id: u32,
    operation: ipc::GitRemoteOperation,
    progress: &RemoteProgress,
) -> SessionEvent {
    SessionEvent::GitRemoteProgress(ipc::GitRemoteProgress {
        id,
        operation,
        phase: progress.phase.clone(),
        percent: progress.percent.map(u32::from),
        message: progress.message.clone(),
    })
}

impl Session {
    /// Fetches from a remote. Returns at once; progress and the end arrive as
    /// `git-remote-progress-event` and `git-remote-finished-event`. Runs only
    /// because this command was called.
    pub async fn git_fetch(
        &self,
        request: ipc::GitFetchRequest,
    ) -> Result<ipc::GitRemoteStarted, IpcError> {
        self.start_remote(RemoteOp::Fetch {
            remote: request.remote,
            prune: request.prune,
        })
        .await
    }

    /// Fetches and integrates the upstream of the current branch, as
    /// [`Session::git_fetch`] reports it.
    pub async fn git_pull(
        &self,
        request: ipc::GitPullRequest,
    ) -> Result<ipc::GitRemoteStarted, IpcError> {
        let mode = match request.mode {
            ipc::GitPullMode::Merge => PullMode::Merge,
            ipc::GitPullMode::Rebase => PullMode::Rebase,
            ipc::GitPullMode::FastForwardOnly => PullMode::FastForwardOnly,
        };
        self.start_remote(RemoteOp::Pull { mode }).await
    }

    /// Pushes the current branch (never forced), as [`Session::git_fetch`]
    /// reports it. A branch without upstream is refused with a `noUpstream`
    /// error unless `set_upstream` is set, which the caller does after the
    /// user confirmed.
    pub async fn git_push(
        &self,
        request: ipc::GitPushRequest,
    ) -> Result<ipc::GitRemoteStarted, IpcError> {
        self.start_remote(RemoteOp::Push {
            remote: request.remote,
            set_upstream: request.set_upstream,
        })
        .await
    }

    /// Cancels the running fetch, pull or push `id`. Git and what it started
    /// end; a pull that was cancelled half-way can leave the repository in
    /// the state git leaves it in.
    pub async fn git_remote_cancel(&self, id: u32) -> Result<(), IpcError> {
        let runtime = self.runtime()?;
        let token = lock(&runtime.git_remotes.state)?
            .active
            .as_ref()
            .filter(|active| active.id == id)
            .map(|active| active.token.clone());
        match token {
            Some(token) => {
                token.cancel();
                Ok(())
            }
            None => Err(IpcError::new(
                IpcErrorKind::NotFound,
                format!("no remote operation {id} is running"),
            )),
        }
    }

    /// The commits a push would send: `@{upstream}..HEAD`, from local data.
    /// Contacts nothing.
    pub async fn git_outgoing(&self) -> Result<ipc::GitOutgoing, IpcError> {
        let runtime = self.runtime()?;
        runtime.git.discovered(Duration::from_secs(10)).await;
        let (repo, _) = runtime.git.repo()?;
        let commits = tokio::task::spawn_blocking(move || repo.outgoing(OUTGOING_LIMIT))
            .await
            .map_err(|err| IpcError::new(IpcErrorKind::Internal, err.to_string()))?
            .map_err(crate::git::git_error)?;
        Ok(match commits {
            Some(commits) => ipc::GitOutgoing {
                has_upstream: true,
                commits: commits
                    .into_iter()
                    .map(|c| ipc::GitCommit {
                        id: c.id,
                        short_id: c.short_id,
                        author: c.author,
                        email: c.email,
                        time: crate::git::seconds(c.time),
                        subject: c.subject,
                        parents: u32::try_from(c.parents.len()).unwrap_or(u32::MAX),
                    })
                    .collect(),
            },
            None => ipc::GitOutgoing {
                has_upstream: false,
                commits: Vec::new(),
            },
        })
    }

    async fn start_remote(&self, op: RemoteOp) -> Result<ipc::GitRemoteStarted, IpcError> {
        let runtime = self.runtime()?;
        runtime.git.discovered(Duration::from_secs(10)).await;
        let (repo, _) = runtime.git.repo()?;
        let remotes = runtime.git_remotes.clone();
        let operation = operation_of(&op);
        let (id, token) = remotes.start(operation)?;
        tracing::info!(id, operation = op.name(), "git remote operation started");
        tokio::task::spawn_blocking(move || {
            let mut last = None::<Instant>;
            let outcome = repo.run_remote(
                &op,
                &mut |progress| {
                    // Lines that only move a percentage are thinned out; the
                    // rest (what changed, what was rejected) always go.
                    if progress.percent.is_some()
                        && progress.percent != Some(100)
                        && last.is_some_and(|at| at.elapsed() < PROGRESS_EVERY)
                    {
                        return;
                    }
                    last = Some(Instant::now());
                    remotes.sink.emit(progress_event(id, operation, progress));
                },
                &|| token.is_cancelled(),
            );
            remotes.finish(id, operation, outcome);
        });
        Ok(ipc::GitRemoteStarted { id })
    }
}
