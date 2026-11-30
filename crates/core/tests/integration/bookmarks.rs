//! Bookmarks through the session: toggling, mnemonics, descriptions, moving
//! with every kind of edit (typing, Enter, paste, delete, several carets,
//! undo and redo, replace in files on a closed file), surviving a restart,
//! and re-anchoring after changes made outside the editor.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ferrule_core::{EventSink, Session, SessionConfig, SessionEvent};
use ferrule_ipc::{
    BookmarkInfo, ChangeTransaction, EditKind, EditorSelection, IpcErrorKind, SelectionRange,
    TextEdit,
};

const SIX_LINES: &str = "const a = 1;\nconst b = 2;\nconst c = 3;\nconst d = 4;\nconst e = 5;\nconsole.log(a, b, c, d, e);\n";

#[derive(Default)]
struct Events(Mutex<Vec<SessionEvent>>);

impl EventSink for Events {
    fn emit(&self, event: SessionEvent) {
        self.0.lock().unwrap().push(event);
    }
}

impl Events {
    /// The newest list sent with `bookmarks-changed-event`.
    fn last_list(&self) -> Option<Vec<BookmarkInfo>> {
        self.0.lock().unwrap().iter().rev().find_map(|e| match e {
            SessionEvent::BookmarksChanged(changed) => Some(changed.bookmarks.clone()),
            _ => None,
        })
    }

    fn count(&self) -> usize {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter(|e| matches!(e, SessionEvent::BookmarksChanged(_)))
            .count()
    }
}

/// `dir/p/main.js` with `text`, opened as a project with Ferrule's data in
/// `dir/data`.
async fn open_in(dir: &Path, text: &str) -> (Arc<Session>, Arc<Events>) {
    let root = dir.join("p");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("main.js"), text).unwrap();
    let events = Arc::new(Events::default());
    let s = Session::with_config(SessionConfig::new(dir.join("data")), events.clone()).unwrap();
    s.open_project(root.to_string_lossy().into_owned())
        .await
        .unwrap();
    (s, events)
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

/// UTF-16 offset of the start of `line` (the text is ASCII).
fn line_start(text: &str, line: usize) -> u32 {
    let offset: usize = text.split('\n').take(line).map(|l| l.len() + 1).sum();
    u32::try_from(offset).unwrap()
}

/// A transaction from `(from, to, insert)` edits, as the view sends them.
fn edit_tx(edits: &[(u32, u32, &str)]) -> ChangeTransaction {
    ChangeTransaction {
        edits: edits
            .iter()
            .map(|(from, to, insert)| TextEdit {
                from: *from,
                to: *to,
                insert: (*insert).to_owned(),
            })
            .collect(),
        kind: EditKind::Other,
        selection_before: caret(0),
        selection_after: caret(0),
    }
}

async fn lines_of(s: &Session) -> Vec<u32> {
    s.bookmarks()
        .await
        .unwrap()
        .iter()
        .map(|b| b.line)
        .collect()
}

/// An open `main.js` with bookmarks on `lines`.
async fn open_with_bookmarks(
    dir: &Path,
    text: &str,
    lines: &[u32],
) -> (Arc<Session>, Arc<Events>, ferrule_ipc::OpenedDocument) {
    let (s, events) = open_in(dir, text).await;
    let doc = s.open_document("main.js".into()).await.unwrap();
    for line in lines {
        s.bookmark_toggle("main.js".into(), *line).await.unwrap();
    }
    (s, events, doc)
}

