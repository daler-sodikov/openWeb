//! Fetch, pull and push: the only code in this crate that reaches the
//! network, and only when a caller asks for one operation by name. Nothing
//! here runs on its own.
//!
//! Credentials are the user's business: `git` is started with its prompts
//! off, so it uses the credential helper, the ssh agent or the keys the user
//! already configured, and fails with [`RemoteFailureKind::AuthFailed`] when
//! they do not suffice. Ferrule asks for, stores and logs no credential, and
//! text taken from git's output has the user and password of any URL removed
//! before it leaves this module.
//!
//! A run is cancellable: the `git` process and everything it started (hooks,
//! `ssh`, the transport helpers) end together.

use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

use crate::error::GitError;
use crate::log::{Commit, LOG_FORMAT, parse_log};
use crate::repo::Repo;

/// How often a running command is checked for cancellation and output.
const POLL: Duration = Duration::from_millis(20);
/// How much of a command's text is kept for the summary and for errors.
const KEEP_LINES: usize = 200;

/// How `pull` combines the remote branch with the local one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PullMode {
    /// Merge (a merge commit when the histories diverged).
    Merge,
    /// Replay the local commits on top of the remote ones.
    Rebase,
    /// Only fast-forward; refuse when the histories diverged.
    FastForwardOnly,
}

/// One operation on a remote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteOp {
    /// Download new commits and branches; the working tree stays as it is.
    Fetch {
        /// The remote; `None` is the upstream's, else `origin`, else the only
        /// remote, else all of them.
        remote: Option<String>,
        /// Delete remote-tracking branches that no longer exist there.
        prune: bool,
    },
    /// Fetch the upstream of the current branch and integrate it.
    Pull {
        /// How to integrate.
        mode: PullMode,
    },
    /// Send the current branch to its upstream, or, with `set_upstream`, to a
    /// remote under the same name, making that its upstream. Never forces.
    Push {
        /// The remote for a first push; `None` is `origin`, else the only
        /// remote. Ignored when the branch has an upstream.
        remote: Option<String>,
        /// Make the pushed branch track its remote branch. Needed when the
        /// branch has no upstream, and only then; the caller sets it after
        /// the user confirmed.
        set_upstream: bool,
    },
}

impl RemoteOp {
    /// The subcommand's name.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Fetch { .. } => "fetch",
            Self::Pull { .. } => "pull",
            Self::Push { .. } => "push",
        }
    }
}

/// A line of what git reports while it works.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteProgress {
    /// What it is doing (`Receiving objects`), when the line is a progress
    /// line.
    pub phase: Option<String>,
    /// How far, in percent, when the line says so.
    pub percent: Option<u8>,
    /// The whole line, with any URL credentials removed.
    pub message: String,
}

/// Why an operation did not complete.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteFailureKind {
    /// The caller cancelled it.
    Cancelled,
    /// The remote refused the credentials, or there were none: no helper
    /// knew them, or the ssh key was not available.
    AuthFailed,
    /// The remote could not be reached (name, connection, repository path).
    Network,
    /// A push was rejected because the remote has commits the local branch
    /// does not (fetch and integrate first).
    NonFastForward,
    /// The current branch has no upstream. Push can set one when asked.
    NoUpstream,
    /// There is no remote to use, or the named one does not exist.
    NoRemote,
    /// HEAD is not on a branch.
    DetachedHead,
    /// A pull stopped on conflicts; resolve them in the working tree.
    Conflicts,
    /// A pull would overwrite local changes (or a rebase needs a clean
    /// tree).
    LocalChanges,
    /// A fast-forward-only pull found diverged histories.
    NotFastForward,
    /// `git` could not be started.
    GitMissing,
    /// Anything else; the message has what git said.
    Other,
}

/// An operation that did not complete.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct RemoteError {
    /// What went wrong.
    pub kind: RemoteFailureKind,
    /// A sentence, or what git said (credentials removed).
    pub message: String,
    /// The remote involved, when known (for `NoUpstream`: the one a first
    /// push would use).
    pub remote: Option<String>,
    /// The branch involved, when known.
    pub branch: Option<String>,
}

