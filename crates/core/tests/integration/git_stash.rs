//! Stashes through the session on real repositories in temp directories:
//! push (saving first), list, files, diff, apply, pop (with a conflict), drop
//! and the refusal to overwrite unsaved documents.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use ferrule_core::{EventSink, Session, SessionConfig, SessionEvent};
use ferrule_ipc::{
    ChangeTransaction, EditKind, EditorSelection, GitDiffMode, GitFileKind, GitLineKind,
    IpcErrorKind, SelectionRange, TextEdit,
};

struct Quiet;

impl EventSink for Quiet {
    fn emit(&self, _event: SessionEvent) {}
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

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// `repo/` with one commit: `a.txt`, `src/b.ts`.
fn make_repo(dir: &Path) -> std::path::PathBuf {
    let root = dir.join("repo");
    fs::create_dir_all(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "user.name", "Test User"]);
    git(&root, &["config", "user.email", "test@example.com"]);
    git(&root, &["config", "commit.gpgsign", "false"]);
    git(&root, &["config", "core.hooksPath", ".git/hooks"]);
    git(&root, &["config", "core.autocrlf", "false"]);
    write(&root, "a.txt", "one\ntwo\nthree\n");
    write(&root, "src/b.ts", "export const b = 1;\n");
    git(&root, &["add", "."]);
    git(&root, &["commit", "-q", "-m", "Initial commit"]);
    root
}

async fn open(dir: &Path, project: &Path) -> Arc<Session> {
    let s = Session::with_config(SessionConfig::new(dir.join("data")), Arc::new(Quiet)).unwrap();
    s.open_project(project.to_string_lossy().into_owned())
        .await
        .unwrap();
    // Git is looked for in the background; the status answers once it has
    // been (a repository or not), as the other Git tests wait.
    s.git_status().await.unwrap();
    s
}

fn caret(pos: u32) -> EditorSelection {
    EditorSelection {
        ranges: vec![SelectionRange {
            anchor: pos,
            head: pos,
        }],
        main: 0,
    }
}

fn typing(at: u32, text: &str) -> ChangeTransaction {
    ChangeTransaction {
        edits: vec![TextEdit {
            from: at,
            to: at,
            insert: text.to_owned(),
        }],
        kind: EditKind::Other,
        selection_before: caret(at),
        selection_after: caret(at),
    }
}

#[tokio::test]
async fn push_list_files_and_a_diff_of_each_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = make_repo(dir.path());
    let s = open(dir.path(), &root).await;
    write(&root, "a.txt", "one\nTWO\nthree\n");
    fs::remove_file(root.join("src/b.ts")).unwrap();
    write(&root, "loose.txt", "loose\n");

    s.git_stash_push(Some("work in progress".into()), true)
        .await
        .unwrap();
    assert_eq!(git(&root, &["status", "--porcelain"]), "");
    assert_eq!(
        fs::read_to_string(root.join("a.txt")).unwrap(),
        "one\ntwo\nthree\n"
    );

    let stashes = s.git_stash_list().await.unwrap();
    assert_eq!(stashes.len(), 1);
    assert_eq!(stashes[0].message, "work in progress");
    assert_eq!(stashes[0].branch, "main");
    assert_eq!(stashes[0].index, 0);

    let files = s.git_stash_files(stashes[0].id.clone()).await.unwrap();
    let got: Vec<_> = files.iter().map(|f| (f.path.as_str(), f.kind)).collect();
    assert_eq!(
        got,
        [
            ("a.txt", GitFileKind::Modified),
            ("loose.txt", GitFileKind::Untracked),
            ("src/b.ts", GitFileKind::Deleted),
        ]
    );

    let diff = s
        .git_stash_diff(stashes[0].id.clone(), "a.txt".into(), GitDiffMode::Unified)
        .await
        .unwrap();
    assert_eq!(diff.path, "a.txt");
    assert_eq!(diff.hunks, 1);
    let changed: Vec<_> = diff
        .unified
        .iter()
        .filter(|r| r.kind != GitLineKind::Context)
        .map(|r| (r.kind, r.text.as_str()))
        .collect();
    assert_eq!(
        changed,
        [(GitLineKind::Deleted, "two"), (GitLineKind::Added, "TWO")]
    );
    assert!(diff.new_label.starts_with("Stash "), "{}", diff.new_label);

    let added = s
        .git_stash_diff(
            stashes[0].id.clone(),
            "loose.txt".into(),
            GitDiffMode::SideBySide,
        )
        .await
        .unwrap();
    assert_eq!(added.old_label, "(new file)");
    assert!(added.unified.is_empty() && !added.split.is_empty());
    let gone = s
        .git_stash_diff(
            stashes[0].id.clone(),
            "src/b.ts".into(),
            GitDiffMode::Unified,
        )
        .await
        .unwrap();
    assert_eq!(gone.new_label, "Stash (deleted)");
    assert!(gone.unified.iter().all(|r| r.kind == GitLineKind::Deleted));

    let missing = s
        .git_stash_diff(
            stashes[0].id.clone(),
            "nope.txt".into(),
            GitDiffMode::Unified,
        )
        .await
        .unwrap_err();
    assert_eq!(missing.kind, IpcErrorKind::NotFound);
}