#[tokio::test]
async fn toggle_adds_lists_and_removes() {
    let dir = tempfile::tempdir().unwrap();
    let (s, events) = open_in(dir.path(), SIX_LINES).await;
    assert!(s.bookmarks().await.unwrap().is_empty());

    let added = s.bookmark_toggle("main.js".into(), 3).await.unwrap();
    assert!(added.added);
    assert_eq!(
        (added.bookmark.path.as_str(), added.bookmark.line),
        ("main.js", 3)
    );
    assert!(!added.bookmark.stale);
    s.bookmark_toggle("main.js".into(), 1).await.unwrap();
    assert_eq!(lines_of(&s).await, [1, 3], "listed by line");
    assert_eq!(
        events.last_list().unwrap().len(),
        2,
        "the event has the list"
    );

    // The same line again removes it.
    let removed = s.bookmark_toggle("main.js".into(), 3).await.unwrap();
    assert!(!removed.added);
    assert_eq!(removed.bookmark.id, added.bookmark.id);
    assert_eq!(lines_of(&s).await, [1]);

    s.bookmark_remove(s.bookmarks().await.unwrap()[0].id)
        .await
        .unwrap();
    assert!(s.bookmarks().await.unwrap().is_empty());
    assert!(events.last_list().unwrap().is_empty());
}

#[tokio::test]
async fn a_bad_path_a_bad_line_and_an_unknown_id_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _events) = open_in(dir.path(), SIX_LINES).await;
    for path in ["../outside.js", "/etc/passwd", "nope/missing.js"] {
        assert!(
            s.bookmark_toggle(path.into(), 0).await.is_err(),
            "{path} is refused"
        );
    }
    // SIX_LINES has six lines and the empty one after the last newline.
    assert!(s.bookmark_toggle("main.js".into(), 6).await.unwrap().added);
    let past = s.bookmark_toggle("main.js".into(), 7).await.unwrap_err();
    assert_eq!(past.kind, IpcErrorKind::InvalidArgument);
    for result in [
        s.bookmark_remove(99).await,
        s.bookmark_set_description(99, "x".into()).await.map(|_| ()),
        s.bookmark_set_mnemonic(99, Some(1)).await.map(|_| ()),
    ] {
        assert_eq!(result.unwrap_err().kind, IpcErrorKind::NotFound);
    }
}

#[tokio::test]
async fn a_mnemonic_is_unique_and_a_digit() {
    let dir = tempfile::tempdir().unwrap();
    let (s, events, _doc) = open_with_bookmarks(dir.path(), SIX_LINES, &[1, 4]).await;
    let ids: Vec<u32> = s.bookmarks().await.unwrap().iter().map(|b| b.id).collect();

    assert_eq!(
        s.bookmark_set_mnemonic(ids[0], Some(2))
            .await
            .unwrap()
            .mnemonic,
        Some(2)
    );
    // Taking it moves it: the first loses it.
    s.bookmark_set_mnemonic(ids[1], Some(2)).await.unwrap();
    let list = s.bookmarks().await.unwrap();
    assert_eq!(list[0].mnemonic, None);
    assert_eq!(list[1].mnemonic, Some(2));
    assert_eq!(
        events.last_list().unwrap()[0].mnemonic,
        None,
        "the event shows both sides of the move"
    );
    assert_eq!(s.bookmark_by_mnemonic(2).await.unwrap().unwrap().id, ids[1]);
    assert!(s.bookmark_by_mnemonic(5).await.unwrap().is_none());

    for bad in [10, 99] {
        assert_eq!(
            s.bookmark_set_mnemonic(ids[0], Some(bad))
                .await
                .unwrap_err()
                .kind,
            IpcErrorKind::InvalidArgument
        );
        assert_eq!(
            s.bookmark_by_mnemonic(bad).await.unwrap_err().kind,
            IpcErrorKind::InvalidArgument
        );
    }
    // The refused ones changed nothing.
    assert_eq!(s.bookmarks().await.unwrap()[1].mnemonic, Some(2));
    // Clearing.
    s.bookmark_set_mnemonic(ids[1], None).await.unwrap();
    assert!(s.bookmark_by_mnemonic(2).await.unwrap().is_none());
}

#[tokio::test]
async fn descriptions_are_edited_and_trimmed() {
    let dir = tempfile::tempdir().unwrap();
    let (s, events, _doc) = open_with_bookmarks(dir.path(), SIX_LINES, &[2]).await;
    let id = s.bookmarks().await.unwrap()[0].id;
    let info = s
        .bookmark_set_description(id, "  where the bug starts \n".into())
        .await
        .unwrap();
    assert_eq!(info.description, "where the bug starts");
    assert_eq!(
        events.last_list().unwrap()[0].description,
        "where the bug starts"
    );
    s.bookmark_set_description(id, String::new()).await.unwrap();
    assert_eq!(s.bookmarks().await.unwrap()[0].description, "");
}

