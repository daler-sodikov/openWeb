//! Stashes against real repositories in temp directories (needs `git` on
//! PATH, as CI runners have).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;
use std::process::Command;

use ferrule_git::{FailureKind, Git, GitError, Repo, StashFileKind};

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

fn write(dir: &Path, rel: &str, text: &str) {
    let path = dir.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn read(dir: &Path, rel: &str) -> String {
    fs::read_to_string(dir.join(rel)).unwrap()
}

/// A repository with one commit (`a.txt`, `src/b.ts`).
fn repo() -> (tempfile::TempDir, Repo) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    git(root, &["config", "user.name", "Test User"]);
    git(root, &["config", "user.email", "test@example.com"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["config", "core.hooksPath", ".git/hooks"]);
    git(root, &["config", "core.autocrlf", "false"]);
    write(root, "a.txt", "one\ntwo\nthree\n");
    write(root, "src/b.ts", "export const b = 1;\n");
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "Initial commit"]);
    let repo = Git::new("git").discover(root).unwrap().unwrap();
    (dir, repo)
}

fn failure(error: GitError) -> FailureKind {
    match error {
        GitError::Failed { kind, .. } => kind,
        other => panic!("expected a failed command, got {other:?}"),
    }
}

#[test]
fn stash_saves_the_changes_and_cleans_the_work_tree() {
    let (dir, repo) = repo();
    let root = dir.path();
    write(root, "a.txt", "one\nTWO\nthree\n");
    write(root, "src/b.ts", "export const b = 2;\n");
    repo.stash_push(Some("half done"), false).unwrap();
    assert_eq!(read(root, "a.txt"), "one\ntwo\nthree\n");
    assert_eq!(git(root, &["status", "--porcelain"]), "");

    let stashes = repo.stash_list().unwrap();
    assert_eq!(stashes.len(), 1);
    assert_eq!(stashes[0].index, 0);
    assert_eq!(stashes[0].branch, "main");
    assert_eq!(stashes[0].message, "half done");
    assert!(stashes[0].time > 1_600_000_000);
    assert_eq!(stashes[0].id.len(), 40);
}

#[test]
fn a_stash_without_a_message_gets_gits_own_and_the_newest_is_first() {
    let (dir, repo) = repo();
    let root = dir.path();
    write(root, "a.txt", "first\n");
    repo.stash_push(None, false).unwrap();
    write(root, "a.txt", "second\n");
    repo.stash_push(Some("second one"), false).unwrap();
    let stashes = repo.stash_list().unwrap();
    assert_eq!(stashes.len(), 2);
    assert_eq!(stashes[0].message, "second one");
    assert!(
        stashes[1].message.contains("Initial commit"),
        "git's WIP text names the commit: {:?}",
        stashes[1].message
    );
    assert_eq!((stashes[0].index, stashes[1].index), (0, 1));
}

#[test]
fn nothing_to_stash_is_an_error_not_an_empty_stash() {
    let (_dir, repo) = repo();
    let error = repo.stash_push(Some("nothing"), false).unwrap_err();
    assert_eq!(failure(error), FailureKind::NothingToStash);
    assert!(repo.stash_list().unwrap().is_empty());
}

#[test]
fn untracked_files_are_stashed_only_when_asked() {
    let (dir, repo) = repo();
    let root = dir.path();
    write(root, "new.txt", "brand new\n");
    // Without the option an untracked file alone is nothing to stash.
    assert_eq!(
        failure(repo.stash_push(None, false).unwrap_err()),
        FailureKind::NothingToStash
    );
    assert!(root.join("new.txt").exists());

    write(root, "a.txt", "changed\n");
    repo.stash_push(Some("without untracked"), false).unwrap();
    assert!(root.join("new.txt").exists(), "left alone");
    assert_eq!(read(root, "a.txt"), "one\ntwo\nthree\n");

    repo.stash_push(Some("untracked too"), true).unwrap();
    assert!(!root.join("new.txt").exists(), "saved with the stash");
    let stashes = repo.stash_list().unwrap();
    let files = repo.stash_files(&stashes[0].id).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, "new.txt");
    assert_eq!(files[0].kind, StashFileKind::Untracked);
}

#[test]
fn the_files_of_a_stash_and_the_text_of_each() {
    let (dir, repo) = repo();
    let root = dir.path();
    write(root, "a.txt", "one\nTWO\nthree\n");
    fs::remove_file(root.join("src/b.ts")).unwrap();
    write(root, "added.txt", "added\n");
    git(root, &["add", "added.txt"]);
    write(root, "loose.txt", "loose\n");
    repo.stash_push(Some("mixed"), true).unwrap();
    let id = repo.stash_list().unwrap().remove(0).id;

    let files = repo.stash_files(&id).unwrap();
    let got: Vec<_> = files.iter().map(|f| (f.path.as_str(), f.kind)).collect();
    assert_eq!(
        got,
        [
            ("a.txt", StashFileKind::Modified),
            ("added.txt", StashFileKind::Added),
            ("loose.txt", StashFileKind::Untracked),
            ("src/b.ts", StashFileKind::Deleted),
        ]
    );
    let texts = |path: &str, kind| repo.stash_file_texts(&id, path, kind).unwrap();
    assert_eq!(
        texts("a.txt", StashFileKind::Modified),
        (
            Some("one\ntwo\nthree\n".to_owned()),
            Some("one\nTWO\nthree\n".to_owned())
        )
    );
    assert_eq!(
        texts("added.txt", StashFileKind::Added),
        (None, Some("added\n".to_owned()))
    );
    assert_eq!(
        texts("loose.txt", StashFileKind::Untracked),
        (None, Some("loose\n".to_owned()))
    );
    assert_eq!(
        texts("src/b.ts", StashFileKind::Deleted),
        (Some("export const b = 1;\n".to_owned()), None)
    );
}

