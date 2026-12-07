//! Fetch, pull and push against a local bare repository: no network, no
//! credentials. Needs `git` on PATH, as CI runners have.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ferrule_git::{
    Git, PullMode, RemoteError, RemoteFailureKind as K, RemoteOp, RemoteProgress, Repo,
};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?} in {}: {}",
        dir.display(),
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

fn commit(dir: &Path, file: &str, text: &str, message: &str) {
    fs::write(dir.join(file), text).unwrap();
    git(dir, &["add", file]);
    git(dir, &["commit", "-q", "-m", message]);
}

/// A bare remote and two clones of it, `work` (the one under test) and
/// `other` (another person's), both on `main` tracking `origin/main`.
struct Fixture {
    _tmp: tempfile::TempDir,
    bare: PathBuf,
    work: PathBuf,
    other: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let bare = root.join("remote.git");
        let seed = root.join("seed");
        fs::create_dir_all(&seed).unwrap();
        git(root, &["init", "-q", "--bare", "-b", "main", "remote.git"]);
        git(&seed, &["init", "-q", "-b", "main"]);
        identity(&seed);
        commit(&seed, "a.txt", "one\ntwo\nthree\n", "Initial commit");
        git(&seed, &["remote", "add", "origin", bare.to_str().unwrap()]);
        git(&seed, &["push", "-q", "-u", "origin", "main"]);
        let clone = |name: &str| {
            // autocrlf off from the first checkout (Git for Windows defaults to
            // true: CRLF files, then "unstaged changes" once `identity` turns it off).
            git(
                root,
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
            _tmp: tmp,
            bare,
            work,
            other,
        }
    }

    fn repo(&self) -> Repo {
        Git::new("git").discover(&self.work).unwrap().unwrap()
    }

    /// The commit `main` of the bare remote points at.
    fn remote_main(&self) -> String {
        git(&self.bare, &["rev-parse", "main"])
    }

    /// Another person pushes a commit.
    fn other_pushes(&self, file: &str, text: &str) {
        commit(&self.other, file, text, &format!("Add {file}"));
        git(&self.other, &["push", "-q", "origin", "main"]);
    }
}

fn run(repo: &Repo, op: RemoteOp) -> Result<ferrule_git::RemoteSummary, RemoteError> {
    repo.run_remote(&op, &mut |_| {}, &|| false)
}

fn fetch() -> RemoteOp {
    RemoteOp::Fetch {
        remote: None,
        prune: false,
    }
}

fn push(set_upstream: bool) -> RemoteOp {
    RemoteOp::Push {
        remote: None,
        set_upstream,
    }
}

fn pull(mode: PullMode) -> RemoteOp {
    RemoteOp::Pull { mode }
}

#[test]
fn fetch_updates_the_remote_tracking_branch_and_leaves_the_work_tree() {
    let f = Fixture::new();
    f.other_pushes("b.txt", "from other\n");
    let before = git(&f.work, &["rev-parse", "HEAD"]);
    let mut seen: Vec<RemoteProgress> = Vec::new();
    f.repo()
        .run_remote(&fetch(), &mut |p| seen.push(p.clone()), &|| false)
        .unwrap();
    assert_eq!(git(&f.work, &["rev-parse", "origin/main"]), f.remote_main());
    assert_eq!(git(&f.work, &["rev-parse", "HEAD"]), before);
    assert!(!f.work.join("b.txt").exists());
    assert!(
        seen.iter().any(|p| p.message.starts_with("From ")),
        "progress lines reach the caller: {seen:?}"
    );
}

#[test]
fn fetch_with_nothing_new_succeeds() {
    let f = Fixture::new();
    run(&f.repo(), fetch()).unwrap();
}

#[test]
fn a_fast_forward_pull_brings_the_new_commit() {
    let f = Fixture::new();
    f.other_pushes("b.txt", "from other\n");
    run(&f.repo(), pull(PullMode::FastForwardOnly)).unwrap();
    assert_eq!(
        fs::read_to_string(f.work.join("b.txt")).unwrap(),
        "from other\n"
    );
    assert_eq!(git(&f.work, &["rev-parse", "HEAD"]), f.remote_main());
}

#[test]
fn a_rebase_pull_replays_the_local_commit_on_top() {
    let f = Fixture::new();
    commit(&f.work, "local.txt", "mine\n", "Local work");
    f.other_pushes("b.txt", "from other\n");
    run(&f.repo(), pull(PullMode::Rebase)).unwrap();
    // Linear: no merge commit, the remote commit is the local one's parent.
    assert_eq!(git(&f.work, &["log", "--merges", "--format=%h"]), "");
    assert_eq!(git(&f.work, &["rev-parse", "HEAD~1"]), f.remote_main());
    assert!(f.work.join("b.txt").exists() && f.work.join("local.txt").exists());
}

#[test]
fn a_merge_pull_makes_a_merge_commit_without_asking_for_a_message() {
    let f = Fixture::new();
    commit(&f.work, "local.txt", "mine\n", "Local work");
    f.other_pushes("b.txt", "from other\n");
    run(&f.repo(), pull(PullMode::Merge)).unwrap();
    assert_eq!(
        git(&f.work, &["log", "--merges", "--format=%h"])
            .lines()
            .count(),
        1
    );
    assert!(f.work.join("b.txt").exists() && f.work.join("local.txt").exists());
}

