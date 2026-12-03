//! The commit graph through the session on real repositories in temp
//! directories: pages and their cursor, branch and author filters, a history
//! that changes between pages, and the per-file history still working.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use ferrule_core::{EventSink, Session, SessionConfig, SessionEvent};
use ferrule_ipc::{GitGraphPage, GitGraphRequest, GitGraphRev, GitRefKind, IpcErrorKind};

struct Quiet;

impl EventSink for Quiet {
    fn emit(&self, _event: SessionEvent) {}
}

/// Git rejects tiny timestamps such as `0 +0000` ("invalid date format"); commands
/// that do not commit pass 0 or 5, which are raised to this. Commits use later times.
const MIN_WHEN: u64 = 1_000_000_000;

fn git_as(dir: &Path, author: &str, when: u64, args: &[&str]) {
    let email = format!("{}@example.com", author.to_lowercase());
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("LC_ALL", "C")
        .env("GIT_AUTHOR_NAME", author)
        .env("GIT_AUTHOR_EMAIL", &email)
        .env("GIT_COMMITTER_NAME", author)
        .env("GIT_COMMITTER_EMAIL", &email)
        .env("GIT_AUTHOR_DATE", format!("{} +0000", when.max(MIN_WHEN)))
        .env(
            "GIT_COMMITTER_DATE",
            format!("{} +0000", when.max(MIN_WHEN)),
        )
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The history of the git crate's fixture: A, B (tag v1), S1, S2 on `side`,
/// C on main, and M merging side. Returns the time of the last commit.
fn make_repo(root: &Path) -> u64 {
    fs::create_dir_all(root).unwrap();
    let mut when = 1_700_000_000;
    let mut commit = |author: &str, name: &str| {
        when += 100;
        fs::write(root.join(format!("{name}.txt")), name).unwrap();
        git_as(root, author, when, &["add", "."]);
        git_as(root, author, when, &["commit", "-q", "-m", name]);
    };
    git_as(root, "Ada", 0, &["init", "-q", "-b", "main"]);
    git_as(root, "Ada", 0, &["config", "commit.gpgsign", "false"]);
    git_as(root, "Ada", 0, &["config", "core.hooksPath", ".git/hooks"]);
    commit("Ada", "A first");
    commit("Ada", "B second");
    git_as(root, "Ada", 0, &["tag", "v1"]);
    git_as(root, "Ada", 0, &["switch", "-q", "-c", "side"]);
    commit("Bob", "S1 first on side");
    commit("Bob", "S2 second on side");
    git_as(root, "Ada", 0, &["switch", "-q", "main"]);
    commit("Cy", "C third on main");
    when += 100;
    git_as(
        root,
        "Ada",
        when,
        &["merge", "--no-ff", "-q", "-m", "M merge side", "side"],
    );
    when
}

async fn open(dir: &Path, project: &Path) -> Arc<Session> {
    let s = Session::with_config(SessionConfig::new(dir.join("data")), Arc::new(Quiet)).unwrap();
    s.open_project(project.to_string_lossy().into_owned())
        .await
        .unwrap();
    // Git is looked for in the background; the status answers once it has
    // been (a repository or not).
    s.git_status().await.unwrap();
    s
}

fn request(limit: u32) -> GitGraphRequest {
    GitGraphRequest {
        rev: GitGraphRev::Current,
        author: None,
        cursor: None,
        limit,
    }
}

fn subjects(page: &GitGraphPage) -> Vec<&str> {
    page.rows.iter().map(|r| r.subject.as_str()).collect()
}

#[tokio::test]
async fn the_first_page_has_commits_lanes_and_labels() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("repo");
    make_repo(&root);
    let s = open(dir.path(), &root).await;

    let page = s.git_graph_page(request(100)).await.unwrap();
    assert!(page.graph && !page.stale && page.next.is_none());
    assert_eq!(
        subjects(&page),
        [
            "M merge side",
            "C third on main",
            "S2 second on side",
            "S1 first on side",
            "B second",
            "A first"
        ]
    );
    let merge = &page.rows[0];
    assert_eq!(merge.parents, 2);
    assert_eq!(
        (merge.lane, merge.outgoing.as_slice()),
        (0, [0, 1].as_slice())
    );
    assert_eq!(merge.width, 2);
    assert!(
        merge
            .refs
            .iter()
            .any(|r| r.name == "main" && r.kind == GitRefKind::Branch)
    );
    assert!(merge.refs.iter().any(|r| r.kind == GitRefKind::Head));
    assert_eq!(page.rows[2].lane, 1, "the side branch runs in lane 1");
    assert!(
        page.rows[4]
            .refs
            .iter()
            .any(|r| r.name == "v1" && r.kind == GitRefKind::Tag)
    );
    assert_eq!(page.rows[0].short_id.len(), 8);
}