impl RemoteError {
    fn new(kind: RemoteFailureKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            remote: None,
            branch: None,
        }
    }
}

/// What a finished operation said, for a notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteSummary {
    /// Git's own report (`Updating a..b`, `To …`, the new branches),
    /// credentials removed. Empty when git had nothing to say.
    pub text: String,
}

/// The upstream of a local branch.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Upstream {
    remote: String,
    /// The full ref on the remote (`refs/heads/main`).
    merge: String,
}

/// Removes the user and password from every `scheme://user:password@host`
/// in `text`.
pub fn redact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let (head, tail) = rest.split_at(at + 3);
        out.push_str(head);
        let authority_end = tail
            .find(|c: char| c == '/' || c == '?' || c == '#' || c.is_whitespace())
            .unwrap_or(tail.len());
        let authority = &tail[..authority_end];
        match authority.rfind('@') {
            Some(i) => out.push_str(&authority[i + 1..]),
            None => out.push_str(authority),
        }
        rest = &tail[authority_end..];
    }
    out.push_str(rest);
    out
}

/// Reads the phase and percentage out of a progress line such as
/// `Receiving objects:  45% (9/20), 1.2 MiB | 2.0 MiB/s`.
fn parse_progress(line: &str) -> RemoteProgress {
    let message = redact(line.trim());
    let body = message.strip_prefix("remote: ").unwrap_or(&message);
    let mut phase = None;
    let mut percent = None;
    if let Some((head, tail)) = body.split_once(':')
        && let Some(end) = tail.find('%')
        && let Ok(value) = tail[..end].trim().parse::<u8>()
        && value <= 100
    {
        phase = Some(head.trim().to_owned());
        percent = Some(value);
    }
    RemoteProgress {
        phase,
        percent,
        message,
    }
}

/// The failure kind git's output says. `op` matters where one phrase means
/// different things.
fn classify_remote(op: &RemoteOp, output: &str) -> RemoteFailureKind {
    let has = |needle: &str| output.contains(needle);
    if has("Authentication failed")
        || has("could not read Username")
        || has("could not read Password")
        || has("terminal prompts disabled")
        || has("Permission denied (")
        || has("Host key verification failed")
        || has("error: The requested URL returned error: 401")
        || has("error: The requested URL returned error: 403")
    {
        RemoteFailureKind::AuthFailed
    } else if has("CONFLICT (")
        || has("Automatic merge failed")
        || has("Resolve all conflicts manually")
        || has("could not apply ")
    {
        RemoteFailureKind::Conflicts
    } else if has("Not possible to fast-forward") {
        RemoteFailureKind::NotFastForward
    } else if has("would be overwritten by merge")
        || has("Please commit or stash them")
        || has("You have unstaged changes")
        || has("cannot pull with rebase")
        || has("Your local changes to the following files would be overwritten")
    {
        RemoteFailureKind::LocalChanges
    } else if matches!(op, RemoteOp::Push { .. })
        && (has("non-fast-forward")
            || has("fetch first")
            || has("Updates were rejected because")
            || has("(stale info)"))
    {
        RemoteFailureKind::NonFastForward
    } else if has("has no upstream branch")
        || has("There is no tracking information for the current branch")
        || has("No configured push destination")
    {
        RemoteFailureKind::NoUpstream
    } else if has("You are not currently on a branch") {
        RemoteFailureKind::DetachedHead
    } else if has("No such remote") {
        RemoteFailureKind::NoRemote
    } else if has("Could not resolve host")
        || has("unable to access")
        || has("Connection refused")
        || has("Connection timed out")
        || has("Network is unreachable")
        || has("does not appear to be a git repository")
        || has("Could not read from remote repository")
    {
        RemoteFailureKind::Network
    } else {
        RemoteFailureKind::Other
    }
}

/// What the reader threads hand to the waiting loop.
struct Line {
    text: String,
    /// From stderr (progress and errors) rather than stdout.
    stderr: bool,
}