#[tokio::test]
async fn next_and_previous_walk_the_list_and_wrap() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _events, _doc) = open_with_bookmarks(dir.path(), SIX_LINES, &[1, 3, 5]).await;
    let next = |line| {
        let s = s.clone();
        async move {
            s.bookmark_next("main.js".into(), line)
                .await
                .unwrap()
                .map(|b| b.line)
        }
    };
    let previous = |line| {
        let s = s.clone();
        async move {
            s.bookmark_previous("main.js".into(), line)
                .await
                .unwrap()
                .map(|b| b.line)
        }
    };
    assert_eq!(next(0).await, Some(1));
    assert_eq!(next(1).await, Some(3));
    assert_eq!(next(2).await, Some(3), "from a line without one");
    assert_eq!(next(5).await, Some(1), "wraps to the first");
    assert_eq!(previous(5).await, Some(3));
    assert_eq!(previous(1).await, Some(5), "wraps to the last");
    assert_eq!(previous(4).await, Some(3));

    let dir = tempfile::tempdir().unwrap();
    let (empty, _events) = open_in(dir.path(), SIX_LINES).await;
    assert!(
        empty
            .bookmark_next("main.js".into(), 0)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        empty
            .bookmark_previous("main.js".into(), 0)
            .await
            .unwrap()
            .is_none()
    );
}

// ---- Every edit path moves bookmarks ------------------------------------

#[tokio::test]
async fn typing_keeps_the_bookmark_on_its_line() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _events, doc) = open_with_bookmarks(dir.path(), SIX_LINES, &[3]).await;
    let at = line_start(SIX_LINES, 3) + 5;
    s.apply_changes(doc.doc_id, 0, vec![edit_tx(&[(at, at, "XYZ")])])
        .await
        .unwrap();
    assert_eq!(lines_of(&s).await, [3]);
}

#[tokio::test]
async fn enter_in_the_core_moves_bookmarks_below_the_caret() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _events, doc) = open_with_bookmarks(dir.path(), SIX_LINES, &[1, 3]).await;
    // Enter at the end of line 0: the bookmark on 1 moves to 2.
    let end_of_0 = line_start(SIX_LINES, 0) + 12;
    let update = s.new_line(doc.doc_id, 0, caret(end_of_0)).await.unwrap();
    assert_eq!(lines_of(&s).await, [2, 4]);
    // Enter inside the bookmarked line 2 (now 'const b = 2;'): it stays on
    // the first half, the one below moves.
    let text = s.open_document("main.js".into()).await.unwrap().text;
    let in_2 = line_start(&text, 2) + 6;
    s.new_line(doc.doc_id, update.status.version, caret(in_2))
        .await
        .unwrap();
    assert_eq!(lines_of(&s).await, [2, 5]);
}

#[tokio::test]
async fn a_multi_line_paste_above_moves_bookmarks_by_its_lines() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _events, doc) = open_with_bookmarks(dir.path(), SIX_LINES, &[3]).await;
    let at = line_start(SIX_LINES, 1);
    s.apply_changes(doc.doc_id, 0, vec![edit_tx(&[(at, at, "x\ny\nz\n")])])
        .await
        .unwrap();
    assert_eq!(lines_of(&s).await, [6]);
}

#[tokio::test]
async fn deleting_lines_moves_or_removes_bookmarks() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _events, doc) = open_with_bookmarks(dir.path(), SIX_LINES, &[1, 3, 4]).await;
    // Delete line 0 whole: everything moves up.
    let (from, to) = (line_start(SIX_LINES, 0), line_start(SIX_LINES, 1));
    let status = s
        .apply_changes(doc.doc_id, 0, vec![edit_tx(&[(from, to, "")])])
        .await
        .unwrap();
    assert_eq!(lines_of(&s).await, [0, 2, 3]);
    // Delete the line that has a bookmark (line 2 now): that one goes.
    let text = s.open_document("main.js".into()).await.unwrap().text;
    let (from, to) = (line_start(&text, 2), line_start(&text, 3));
    s.apply_changes(doc.doc_id, status.version, vec![edit_tx(&[(from, to, "")])])
        .await
        .unwrap();
    assert_eq!(lines_of(&s).await, [0, 2]);
}

