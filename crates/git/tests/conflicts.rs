//! Merge conflicts on real repositories in temp directories (needs `git` on
//! PATH): text conflicts with several hunks, add/add, delete/modify and
//! binary files; resolving and staging leaves a clean status.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;
use std::process::Command;

use ferrule_git::{
    ConflictKind, Git, ManualReason, Repo, Resolution, StatusKind, parse_conflict_markers,
};

fn run(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .unwrap()
}

fn sh(dir: &Path, args: &[&str]) {
    let out = run(dir, args);
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn write(dir: &Path, rel: &str, text: &[u8]) {
    let path = dir.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn commit_all(dir: &Path, message: &str) {
    sh(dir, &["add", "--all"]);
    sh(dir, &["commit", "-q", "-m", message]);
}

/// `main` and `topic` both change the repository from a common base, then
/// `topic` is merged into `main` (which stops with conflicts).
fn conflicted(
    base: &[(&str, &[u8])],
    ours: &[(&str, Option<&[u8]>)],
    theirs: &[(&str, Option<&[u8]>)],
) -> (tempfile::TempDir, Repo) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    sh(root, &["init", "-q", "-b", "main"]);
    sh(root, &["config", "user.name", "Test User"]);
    sh(root, &["config", "user.email", "test@example.com"]);
    sh(root, &["config", "commit.gpgsign", "false"]);
    sh(root, &["config", "core.hooksPath", ".git/hooks"]);
    sh(root, &["config", "core.autocrlf", "false"]);
    sh(root, &["config", "merge.conflictStyle", "merge"]);
    for (path, text) in base {
        write(root, path, text);
    }
    commit_all(root, "base");
    sh(root, &["checkout", "-q", "-b", "topic"]);
    apply(root, theirs);
    commit_all(root, "theirs");
    sh(root, &["checkout", "-q", "main"]);
    apply(root, ours);
    commit_all(root, "ours");
    let merge = run(root, &["merge", "topic"]);
    assert!(!merge.status.success(), "the merge should conflict");
    let repo = Git::new("git").discover(root).unwrap().unwrap();
    (dir, repo)
}

fn apply(root: &Path, changes: &[(&str, Option<&[u8]>)]) {
    for (path, text) in changes {
        match text {
            Some(t) => write(root, path, t),
            None => fs::remove_file(root.join(path)).unwrap(),
        }
    }
}

fn conflicted_kinds(repo: &Repo) -> Vec<String> {
    repo.status()
        .unwrap()
        .files
        .into_iter()
        .filter(|f| f.kind == StatusKind::Conflicted)
        .map(|f| f.path)
        .collect()
}

const BASE: &[u8] = b"1\n2\n3\n4\n5\n6\n7\n8\n9\n";

fn text_conflict() -> (tempfile::TempDir, Repo) {
    conflicted(
        &[("a.txt", BASE), ("other.txt", b"x\n")],
        &[("a.txt", Some(b"1\nours2\n3\n4\n5\n6\n7\nours8\n9\n"))],
        &[("a.txt", Some(b"1\ntheirs2\n3\n4\n5\n6\n7\ntheirs8\n9\n"))],
    )
}

#[test]
fn reads_stages_and_hunks_of_a_text_conflict() {
    let (_dir, repo) = text_conflict();
    assert_eq!(repo.conflicted_paths().unwrap(), vec!["a.txt"]);
    let file = repo.conflict("a.txt").unwrap();
    assert_eq!(file.kind, ConflictKind::Text);
    assert_eq!(file.manual, None);
    assert_eq!(file.stages.base.as_deref(), Some(BASE));
    assert_eq!(
        file.stages.ours.as_deref(),
        Some(&b"1\nours2\n3\n4\n5\n6\n7\nours8\n9\n"[..])
    );
    assert_eq!(
        file.stages.theirs.as_deref(),
        Some(&b"1\ntheirs2\n3\n4\n5\n6\n7\ntheirs8\n9\n"[..])
    );
    let hunks: Vec<_> = file
        .parts
        .iter()
        .filter_map(|p| match p {
            ferrule_git::ConflictPart::Hunk(h) => Some(h),
            ferrule_git::ConflictPart::Text(_) => None,
        })
        .collect();
    assert_eq!(hunks.len(), 2);
    assert_eq!(hunks[0].ours, "ours2\n");
    assert_eq!(hunks[0].theirs, "theirs2\n");
    assert_eq!(hunks[1].ours, "ours8\n");
    assert_eq!(hunks[1].theirs, "theirs8\n");
    assert_eq!(hunks[0].theirs_label, "topic");
}

#[test]
fn resolving_every_hunk_and_staging_leaves_a_clean_status() {
    let (dir, repo) = text_conflict();
    repo.write_resolution("a.txt", &[Resolution::Ours, Resolution::TheirsThenOurs])
        .unwrap();
    let text = fs::read_to_string(dir.path().join("a.txt")).unwrap();
    assert_eq!(text, "1\nours2\n3\n4\n5\n6\n7\ntheirs8\nours8\n9\n");
    assert!(parse_conflict_markers(&text).is_some());
    // Writing alone does not stage: still conflicted until the user stages.
    assert_eq!(conflicted_kinds(&repo), vec!["a.txt"]);
    repo.stage(&["a.txt"]).unwrap();
    assert!(conflicted_kinds(&repo).is_empty());
    sh(dir.path(), &["commit", "-q", "--no-edit"]);
    assert!(repo.status().unwrap().files.is_empty());
}

#[test]
fn an_edited_resolution_is_written_as_given() {
    let (dir, repo) = text_conflict();
    repo.write_resolution(
        "a.txt",
        &[Resolution::Theirs, Resolution::Edited("merged8\n".into())],
    )
    .unwrap();
    let text = fs::read_to_string(dir.path().join("a.txt")).unwrap();
    assert_eq!(text, "1\ntheirs2\n3\n4\n5\n6\n7\nmerged8\n9\n");
    repo.stage(&["a.txt"]).unwrap();
    sh(dir.path(), &["commit", "-q", "--no-edit"]);
    assert!(repo.status().unwrap().files.is_empty());
}

#[test]
fn a_wrong_number_of_resolutions_changes_nothing() {
    let (dir, repo) = text_conflict();
    let before = fs::read(dir.path().join("a.txt")).unwrap();
    assert!(repo.write_resolution("a.txt", &[Resolution::Ours]).is_err());
    assert_eq!(fs::read(dir.path().join("a.txt")).unwrap(), before);
}

#[test]
fn add_add_is_resolve_manually() {
    let (dir, repo) = conflicted(
        &[("keep.txt", b"k\n")],
        &[("new.txt", Some(b"ours\n"))],
        &[("new.txt", Some(b"theirs\n"))],
    );
    let file = repo.conflict("new.txt").unwrap();
    assert_eq!(file.kind, ConflictKind::AddAdd);
    assert_eq!(file.manual, Some(ManualReason::AddAdd));
    assert!(file.stages.base.is_none());
    assert_eq!(file.stages.ours.as_deref(), Some(&b"ours\n"[..]));
    assert_eq!(file.stages.theirs.as_deref(), Some(&b"theirs\n"[..]));
    let before = fs::read(dir.path().join("new.txt")).unwrap();
    assert!(repo.write_resolution("new.txt", &[]).is_err());
    assert_eq!(fs::read(dir.path().join("new.txt")).unwrap(), before);
}

#[test]
fn delete_modify_is_resolve_manually_on_either_side() {
    // We modified, they deleted.
    let (_dir, repo) = conflicted(
        &[("a.txt", b"one\n")],
        &[("a.txt", Some(b"changed\n"))],
        &[("a.txt", None)],
    );
    let file = repo.conflict("a.txt").unwrap();
    assert_eq!(file.kind, ConflictKind::DeleteModify);
    assert_eq!(file.manual, Some(ManualReason::DeleteModify));
    assert!(file.stages.ours.is_some() && file.stages.theirs.is_none());
    assert!(repo.write_resolution("a.txt", &[]).is_err());

    // We deleted, they modified.
    let (dir, repo) = conflicted(
        &[("a.txt", b"one\n")],
        &[("a.txt", None)],
        &[("a.txt", Some(b"changed\n"))],
    );
    let file = repo.conflict("a.txt").unwrap();
    assert_eq!(file.manual, Some(ManualReason::DeleteModify));
    assert!(file.stages.ours.is_none() && file.stages.theirs.is_some());

    // Git leaves their modified file in the working tree. The user decides by
    // hand (here: delete it) and stages: clean status.
    assert!(dir.path().join("a.txt").exists());
    fs::remove_file(dir.path().join("a.txt")).unwrap();
    repo.stage(&["a.txt"]).unwrap();
    assert!(conflicted_kinds(&repo).is_empty());
    assert!(!dir.path().join("a.txt").exists());
    sh(dir.path(), &["commit", "-q", "--no-edit"]);
    assert!(repo.status().unwrap().files.is_empty());
}

#[test]
fn binary_conflicts_are_resolve_manually() {
    let (dir, repo) = conflicted(
        &[("img.bin", b"\x00\x01base")],
        &[("img.bin", Some(b"\x00\x01ours"))],
        &[("img.bin", Some(b"\x00\x01theirs"))],
    );
    let file = repo.conflict("img.bin").unwrap();
    assert_eq!(file.kind, ConflictKind::Binary);
    assert_eq!(file.manual, Some(ManualReason::Binary));
    assert!(file.parts.is_empty());
    assert!(repo.write_resolution("img.bin", &[]).is_err());
    // Taking a side by hand and staging resolves it.
    fs::write(dir.path().join("img.bin"), b"\x00\x01theirs").unwrap();
    repo.stage(&["img.bin"]).unwrap();
    assert!(conflicted_kinds(&repo).is_empty());
    sh(dir.path(), &["commit", "-q", "--no-edit"]);
    assert!(repo.status().unwrap().files.is_empty());
}

#[test]
fn a_file_whose_markers_were_removed_is_reported_not_guessed() {
    let (dir, repo) = text_conflict();
    fs::write(dir.path().join("a.txt"), "edited by hand\n").unwrap();
    let file = repo.conflict("a.txt").unwrap();
    assert_eq!(file.manual, Some(ManualReason::MalformedMarkers));
    assert!(repo.write_resolution("a.txt", &[Resolution::Ours]).is_err());
}

#[test]
fn paths_outside_the_repository_and_clean_files_are_refused() {
    let (_dir, repo) = text_conflict();
    assert!(repo.conflict("other.txt").is_err());
    assert!(repo.conflict("../a.txt").is_err());
    assert!(repo.write_resolution("../a.txt", &[]).is_err());
    assert!(repo.write_resolution("/etc/passwd", &[]).is_err());
}