#[test]
fn a_fast_forward_only_pull_refuses_diverged_histories() {
    let f = Fixture::new();
    commit(&f.work, "local.txt", "mine\n", "Local work");
    f.other_pushes("b.txt", "from other\n");
    let before = git(&f.work, &["rev-parse", "HEAD"]);
    let error = run(&f.repo(), pull(PullMode::FastForwardOnly)).unwrap_err();
    assert_eq!(error.kind, K::NotFastForward, "{error}");
    assert_eq!(git(&f.work, &["rev-parse", "HEAD"]), before);
}

#[test]
fn a_pull_that_conflicts_says_so() {
    let f = Fixture::new();
    commit(&f.work, "a.txt", "one\nmine\nthree\n", "Mine");
    f.other_pushes("a.txt", "one\ntheirs\nthree\n");
    let error = run(&f.repo(), pull(PullMode::Merge)).unwrap_err();
    assert_eq!(error.kind, K::Conflicts, "{error}");
    // The conflict is left in the work tree for the user to resolve.
    assert!(git(&f.work, &["status", "--porcelain"]).contains("UU a.txt"));
}

#[test]
fn a_pull_over_local_changes_is_refused() {
    let f = Fixture::new();
    f.other_pushes("a.txt", "one\ntheirs\nthree\n");
    fs::write(f.work.join("a.txt"), "one\nunsaved local\nthree\n").unwrap();
    let error = run(&f.repo(), pull(PullMode::Merge)).unwrap_err();
    assert_eq!(error.kind, K::LocalChanges, "{error}");
    assert_eq!(
        fs::read_to_string(f.work.join("a.txt")).unwrap(),
        "one\nunsaved local\nthree\n"
    );
}

#[test]
fn a_push_sends_the_commit() {
    let f = Fixture::new();
    commit(&f.work, "local.txt", "mine\n", "Local work");
    let head = git(&f.work, &["rev-parse", "HEAD"]);
    run(&f.repo(), push(false)).unwrap();
    assert_eq!(f.remote_main(), head);
}

#[test]
fn a_non_fast_forward_push_is_rejected_and_sends_nothing() {
    let f = Fixture::new();
    f.other_pushes("b.txt", "from other\n");
    let remote = f.remote_main();
    commit(&f.work, "local.txt", "mine\n", "Local work");
    let error = run(&f.repo(), push(false)).unwrap_err();
    assert_eq!(error.kind, K::NonFastForward, "{error}");
    assert_eq!(f.remote_main(), remote, "the remote is untouched");
    // Never forced: integrating first makes the same push succeed.
    run(&f.repo(), pull(PullMode::Rebase)).unwrap();
    run(&f.repo(), push(false)).unwrap();
    assert_eq!(f.remote_main(), git(&f.work, &["rev-parse", "HEAD"]));
}

#[test]
fn a_branch_without_upstream_pushes_only_after_confirmation() {
    let f = Fixture::new();
    git(&f.work, &["switch", "-q", "-c", "feature"]);
    commit(&f.work, "feature.txt", "x\n", "Feature");

    // Without the user's confirmation nothing is sent, and the error has what
    // the confirmation needs.
    let error = run(&f.repo(), push(false)).unwrap_err();
    assert_eq!(error.kind, K::NoUpstream, "{error}");
    assert_eq!(error.remote.as_deref(), Some("origin"));
    assert_eq!(error.branch.as_deref(), Some("feature"));
    let refs = git(&f.bare, &["for-each-ref", "--format=%(refname)"]);
    assert!(!refs.contains("feature"), "{refs}");

    // Confirmed: pushed, and the branch now tracks it.
    run(&f.repo(), push(true)).unwrap();
    assert_eq!(
        git(&f.bare, &["rev-parse", "feature"]),
        git(&f.work, &["rev-parse", "HEAD"])
    );
    assert_eq!(
        git(&f.work, &["rev-parse", "--abbrev-ref", "feature@{u}"]),
        "origin/feature"
    );
    // From now on a plain push works.
    commit(&f.work, "feature2.txt", "y\n", "More");
    run(&f.repo(), push(false)).unwrap();
    assert_eq!(
        git(&f.bare, &["rev-parse", "feature"]),
        git(&f.work, &["rev-parse", "HEAD"])
    );
}

#[test]
fn a_pull_without_upstream_is_reported_before_anything_runs() {
    let f = Fixture::new();
    git(&f.work, &["switch", "-q", "-c", "feature"]);
    let error = run(&f.repo(), pull(PullMode::Merge)).unwrap_err();
    assert_eq!(error.kind, K::NoUpstream, "{error}");
    assert_eq!(error.branch.as_deref(), Some("feature"));
}