#[tokio::test]
async fn several_carets_in_one_transaction_move_bookmarks_once_each() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _events, doc) = open_with_bookmarks(dir.path(), SIX_LINES, &[3, 5]).await;
    // Enter at the end of lines 0 and 1 in one transaction.
    let (a, b) = (line_start(SIX_LINES, 0) + 12, line_start(SIX_LINES, 1) + 12);
    s.apply_changes(doc.doc_id, 0, vec![edit_tx(&[(a, a, "\n"), (b, b, "\n")])])
        .await
        .unwrap();
    assert_eq!(lines_of(&s).await, [5, 7]);
}

#[tokio::test]
async fn a_format_style_edit_that_splits_a_line_moves_bookmarks_below() {
    let dir = tempfile::tempdir().unwrap();
    let text = "const a = 1; const b = 2;\nconst c = 3;\nconst d = 4;\n";
    let (s, _events, doc) = open_with_bookmarks(dir.path(), text, &[0, 2]).await;
    // A formatter replaces the space between the statements by a line break.
    s.apply_changes(doc.doc_id, 0, vec![edit_tx(&[(12, 13, "\n")])])
        .await
        .unwrap();
    assert_eq!(lines_of(&s).await, [0, 3]);
}

#[tokio::test]
async fn undo_and_redo_move_bookmarks_back_and_forth() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _events, doc) = open_with_bookmarks(dir.path(), SIX_LINES, &[3]).await;
    let at = line_start(SIX_LINES, 1);
    let status = s
        .apply_changes(doc.doc_id, 0, vec![edit_tx(&[(at, at, "x\ny\n")])])
        .await
        .unwrap();
    assert_eq!(lines_of(&s).await, [5]);

    let undone = s.undo(doc.doc_id, status.version).await.unwrap();
    assert_eq!(lines_of(&s).await, [3], "undo moves it back");
    let redone = s
        .redo(
            doc.doc_id,
            undone.expect("something to undo").status.version,
        )
        .await
        .unwrap();
    assert_eq!(lines_of(&s).await, [5], "redo moves it down again");
    assert!(redone.is_some());
}

#[tokio::test]
async fn undoing_the_deletion_of_a_bookmarked_line_does_not_bring_the_bookmark_back() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _events, doc) = open_with_bookmarks(dir.path(), SIX_LINES, &[2]).await;
    let (from, to) = (line_start(SIX_LINES, 2), line_start(SIX_LINES, 3));
    let status = s
        .apply_changes(doc.doc_id, 0, vec![edit_tx(&[(from, to, "")])])
        .await
        .unwrap();
    assert!(lines_of(&s).await.is_empty(), "the line went, so did it");
    s.undo(doc.doc_id, status.version).await.unwrap();
    assert!(
        lines_of(&s).await.is_empty(),
        "a removed bookmark stays removed: the user can set it again"
    );
}

#[tokio::test]
async fn bookmarks_follow_edits_of_a_document_that_is_later_closed() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _events, doc) = open_with_bookmarks(dir.path(), SIX_LINES, &[3]).await;
    let at = line_start(SIX_LINES, 0);
    s.apply_changes(doc.doc_id, 0, vec![edit_tx(&[(at, at, "// header\n")])])
        .await
        .unwrap();
    s.save_document(doc.doc_id).await.unwrap();
    s.close_document(doc.doc_id).await.unwrap();
    assert_eq!(lines_of(&s).await, [4]);
}