#[tokio::test]
async fn nothing_to_stash_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let root = make_repo(dir.path());
    let s = open(dir.path(), &root).await;
    let error = s.git_stash_push(None, false).await.unwrap_err();
    assert!(
        error.message.contains("no local changes"),
        "{}",
        error.message
    );
    assert!(s.git_stash_list().await.unwrap().is_empty());
}

#[tokio::test]
async fn push_saves_unsaved_documents_first_so_the_stash_has_them() {
    let dir = tempfile::tempdir().unwrap();
    let root = make_repo(dir.path());
    let s = open(dir.path(), &root).await;
    let doc = s.open_document("a.txt".into()).await.unwrap();
    s.apply_changes(doc.doc_id, 0, vec![typing(0, "NEW ")])
        .await
        .unwrap();
    // Not saved: the file on disk is untouched.
    assert_eq!(
        fs::read_to_string(root.join("a.txt")).unwrap(),
        "one\ntwo\nthree\n"
    );
    s.git_stash_push(Some("with unsaved".into()), false)
        .await
        .unwrap();
    let id = s.git_stash_list().await.unwrap().remove(0).id;
    let diff = s
        .git_stash_diff(id, "a.txt".into(), GitDiffMode::Unified)
        .await
        .unwrap();
    assert!(
        diff.unified
            .iter()
            .any(|r| r.kind == GitLineKind::Added && r.text == "NEW one"),
        "{:?}",
        diff.unified
    );
}

#[tokio::test]
async fn apply_keeps_the_stash_and_pop_drops_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = make_repo(dir.path());
    let s = open(dir.path(), &root).await;
    write(&root, "a.txt", "one\nTWO\nthree\n");
    s.git_stash_push(None, false).await.unwrap();
    let id = s.git_stash_list().await.unwrap().remove(0).id;

    s.git_stash_apply(id.clone()).await.unwrap();
    assert_eq!(
        fs::read_to_string(root.join("a.txt")).unwrap(),
        "one\nTWO\nthree\n"
    );
    assert_eq!(s.git_stash_list().await.unwrap().len(), 1);

    // Back to clean, then pop.
    git(&root, &["checkout", "--", "a.txt"]);
    s.git_stash_pop(id).await.unwrap();
    assert_eq!(
        fs::read_to_string(root.join("a.txt")).unwrap(),
        "one\nTWO\nthree\n"
    );
    assert!(s.git_stash_list().await.unwrap().is_empty());
}

#[tokio::test]
async fn pop_with_a_conflict_says_so_keeps_the_stash_and_lists_the_conflict() {
    let dir = tempfile::tempdir().unwrap();
    let root = make_repo(dir.path());
    let s = open(dir.path(), &root).await;
    write(&root, "a.txt", "one\nstashed\nthree\n");
    s.git_stash_push(Some("conflicting".into()), false)
        .await
        .unwrap();
    write(&root, "a.txt", "one\ncommitted\nthree\n");
    git(&root, &["commit", "-q", "-am", "Change line two"]);
    let id = s.git_stash_list().await.unwrap().remove(0).id;

    let error = s.git_stash_pop(id).await.unwrap_err();
    assert_eq!(error.kind, IpcErrorKind::Conflict);
    assert!(error.message.contains("conflicts"), "{}", error.message);
    assert!(error.message.contains("kept"), "{}", error.message);
    assert_eq!(s.git_stash_list().await.unwrap().len(), 1, "nothing lost");
    assert_eq!(s.git_conflicts().await.unwrap(), ["a.txt"]);
}

