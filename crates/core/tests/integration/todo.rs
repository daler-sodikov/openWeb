//! The TODO list through the session: project scope (index, ignore rules,
//! events), open files and current file (unsaved text), paging and settings.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ferrule_core::{EventSink, Session, SessionConfig, SessionEvent};
use ferrule_ipc::{
    ChangeTransaction, EditKind, EditorSelection, IpcErrorKind, SelectionRange, TextEdit, TodoPage,
    TodoQuery, TodoScope,
};

#[derive(Default)]
struct Events(Mutex<Vec<SessionEvent>>);

impl EventSink for Events {
    fn emit(&self, event: SessionEvent) {
        self.0.lock().unwrap().push(event);
    }
}

impl Events {
    fn todo_changes(&self) -> Vec<Vec<String>> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|e| match e {
                SessionEvent::TodoChanged(c) => Some(c.paths.clone()),
                _ => None,
            })
            .collect()
    }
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
            insert: text.into(),
        }],
        kind: EditKind::Typing,
        selection_before: caret(at),
        selection_after: caret(at + text.encode_utf16().count() as u32),
    }
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn query(scope: Option<TodoScope>) -> TodoQuery {
    TodoQuery {
        scope,
        doc_id: None,
        offset: 0,
        limit: 0,
    }
}

async fn open(dir: &Path) -> (Arc<Session>, Arc<Events>) {
    let root = dir.join("demo");
    write(&root, ".gitignore", "dist\n");
    write(
        &root,
        "src/a.ts",
        "// TODO first\nconst s = \"TODO not\";\n",
    );
    write(&root, "src/b.css", "/* FIXME style */\n");
    write(&root, "dist/out.js", "// TODO built\n");
    write(&root, "node_modules/x/index.js", "// TODO vendored\n");
    write(&root, "README.md", "TODO in prose\n");
    let events = Arc::new(Events::default());
    let session =
        Session::with_config(SessionConfig::new(dir.join("data")), events.clone()).unwrap();
    session
        .open_project(root.to_string_lossy().into_owned())
        .await
        .unwrap();
    (session, events)
}