#[tokio::test]
async fn replace_in_files_on_a_closed_file_moves_its_stored_bookmarks() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _events) = open_in(dir.path(), SIX_LINES).await;
    // Not opened: the file has no document, only stored bookmarks.
    s.bookmark_toggle("main.js".into(), 4).await.unwrap();
    s.bookmark_toggle("main.js".into(), 0).await.unwrap();
    let search = ferrule_ipc::TextSearch {
        pattern: "const b".into(),
        regex: false,
        case_sensitive: true,
        whole_word: false,
        replacement: None,
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    let replaced = loop {
        match s
            .replace_in_files(search.clone(), "let x = 0;\nlet y = 0;\nconst b".into())
            .await
        {
            Ok(done) => break done,
            Err(err) if err.kind == IpcErrorKind::Conflict && Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(err) => panic!("replace in files failed: {err:?}"),
        }
    };
    assert_eq!(replaced.files_written, 1);
    // Two lines were added above line 4.
    assert_eq!(lines_of(&s).await, [0, 6]);
}

// ---- Persistence ----------------------------------------------------------

#[tokio::test]
async fn bookmarks_survive_closing_the_project_and_a_new_session() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _events, doc) = open_with_bookmarks(dir.path(), SIX_LINES, &[1, 4]).await;
    let ids: Vec<u32> = s.bookmarks().await.unwrap().iter().map(|b| b.id).collect();
    s.bookmark_set_mnemonic(ids[1], Some(7)).await.unwrap();
    s.bookmark_set_description(ids[1], "the entry".into())
        .await
        .unwrap();
    // A move that is stored too: a line added at the top.
    s.apply_changes(doc.doc_id, 0, vec![edit_tx(&[(0, 0, "// top\n")])])
        .await
        .unwrap();
    s.save_document(doc.doc_id).await.unwrap();
    let before = s.bookmarks().await.unwrap();
    assert_eq!(before.iter().map(|b| b.line).collect::<Vec<_>>(), [2, 5]);
    s.close_project().await.unwrap();
    drop(s);

    // A new session, as after restarting the app: the same data folder.
    let events = Arc::new(Events::default());
    let again = Session::with_config(SessionConfig::new(dir.path().join("data")), events).unwrap();
    again
        .open_project(dir.path().join("p").to_string_lossy().into_owned())
        .await
        .unwrap();
    assert_eq!(again.bookmarks().await.unwrap(), before);
    // Ids continue after the stored ones, and the mnemonic is still held.
    let added = again.bookmark_toggle("main.js".into(), 0).await.unwrap();
    assert!(added.bookmark.id > ids[1]);
    assert_eq!(
        again.bookmark_by_mnemonic(7).await.unwrap().unwrap().id,
        ids[1]
    );
}

#[tokio::test]
async fn a_damaged_bookmark_file_is_ignored_and_replaced_by_the_next_change() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _events, _doc) = open_with_bookmarks(dir.path(), SIX_LINES, &[1]).await;
    s.close_project().await.unwrap();
    drop(s);
    let projects = dir.path().join("data").join("projects");
    let file = fs::read_dir(&projects)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| p.to_string_lossy().ends_with(".bookmarks.json"))
        .expect("the bookmark file is in Ferrule's data folder, not in the project");
    fs::write(&file, "{ this is not json").unwrap();
    assert!(
        !dir.path().join("p").join(".bookmarks.json").exists(),
        "nothing is written into the project"
    );

    let events = Arc::new(Events::default());
    let again = Session::with_config(SessionConfig::new(dir.path().join("data")), events).unwrap();
    again
        .open_project(dir.path().join("p").to_string_lossy().into_owned())
        .await
        .unwrap();
    assert!(again.bookmarks().await.unwrap().is_empty());
    again.bookmark_toggle("main.js".into(), 2).await.unwrap();
    assert!(
        fs::read_to_string(&file).unwrap().contains("\"version\""),
        "the next change wrote a good file"
    );
}

// ---- Changes made outside the editor ---------------------------------------

