//! The commit graph of the History window: pages of commits with the lanes to
//! draw, computed here (`ferrule_git::assign_lanes`) so the view only renders
//! what it receives.
//!
//! The server keeps nothing between pages. A page request carries a cursor
//! with the number of commits listed so far, the last one listed and the lanes
//! the previous page ended with. The page reads one commit of overlap (the last
//! one listed) to notice that the history changed (a commit, a fetch, a
//! checkout) between the two requests: then the answer is `stale` and the view
//! starts again from the first page, rather than showing a list with a commit
//! twice or missing.

use ferrule_git::{DecorationKind, GraphCommit, GraphLogQuery, GraphRev, Lanes, assign_lanes};
use ferrule_ipc::{self as ipc, IpcError};

use crate::git::{git_error, seconds};
use crate::session::{Session, blocking};

/// Rows of a page when the view does not say, and the most it may ask.
const DEFAULT_LIMIT: u32 = 200;
const MAX_LIMIT: u32 = 1000;

fn rev_from_ipc(rev: ipc::GitGraphRev) -> GraphRev {
    match rev {
        ipc::GitGraphRev::Current => GraphRev::Current,
        ipc::GitGraphRev::All => GraphRev::All,
        ipc::GitGraphRev::Branch { name } => GraphRev::Branch(name),
    }
}

fn ref_kind(kind: DecorationKind) -> ipc::GitRefKind {
    match kind {
        DecorationKind::Head => ipc::GitRefKind::Head,
        DecorationKind::Branch => ipc::GitRefKind::Branch,
        DecorationKind::Remote => ipc::GitRefKind::Remote,
        DecorationKind::Tag => ipc::GitRefKind::Tag,
    }
}

/// The row of a commit; `lanes` is `None` for a list without graph lines.
fn row_of(commit: GraphCommit, lanes: Option<&mut Lanes>) -> ipc::GitGraphRow {
    let drawn = lanes
        .map(|lanes| assign_lanes(lanes, &commit.id, &commit.parents))
        .unwrap_or_default();
    ipc::GitGraphRow {
        short_id: commit.id.chars().take(8).collect(),
        id: commit.id,
        author: commit.author,
        email: commit.email,
        time: seconds(commit.time),
        subject: commit.subject,
        parents: u32::try_from(commit.parents.len()).unwrap_or(u32::MAX),
        refs: commit
            .decorations
            .into_iter()
            .map(|d| ipc::GitRefLabel {
                name: d.name,
                kind: ref_kind(d.kind),
            })
            .collect(),
        lane: drawn.lane,
        passing: drawn.passing,
        incoming: drawn.incoming,
        outgoing: drawn.outgoing,
        width: drawn.width.max(1),
    }
}

impl Session {
    /// One page of the commit graph of the open project: the commits of a
    /// branch (or all of them), newest first, each with the lanes to draw.
    ///
    /// # Errors
    /// No repository, or an unknown branch.
    pub async fn git_graph_page(
        &self,
        request: ipc::GitGraphRequest,
    ) -> Result<ipc::GitGraphPage, IpcError> {
        let git = self.git()?;
        let limit = if request.limit == 0 {
            DEFAULT_LIMIT
        } else {
            request.limit.min(MAX_LIMIT)
        } as usize;
        blocking(move || {
            let (repo, _) = git.repo()?;
            let author = request.author.filter(|a| !a.trim().is_empty());
            let graph = author.is_none();
            let cursor = request.cursor;
            // With a cursor, one commit before the page is read too: it must be
            // the last one the view has, or the history changed.
            let (skip, take) = match &cursor {
                Some(c) => (c.skip.saturating_sub(1) as usize, limit + 1),
                None => (0, limit),
            };
            let mut commits = repo
                .graph_log(&GraphLogQuery {
                    rev: rev_from_ipc(request.rev),
                    author,
                    skip,
                    limit: take,
                    topo: repo.has_commit_graph(),
                })
                .map_err(git_error)?;
            if let Some(c) = &cursor {
                if commits.first().map(|x| x.id.as_str()) != Some(c.last_id.as_str()) {
                    return Ok(ipc::GitGraphPage {
                        rows: Vec::new(),
                        next: None,
                        stale: true,
                        graph,
                    });
                }
                commits.remove(0);
            }
            let listed_before = cursor.as_ref().map_or(0, |c| c.skip as usize);
            let mut lanes = cursor.map(|c| c.lanes).unwrap_or_default();
            let more = commits.len() == limit;
            let last_id = commits.last().map(|c| c.id.clone());
            let listed = listed_before + commits.len();
            let rows: Vec<ipc::GitGraphRow> = commits
                .into_iter()
                .map(|commit| row_of(commit, graph.then_some(&mut lanes)))
                .collect();
            let next = match last_id {
                Some(last_id) if more => Some(ipc::GitGraphCursor {
                    skip: u32::try_from(listed).unwrap_or(u32::MAX),
                    last_id,
                    lanes: if graph { lanes } else { Vec::new() },
                }),
                _ => None,
            };
            Ok(ipc::GitGraphPage {
                rows,
                next,
                stale: false,
                graph,
            })
        })
        .await
    }
}
