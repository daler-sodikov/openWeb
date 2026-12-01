//! Running `git`: discovery and every operation Ferrule uses. Only local
//! subcommands; prompts are disabled and no credentials are read.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::blame::{BlameLine, parse_blame};
use crate::branches::{BRANCH_FORMAT, Branch, parse_branches};
use crate::conflict::{
    ConflictKind, ConflictPart, ConflictStages, ManualReason, Resolution, StageEntry,
    apply_resolutions, kind_of, parse_conflict_markers, parse_unmerged,
};
use crate::error::{FailureKind, GitError, classify};
use crate::log::{Commit, LOG_FORMAT, parse_log};
use crate::status::{RepoStatus, parse_status};

/// The `git` executable.
#[derive(Debug, Clone)]
pub struct Git {
    program: PathBuf,
}

/// Output of a finished command.
pub(crate) struct Output {
    pub(crate) ok: bool,
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr: String,
}

impl Git {
    /// Uses `program` (a path, or `git` to search `PATH`).
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
        }
    }

    pub(crate) fn command(&self, dir: &Path, args: &[&str]) -> Command {
        let mut cmd = Command::new(&self.program);
        cmd.current_dir(dir)
            .args(["-c", "core.quotepath=off", "-c", "color.ui=false"])
            .args(args)
            // Stable messages to recognize failures; no prompts, ever.
            .env("LC_ALL", "C")
            .env("LANGUAGE", "C")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_LITERAL_PATHSPECS", "1")
            .env("GIT_PAGER", "cat")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // CREATE_NO_WINDOW: no console window flashes for each call.
            cmd.creation_flags(0x0800_0000);
        }
        cmd
    }

    pub(crate) fn output(
        &self,
        mut cmd: Command,
        stdin: Option<&[u8]>,
    ) -> Result<Output, GitError> {
        let not_installed = |err: std::io::Error| GitError::NotInstalled {
            program: self.program.display().to_string(),
            message: err.to_string(),
        };
        if stdin.is_some() {
            cmd.stdin(Stdio::piped());
        }
        let mut child = cmd.spawn().map_err(not_installed)?;
        if let Some(input) = stdin
            && let Some(mut pipe) = child.stdin.take()
        {
            // A thread, so a large input cannot deadlock against the
            // output pipes.
            let input = input.to_vec();
            std::thread::spawn(move || {
                let _ = pipe.write_all(&input);
            });
        }
        let out = child.wait_with_output().map_err(not_installed)?;
        Ok(Output {
            ok: out.status.success(),
            stdout: out.stdout,
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        })
    }

    /// The git version (`git version 2.45.0`), to check it runs.
    pub fn version(&self) -> Result<String, GitError> {
        let cmd = self.command(Path::new("."), &["--version"]);
        let out = self.output(cmd, None)?;
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    }

    /// The repository containing `dir`, if any.
    pub fn discover(&self, dir: &Path) -> Result<Option<Repo>, GitError> {
        let cmd = self.command(dir, &["rev-parse", "--show-toplevel", "--show-prefix"]);
        let out = self.output(cmd, None)?;
        if !out.ok {
            return Ok(None);
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let mut lines = text.lines();
        let root = lines
            .next()
            .ok_or_else(|| GitError::Parse("rev-parse printed nothing".into()))?;
        let prefix = lines.next().unwrap_or("").trim_end_matches('/').to_owned();
        Ok(Some(Repo {
            git: self.clone(),
            root: PathBuf::from(root),
            prefix,
        }))
    }
}

/// A conflicted file: its sides and, for a resolvable text conflict, its
/// parts (plain text and hunks).
#[derive(Debug, Clone)]
pub struct ConflictFile {
    /// Repository-relative path.
    pub path: String,
    /// What kind of conflict.
    pub kind: ConflictKind,
    /// `Some` when the file must be resolved by hand.
    pub manual: Option<ManualReason>,
    /// The index stages.
    pub stages: ConflictStages,
    /// The working file split at its markers (empty when `manual`).
    pub parts: Vec<ConflictPart>,
}

/// A repository (its worktree root).
#[derive(Debug, Clone)]
pub struct Repo {
    pub(crate) git: Git,
    pub(crate) root: PathBuf,
    prefix: String,
}

pub(crate) fn failed(out: &Output) -> GitError {
    let stdout = String::from_utf8_lossy(&out.stdout);
    let text = if out.stderr.trim().is_empty() {
        stdout.trim().to_owned()
    } else {
        out.stderr.trim().to_owned()
    };
    GitError::Failed {
        kind: classify(&format!("{}\n{stdout}", out.stderr)),
        message: text,
    }
}

impl Repo {
    /// Worktree root.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The directory `discover` was called with, relative to the root
    /// (`""` at the root, else `a/b`).
    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    fn run_with(&self, args: &[&str], stdin: Option<&[u8]>) -> Result<Vec<u8>, GitError> {
        let out = self.git.output(self.git.command(&self.root, args), stdin)?;
        if out.ok {
            Ok(out.stdout)
        } else {
            Err(failed(&out))
        }
    }