#[tokio::test]
async fn an_external_change_that_adds_lines_re_anchors_by_text() {
    let dir = tempfile::tempdir().unwrap();
    let (s, events, doc) = open_with_bookmarks(dir.path(), SIX_LINES, &[3]).await;
    // A Git checkout puts two lines at the top of the file.
    fs::write(
        dir.path().join("p/main.js"),
        format!("// one\n// two\n{SIX_LINES}"),
    )
    .unwrap();
    s.reload_document(doc.doc_id, 0).await.unwrap();
    let list = s.bookmarks().await.unwrap();
    assert_eq!(list[0].line, 5, "found again by its text: 'const d = 4;'");
    assert!(!list[0].stale);
    assert_eq!(events.last_list().unwrap()[0].line, 5);
}

#[tokio::test]
async fn an_external_change_that_removes_the_line_marks_the_bookmark_stale() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _events, doc) = open_with_bookmarks(dir.path(), SIX_LINES, &[3, 1]).await;
    // `const d = 4;` is gone; `const b = 2;` is where it was.
    fs::write(
        dir.path().join("p/main.js"),
        "const a = 1;\nconst b = 2;\nconst c = 3;\nconst e = 5;\nconsole.log(a);\n",
    )
    .unwrap();
    let status = s.reload_document(doc.doc_id, 0).await.unwrap().status;
    let list = s.bookmarks().await.unwrap();
    assert_eq!(list.len(), 2, "nothing is deleted behind the user's back");
    let kept = list.iter().find(|b| !b.stale).unwrap();
    assert_eq!(kept.line, 1);
    let stale = list.iter().find(|b| b.stale).unwrap();
    assert!(stale.line <= 4, "it sits on a line that exists: {stale:?}");

    // Its text comes back: found again, no longer stale.
    fs::write(
        dir.path().join("p/main.js"),
        "const a = 1;\nconst b = 2;\nconst c = 3;\nconst d = 4;\nconsole.log(a);\n",
    )
    .unwrap();
    s.reload_document(doc.doc_id, status.version).await.unwrap();
    let list = s.bookmarks().await.unwrap();
    assert!(list.iter().all(|b| !b.stale), "{list:?}");
    assert_eq!(list.iter().map(|b| b.line).collect::<Vec<_>>(), [1, 3]);
}

#[tokio::test]
async fn a_file_changed_while_closed_is_re_anchored_when_it_is_opened() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _events) = open_in(dir.path(), SIX_LINES).await;
    s.bookmark_toggle("main.js".into(), 4).await.unwrap();
    fs::write(
        dir.path().join("p/main.js"),
        format!("// a\n// b\n// c\n{SIX_LINES}"),
    )
    .unwrap();
    // Nothing has looked at the file yet.
    assert_eq!(lines_of(&s).await, [4]);
    s.open_document("main.js".into()).await.unwrap();
    assert_eq!(
        lines_of(&s).await,
        [7],
        "'const e = 5;' moved down three lines"
    );
}

#[tokio::test]
async fn bookmarks_of_a_deleted_file_are_stale_and_kept() {
    let dir = tempfile::tempdir().unwrap();
    let (s, events) = open_in(dir.path(), SIX_LINES).await;
    s.bookmark_toggle("main.js".into(), 2).await.unwrap();
    fs::remove_file(dir.path().join("p/main.js")).unwrap();
    let list = s.bookmarks().await.unwrap();
    assert_eq!(list.len(), 1);
    assert!(list[0].stale);
    assert!(events.last_list().unwrap()[0].stale);
    // It can be removed like any other.
    s.bookmark_remove(list[0].id).await.unwrap();
    assert!(s.bookmarks().await.unwrap().is_empty());
}

#[tokio::test]
async fn changes_that_move_nothing_send_no_event() {
    let dir = tempfile::tempdir().unwrap();
    let (s, events, doc) = open_with_bookmarks(dir.path(), SIX_LINES, &[1]).await;
    let before = events.count();
    // Typing on another line, below the bookmark: nothing it remembers
    // changed.
    let at = line_start(SIX_LINES, 4);
    s.apply_changes(doc.doc_id, 0, vec![edit_tx(&[(at, at, "x")])])
        .await
        .unwrap();
    assert_eq!(events.count(), before);
}