#[tokio::test]
async fn apply_over_saved_local_changes_is_refused_by_git_and_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let root = make_repo(dir.path());
    let s = open(dir.path(), &root).await;
    write(&root, "a.txt", "one\nstashed\nthree\n");
    s.git_stash_push(None, false).await.unwrap();
    let id = s.git_stash_list().await.unwrap().remove(0).id;
    write(&root, "a.txt", "one\nlocal\nthree\n");
    let error = s.git_stash_apply(id).await.unwrap_err();
    assert_eq!(error.kind, IpcErrorKind::Conflict);
    assert!(
        error.message.contains("overwrite local changes"),
        "{}",
        error.message
    );
    assert_eq!(
        fs::read_to_string(root.join("a.txt")).unwrap(),
        "one\nlocal\nthree\n"
    );
}

#[tokio::test]
async fn apply_and_pop_are_refused_over_unsaved_documents_the_stash_would_change() {
    let dir = tempfile::tempdir().unwrap();
    let root = make_repo(dir.path());
    let s = open(dir.path(), &root).await;
    write(&root, "a.txt", "one\nTWO\nthree\n");
    s.git_stash_push(None, false).await.unwrap();
    let id = s.git_stash_list().await.unwrap().remove(0).id;

    // An unsaved edit in a file the stash changes.
    let doc = s.open_document("a.txt".into()).await.unwrap();
    s.apply_changes(doc.doc_id, 0, vec![typing(0, "unsaved ")])
        .await
        .unwrap();
    for result in [
        s.git_stash_apply(id.clone()).await,
        s.git_stash_pop(id.clone()).await,
    ] {
        let error = result.unwrap_err();
        assert_eq!(error.kind, IpcErrorKind::Conflict);
        assert!(error.message.contains("a.txt"), "{}", error.message);
        assert!(error.message.contains("unsaved"), "{}", error.message);
    }
    assert_eq!(
        fs::read_to_string(root.join("a.txt")).unwrap(),
        "one\ntwo\nthree\n",
        "nothing was applied"
    );
    assert_eq!(s.git_stash_list().await.unwrap().len(), 1);

    // An unsaved document the stash does not touch is no obstacle.
    s.close_document(doc.doc_id).await.ok();
    let other = s.open_document("src/b.ts".into()).await.unwrap();
    s.apply_changes(other.doc_id, 0, vec![typing(0, "// ")])
        .await
        .unwrap();
    s.git_stash_apply(id).await.unwrap();
    assert_eq!(
        fs::read_to_string(root.join("a.txt")).unwrap(),
        "one\nTWO\nthree\n"
    );
}

#[tokio::test]
async fn drop_removes_the_stash_it_was_given_and_a_gone_stash_is_not_found() {
    let dir = tempfile::tempdir().unwrap();
    let root = make_repo(dir.path());
    let s = open(dir.path(), &root).await;
    write(&root, "a.txt", "first\n");
    s.git_stash_push(Some("older".into()), false).await.unwrap();
    let older = s.git_stash_list().await.unwrap().remove(0).id;
    write(&root, "a.txt", "second\n");
    s.git_stash_push(Some("newer".into()), false).await.unwrap();

    // `older` is stash@{1} now; the id still finds it.
    s.git_stash_drop(older.clone()).await.unwrap();
    let left = s.git_stash_list().await.unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].message, "newer");

    for result in [
        s.git_stash_drop(older.clone()).await,
        s.git_stash_apply(older.clone()).await,
        s.git_stash_pop(older).await,
    ] {
        assert_eq!(result.unwrap_err().kind, IpcErrorKind::NotFound);
    }
    assert_eq!(
        s.git_stash_drop("--all".into()).await.unwrap_err().kind,
        IpcErrorKind::NotFound
    );
    assert_eq!(s.git_stash_list().await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_project_without_a_repository_refuses_stashes() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("plain");
    fs::create_dir_all(&project).unwrap();
    write(&project, "a.txt", "x\n");
    let s = open(dir.path(), &project).await;
    assert_eq!(
        s.git_stash_list().await.unwrap_err().kind,
        IpcErrorKind::Conflict
    );
    assert_eq!(
        s.git_stash_push(None, false).await.unwrap_err().kind,
        IpcErrorKind::Conflict
    );
}