#[tokio::test]
async fn pages_with_a_cursor_are_exactly_the_whole_list() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("repo");
    make_repo(&root);
    let s = open(dir.path(), &root).await;
    let whole = s.git_graph_page(request(100)).await.unwrap();

    for size in [1, 2, 4] {
        let mut rows = Vec::new();
        let mut cursor = None;
        let mut pages = 0;
        loop {
            let mut req = request(size);
            req.cursor = cursor;
            let page = s.git_graph_page(req).await.unwrap();
            assert!(!page.stale);
            rows.extend(page.rows);
            pages += 1;
            cursor = page.next;
            if cursor.is_none() {
                break;
            }
            assert!(pages < 20, "the pages end");
        }
        assert_eq!(rows, whole.rows, "pages of {size}: same rows, same lanes");
    }
}

#[tokio::test]
async fn a_history_that_changed_between_pages_is_stale_not_garbled() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("repo");
    let when = make_repo(&root);
    let s = open(dir.path(), &root).await;
    let first = s.git_graph_page(request(2)).await.unwrap();
    let cursor = first.next.expect("more pages");

    // A new commit on main moves every position.
    fs::write(root.join("new.txt"), "new").unwrap();
    git_as(&root, "Ada", when + 100, &["add", "."]);
    git_as(
        &root,
        "Ada",
        when + 100,
        &["commit", "-q", "-m", "N newest"],
    );

    let mut req = request(2);
    req.cursor = Some(cursor);
    let page = s.git_graph_page(req).await.unwrap();
    assert!(page.stale);
    assert!(page.rows.is_empty() && page.next.is_none());
    // Starting again gives the new list.
    let again = s.git_graph_page(request(2)).await.unwrap();
    assert_eq!(subjects(&again)[0], "N newest");
}

#[tokio::test]
async fn a_branch_filter_and_all_branches() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("repo");
    let when = make_repo(&root);
    git_as(&root, "Ada", 5, &["switch", "-q", "-c", "lonely", "v1"]);
    fs::write(root.join("l.txt"), "l").unwrap();
    git_as(&root, "Ada", when + 100, &["add", "."]);
    git_as(
        &root,
        "Ada",
        when + 100,
        &["commit", "-q", "-m", "L lonely"],
    );
    git_as(&root, "Ada", 5, &["switch", "-q", "main"]);
    let s = open(dir.path(), &root).await;

    let mut req = request(100);
    req.rev = GitGraphRev::Branch {
        name: "side".into(),
    };
    let side = s.git_graph_page(req).await.unwrap();
    assert_eq!(
        subjects(&side),
        [
            "S2 second on side",
            "S1 first on side",
            "B second",
            "A first"
        ]
    );
    // The lanes of a filtered list are its own: one straight line.
    assert!(side.rows.iter().all(|r| r.lane == 0 && r.width == 1));

    let current = s.git_graph_page(request(100)).await.unwrap();
    assert!(!subjects(&current).contains(&"L lonely"));
    let mut req = request(100);
    req.rev = GitGraphRev::All;
    let all = s.git_graph_page(req).await.unwrap();
    assert_eq!(subjects(&all)[0], "L lonely", "the newest of all");
    assert_eq!(all.rows.len(), 7);

    let mut req = request(100);
    req.rev = GitGraphRev::Branch {
        name: "nope".into(),
    };
    assert!(s.git_graph_page(req).await.is_err());
}

#[tokio::test]
async fn an_author_filter_lists_without_graph_lines_and_still_pages() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("repo");
    make_repo(&root);
    let s = open(dir.path(), &root).await;

    let mut req = request(1);
    req.author = Some("ada".into());
    let first = s.git_graph_page(req.clone()).await.unwrap();
    assert!(!first.graph);
    assert_eq!(first.rows.len(), 1);
    assert!(first.rows[0].outgoing.is_empty() && first.rows[0].lane == 0);
    let cursor = first.next.expect("Ada has more commits");
    assert!(cursor.lanes.is_empty());

    req.cursor = Some(cursor);
    let second = s.git_graph_page(req).await.unwrap();
    assert!(!second.stale);
    assert_eq!(second.rows.len(), 1);
    assert_ne!(second.rows[0].id, first.rows[0].id);

    let mut all = request(100);
    all.author = Some("ada".into());
    let page = s.git_graph_page(all).await.unwrap();
    assert_eq!(
        subjects(&page),
        ["M merge side", "B second", "A first"],
        "Ada's commits only"
    );
}

#[tokio::test]
async fn the_per_file_history_still_works() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("repo");
    make_repo(&root);
    let s = open(dir.path(), &root).await;
    let log = s.git_log(Some("B second.txt".into())).await.unwrap();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].subject, "B second");
    assert_eq!(s.git_log(None).await.unwrap().len(), 6);
}

#[tokio::test]
async fn a_project_without_a_repository_refuses() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("plain");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join("a.txt"), "x\n").unwrap();
    let s = open(dir.path(), &project).await;
    assert_eq!(
        s.git_graph_page(request(10)).await.unwrap_err().kind,
        IpcErrorKind::Conflict
    );
}
