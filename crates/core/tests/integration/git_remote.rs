//! Fetch, pull and push through the session against a local bare repository:
//! results as events, one operation at a time, cancel, closing the project,
//! and proof that nothing touches a remote unless a command asks for it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ferrule_core::{EventSink, Session, SessionConfig, SessionEvent};
use ferrule_ipc::{
    GitFetchRequest, GitPullMode, GitPullRequest, GitPushRequest, GitRemoteErrorKind,
    GitRemoteFinished, GitRemoteOperation, IpcErrorKind,
};

#[derive(Default)]
struct Events(Mutex<Vec<SessionEvent>>);

impl EventSink for Events {
    fn emit(&self, event: SessionEvent) {
        self.0.lock().unwrap().push(event);
    }
}

impl Events {
    fn finished(&self, id: u32) -> Option<GitRemoteFinished> {
        self.0.lock().unwrap().iter().find_map(|event| match event {
            SessionEvent::GitRemoteFinished(done) if done.id == id => Some(done.clone()),
            _ => None,
        })
    }

    fn remote_events(&self) -> usize {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter(|e| {
                matches!(
                    e,
                    SessionEvent::GitRemoteProgress(_) | SessionEvent::GitRemoteFinished(_)
                )
            })
            .count()
    }

    async fn wait(&self, id: u32) -> GitRemoteFinished {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(done) = self.finished(id) {
                return done;
            }
            assert!(Instant::now() < deadline, "operation {id} did not finish");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn identity(dir: &Path) {
    git(dir, &["config", "user.name", "Test User"]);
    git(dir, &["config", "user.email", "test@example.com"]);
    git(dir, &["config", "commit.gpgsign", "false"]);
    git(dir, &["config", "core.hooksPath", ".git/hooks"]);
    git(dir, &["config", "core.autocrlf", "false"]);
}

fn commit(dir: &Path, file: &str, text: &str) {
    fs::write(dir.join(file), text).unwrap();
    git(dir, &["add", file]);
    git(dir, &["commit", "-q", "-m", &format!("Add {file}")]);
}

struct Fixture {
    tmp: tempfile::TempDir,
    bare: PathBuf,
    work: PathBuf,
    other: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        let bare = root.join("remote.git");
        let seed = root.join("seed");
        fs::create_dir_all(&seed).unwrap();
        git(&root, &["init", "-q", "--bare", "-b", "main", "remote.git"]);
        git(&seed, &["init", "-q", "-b", "main"]);
        identity(&seed);
        commit(&seed, "a.txt", "one\n");
        git(&seed, &["remote", "add", "origin", bare.to_str().unwrap()]);
        git(&seed, &["push", "-q", "-u", "origin", "main"]);
        let clone = |name: &str| {
            // autocrlf off from the first checkout: with Git for Windows' default
            // (true) the clone would write a.txt with CRLF and, once `identity`
            // turned autocrlf off, git would see the file as modified and refuse
            // `pull --rebase` ("You have unstaged changes").
            git(
                &root,
                &[
                    "clone",
                    "-q",
                    "-c",
                    "core.autocrlf=false",
                    bare.to_str().unwrap(),
                    name,
                ],
            );
            let dir = root.join(name);
            identity(&dir);
            dir
        };
        let work = clone("work");
        let other = clone("other");
        Self {
            tmp,
            bare,
            work,
            other,
        }
    }

    fn remote_main(&self) -> String {
        git(&self.bare, &["rev-parse", "main"])
    }

    fn other_pushes(&self, file: &str) {
        commit(&self.other, file, "from other\n");
        git(&self.other, &["push", "-q", "origin", "main"]);
    }

    async fn open(&self) -> (Arc<Session>, Arc<Events>) {
        let events = Arc::new(Events::default());
        let data = self.tmp.path().join("data");
        let s = Session::with_config(SessionConfig::new(data), events.clone()).unwrap();
        s.open_project(self.work.to_string_lossy().into_owned())
            .await
            .unwrap();
        (s, events)
    }
}

fn fetch() -> GitFetchRequest {
    GitFetchRequest {
        remote: None,
        prune: false,
    }
}

fn push(set_upstream: bool) -> GitPushRequest {
    GitPushRequest {
        remote: None,
        set_upstream,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn fetch_reports_progress_and_finishes_without_error() {
    let f = Fixture::new();
    f.other_pushes("b.txt");
    let (s, events) = f.open().await;
    let started = s.git_fetch(fetch()).await.unwrap();
    let done = events.wait(started.id).await;
    assert_eq!(done.operation, GitRemoteOperation::Fetch);
    assert!(done.error.is_none(), "{done:?}");
    assert_eq!(git(&f.work, &["rev-parse", "origin/main"]), f.remote_main());
    assert!(
        events
            .0
            .lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, SessionEvent::GitRemoteProgress(p) if p.id == started.id)),
        "at least one progress event"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn pull_with_rebase_and_push_through_the_session() {
    let f = Fixture::new();
    commit(&f.work, "local.txt", "mine\n");
    f.other_pushes("b.txt");
    let (s, events) = f.open().await;

    let pull = s
        .git_pull(GitPullRequest {
            mode: GitPullMode::Rebase,
        })
        .await
        .unwrap();
    let done = events.wait(pull.id).await;
    assert_eq!(done.operation, GitRemoteOperation::Pull);
    assert!(done.error.is_none(), "{done:?}");
    assert!(f.work.join("b.txt").exists());

    let pushed = s.git_push(push(false)).await.unwrap();
    let done = events.wait(pushed.id).await;
    assert!(done.error.is_none(), "{done:?}");
    assert_eq!(f.remote_main(), git(&f.work, &["rev-parse", "HEAD"]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rejected_push_is_an_error_event_and_sends_nothing() {
    let f = Fixture::new();
    f.other_pushes("b.txt");
    let remote = f.remote_main();
    commit(&f.work, "local.txt", "mine\n");
    let (s, events) = f.open().await;
    let started = s.git_push(push(false)).await.unwrap();
    let done = events.wait(started.id).await;
    let error = done.error.expect("rejected");
    assert_eq!(error.kind, GitRemoteErrorKind::NonFastForward);
    assert_eq!(f.remote_main(), remote);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_branch_without_upstream_needs_the_confirmation_flag() {
    let f = Fixture::new();
    git(&f.work, &["switch", "-q", "-c", "feature"]);
    commit(&f.work, "feature.txt", "x\n");
    let (s, events) = f.open().await;

    let started = s.git_push(push(false)).await.unwrap();
    let error = events.wait(started.id).await.error.expect("refused");
    assert_eq!(error.kind, GitRemoteErrorKind::NoUpstream);
    assert_eq!(error.remote.as_deref(), Some("origin"));
    assert_eq!(error.branch.as_deref(), Some("feature"));
    assert!(
        !git(&f.bare, &["for-each-ref", "--format=%(refname)"]).contains("feature"),
        "nothing was sent"
    );

    let started = s.git_push(push(true)).await.unwrap();
    let done = events.wait(started.id).await;
    assert!(done.error.is_none(), "{done:?}");
    assert_eq!(
        git(&f.work, &["rev-parse", "--abbrev-ref", "feature@{u}"]),
        "origin/feature"
    );
}

/// A `pre-push` hook that signals it started and then takes 30 s.
fn slow_pre_push(work: &Path) -> PathBuf {
    let hooks = work.join(".git").join("hooks");
    fs::create_dir_all(&hooks).unwrap();
    let started = work.join("hook-started");
    let script = format!(
        "#!/bin/sh\ntouch '{}'\nsleep 30\n",
        started.display().to_string().replace('\\', "/"),
    );
    let hook = hooks.join("pre-push");
    fs::write(&hook, script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    }
    started
}

async fn wait_for(path: &Path) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !path.exists() {
        assert!(
            Instant::now() < deadline,
            "{} never appeared",
            path.display()
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn one_operation_at_a_time_and_cancel_ends_the_running_one() {
    let f = Fixture::new();
    commit(&f.work, "local.txt", "mine\n");
    let remote = f.remote_main();
    let started_marker = slow_pre_push(&f.work);
    let (s, events) = f.open().await;

    let pushing = s.git_push(push(false)).await.unwrap();
    wait_for(&started_marker).await;

    // A second operation is refused while the first runs.
    let busy = s.git_fetch(fetch()).await.unwrap_err();
    assert_eq!(busy.kind, IpcErrorKind::Conflict);
    // An unknown id is not found.
    let unknown = s.git_remote_cancel(pushing.id + 99).await.unwrap_err();
    assert_eq!(unknown.kind, IpcErrorKind::NotFound);

    let began = Instant::now();
    s.git_remote_cancel(pushing.id).await.unwrap();
    let done = events.wait(pushing.id).await;
    assert!(began.elapsed() < Duration::from_secs(10));
    assert_eq!(
        done.error.expect("cancelled").kind,
        GitRemoteErrorKind::Cancelled
    );
    assert_eq!(f.remote_main(), remote, "nothing was pushed");

    // The slot is free again.
    let next = s.git_fetch(fetch()).await.unwrap();
    assert!(events.wait(next.id).await.error.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn closing_the_project_cancels_a_running_operation() {
    let f = Fixture::new();
    commit(&f.work, "local.txt", "mine\n");
    let started_marker = slow_pre_push(&f.work);
    let (s, events) = f.open().await;
    let pushing = s.git_push(push(false)).await.unwrap();
    wait_for(&started_marker).await;

    let began = Instant::now();
    s.close_project().await.unwrap();
    assert!(began.elapsed() < Duration::from_secs(15));
    let done = events.wait(pushing.id).await;
    assert_eq!(
        done.error.expect("cancelled").kind,
        GitRemoteErrorKind::Cancelled
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_touches_the_remote_unless_a_command_asks() {
    let f = Fixture::new();
    // The remote is ahead of the clone, and the clone is ahead of the remote:
    // a fetch, a pull or a push at any point would change one side.
    f.other_pushes("b.txt");
    commit(&f.work, "local.txt", "mine\n");
    let remote_before = f.remote_main();
    let tracking_before = git(&f.work, &["rev-parse", "origin/main"]);
    let head_before = git(&f.work, &["rev-parse", "HEAD"]);

    let (s, events) = f.open().await;
    // Everything the app does by itself: open the project, discover and
    // refresh Git, see files change on disk, ask for the status.
    s.git_status().await.unwrap();
    fs::write(f.work.join("new.txt"), "untracked\n").unwrap();
    s.git_refresh().await.unwrap();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    s.git_status().await.unwrap();

    assert_eq!(f.remote_main(), remote_before, "nothing was pushed");
    assert_eq!(
        git(&f.work, &["rev-parse", "origin/main"]),
        tracking_before,
        "nothing was fetched"
    );
    assert_eq!(git(&f.work, &["rev-parse", "HEAD"]), head_before);
    assert_eq!(events.remote_events(), 0, "no remote operation ran");

    // The explicit command is what makes it happen.
    let started = s.git_fetch(fetch()).await.unwrap();
    assert!(events.wait(started.id).await.error.is_none());
    assert_ne!(git(&f.work, &["rev-parse", "origin/main"]), tracking_before);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_without_a_repository_refuses_every_operation() {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("plain");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join("a.txt"), "x\n").unwrap();
    let events = Arc::new(Events::default());
    let s =
        Session::with_config(SessionConfig::new(tmp.path().join("data")), events.clone()).unwrap();
    s.open_project(project.to_string_lossy().into_owned())
        .await
        .unwrap();
    let error = s.git_fetch(fetch()).await.unwrap_err();
    assert_eq!(error.kind, IpcErrorKind::Conflict);
    assert_eq!(events.remote_events(), 0);
}
