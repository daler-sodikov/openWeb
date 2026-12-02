//! The commit graph of the History window: the commits of a branch (or all of
//! them) in pages, each with the lanes to draw, computed here so the view only
//! renders what it receives.
//!
//! Lane assignment ([`assign_lanes`]) is pure and incremental: it takes the
//! commits in the order git lists them (children before parents) and a state
//! of "which commit each lane is waiting for", which is all a later page needs
//! to continue. The state is small (one id per lane), so a page request carries
//! it instead of the server keeping anything between calls.
//!
//! Git's default order streams: the first page of a 100 000-commit history is
//! there in a few milliseconds. `--topo-order` guarantees that no parent comes
//! before one of its children, but without a commit-graph file git must walk
//! the whole history first (about half a second at 100 000 commits), so it is
//! used only when that file exists ([`Repo::has_commit_graph`]). In date order
//! a parent can come before a child only when commit dates run backwards; the
//! child then draws a line to a commit that is already above it, which shows
//! as a lane that stays open instead of going wrong.

use crate::error::{FailureKind, GitError};
use crate::repo::Repo;

/// The `--format` that [`parse_graph_log`] reads: fields separated by 0x1f,
/// records ended by 0x1e. Used with `--decorate=full` so that ref names are
/// unambiguous.
pub const GRAPH_FORMAT: &str = "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%ct%x1f%D%x1f%s%x1e";

/// What a ref name on a commit is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecorationKind {
    /// The checked-out commit (`HEAD`, detached or not).
    Head,
    /// A local branch.
    Branch,
    /// A remote-tracking branch.
    Remote,
    /// A tag.
    Tag,
}

/// A branch or tag name on a commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decoration {
    /// The short name (`main`, `origin/main`, `v1.0`, `HEAD`).
    pub name: String,
    /// What it is.
    pub kind: DecorationKind,
}

/// A commit of the graph list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphCommit {
    /// Full id.
    pub id: String,
    /// Parent ids, the first parent first.
    pub parents: Vec<String>,
    /// Author name.
    pub author: String,
    /// Author email.
    pub email: String,
    /// Committer time, seconds since the epoch.
    pub time: i64,
    /// Branches, remote branches, tags and HEAD pointing at it.
    pub decorations: Vec<Decoration>,
    /// First line of the message.
    pub subject: String,
}

/// The lanes to draw for one commit. Columns are zero-based lane numbers; a
/// row is drawn in two halves, the top (from the row above) and the bottom
/// (towards the row below).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LaneRow {
    /// The column of the commit's dot.
    pub lane: u32,
    /// Columns whose line goes straight through this row.
    pub passing: Vec<u32>,
    /// Columns at the top whose lines end at the commit (a line from the row
    /// above in the commit's own column, or bending into it: a merge).
    pub incoming: Vec<u32>,
    /// Columns at the bottom that start at the commit (to its parents; more
    /// than one for a merge).
    pub outgoing: Vec<u32>,
    /// Number of columns this row needs.
    pub width: u32,
}

/// What each lane waits for: the id of the commit it will end at, `None` for a
/// free lane. This is everything a later page needs to continue.
pub type Lanes = Vec<Option<String>>;

fn first_free(lanes: &[Option<String>]) -> usize {
    lanes
        .iter()
        .position(Option::is_none)
        .unwrap_or(lanes.len())
}

fn put(lanes: &mut Lanes, at: usize, id: &str) {
    if at == lanes.len() {
        lanes.push(Some(id.to_owned()));
    } else {
        lanes[at] = Some(id.to_owned());
    }
}

fn col(index: usize) -> u32 {
    u32::try_from(index).unwrap_or(u32::MAX)
}