/// The page once the index is ready.
async fn ready(session: &Session, query: TodoQuery) -> TodoPage {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let page = session.todo_list(query.clone()).await.unwrap();
        if !page.indexing {
            return page;
        }
        assert!(Instant::now() < deadline, "the index never became ready");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn summary(page: &TodoPage) -> Vec<(String, Vec<(u32, String)>)> {
    page.files
        .iter()
        .map(|f| {
            (
                f.path.clone(),
                f.items.iter().map(|i| (i.line, i.tag.clone())).collect(),
            )
        })
        .collect()
}

#[tokio::test]
async fn the_project_list_has_comments_only_and_skips_ignored_directories() {
    let dir = tempfile::tempdir().unwrap();
    let (session, events) = open(dir.path()).await;
    let page = ready(&session, query(None)).await;
    assert_eq!(page.scope, TodoScope::Project);
    assert_eq!(
        summary(&page),
        [
            ("src/a.ts".to_owned(), vec![(0, "TODO".to_owned())]),
            ("src/b.css".to_owned(), vec![(0, "FIXME".to_owned())]),
        ]
    );
    assert_eq!((page.total_files, page.total_items), (2, 2));
    assert_eq!(page.next_offset, None);
    assert!(page.invalid_patterns.is_empty());
    assert_eq!(page.files[0].items[0].text, "TODO first");
    // "The index is ready" was announced.
    assert!(events.todo_changes().iter().any(Vec::is_empty));
}

#[tokio::test]
async fn pages_hold_whole_files() {
    let dir = tempfile::tempdir().unwrap();
    let (session, _) = open(dir.path()).await;
    let root = dir.path().join("demo");
    for n in 0..5 {
        write(&root, &format!("many/f{n}.ts"), "// TODO a\n// TODO b\n");
    }
    // The watcher reports them; wait for the totals to settle.
    let deadline = Instant::now() + Duration::from_secs(15);
    let first = loop {
        let page = ready(
            &session,
            TodoQuery {
                limit: 3,
                ..query(None)
            },
        )
        .await;
        if page.total_files == 7 {
            break page;
        }
        assert!(Instant::now() < deadline, "{page:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(first.files.len(), 3);
    assert_eq!(first.total_items, 12);
    assert_eq!(first.next_offset, Some(3));
    let second = ready(
        &session,
        TodoQuery {
            offset: 3,
            limit: 3,
            ..query(None)
        },
    )
    .await;
    assert_eq!(second.files.len(), 3);
    let last = ready(
        &session,
        TodoQuery {
            offset: 6,
            limit: 3,
            ..query(None)
        },
    )
    .await;
    assert_eq!(last.files.len(), 1);
    assert_eq!(last.next_offset, None);
    let mut paths: Vec<String> = [first, second, last]
        .iter()
        .flat_map(|p| p.files.iter().map(|f| f.path.clone()))
        .collect();
    let sorted = {
        let mut s = paths.clone();
        s.sort();
        s
    };
    assert_eq!(paths, sorted, "path order across pages");
    paths.dedup();
    assert_eq!(paths.len(), 7);
}

#[tokio::test]
async fn saving_an_edit_changes_the_list_and_sends_an_event() {
    let dir = tempfile::tempdir().unwrap();
    let (session, events) = open(dir.path()).await;
    ready(&session, query(None)).await;
    let before = events.todo_changes().len();

    write(&dir.path().join("demo"), "src/c.ts", "// TODO brand new\n");
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let page = ready(&session, query(None)).await;
        if page.files.iter().any(|f| f.path == "src/c.ts") {
            break;
        }
        assert!(Instant::now() < deadline, "the new file never appeared");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        events.todo_changes()[before..]
            .iter()
            .any(|paths| paths == &["src/c.ts".to_owned()])
    );

    fs::remove_file(dir.path().join("demo/src/c.ts")).unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let page = ready(&session, query(None)).await;
        if page.files.iter().all(|f| f.path != "src/c.ts") {
            break;
        }
        assert!(Instant::now() < deadline, "the deleted file stayed");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn open_files_and_the_current_file_use_the_unsaved_text() {
    let dir = tempfile::tempdir().unwrap();
    let (session, _) = open(dir.path()).await;
    let a = session.open_document("src/a.ts".into()).await.unwrap();
    session.open_document("src/b.css".into()).await.unwrap();
    session
        .apply_changes(a.doc_id, a.version, vec![typing(0, "// FIXME unsaved\n")])
        .await
        .unwrap();

    let open_files = session
        .todo_list(query(Some(TodoScope::OpenFiles)))
        .await
        .unwrap();
    assert_eq!(open_files.scope, TodoScope::OpenFiles);
    assert_eq!(
        summary(&open_files),
        [
            (
                "src/a.ts".to_owned(),
                vec![(0, "FIXME".to_owned()), (1, "TODO".to_owned())]
            ),
            ("src/b.css".to_owned(), vec![(0, "FIXME".to_owned())]),
        ]
    );
    // The project list still shows the disk.
    let project = ready(&session, query(None)).await;
    assert_eq!(project.files[0].items.len(), 1);

    let current = session
        .todo_list(TodoQuery {
            doc_id: Some(a.doc_id),
            ..query(Some(TodoScope::CurrentFile))
        })
        .await
        .unwrap();
    assert_eq!(current.files.len(), 1);
    assert_eq!(current.total_items, 2);
    let missing = session
        .todo_list(query(Some(TodoScope::CurrentFile)))
        .await
        .unwrap_err();
    assert_eq!(missing.kind, IpcErrorKind::InvalidArgument);
}

#[tokio::test]
async fn patterns_case_and_scope_come_from_the_settings() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("data")).unwrap();
    fs::write(
        dir.path().join("data/settings.json"),
        r#"{ "todo": { "patterns": ["\\bfixme\\b", "(broken"], "caseSensitive": false, "scope": "openFiles" } }"#,
    )
    .unwrap();
    let (session, _) = open(dir.path()).await;
    let a = session.open_document("src/a.ts".into()).await.unwrap();
    session.open_document("src/b.css".into()).await.unwrap();
    // Scope from the settings: open files. Custom pattern, any case.
    let page = session.todo_list(query(None)).await.unwrap();
    assert_eq!(page.scope, TodoScope::OpenFiles);
    assert_eq!(
        summary(&page),
        [("src/b.css".to_owned(), vec![(0, "FIXME".to_owned())])]
    );
    assert_eq!(page.invalid_patterns, ["(broken"]);
    let _ = a;
    // The same settings drive the project list.
    let project = ready(&session, query(Some(TodoScope::Project))).await;
    assert_eq!(
        summary(&project),
        [("src/b.css".to_owned(), vec![(0, "FIXME".to_owned())])]
    );
}

#[tokio::test]
async fn changing_the_patterns_updates_the_project_list_and_the_cache() {
    let dir = tempfile::tempdir().unwrap();
    let (session, events) = open(dir.path()).await;
    let before = ready(&session, query(None)).await;
    assert_eq!(before.total_items, 2);
    let announced = events.todo_changes().len();

    fs::write(
        dir.path().join("data/settings.json"),
        r#"{ "todo": { "patterns": ["\\bfirst\\b"], "caseSensitive": true } }"#,
    )
    .unwrap();
    let after = ready(&session, query(None)).await;
    assert_eq!(
        summary(&after),
        [("src/a.ts".to_owned(), vec![(0, "first".to_owned())])]
    );
    assert!(
        events.todo_changes().len() > announced,
        "the change was announced"
    );

    // A new session finds the cache written with the new patterns.
    session.close_project().await.unwrap();
    let reopened = Session::with_config(
        SessionConfig::new(dir.path().join("data")),
        Arc::new(Events::default()),
    )
    .unwrap();
    reopened
        .open_project(dir.path().join("demo").to_string_lossy().into_owned())
        .await
        .unwrap();
    assert_eq!(
        summary(&ready(&reopened, query(None)).await),
        summary(&after)
    );
}