#[test]
fn a_detached_head_cannot_pull_or_push() {
    let f = Fixture::new();
    git(&f.work, &["checkout", "-q", "--detach"]);
    assert_eq!(
        run(&f.repo(), pull(PullMode::Merge)).unwrap_err().kind,
        K::DetachedHead
    );
    assert_eq!(
        run(&f.repo(), push(true)).unwrap_err().kind,
        K::DetachedHead
    );
    // A fetch needs no branch.
    run(&f.repo(), fetch()).unwrap();
}

#[test]
fn remote_names_are_checked_and_never_taken_for_options() {
    let f = Fixture::new();
    for name in ["nope", "--upload-pack=touch pwned", "-v"] {
        let error = run(
            &f.repo(),
            RemoteOp::Fetch {
                remote: Some(name.into()),
                prune: false,
            },
        )
        .unwrap_err();
        assert_eq!(error.kind, K::NoRemote, "{name}: {error}");
    }
    assert!(!f.work.join("pwned").exists());
}

#[test]
fn a_repository_without_remotes_says_so() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    identity(dir.path());
    commit(dir.path(), "a.txt", "x\n", "First");
    let repo = Git::new("git").discover(dir.path()).unwrap().unwrap();
    assert_eq!(run(&repo, fetch()).unwrap_err().kind, K::NoRemote);
    assert_eq!(run(&repo, push(true)).unwrap_err().kind, K::NoRemote);
}

#[test]
fn credentials_in_a_remote_url_never_appear_in_an_error() {
    let f = Fixture::new();
    git(
        &f.work,
        &[
            "remote",
            "set-url",
            "origin",
            "https://someone:s3cret-token@127.0.0.1:1/x.git",
        ],
    );
    let error = run(&f.repo(), fetch()).unwrap_err();
    assert!(
        matches!(error.kind, K::Network | K::AuthFailed),
        "{error:?}"
    );
    assert!(!error.message.contains("s3cret-token"), "{}", error.message);
    assert!(!error.message.contains("someone:"), "{}", error.message);
}

/// A `pre-push` hook that signals it started and then takes 3 s.
fn slow_pre_push(f: &Fixture) -> (PathBuf, PathBuf) {
    let hooks = f.work.join(".git").join("hooks");
    fs::create_dir_all(&hooks).unwrap();
    let started = f.work.join("hook-started");
    let finished = f.work.join("hook-finished");
    let script = format!(
        "#!/bin/sh\ntouch '{}'\nsleep 3\ntouch '{}'\n",
        started.display().to_string().replace('\\', "/"),
        finished.display().to_string().replace('\\', "/"),
    );
    let hook = hooks.join("pre-push");
    fs::write(&hook, script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    }
    (started, finished)
}

#[test]
fn cancelling_a_running_push_stops_it_and_everything_it_started() {
    let f = Fixture::new();
    commit(&f.work, "local.txt", "mine\n", "Local work");
    let remote = f.remote_main();
    let (started, finished) = slow_pre_push(&f);
    let began = Instant::now();
    // Cancel once the hook is running: git is demonstrably mid-run.
    let error = f
        .repo()
        .run_remote(&push(false), &mut |_| {}, &|| started.exists())
        .unwrap_err();
    assert_eq!(error.kind, K::Cancelled, "{error}");
    assert!(
        began.elapsed() < Duration::from_secs(20),
        "returned at once"
    );
    assert_eq!(f.remote_main(), remote, "nothing was pushed");
    // The hook was ended with git: had it survived, it would have finished
    // within its 3 s.
    std::thread::sleep(Duration::from_secs(4));
    assert!(!finished.exists());
}

#[test]
fn a_run_cancelled_before_it_starts_runs_nothing() {
    let f = Fixture::new();
    f.other_pushes("b.txt", "from other\n");
    let error = f
        .repo()
        .run_remote(&fetch(), &mut |_| {}, &|| true)
        .unwrap_err();
    assert_eq!(error.kind, K::Cancelled);
    assert_ne!(git(&f.work, &["rev-parse", "origin/main"]), f.remote_main());
}

#[test]
fn outgoing_lists_the_unpushed_commits_newest_first_and_nothing_once_pushed() {
    let f = Fixture::new();
    let repo = f.repo();
    assert_eq!(repo.outgoing(50).unwrap(), Some(Vec::new()));
    commit(&f.work, "b.txt", "b\n", "Add b");
    commit(&f.work, "c.txt", "c\n", "Add c");
    let outgoing = repo.outgoing(50).unwrap().unwrap();
    let subjects: Vec<&str> = outgoing.iter().map(|c| c.subject.as_str()).collect();
    assert_eq!(subjects, ["Add c", "Add b"]);
    assert_eq!(repo.outgoing(1).unwrap().unwrap().len(), 1);
    run(&repo, push(false)).unwrap();
    assert_eq!(repo.outgoing(50).unwrap(), Some(Vec::new()));
}

#[test]
fn outgoing_is_none_without_an_upstream() {
    let f = Fixture::new();
    git(&f.work, &["checkout", "-q", "-b", "topic"]);
    commit(&f.work, "t.txt", "t\n", "Topic");
    assert_eq!(f.repo().outgoing(50).unwrap(), None);
}