/// Places one commit: finds (or opens) its lane, lets the lanes that waited for
/// it end there, and lets its parents take lanes. `lanes` is updated for the
/// next commit.
///
/// - A commit nobody waited for (a branch tip) opens the first free lane.
/// - The first parent continues in the commit's lane, unless another lane
///   already waits for it (then the commit's lane ends and the line bends
///   into that one).
/// - Every other parent joins the lane that waits for it, or opens one.
pub fn assign_lanes(lanes: &mut Lanes, id: &str, parents: &[String]) -> LaneRow {
    let waiting: Vec<usize> = lanes
        .iter()
        .enumerate()
        .filter(|(_, l)| l.as_deref() == Some(id))
        .map(|(i, _)| i)
        .collect();
    let lane = waiting
        .first()
        .copied()
        .unwrap_or_else(|| first_free(lanes));
    let passing: Vec<u32> = lanes
        .iter()
        .enumerate()
        .filter(|(i, l)| l.is_some() && !waiting.contains(i))
        .map(|(i, _)| col(i))
        .collect();
    for i in &waiting {
        lanes[*i] = None;
    }
    let mut outgoing: Vec<u32> = Vec::new();
    for (n, parent) in parents.iter().enumerate() {
        let existing = lanes
            .iter()
            .position(|l| l.as_deref() == Some(parent.as_str()));
        let target = match existing {
            Some(k) => k,
            None => {
                // The first parent continues in the commit's own lane (free
                // again, or newly opened for a tip); the others open one.
                let at = if n == 0 { lane } else { first_free(lanes) };
                put(lanes, at, parent);
                at
            }
        };
        let target = col(target);
        if !outgoing.contains(&target) {
            outgoing.push(target);
        }
    }
    let incoming: Vec<u32> = waiting.iter().map(|i| col(*i)).collect();
    while lanes.last().is_some_and(Option::is_none) {
        lanes.pop();
    }
    let width = passing
        .iter()
        .chain(&incoming)
        .chain(&outgoing)
        .map(|c| *c + 1)
        .max()
        .unwrap_or(0)
        .max(col(lane) + 1);
    LaneRow {
        lane: col(lane),
        passing,
        incoming,
        outgoing,
        width,
    }
}

fn parse_decorations(field: &str) -> Vec<Decoration> {
    let mut out = Vec::new();
    let mut push = |name: &str, kind| {
        out.push(Decoration {
            name: name.to_owned(),
            kind,
        });
    };
    for part in field.split(", ").map(str::trim).filter(|p| !p.is_empty()) {
        if let Some(target) = part.strip_prefix("HEAD -> ") {
            push("HEAD", DecorationKind::Head);
            if let Some(branch) = target.strip_prefix("refs/heads/") {
                push(branch, DecorationKind::Branch);
            }
        } else if part == "HEAD" {
            push("HEAD", DecorationKind::Head);
        } else if let Some(tag) = part.strip_prefix("tag: ") {
            push(
                tag.strip_prefix("refs/tags/").unwrap_or(tag),
                DecorationKind::Tag,
            );
        } else if let Some(branch) = part.strip_prefix("refs/heads/") {
            push(branch, DecorationKind::Branch);
        } else if let Some(remote) = part.strip_prefix("refs/remotes/") {
            // `origin/HEAD` is a pointer, not a branch worth a label.
            if !remote.ends_with("/HEAD") {
                push(remote, DecorationKind::Remote);
            }
        }
    }
    out
}

/// Parses output produced with [`GRAPH_FORMAT`].
pub fn parse_graph_log(output: &str) -> Vec<GraphCommit> {
    output
        .split('\x1e')
        .map(|r| r.trim_start_matches(['\n', '\r']))
        .filter(|r| !r.is_empty())
        .filter_map(|record| {
            let f: Vec<&str> = record.split('\x1f').collect();
            let [id, parents, author, email, time, decorations, subject] = f.as_slice() else {
                return None;
            };
            Some(GraphCommit {
                id: (*id).to_owned(),
                parents: parents.split_whitespace().map(str::to_owned).collect(),
                author: (*author).to_owned(),
                email: (*email).to_owned(),
                time: time.parse().unwrap_or(0),
                decorations: parse_decorations(decorations),
                subject: (*subject).to_owned(),
            })
        })
        .collect()
}

/// Which commits the graph lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GraphRev {
    /// The history of the checked-out commit.
    Current,
    /// Every branch, remote branch and tag.
    All,
    /// One local or remote-tracking branch, by its short name.
    Branch(String),
}

/// A page of the graph list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphLogQuery {
    /// Which history.
    pub rev: GraphRev,
    /// Only commits whose author contains this text (not a pattern; case
    /// does not matter).
    pub author: Option<String>,
    /// Commits to skip (the ones of the earlier pages).
    pub skip: usize,
    /// At most this many commits.
    pub limit: usize,
    /// `--topo-order` (see the module's notes).
    pub topo: bool,
}

impl Repo {
    /// Whether the repository has a commit-graph file, which makes
    /// `--topo-order` cheap.
    pub fn has_commit_graph(&self) -> bool {
        ["objects/info/commit-graph", "objects/info/commit-graphs"]
            .iter()
            .any(|name| {
                self.text(&["rev-parse", "--git-path", name])
                    .ok()
                    .is_some_and(|path| self.root.join(path.trim()).exists())
            })
    }

