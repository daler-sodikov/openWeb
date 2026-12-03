//! Local history through the session: automatic snapshots, manual ones,
//! restoring as one undo step, settings, and persistence across a project
//! close.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ferrule_core::{NoEvents, Session, SessionConfig};
use ferrule_ipc::{
    ChangeTransaction, DocId, EditKind, EditorSelection, GitDiffMode, HistoryDiffAgainst,
    HistoryRevision, HistorySnapshot, HistoryTrigger, IpcErrorKind, SelectionRange, TextEdit,
};

fn caret(pos: u32) -> EditorSelection {
    EditorSelection {
        ranges: vec![SelectionRange {
            anchor: pos,
            head: pos,
        }],
        main: 0,
    }
}

fn insert(at: u32, text: &str) -> ChangeTransaction {
    ChangeTransaction {
        edits: vec![TextEdit {
            from: at,
            to: at,
            insert: text.into(),
        }],
        kind: EditKind::Typing,
        selection_before: caret(at),
        selection_after: caret(at + text.encode_utf16().count() as u32),
    }
}

async fn open(dir: &Path) -> Arc<Session> {
    let root = dir.join("demo");
    fs::create_dir_all(root.join("src")).unwrap();
    if !root.join("src/app.ts").exists() {
        fs::write(root.join("src/app.ts"), "const a = 1;\n").unwrap();
        fs::write(root.join("src/win.ts"), "let x = 1;\r\nlet y = 2;\r\n").unwrap();
    }
    let mut config = SessionConfig::new(dir.join("data"));
    config.autosave_delay = Duration::from_millis(20);
    let session = Session::with_config(config, Arc::new(NoEvents)).unwrap();
    session
        .open_project(root.to_string_lossy().into_owned())
        .await
        .unwrap();
    session
}