/// Splits a stream into lines at `\n` and `\r` (git redraws progress with a
/// bare `\r`) and sends them.
fn read_lines(
    mut stream: impl Read + Send + 'static,
    stderr: bool,
    tx: mpsc::Sender<Line>,
) -> JoinHandle<()> {
    std::thread::spawn(move || {
        let mut pending = Vec::new();
        let mut chunk = [0u8; 4096];
        let flush = |pending: &mut Vec<u8>| {
            if pending.iter().any(|b| !b.is_ascii_whitespace()) {
                let text = String::from_utf8_lossy(pending).into_owned();
                let _ = tx.send(Line { text, stderr });
            }
            pending.clear();
        };
        loop {
            match stream.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    for &byte in &chunk[..n] {
                        if byte == b'\n' || byte == b'\r' {
                            flush(&mut pending);
                        } else {
                            pending.push(byte);
                        }
                    }
                }
            }
        }
        flush(&mut pending);
    })
}

impl Repo {
    /// The names of the repository's remotes.
    pub fn remotes(&self) -> Result<Vec<String>, GitError> {
        Ok(self
            .text(&["remote"])?
            .lines()
            .map(|l| l.trim().to_owned())
            .filter(|l| !l.is_empty())
            .collect())
    }

    /// The commits `git push` would send: those of `HEAD` the upstream does
    /// not have (`@{upstream}..HEAD`), newest first, at most `limit`. `None`
    /// when the branch has no upstream, or its remote-tracking branch does
    /// not exist (never fetched). Reads local data only; never contacts the
    /// remote.
    pub fn outgoing(&self, limit: usize) -> Result<Option<Vec<Commit>>, GitError> {
        let limit = format!("-n{limit}");
        match self.text(&["log", LOG_FORMAT, limit.as_str(), "@{upstream}..HEAD"]) {
            Ok(out) => Ok(Some(parse_log(&out))),
            // No upstream, a missing remote-tracking branch, or no commits.
            Err(GitError::Failed { .. }) => Ok(None),
            Err(err) => Err(err),
        }
    }

    /// The checked-out branch, `None` when HEAD is detached.
    pub fn current_branch(&self) -> Result<Option<String>, GitError> {
        match self.text(&["symbolic-ref", "--short", "-q", "HEAD"]) {
            Ok(name) => Ok(Some(name.trim().to_owned()).filter(|n| !n.is_empty())),
            Err(GitError::Failed { .. }) => Ok(None),
            Err(err) => Err(err),
        }
    }

    fn config(&self, key: &str) -> Result<Option<String>, GitError> {
        match self.text(&["config", "--get", key]) {
            Ok(value) => Ok(Some(value.trim().to_owned()).filter(|v| !v.is_empty())),
            // Exit code 1: not set.
            Err(GitError::Failed { .. }) => Ok(None),
            Err(err) => Err(err),
        }
    }

    fn upstream(&self, branch: &str) -> Result<Option<Upstream>, GitError> {
        let remote = self.config(&format!("branch.{branch}.remote"))?;
        let merge = self.config(&format!("branch.{branch}.merge"))?;
        Ok(match (remote, merge) {
            (Some(remote), Some(merge)) => Some(Upstream { remote, merge }),
            _ => None,
        })
    }

    /// The remote a first push or a fetch uses: `requested` when given (it
    /// must exist), else `origin`, else the only one.
    fn pick_remote(
        &self,
        requested: Option<&str>,
        remotes: &[String],
    ) -> Result<String, RemoteError> {
        if let Some(name) = requested {
            // Checked against the list, so a name can never be taken for an
            // option.
            return remotes.iter().find(|r| *r == name).cloned().ok_or_else(|| {
                RemoteError::new(
                    RemoteFailureKind::NoRemote,
                    format!("This repository has no remote named '{name}'."),
                )
            });
        }
        if remotes.iter().any(|r| r == "origin") {
            return Ok("origin".to_owned());
        }
        match remotes {
            [only] => Ok(only.clone()),
            [] => Err(RemoteError::new(
                RemoteFailureKind::NoRemote,
                "This repository has no remote. Add one with `git remote add`.",
            )),
            _ => Err(RemoteError::new(
                RemoteFailureKind::NoRemote,
                "This repository has several remotes and none is called origin; choose one.",
            )),
        }
    }