    /// One page of the history in git's order, with decorations.
    ///
    /// # Errors
    /// An unknown branch, or git failing (an empty repository has no history:
    /// that is an empty page).
    pub fn graph_log(&self, query: &GraphLogQuery) -> Result<Vec<GraphCommit>, GitError> {
        let mut args: Vec<String> = vec![
            "log".into(),
            "--decorate=full".into(),
            format!("--skip={}", query.skip),
            format!("-n{}", query.limit),
            GRAPH_FORMAT.into(),
        ];
        if query.topo {
            args.push("--topo-order".into());
        }
        if let Some(author) = query.author.as_deref().filter(|a| !a.is_empty()) {
            args.push("--fixed-strings".into());
            args.push("--regexp-ignore-case".into());
            args.push(format!("--author={author}"));
        }
        match &query.rev {
            GraphRev::Current => {}
            GraphRev::All => args.push("--all".into()),
            GraphRev::Branch(name) => {
                // Checked against the branches that exist and given as a full
                // ref, so a name can never be taken for an option.
                let branch = self
                    .branches()?
                    .into_iter()
                    .find(|b| b.name == *name)
                    .ok_or_else(|| GitError::Failed {
                        kind: FailureKind::Other,
                        message: format!("There is no branch named '{name}'."),
                    })?;
                args.push(if branch.remote {
                    format!("refs/remotes/{}", branch.name)
                } else {
                    format!("refs/heads/{}", branch.name)
                });
            }
        }
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        match self.text(&refs) {
            Ok(out) => Ok(parse_graph_log(&out)),
            // No commits yet.
            Err(GitError::Failed { message, .. })
                if message.contains("does not have any commits")
                    || message.contains("bad default revision") =>
            {
                Ok(Vec::new())
            }
            Err(err) => Err(err),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    type History<'a> = &'a [(&'a str, &'a [&'a str])];

    fn ids(parents: &[&str]) -> Vec<String> {
        parents.iter().map(|p| (*p).to_owned()).collect()
    }

    /// The lanes of each commit, one line per commit: the golden form.
    fn trace(history: History) -> String {
        let mut lanes = Lanes::new();
        let mut out = String::new();
        for (id, parents) in history {
            let r = assign_lanes(&mut lanes, id, &ids(parents));
            out.push_str(&format!(
                "{id} lane={} in={:?} pass={:?} out={:?} w={}\n",
                r.lane, r.incoming, r.passing, r.outgoing, r.width
            ));
        }
        out
    }

    #[test]
    fn a_linear_history_stays_in_one_lane() {
        assert_eq!(
            trace(&[("c", &["b"]), ("b", &["a"]), ("a", &[])]),
            "\
c lane=0 in=[] pass=[] out=[0] w=1
b lane=0 in=[0] pass=[] out=[0] w=1
a lane=0 in=[0] pass=[] out=[] w=1
"
        );
    }

    #[test]
    fn a_branch_and_its_merge() {
        // m merges side (s2, s1) into main (m1, m0).
        assert_eq!(
            trace(&[
                ("m", &["m1", "s2"]),
                ("s2", &["s1"]),
                ("m1", &["m0"]),
                ("s1", &["m0"]),
                ("m0", &[]),
            ]),
            "\
m lane=0 in=[] pass=[] out=[0, 1] w=2
s2 lane=1 in=[1] pass=[0] out=[1] w=2
m1 lane=0 in=[0] pass=[1] out=[0] w=2
s1 lane=1 in=[1] pass=[0] out=[0] w=2
m0 lane=0 in=[0] pass=[] out=[] w=1
"
        );
    }

    #[test]
    fn an_octopus_merge_opens_a_lane_per_parent_and_closes_them_all() {
        assert_eq!(
            trace(&[
                ("o", &["p1", "p2", "p3"]),
                ("p1", &["r"]),
                ("p2", &["r"]),
                ("p3", &["r"]),
                ("r", &[]),
            ]),
            "\
o lane=0 in=[] pass=[] out=[0, 1, 2] w=3
p1 lane=0 in=[0] pass=[1, 2] out=[0] w=3
p2 lane=1 in=[1] pass=[0, 2] out=[0] w=3
p3 lane=2 in=[2] pass=[0] out=[0] w=3
r lane=0 in=[0] pass=[] out=[] w=1
"
        );
    }

    #[test]
    fn two_tips_on_one_parent_and_an_unrelated_root() {
        assert_eq!(
            trace(&[
                ("x", &["base"]),
                ("y", &["base"]),
                ("base", &[]),
                ("z", &[])
            ]),
            "\
x lane=0 in=[] pass=[] out=[0] w=1
y lane=1 in=[] pass=[0] out=[0] w=2
base lane=0 in=[0] pass=[] out=[] w=1
z lane=0 in=[] pass=[] out=[] w=1
"
        );
    }

    #[test]
    fn a_finished_lane_is_reused_but_a_lane_in_the_middle_stays_until_its_line_ends() {
        assert_eq!(
            trace(&[
                ("t1", &["p"]),
                ("t2", &["q"]),
                ("p", &[]),
                ("q", &[]),
                ("t3", &[]),
            ]),
            "\
t1 lane=0 in=[] pass=[] out=[0] w=1
t2 lane=1 in=[] pass=[0] out=[1] w=2
p lane=0 in=[0] pass=[1] out=[] w=2
q lane=1 in=[1] pass=[] out=[] w=2
t3 lane=0 in=[] pass=[] out=[] w=1
"
        );
    }

    #[test]
    fn pages_continue_from_the_lanes_the_previous_page_left() {
        let history: History = &[
            ("m", &["m1", "s2"]),
            ("s2", &["s1"]),
            ("m1", &["m0"]),
            ("s1", &["m0"]),
            ("m0", &[]),
        ];
        let whole = trace(history);
        // The same commits in pages of 2, 2 and 1, each page starting from the
        // lanes the page before it ended with (what a cursor carries).
        let mut paged = String::new();
        let mut cursor = Lanes::new();
        for page in history.chunks(2) {
            let mut lanes = cursor.clone();
            for (id, parents) in page {
                let r = assign_lanes(&mut lanes, id, &ids(parents));
                paged.push_str(&format!(
                    "{id} lane={} in={:?} pass={:?} out={:?} w={}\n",
                    r.lane, r.incoming, r.passing, r.outgoing, r.width
                ));
            }
            cursor = lanes;
        }
        assert_eq!(paged, whole);
        assert!(cursor.is_empty(), "nothing is left waiting at the root");
    }

    #[test]
    fn a_child_after_its_parent_leaves_a_lane_open_instead_of_failing() {
        // Clock skew in date order: `p` is listed before its second child.
        let mut lanes = Lanes::new();
        assign_lanes(&mut lanes, "c1", &ids(&["p"]));
        assign_lanes(&mut lanes, "p", &[]);
        let row = assign_lanes(&mut lanes, "c2", &ids(&["p"]));
        assert_eq!((row.lane, row.outgoing.as_slice()), (0, [0].as_slice()));
        assert_eq!(
            lanes,
            [Some("p".to_owned())],
            "the lane waits for a parent that is gone"
        );
    }

    #[test]
    fn parses_decorations_in_full_ref_form() {
        let d = parse_decorations(
            "HEAD -> refs/heads/main, tag: refs/tags/v1, refs/remotes/origin/main, \
             refs/remotes/origin/HEAD, refs/heads/feature/x",
        );
        let got: Vec<_> = d.iter().map(|d| (d.name.as_str(), d.kind)).collect();
        assert_eq!(
            got,
            [
                ("HEAD", DecorationKind::Head),
                ("main", DecorationKind::Branch),
                ("v1", DecorationKind::Tag),
                ("origin/main", DecorationKind::Remote),
                ("feature/x", DecorationKind::Branch),
            ]
        );
        let detached = parse_decorations("HEAD, refs/heads/x");
        assert_eq!(detached[0].kind, DecorationKind::Head);
        assert_eq!(detached[1].name, "x");
        assert!(parse_decorations("").is_empty());
    }

    #[test]
    fn parses_records() {
        let out = "aaa\x1fbbb ccc\x1fAda\x1fada@x\x1f17\x1fHEAD -> refs/heads/main\x1fMerge it\x1e\n\
                   bbb\x1f\x1fBob\x1fbob@x\x1f16\x1f\x1fFirst\x1e\n";
        let commits = parse_graph_log(out);
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].parents, ["bbb", "ccc"]);
        assert_eq!(commits[0].decorations.len(), 2);
        assert_eq!(commits[0].subject, "Merge it");
        assert!(commits[1].parents.is_empty());
        assert_eq!(commits[1].time, 16);
        assert!(parse_graph_log("junk").is_empty());
    }
}