    pub(crate) fn run(&self, args: &[&str]) -> Result<Vec<u8>, GitError> {
        self.run_with(args, None)
    }

    pub(crate) fn text(&self, args: &[&str]) -> Result<String, GitError> {
        Ok(String::from_utf8_lossy(&self.run(args)?).into_owned())
    }

    /// The status: branch, changed, untracked and ignored files.
    pub fn status(&self) -> Result<RepoStatus, GitError> {
        let mut cmd = self.git.command(
            &self.root,
            &[
                "status",
                "--porcelain=v2",
                "-z",
                "--branch",
                "--untracked-files=all",
                "--ignored=matching",
            ],
        );
        // A read: never take the index lock (an editor polls often).
        cmd.env("GIT_OPTIONAL_LOCKS", "0");
        let out = self.git.output(cmd, None)?;
        if !out.ok {
            return Err(failed(&out));
        }
        parse_status(&out.stdout)
    }

    /// The index version of a file (`None` if not in the index).
    pub fn index_text(&self, path: &str) -> Result<Option<String>, GitError> {
        self.show(&format!(":{path}"))
    }

    /// The HEAD version of a file (`None` if not in HEAD).
    pub fn head_text(&self, path: &str) -> Result<Option<String>, GitError> {
        self.show(&format!("HEAD:{path}"))
    }

    pub(crate) fn show(&self, spec: &str) -> Result<Option<String>, GitError> {
        match self.run(&["show", spec]) {
            Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
            Err(GitError::Failed { .. }) => Ok(None),
            Err(err) => Err(err),
        }
    }

    /// Blame of `path` with `contents` as its current text (unsaved edits
    /// included), one entry per line.
    pub fn blame(&self, path: &str, contents: &str) -> Result<Vec<BlameLine>, GitError> {
        let out = self.run_with(
            &["blame", "--porcelain", "--contents", "-", "--", path],
            Some(contents.as_bytes()),
        )?;
        parse_blame(&String::from_utf8_lossy(&out))
    }

    /// Up to `limit` commits of the current branch, or of `path` (following
    /// renames).
    pub fn log(&self, path: Option<&str>, limit: usize) -> Result<Vec<Commit>, GitError> {
        let limit = format!("-n{limit}");
        let mut args = vec!["log", LOG_FORMAT, limit.as_str()];
        if let Some(path) = path {
            args.extend(["--follow", "--", path]);
        }
        match self.text(&args) {
            Ok(out) => Ok(parse_log(&out)),
            // No commits yet.
            Err(GitError::Failed { message, .. })
                if message.contains("does not have any commits") =>
            {
                Ok(Vec::new())
            }
            Err(err) => Err(err),
        }
    }

    /// Local and remote branches.
    pub fn branches(&self) -> Result<Vec<Branch>, GitError> {
        let out = self.text(&["for-each-ref", BRANCH_FORMAT, "refs/heads", "refs/remotes"])?;
        Ok(parse_branches(&out))
    }

    /// Checks out a local branch, or a remote one as a new tracking branch.
    /// Git refuses when local changes would be overwritten.
    pub fn checkout(&self, name: &str, remote: bool) -> Result<(), GitError> {
        if remote {
            self.run(&["switch", "--track", name])?;
        } else {
            self.run(&["switch", name])?;
        }
        Ok(())
    }

    /// Creates a branch at HEAD and optionally checks it out.
    pub fn create_branch(&self, name: &str, checkout: bool) -> Result<(), GitError> {
        if checkout {
            self.run(&["switch", "-c", name])?;
        } else {
            self.run(&["branch", "--", name])?;
        }
        Ok(())
    }

    /// Deletes a local branch; refuses an unmerged one unless `force`.
    pub fn delete_branch(&self, name: &str, force: bool) -> Result<(), GitError> {
        self.run(&["branch", if force { "-D" } else { "-d" }, "--", name])?;
        Ok(())
    }

    /// Repository paths in a merge conflict, sorted.
    pub fn conflicted_paths(&self) -> Result<Vec<String>, GitError> {
        let mut paths: Vec<String> = parse_unmerged(&self.run(&["ls-files", "-u", "-z"])?)?
            .into_iter()
            .map(|e| e.path)
            .collect();
        paths.dedup();
        Ok(paths)
    }