    /// Runs `op`, calling `on_progress` for each line git prints while it
    /// works, and ending the run (and everything it started) as soon as
    /// `cancelled` returns true. Blocks until it is over.
    ///
    /// A failure to start or a check that the operation cannot work (no
    /// upstream, a detached HEAD, an unknown remote) is reported before
    /// anything is sent.
    pub fn run_remote(
        &self,
        op: &RemoteOp,
        on_progress: &mut dyn FnMut(&RemoteProgress),
        cancelled: &dyn Fn() -> bool,
    ) -> Result<RemoteSummary, RemoteError> {
        let git_err = |err: GitError| match err {
            GitError::NotInstalled { program, message } => RemoteError::new(
                RemoteFailureKind::GitMissing,
                format!("cannot run git ({program}): {message}"),
            ),
            other => RemoteError::new(RemoteFailureKind::Other, other.to_string()),
        };
        let remotes = self.remotes().map_err(git_err)?;
        let branch = self.current_branch().map_err(git_err)?;
        let args = self.plan(op, &remotes, branch.as_deref())?;
        if cancelled() {
            return Err(RemoteError::new(RemoteFailureKind::Cancelled, "Cancelled."));
        }
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        self.spawn_and_wait(op, &refs, on_progress, cancelled)
    }

    /// The arguments of `op`, or why it cannot run.
    fn plan(
        &self,
        op: &RemoteOp,
        remotes: &[String],
        branch: Option<&str>,
    ) -> Result<Vec<String>, RemoteError> {
        let git_err = |err: GitError| RemoteError::new(RemoteFailureKind::Other, err.to_string());
        let need_branch = || {
            branch.ok_or_else(|| {
                RemoteError::new(
                    RemoteFailureKind::DetachedHead,
                    "HEAD is not on a branch. Check out a branch first.",
                )
            })
        };
        let mut args: Vec<String> = Vec::new();
        match op {
            RemoteOp::Fetch { remote, prune } => {
                args.extend(["fetch".into(), "--progress".into()]);
                if *prune {
                    args.push("--prune".into());
                }
                let upstream_remote = match branch {
                    Some(b) => self.upstream(b).map_err(git_err)?.map(|u| u.remote),
                    None => None,
                };
                match remote {
                    Some(_) => args.push(self.pick_remote(remote.as_deref(), remotes)?),
                    None => match upstream_remote.filter(|r| remotes.contains(r)) {
                        Some(r) => args.push(r),
                        None if remotes.len() > 1 && !remotes.iter().any(|r| r == "origin") => {
                            args.push("--all".into());
                        }
                        None => args.push(self.pick_remote(None, remotes)?),
                    },
                }
            }
            RemoteOp::Pull { mode } => {
                let branch = need_branch()?;
                if self.upstream(branch).map_err(git_err)?.is_none() {
                    let mut error = RemoteError::new(
                        RemoteFailureKind::NoUpstream,
                        format!("The branch '{branch}' has no upstream branch to pull from."),
                    );
                    error.branch = Some(branch.to_owned());
                    return Err(error);
                }
                args.extend(["pull".into(), "--progress".into()]);
                args.push(
                    match mode {
                        PullMode::Merge => "--no-rebase",
                        PullMode::Rebase => "--rebase",
                        PullMode::FastForwardOnly => "--ff-only",
                    }
                    .into(),
                );
                if *mode == PullMode::Merge {
                    args.push("--no-edit".into());
                }
            }
            RemoteOp::Push {
                remote,
                set_upstream,
            } => {
                let branch = need_branch()?;
                args.extend(["push".into(), "--progress".into()]);
                match self.upstream(branch).map_err(git_err)? {
                    Some(upstream) if remotes.contains(&upstream.remote) => {
                        args.push(upstream.remote);
                        args.push(format!("{branch}:{}", upstream.merge));
                    }
                    _ => {
                        let target = self.pick_remote(remote.as_deref(), remotes)?;
                        if !*set_upstream {
                            let mut error = RemoteError::new(
                                RemoteFailureKind::NoUpstream,
                                format!(
                                    "The branch '{branch}' has no upstream branch. Push it to \
                                     '{target}' and make that its upstream?"
                                ),
                            );
                            error.remote = Some(target);
                            error.branch = Some(branch.to_owned());
                            return Err(error);
                        }
                        args.extend(["--set-upstream".into(), target, branch.to_owned()]);
                    }
                }
            }
        }
        Ok(args)
    }

