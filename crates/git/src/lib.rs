//! Git integration (`docs/ARCHITECTURE.md`, 4.9): runs the user's `git`
//! executable with machine-readable output and parses it. Line diffs (for
//! gutter markers, rollback and the diff viewer) are computed here.
//!
//! Everything here is local except `Repo::run_remote` (fetch, pull, push),
//! which runs only when a caller asks for one operation. Prompts are always
//! disabled and no credential is read, stored or logged.

mod blame;
mod branches;
mod conflict;
mod diff;
mod error;
mod graph;
mod log;
mod remote;
mod repo;
mod stash;
mod status;

pub use blame::{BlameLine, parse_blame};
pub use branches::{BRANCH_FORMAT, Branch, parse_branches};
pub use conflict::{
    ConflictHunk, ConflictKind, ConflictPart, ConflictStages, ManualReason, Resolution,
    apply_resolutions, parse_conflict_markers,
};
pub use diff::{
    DiffRow, Hunk, HunkKind, LineKind, Ranges, SplitRow, diff_lines, hunk_base_text, rollback_hunk,
    split_rows, unified_rows, word_ranges,
};
pub use error::{FailureKind, GitError};
pub use graph::{
    Decoration, DecorationKind, GRAPH_FORMAT, GraphCommit, GraphLogQuery, GraphRev, LaneRow, Lanes,
    assign_lanes, parse_graph_log,
};
pub use log::{Commit, LOG_FORMAT, parse_log};
pub use remote::{
    PullMode, RemoteError, RemoteFailureKind, RemoteOp, RemoteProgress, RemoteSummary, redact,
};
pub use repo::{ConflictFile, Git, Repo};
pub use stash::{Stash, StashFile, StashFileKind, parse_name_status, parse_stash_list};
pub use status::{BranchInfo, Change, FileStatus, RepoStatus, StatusKind, parse_status};