    /// Reads the three stages of a conflicted path and, for a text
    /// conflict, the hunks in the working file. Add/add, delete/modify,
    /// both-deleted, binary and malformed files are marked `manual`.
    pub fn conflict(&self, path: &str) -> Result<ConflictFile, GitError> {
        let entries: Vec<StageEntry> = parse_unmerged(&self.run(&["ls-files", "-u", "-z"])?)?
            .into_iter()
            .filter(|e| e.path == path)
            .collect();
        if entries.is_empty() {
            return Err(GitError::Failed {
                kind: FailureKind::Other,
                message: format!("{path} is not in a merge conflict"),
            });
        }
        let blob = |stage: u8| -> Result<Option<Vec<u8>>, GitError> {
            entries
                .iter()
                .find(|e| e.stage == stage)
                .map(|e| self.run(&["cat-file", "blob", &e.oid]))
                .transpose()
        };
        let stages = ConflictStages {
            base: blob(1)?,
            ours: blob(2)?,
            theirs: blob(3)?,
        };
        let kind = if stages.is_binary() {
            ConflictKind::Binary
        } else {
            kind_of(
                stages.base.is_some(),
                stages.ours.is_some(),
                stages.theirs.is_some(),
            )
        };
        let mut manual = match kind {
            ConflictKind::Text => None,
            ConflictKind::AddAdd => Some(ManualReason::AddAdd),
            ConflictKind::DeleteModify => Some(ManualReason::DeleteModify),
            ConflictKind::BothDeleted => Some(ManualReason::BothDeleted),
            ConflictKind::Binary => Some(ManualReason::Binary),
        };
        let mut parts = Vec::new();
        if manual.is_none() {
            let parsed = fs::read(self.work_path(path)?)
                .ok()
                .and_then(|b| String::from_utf8(b).ok())
                .and_then(|t| parse_conflict_markers(&t))
                .filter(|p| p.iter().any(|p| matches!(p, ConflictPart::Hunk(_))));
            match parsed {
                Some(p) => parts = p,
                None => manual = Some(ManualReason::MalformedMarkers),
            }
        }
        Ok(ConflictFile {
            path: path.to_owned(),
            kind,
            manual,
            stages,
            parts,
        })
    }

    /// Writes the working file with one resolution per hunk. Does **not**
    /// stage it: the file stays conflicted until [`Repo::stage`] is called.
    /// Fails if the file changed since it was read (another hunk count).
    pub fn write_resolution(&self, path: &str, resolutions: &[Resolution]) -> Result<(), GitError> {
        let file = self.conflict(path)?;
        if let Some(reason) = file.manual {
            return Err(GitError::Failed {
                kind: FailureKind::Other,
                message: format!("{path} must be resolved manually ({reason:?})"),
            });
        }
        let text = apply_resolutions(&file.parts, resolutions)?;
        fs::write(self.work_path(path)?, text).map_err(|e| GitError::Failed {
            kind: FailureKind::Other,
            message: format!("cannot write {path}: {e}"),
        })
    }

    /// The working-tree path of a repository-relative `path`; refuses
    /// absolute paths and `..`.
    fn work_path(&self, path: &str) -> Result<PathBuf, GitError> {
        let rel = Path::new(path);
        let safe = !path.is_empty()
            && rel
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)));
        if safe {
            Ok(self.root.join(rel))
        } else {
            Err(GitError::Failed {
                kind: FailureKind::Other,
                message: format!("invalid path {path}"),
            })
        }
    }

    /// Stages files (new, changed or deleted).
    pub fn stage(&self, paths: &[&str]) -> Result<(), GitError> {
        let mut args = vec!["add", "--all", "--"];
        args.extend(paths);
        self.run(&args)?;
        Ok(())
    }

    /// Unstages files (back to HEAD in the index; before the first commit,
    /// removes them from the index).
    pub fn unstage(&self, paths: &[&str]) -> Result<(), GitError> {
        let has_head = self.run(&["rev-parse", "--verify", "-q", "HEAD"]).is_ok();
        let mut args = if has_head {
            vec!["restore", "--staged", "--"]
        } else {
            vec!["rm", "--cached", "-r", "-q", "--"]
        };
        args.extend(paths);
        self.run(&args)?;
        Ok(())
    }

    /// Commits the index. Hooks run; a failing hook is reported as
    /// [`FailureKind::HookFailed`].
    pub fn commit(&self, message: &str, amend: bool) -> Result<String, GitError> {
        let mut args = vec!["commit", "--cleanup=strip", "-F", "-"];
        if amend {
            args.push("--amend");
        }
        match self.run_with(&args, Some(message.as_bytes())) {
            Ok(_) => Ok(self
                .text(&["rev-parse", "--short", "HEAD"])?
                .trim()
                .to_owned()),
            Err(GitError::Failed {
                kind: FailureKind::Other,
                message,
            }) if self.has_commit_hooks() => Err(GitError::Failed {
                kind: FailureKind::HookFailed,
                message,
            }),
            Err(err) => Err(err),
        }
    }

    fn has_commit_hooks(&self) -> bool {
        let Ok(dir) = self.text(&["rev-parse", "--git-path", "hooks"]) else {
            return false;
        };
        let dir = self.root.join(dir.trim());
        ["pre-commit", "commit-msg", "prepare-commit-msg"]
            .iter()
            .any(|hook| dir.join(hook).is_file())
    }

    /// The message of the last commit (for Amend).
    pub fn last_message(&self) -> Result<Option<String>, GitError> {
        match self.text(&["log", "-1", "--format=%B"]) {
            Ok(text) => Ok(Some(text.trim_end().to_owned())),
            Err(GitError::Failed { .. }) => Ok(None),
            Err(err) => Err(err),
        }
    }
}