    fn spawn_and_wait(
        &self,
        op: &RemoteOp,
        args: &[&str],
        on_progress: &mut dyn FnMut(&RemoteProgress),
        cancelled: &dyn Fn() -> bool,
    ) -> Result<RemoteSummary, RemoteError> {
        // `core.askPass=` (empty) switches the configured askpass program
        // off; the environment variables are removed for the same reason.
        let mut full: Vec<&str> = vec!["-c", "core.askPass="];
        full.extend(args);
        let mut cmd: Command = self.git.command(&self.root, &full);
        cmd.env("GIT_EDITOR", "true")
            .env("GIT_MERGE_AUTOEDIT", "no")
            // Git Credential Manager: no sign-in window.
            .env("GCM_INTERACTIVE", "never")
            .env_remove("GIT_ASKPASS")
            .env_remove("SSH_ASKPASS");
        // ssh must not ask for a password or a host key on a terminal either,
        // unless the user chose how ssh is started.
        if std::env::var_os("GIT_SSH_COMMAND").is_none() && std::env::var_os("GIT_SSH").is_none() {
            cmd.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        let mut child = cmd.spawn().map_err(|err| {
            RemoteError::new(
                RemoteFailureKind::GitMissing,
                format!("cannot run git: {err}"),
            )
        })?;
        #[cfg(unix)]
        let tree = ferrule_process::ProcessTree::group(child.id());
        #[cfg(windows)]
        let tree = ferrule_process::ProcessTree::job(
            std::os::windows::io::AsRawHandle::as_raw_handle(&child),
        );
        let (tx, rx) = mpsc::channel();
        let readers: Vec<JoinHandle<()>> = [
            child
                .stdout
                .take()
                .map(|s| read_lines(s, false, tx.clone())),
            child.stderr.take().map(|s| read_lines(s, true, tx.clone())),
        ]
        .into_iter()
        .flatten()
        .collect();
        drop(tx);

        let mut kept: Vec<String> = Vec::new();
        let mut stdout_kept: Vec<String> = Vec::new();
        let mut take = |line: Line, on_progress: &mut dyn FnMut(&RemoteProgress)| {
            let progress = parse_progress(&line.text);
            if progress.percent.is_none() {
                let target = if line.stderr {
                    &mut kept
                } else {
                    &mut stdout_kept
                };
                if target.len() < KEEP_LINES {
                    target.push(progress.message.clone());
                }
            }
            on_progress(&progress);
        };

        let mut was_cancelled = false;
        let status = loop {
            while let Ok(line) = rx.try_recv() {
                take(line, on_progress);
            }
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) => {}
                Err(_) => break None,
            }
            if cancelled() {
                was_cancelled = true;
                match &tree {
                    Some(tree) => tree.kill(),
                    None => {
                        let _ = child.kill();
                    }
                }
                let _ = child.wait();
                break None;
            }
            std::thread::sleep(POLL);
        };
        for reader in readers {
            let _ = reader.join();
        }
        while let Ok(line) = rx.try_recv() {
            take(line, on_progress);
        }
        if was_cancelled {
            return Err(RemoteError::new(RemoteFailureKind::Cancelled, "Cancelled."));
        }
        match status {
            Some(status) if status.success() => {
                let mut text = stdout_kept;
                text.extend(kept);
                Ok(RemoteSummary {
                    text: text.join("\n"),
                })
            }
            _ => {
                let all = format!("{}\n{}", kept.join("\n"), stdout_kept.join("\n"));
                let kind = classify_remote(op, &all);
                let tail: Vec<&str> = kept.iter().rev().take(6).map(String::as_str).collect();
                let message = if tail.is_empty() {
                    format!("git {} failed.", op.name())
                } else {
                    tail.into_iter().rev().collect::<Vec<_>>().join("\n")
                };
                Err(RemoteError::new(kind, message))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push() -> RemoteOp {
        RemoteOp::Push {
            remote: None,
            set_upstream: false,
        }
    }

    #[test]
    fn credentials_are_removed_from_urls() {
        assert_eq!(
            redact("fatal: unable to access 'https://user:s3cret@example.com/a/b.git/': 403"),
            "fatal: unable to access 'https://example.com/a/b.git/': 403"
        );
        assert_eq!(
            redact("To https://x-access-token:ghp_abc123@github.com/o/r.git\n * [new branch]"),
            "To https://github.com/o/r.git\n * [new branch]"
        );
        assert_eq!(
            redact("remote: https://tok@host and ssh://git@host:22/r"),
            "remote: https://host and ssh://host:22/r"
        );
        // Nothing to remove.
        assert_eq!(
            redact("From /tmp/x\n a..b main -> origin/main"),
            "From /tmp/x\n a..b main -> origin/main"
        );
        assert_eq!(redact("git@github.com:o/r.git"), "git@github.com:o/r.git");
    }

    #[test]
    fn progress_lines_give_phase_and_percent() {
        let p = parse_progress("Receiving objects:  45% (9/20), 1.2 MiB | 2.0 MiB/s");
        assert_eq!(p.phase.as_deref(), Some("Receiving objects"));
        assert_eq!(p.percent, Some(45));
        let p = parse_progress("remote: Counting objects: 100% (5/5), done.");
        assert_eq!(p.phase.as_deref(), Some("Counting objects"));
        assert_eq!(p.percent, Some(100));
        let p = parse_progress("From /tmp/remote");
        assert_eq!((p.phase, p.percent), (None, None));
        assert_eq!(p.message, "From /tmp/remote");
        // A URL with a password never reaches a message.
        let p = parse_progress("From https://u:pw@host/r.git");
        assert_eq!(p.message, "From https://host/r.git");
    }

    #[test]
    fn failures_are_recognized() {
        use RemoteFailureKind as K;
        let fetch = RemoteOp::Fetch {
            remote: None,
            prune: false,
        };
        let pull = RemoteOp::Pull {
            mode: PullMode::Merge,
        };
        let rejected = "! [rejected]        main -> main (non-fast-forward)\nerror: failed to push";
        assert_eq!(classify_remote(&push(), rejected), K::NonFastForward);
        assert_eq!(
            classify_remote(&push(), "! [rejected] main -> main (fetch first)"),
            K::NonFastForward
        );
        assert_eq!(
            classify_remote(
                &fetch,
                "fatal: could not read Username for 'https://h': terminal prompts disabled"
            ),
            K::AuthFailed
        );
        assert_eq!(
            classify_remote(
                &fetch,
                "git@h: Permission denied (publickey).\nfatal: Could not read from remote repository."
            ),
            K::AuthFailed
        );
        assert_eq!(
            classify_remote(
                &fetch,
                "fatal: unable to access 'https://h/': Could not resolve host: h"
            ),
            K::Network
        );
        assert_eq!(
            classify_remote(
                &pull,
                "CONFLICT (content): Merge conflict in a.txt\nAutomatic merge failed"
            ),
            K::Conflicts
        );
        assert_eq!(
            classify_remote(&pull, "fatal: Not possible to fast-forward, aborting."),
            K::NotFastForward
        );
        assert_eq!(
            classify_remote(
                &pull,
                "error: Your local changes to the following files would be overwritten by merge:\n\ta.txt"
            ),
            K::LocalChanges
        );
        assert_eq!(classify_remote(&pull, "fatal: something odd"), K::Other);
        // "non-fast-forward" only means a rejection for a push.
        assert_eq!(classify_remote(&pull, "non-fast-forward"), K::Other);
    }
}