#[test]
fn apply_restores_the_changes_and_keeps_the_stash() {
    let (dir, repo) = repo();
    let root = dir.path();
    write(root, "a.txt", "one\nTWO\nthree\n");
    repo.stash_push(Some("keep me"), false).unwrap();
    let id = repo.stash_list().unwrap().remove(0).id;
    repo.stash_apply(&id).unwrap();
    assert_eq!(read(root, "a.txt"), "one\nTWO\nthree\n");
    assert_eq!(repo.stash_list().unwrap().len(), 1, "apply keeps it");
}

#[test]
fn pop_restores_the_changes_and_drops_the_stash() {
    let (dir, repo) = repo();
    let root = dir.path();
    write(root, "a.txt", "one\nTWO\nthree\n");
    repo.stash_push(None, false).unwrap();
    let id = repo.stash_list().unwrap().remove(0).id;
    repo.stash_pop(&id).unwrap();
    assert_eq!(read(root, "a.txt"), "one\nTWO\nthree\n");
    assert!(repo.stash_list().unwrap().is_empty());
}

#[test]
fn pop_that_conflicts_keeps_the_stash_and_leaves_markers() {
    let (dir, repo) = repo();
    let root = dir.path();
    write(root, "a.txt", "one\nstashed\nthree\n");
    repo.stash_push(Some("conflicting"), false).unwrap();
    // The branch moved on and changed the same line.
    write(root, "a.txt", "one\ncommitted\nthree\n");
    git(root, &["commit", "-q", "-am", "Change line two"]);
    let id = repo.stash_list().unwrap().remove(0).id;

    let error = repo.stash_pop(&id).unwrap_err();
    assert_eq!(failure(error), FailureKind::Conflicts);
    assert_eq!(
        repo.stash_list().unwrap().len(),
        1,
        "a conflicting pop does not lose the stash"
    );
    let text = read(root, "a.txt");
    assert!(
        text.contains("<<<<<<<") && text.contains("stashed") && text.contains("committed"),
        "{text}"
    );
    assert_eq!(repo.conflicted_paths().unwrap(), ["a.txt"]);
}

#[test]
fn apply_over_local_changes_is_refused_and_changes_nothing() {
    let (dir, repo) = repo();
    let root = dir.path();
    write(root, "a.txt", "one\nstashed\nthree\n");
    repo.stash_push(None, false).unwrap();
    let id = repo.stash_list().unwrap().remove(0).id;
    write(root, "a.txt", "one\nlocal edit\nthree\n");
    let error = repo.stash_apply(&id).unwrap_err();
    assert_eq!(failure(error), FailureKind::LocalChanges);
    assert_eq!(read(root, "a.txt"), "one\nlocal edit\nthree\n");
    assert_eq!(repo.stash_list().unwrap().len(), 1);
}

#[test]
fn drop_removes_only_that_stash() {
    let (dir, repo) = repo();
    let root = dir.path();
    write(root, "a.txt", "first\n");
    repo.stash_push(Some("older"), false).unwrap();
    write(root, "a.txt", "second\n");
    repo.stash_push(Some("newer"), false).unwrap();
    let stashes = repo.stash_list().unwrap();
    repo.stash_drop(&stashes[1].id).unwrap();
    let left = repo.stash_list().unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].message, "newer");
    assert_eq!(left[0].index, 0);
}

#[test]
fn a_stash_is_found_by_id_even_after_the_positions_shifted() {
    let (dir, repo) = repo();
    let root = dir.path();
    write(root, "a.txt", "first\n");
    repo.stash_push(Some("older"), false).unwrap();
    let older = repo.stash_list().unwrap().remove(0).id;
    // A newer stash pushes the older one to stash@{1}.
    write(root, "a.txt", "second\n");
    repo.stash_push(Some("newer"), false).unwrap();
    repo.stash_drop(&older).unwrap();
    let left = repo.stash_list().unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(
        left[0].message, "newer",
        "the one asked for went, not stash@{{0}}"
    );
}

#[test]
fn a_stash_that_is_gone_or_not_an_id_is_an_error() {
    let (dir, repo) = repo();
    let root = dir.path();
    write(root, "a.txt", "x\n");
    repo.stash_push(None, false).unwrap();
    let id = repo.stash_list().unwrap().remove(0).id;
    repo.stash_drop(&id).unwrap();
    for result in [
        repo.stash_drop(&id),
        repo.stash_apply(&id),
        repo.stash_pop(&id),
        repo.stash_drop("stash@{0}"),
        repo.stash_drop("--all"),
    ] {
        assert_eq!(failure(result.unwrap_err()), FailureKind::StashNotFound);
    }
    assert!(repo.stash_files(&id).is_err());
}