/// The revisions of `path` once there are `count` of them (snapshots are
/// written by a worker thread, so they appear a moment after the save).
async fn revisions(session: &Session, path: &str, count: usize) -> Vec<HistoryRevision> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let found = session
            .local_history_list(path.into(), false)
            .await
            .unwrap();
        if found.len() >= count {
            return found;
        }
        assert!(
            Instant::now() < deadline,
            "wanted {count} revisions of {path}, have {}",
            found.len()
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn text_of(session: &Session, revision: &HistoryRevision) -> String {
    session
        .local_history_read(revision.id)
        .await
        .unwrap()
        .text
        .unwrap()
}

#[tokio::test]
async fn saving_snapshots_the_file_once_per_distinct_content() {
    let dir = tempfile::tempdir().unwrap();
    let session = open(dir.path()).await;
    let doc = session.open_document("src/app.ts".into()).await.unwrap();

    // Saving an unchanged file takes the first snapshot.
    session.save_document(doc.doc_id).await.unwrap();
    let found = revisions(&session, "src/app.ts", 1).await;
    assert_eq!(found[0].trigger, HistoryTrigger::Save);
    assert_eq!(text_of(&session, &found[0]).await, "const a = 1;\n");

    // Saving again without a change adds nothing; an edit adds one.
    session.save_document(doc.doc_id).await.unwrap();
    session
        .apply_changes(doc.doc_id, doc.version, vec![insert(0, "// hi\n")])
        .await
        .unwrap();
    session.save_document(doc.doc_id).await.unwrap();
    let found = revisions(&session, "src/app.ts", 2).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let found_later = session
        .local_history_list("src/app.ts".into(), false)
        .await
        .unwrap();
    assert_eq!(found_later.len(), found.len());
    assert_eq!(found.len(), 2);
    assert_eq!(text_of(&session, &found[0]).await, "// hi\nconst a = 1;\n");
}

#[tokio::test]
async fn a_snapshot_keeps_the_files_own_line_endings() {
    let dir = tempfile::tempdir().unwrap();
    let session = open(dir.path()).await;
    let doc = session.open_document("src/win.ts".into()).await.unwrap();
    session.save_document(doc.doc_id).await.unwrap();
    let found = revisions(&session, "src/win.ts", 1).await;
    assert_eq!(found[0].size, 24.0, "the CRLF bytes are what is kept");
}

#[tokio::test]
async fn a_manual_snapshot_has_a_label_and_is_kept_even_when_nothing_changed() {
    let dir = tempfile::tempdir().unwrap();
    let session = open(dir.path()).await;
    let doc = session.open_document("src/app.ts".into()).await.unwrap();
    session.save_document(doc.doc_id).await.unwrap();
    revisions(&session, "src/app.ts", 1).await;
    let HistorySnapshot::Created(manual) = session
        .local_history_snapshot(doc.doc_id, Some("  before the demo  ".into()))
        .await
        .unwrap()
    else {
        panic!("expected a revision");
    };
    assert_eq!(manual.trigger, HistoryTrigger::Manual);
    assert_eq!(manual.label.as_deref(), Some("before the demo"));
    assert_eq!(revisions(&session, "src/app.ts", 2).await.len(), 2);
}

#[tokio::test]
async fn a_folder_lists_every_file_under_it() {
    let dir = tempfile::tempdir().unwrap();
    let session = open(dir.path()).await;
    for path in ["src/app.ts", "src/win.ts"] {
        let doc = session.open_document(path.into()).await.unwrap();
        session.save_document(doc.doc_id).await.unwrap();
    }
    revisions(&session, "src/win.ts", 1).await;
    let all = session
        .local_history_list("src".into(), true)
        .await
        .unwrap();
    let mut paths: Vec<_> = all.iter().map(|r| r.path.as_str()).collect();
    paths.sort_unstable();
    assert_eq!(paths, ["src/app.ts", "src/win.ts"]);
    assert!(
        session
            .local_history_list("elsewhere".into(), true)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn an_external_reload_first_keeps_what_the_buffer_held() {
    let dir = tempfile::tempdir().unwrap();
    let session = open(dir.path()).await;
    let doc = session.open_document("src/app.ts".into()).await.unwrap();
    session
        .apply_changes(doc.doc_id, doc.version, vec![insert(0, "// unsaved\n")])
        .await
        .unwrap();
    fs::write(dir.path().join("demo/src/app.ts"), "const a = 2;\n").unwrap();
    session.reload_document(doc.doc_id, 1).await.unwrap();
    let found = revisions(&session, "src/app.ts", 1).await;
    assert_eq!(found[0].trigger, HistoryTrigger::ExternalReload);
    assert_eq!(
        text_of(&session, &found[0]).await,
        "// unsaved\nconst a = 1;\n"
    );
}

#[tokio::test]
async fn restoring_is_one_undo_step_and_keeps_what_it_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let session = open(dir.path()).await;
    let doc = session.open_document("src/app.ts".into()).await.unwrap();
    session.save_document(doc.doc_id).await.unwrap();
    let original = revisions(&session, "src/app.ts", 1).await.remove(0);

    // Several edits, then restore the first revision.
    let mut version = doc.version;
    for (n, line) in ["// one\n", "// two\n", "// three\n"].iter().enumerate() {
        session
            .apply_changes(doc.doc_id, version, vec![insert(0, line)])
            .await
            .unwrap();
        version = doc.version + n as u32 + 1;
        if n == 0 {
            // The file on disk now differs from the revision to restore.
            session.save_document(doc.doc_id).await.unwrap();
        }
    }
    let edited = "// three\n// two\n// one\nconst a = 1;\n";
    assert_eq!(
        session
            .open_document("src/app.ts".into())
            .await
            .unwrap()
            .text,
        edited
    );
    let reload = session
        .local_history_restore(doc.doc_id, original.id, version)
        .await
        .unwrap();
    assert_eq!(reload.updates.len(), 1, "one version step");
    assert_eq!(reload.status.version, version + 1);
    assert!(reload.status.dirty, "the file on disk is not touched");
    assert_eq!(
        session
            .open_document("src/app.ts".into())
            .await
            .unwrap()
            .text,
        "const a = 1;\n"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("demo/src/app.ts")).unwrap(),
        "// one\nconst a = 1;\n",
        "the file on disk keeps its saved text"
    );

    // One undo brings back all the edits that were replaced.
    let undone = session
        .undo(doc.doc_id, reload.status.version)
        .await
        .unwrap()
        .expect("something to undo");
    assert_eq!(undone.updates.len(), 1);
    assert_eq!(
        session
            .open_document("src/app.ts".into())
            .await
            .unwrap()
            .text,
        edited
    );

    // And the replaced text is in the history (as a rollback revision).
    let found = revisions(&session, "src/app.ts", 3).await;
    assert_eq!(found[0].trigger, HistoryTrigger::Rollback);
    assert_eq!(text_of(&session, &found[0]).await, edited);
}

#[tokio::test]
async fn restoring_checks_the_version_the_file_and_the_revision() {
    let dir = tempfile::tempdir().unwrap();
    let session = open(dir.path()).await;
    let app = session.open_document("src/app.ts".into()).await.unwrap();
    let win = session.open_document("src/win.ts".into()).await.unwrap();
    session.save_document(app.doc_id).await.unwrap();
    session.save_document(win.doc_id).await.unwrap();
    let app_revision = revisions(&session, "src/app.ts", 1).await.remove(0);
    revisions(&session, "src/win.ts", 1).await;

    let stale = session
        .local_history_restore(app.doc_id, app_revision.id, 99)
        .await
        .unwrap_err();
    assert_eq!(stale.kind, IpcErrorKind::Conflict);
    let wrong_file = session
        .local_history_restore(win.doc_id, app_revision.id, win.version)
        .await
        .unwrap_err();
    assert_eq!(wrong_file.kind, IpcErrorKind::InvalidArgument);
    let missing = session
        .local_history_restore(app.doc_id, 12345, app.version)
        .await
        .unwrap_err();
    assert_eq!(missing.kind, IpcErrorKind::NotFound);
    // Restoring what the buffer already has changes nothing.
    let same = session
        .local_history_restore(app.doc_id, app_revision.id, app.version)
        .await
        .unwrap();
    assert!(same.updates.is_empty());
    assert_eq!(same.status.version, app.version);
    let _ = DocId(0);
}

#[tokio::test]
async fn history_survives_closing_the_project() {
    let dir = tempfile::tempdir().unwrap();
    {
        let session = open(dir.path()).await;
        let doc = session.open_document("src/app.ts".into()).await.unwrap();
        session.save_document(doc.doc_id).await.unwrap();
        // Closing waits for the queued snapshot.
        let report = session.close_project().await.unwrap();
        assert!(
            report.still_running.is_empty(),
            "{:?}",
            report.still_running
        );
    }
    let session = open(dir.path()).await;
    let found = session
        .local_history_list("src/app.ts".into(), false)
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(text_of(&session, &found[0]).await, "const a = 1;\n");
}

#[tokio::test]
async fn it_can_be_turned_off_in_the_settings() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("data")).unwrap();
    fs::write(
        dir.path().join("data/settings.json"),
        r#"{ "localHistory": { "enabled": false } }"#,
    )
    .unwrap();
    let session = open(dir.path()).await;
    let doc = session.open_document("src/app.ts".into()).await.unwrap();
    session.save_document(doc.doc_id).await.unwrap();
    assert_eq!(
        session
            .local_history_snapshot(doc.doc_id, None)
            .await
            .unwrap(),
        HistorySnapshot::Disabled
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        session
            .local_history_list("src/app.ts".into(), false)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        session.local_history_read(1).await.unwrap_err().kind,
        IpcErrorKind::Conflict
    );
}

