//! The commit graph's git side against real repositories in temp directories
//! (needs `git` on PATH, as CI runners have).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;
use std::process::Command;

use ferrule_git::{
    DecorationKind, Git, GraphCommit, GraphLogQuery, GraphRev, Lanes, Repo, assign_lanes,
};

/// Git rejects tiny timestamps such as `0 +0000` ("invalid date format"); commands
/// that do not commit pass 0 or 5, which are raised to this. Commits use later times.
const MIN_WHEN: u64 = 1_000_000_000;

fn git_as(dir: &Path, author: &str, when: u64, args: &[&str]) -> String {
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
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// A repository with this history (dates increase down the list):
///
/// ```text
/// M  merge side            (Ada)   main, HEAD
/// C  third on main         (Cy)
/// S2 second on side        (Bob)   side
/// S1 first on side         (Bob)
/// B  second                (Ada)   tag v1
/// A  first                 (Ada)
/// ```
struct Fixture {
    _dir: tempfile::TempDir,
    repo: Repo,
    root: std::path::PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let mut when = 1_700_000_000;
    let mut commit = |author: &str, name: &str| {
        when += 100;
        fs::write(root.join(format!("{name}.txt")), name).unwrap();
        git_as(&root, author, when, &["add", "."]);
        git_as(&root, author, when, &["commit", "-q", "-m", name]);
    };
    git_as(&root, "Ada", 0, &["init", "-q", "-b", "main"]);
    git_as(&root, "Ada", 0, &["config", "commit.gpgsign", "false"]);
    git_as(&root, "Ada", 0, &["config", "core.hooksPath", ".git/hooks"]);
    commit("Ada", "A first");
    commit("Ada", "B second");
    git_as(&root, "Ada", 0, &["tag", "v1"]);
    git_as(&root, "Ada", 0, &["switch", "-q", "-c", "side"]);
    commit("Bob", "S1 first on side");
    commit("Bob", "S2 second on side");
    git_as(&root, "Ada", 0, &["switch", "-q", "main"]);
    commit("Cy", "C third on main");
    when += 100;
    git_as(
        &root,
        "Ada",
        when,
        &["merge", "--no-ff", "-q", "-m", "M merge side", "side"],
    );
    let repo = Git::new("git").discover(&root).unwrap().unwrap();
    Fixture {
        _dir: dir,
        repo,
        root,
    }
}

fn query(rev: GraphRev) -> GraphLogQuery {
    GraphLogQuery {
        rev,
        author: None,
        skip: 0,
        limit: 100,
        topo: false,
    }
}

fn subjects(commits: &[GraphCommit]) -> Vec<&str> {
    commits.iter().map(|c| c.subject.as_str()).collect()
}

#[test]
fn lists_the_history_newest_first_with_parents_and_decorations() {
    let f = fixture();
    let commits = f.repo.graph_log(&query(GraphRev::Current)).unwrap();
    assert_eq!(
        subjects(&commits),
        [
            "M merge side",
            "C third on main",
            "S2 second on side",
            "S1 first on side",
            "B second",
            "A first"
        ]
    );
    assert_eq!(commits[0].parents.len(), 2);
    assert_eq!(commits[0].parents[0], commits[1].id, "first parent: main");
    assert_eq!(commits[0].parents[1], commits[2].id, "second parent: side");
    assert!(commits[5].parents.is_empty());
    assert_eq!(commits[2].author, "Bob");

    let names = |c: &GraphCommit| -> Vec<(String, DecorationKind)> {
        c.decorations
            .iter()
            .map(|d| (d.name.clone(), d.kind))
            .collect()
    };
    assert_eq!(
        names(&commits[0]),
        [
            ("HEAD".to_owned(), DecorationKind::Head),
            ("main".to_owned(), DecorationKind::Branch)
        ]
    );
    assert_eq!(
        names(&commits[2]),
        [("side".to_owned(), DecorationKind::Branch)]
    );
    assert_eq!(names(&commits[4]), [("v1".to_owned(), DecorationKind::Tag)]);
    assert!(names(&commits[1]).is_empty());
}

#[test]
fn pages_put_together_are_the_whole_list_and_their_lanes_match() {
    let f = fixture();
    let whole = f.repo.graph_log(&query(GraphRev::Current)).unwrap();
    let mut paged: Vec<GraphCommit> = Vec::new();
    loop {
        let mut q = query(GraphRev::Current);
        q.skip = paged.len();
        q.limit = 2;
        let page = f.repo.graph_log(&q).unwrap();
        if page.is_empty() {
            break;
        }
        paged.extend(page);
    }
    assert_eq!(paged, whole);

    // The lanes only depend on the commits and their order.
    let mut one_pass = Lanes::new();
    let all: Vec<_> = whole
        .iter()
        .map(|c| assign_lanes(&mut one_pass, &c.id, &c.parents))
        .collect();
    assert_eq!(all[0].outgoing, [0, 1], "the merge opens a second lane");
    assert_eq!(all[1].lane, 0, "main continues in lane 0");
    assert_eq!(all[2].lane, 1, "side runs in lane 1");
    assert!(one_pass.is_empty(), "the root ends every lane");
}

#[test]
fn a_branch_filter_lists_only_that_branch_and_its_ancestors() {
    let f = fixture();
    let side = f
        .repo
        .graph_log(&query(GraphRev::Branch("side".into())))
        .unwrap();
    assert_eq!(
        subjects(&side),
        [
            "S2 second on side",
            "S1 first on side",
            "B second",
            "A first"
        ]
    );
    // A branch the current one does not contain shows in All only.
    git_as(&f.root, "Ada", 5, &["switch", "-q", "-c", "lonely", "v1"]);
    fs::write(f.root.join("l.txt"), "l").unwrap();
    git_as(&f.root, "Ada", 1_800_000_000, &["add", "."]);
    git_as(
        &f.root,
        "Ada",
        1_800_000_000,
        &["commit", "-q", "-m", "L lonely"],
    );
    git_as(&f.root, "Ada", 5, &["switch", "-q", "main"]);
    let current = f.repo.graph_log(&query(GraphRev::Current)).unwrap();
    let all = f.repo.graph_log(&query(GraphRev::All)).unwrap();
    assert!(!subjects(&current).contains(&"L lonely"));
    assert!(subjects(&all).contains(&"L lonely"));
}

#[test]
fn an_unknown_branch_is_an_error_and_never_an_option() {
    let f = fixture();
    for name in ["nope", "--all", "-n1", "refs/heads/side"] {
        assert!(
            f.repo
                .graph_log(&query(GraphRev::Branch(name.into())))
                .is_err(),
            "{name} is refused"
        );
    }
}

#[test]
fn an_author_filter_matches_text_not_patterns_and_ignores_case() {
    let f = fixture();
    let mut q = query(GraphRev::Current);
    q.author = Some("bob".into());
    let bob = f.repo.graph_log(&q).unwrap();
    assert_eq!(subjects(&bob), ["S2 second on side", "S1 first on side"]);
    q.author = Some("B.*".into());
    assert!(
        f.repo.graph_log(&q).unwrap().is_empty(),
        "not a regular expression"
    );
    q.author = Some(String::new());
    assert_eq!(
        f.repo.graph_log(&q).unwrap().len(),
        6,
        "empty means no filter"
    );
    q.author = Some("--all".into());
    assert!(f.repo.graph_log(&q).unwrap().is_empty(), "never an option");
}

#[test]
fn a_repository_without_commits_has_an_empty_graph() {
    let dir = tempfile::tempdir().unwrap();
    git_as(dir.path(), "Ada", 0, &["init", "-q", "-b", "main"]);
    let repo = Git::new("git").discover(dir.path()).unwrap().unwrap();
    assert!(
        repo.graph_log(&query(GraphRev::Current))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn topological_order_never_puts_a_parent_before_a_child() {
    let f = fixture();
    let mut q = query(GraphRev::Current);
    q.topo = true;
    let commits = f.repo.graph_log(&q).unwrap();
    assert_eq!(commits.len(), 6);
    for (i, c) in commits.iter().enumerate() {
        for p in &c.parents {
            let at = commits.iter().position(|x| &x.id == p).unwrap();
            assert!(at > i, "{p} comes after its child {}", c.id);
        }
    }
}

#[test]
fn the_commit_graph_file_is_noticed() {
    let f = fixture();
    assert!(!f.repo.has_commit_graph());
    git_as(&f.root, "Ada", 0, &["commit-graph", "write", "--reachable"]);
    assert!(f.repo.has_commit_graph());
}