#[tokio::test]
async fn the_size_limit_in_the_settings_skips_big_files() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("data")).unwrap();
    // maxFileMb is whole megabytes: a 2 MiB file against a 1 MiB limit.
    fs::write(
        dir.path().join("data/settings.json"),
        r#"{ "localHistory": { "maxFileMb": 1 } }"#,
    )
    .unwrap();
    let root = dir.path().join("demo/src");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("big.txt"), "x".repeat(2 * 1024 * 1024)).unwrap();
    let session = open(dir.path()).await;
    let doc = session.open_document("src/big.txt".into()).await.unwrap();
    assert_eq!(
        session
            .local_history_snapshot(doc.doc_id, None)
            .await
            .unwrap(),
        HistorySnapshot::TooLarge
    );
}

#[tokio::test]
async fn a_revision_is_diffed_against_the_current_text_and_the_previous_revision() {
    let dir = tempfile::tempdir().unwrap();
    let session = open(dir.path()).await;
    let doc = session.open_document("src/app.ts".into()).await.unwrap();
    session.save_document(doc.doc_id).await.unwrap();
    session
        .apply_changes(doc.doc_id, doc.version, vec![insert(0, "// hi\n")])
        .await
        .unwrap();
    session.save_document(doc.doc_id).await.unwrap();
    let found = revisions(&session, "src/app.ts", 2).await;
    let (newest, oldest) = (&found[0], &found[1]);
    let diff = |revision: &HistoryRevision, against| {
        session.local_history_diff(doc.doc_id, revision.id, against, GitDiffMode::Unified)
    };

    // Against the current text: the oldest revision lacks the comment line.
    let current = diff(oldest, HistoryDiffAgainst::Current).await.unwrap();
    assert_eq!(current.new_label, "Current text");
    assert_eq!(current.hunks, 1);
    assert!(
        current
            .unified
            .iter()
            .any(|l| l.text == "// hi" && l.kind == ferrule_ipc::GitLineKind::Added)
    );
    // The newest revision equals the current text.
    let same = diff(newest, HistoryDiffAgainst::Current).await.unwrap();
    assert_eq!(same.hunks, 0);

    // Against the previous revision: what the newest revision added.
    let previous = diff(newest, HistoryDiffAgainst::Previous).await.unwrap();
    assert_eq!(previous.hunks, 1);
    assert!(previous.old_label.starts_with("Revision "));
    assert!(previous.unified.iter().any(|l| l.text == "// hi"));

    // The first revision has no previous one: all of it is added.
    let first = diff(oldest, HistoryDiffAgainst::Previous).await.unwrap();
    assert_eq!(first.old_label, "(no earlier revision)");
    assert_eq!(first.hunks, 1);
    assert!(
        first
            .unified
            .iter()
            .all(|l| l.kind == ferrule_ipc::GitLineKind::Added)
    );

    // Another file's revision is refused.
    let other = session.open_document("src/win.ts".into()).await.unwrap();
    let err = session
        .local_history_diff(
            other.doc_id,
            oldest.id,
            HistoryDiffAgainst::Current,
            GitDiffMode::Unified,
        )
        .await
        .unwrap_err();
    assert_eq!(err.kind, IpcErrorKind::InvalidArgument);
}
