//! Stashes: save the working changes away (with a message, untracked files
//! optional), list them, see the files and the text of each, apply, pop and
//! drop. Local only, like the rest of this module's neighbours.
//!
//! A stash is named by its commit id, not by its `stash@{n}` position: the
//! positions shift whenever one is pushed or dropped, so a position the user
//! saw a moment ago can mean another stash by the time it is used. The
//! methods look the position up again, so a stash that is gone is an error and
//! never another stash.

use crate::error::{FailureKind, GitError};
use crate::repo::{Repo, failed};

/// A stash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stash {
    /// The stash commit's id: what every other method takes.
    pub id: String,
    /// The position now (`stash@{index}`), newest is 0. Not stable.
    pub index: usize,
    /// The branch it was made on (empty when git did not say).
    pub branch: String,
    /// The message the user gave, or git's `abc1234 subject of HEAD`.
    pub message: String,
    /// Commit time, seconds since the epoch.
    pub time: i64,
}

/// How a file differs in a stash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StashFileKind {
    /// Changed.
    Modified,
    /// Added (new in the index).
    Added,
    /// Deleted.
    Deleted,
    /// A file git did not track, saved with untracked files included.
    Untracked,
}

/// A file in a stash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StashFile {
    /// Repository-relative path, `/` separated.
    pub path: String,
    /// What the stash does to it.
    pub kind: StashFileKind,
}

/// Whether `text` is a full object id (40 or 64 hexadecimal digits), so it
/// can never be taken for an option or a revision expression.
fn is_object_id(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The stashes of `git stash list -z --format=%H%x1f%ct%x1f%gs`.
pub fn parse_stash_list(output: &str) -> Vec<Stash> {
    output
        .split('\0')
        .filter(|record| !record.trim().is_empty())
        .enumerate()
        .filter_map(|(index, record)| {
            let mut parts = record.trim_start_matches('\n').splitn(3, '\u{1f}');
            let id = parts.next()?.trim().to_owned();
            let time = parts.next()?.trim().parse().unwrap_or(0);
            let subject = parts.next().unwrap_or("").trim();
            if !is_object_id(&id) {
                return None;
            }
            // `On main: the message` or `WIP on main: 1234abc subject`.
            let (branch, message) = match subject.split_once(": ") {
                Some((head, message)) => {
                    let branch = head
                        .strip_prefix("WIP on ")
                        .or_else(|| head.strip_prefix("On "))
                        .unwrap_or(head);
                    (branch.to_owned(), message.to_owned())
                }
                None => (String::new(), subject.to_owned()),
            };
            Some(Stash {
                id,
                index,
                branch,
                message,
                time,
            })
        })
        .collect()
}

/// The files of `git diff --name-status -z` output (`M\0path\0A\0path\0`).
pub fn parse_name_status(output: &str) -> Vec<StashFile> {
    let mut parts = output.split('\0');
    let mut files = Vec::new();
    while let Some(status) = parts.next() {
        let status = status.trim();
        if status.is_empty() {
            continue;
        }
        let Some(path) = parts.next().filter(|p| !p.is_empty()) else {
            break;
        };
        let kind = match status.chars().next() {
            Some('A') => StashFileKind::Added,
            Some('D') => StashFileKind::Deleted,
            _ => StashFileKind::Modified,
        };
        files.push(StashFile {
            path: path.to_owned(),
            kind,
        });
    }
    files
}

fn not_found(id: &str) -> GitError {
    GitError::Failed {
        kind: FailureKind::StashNotFound,
        message: format!(
            "The stash {} no longer exists.",
            id.chars().take(8).collect::<String>()
        ),
    }
}

impl Repo {
    /// Runs a `git stash` subcommand. Every other command of this crate runs
    /// with `GIT_LITERAL_PATHSPECS=1` so that file names are never read as
    /// patterns, but `git stash` builds pathspecs of its own, and with them
    /// literal it saves the untracked files and then leaves them in the work
    /// tree. The paths handed to stash commands here are ids and positions,
    /// never user file names, so the variable is not needed.
    fn run_stash(&self, args: &[&str]) -> Result<Vec<u8>, GitError> {
        let mut cmd = self.git.command(&self.root, args);
        cmd.env_remove("GIT_LITERAL_PATHSPECS");
        let out = self.git.output(cmd, None)?;
        if out.ok {
            Ok(out.stdout)
        } else {
            Err(failed(&out))
        }
    }

    /// Stashes the working changes (staged and unstaged), with `message`, and
    /// with the untracked files when asked. The working tree is clean after.
    ///
    /// # Errors
    /// [`FailureKind::NothingToStash`] when there is nothing to save.
    pub fn stash_push(
        &self,
        message: Option<&str>,
        include_untracked: bool,
    ) -> Result<(), GitError> {
        let mut args = vec!["stash", "push"];
        if include_untracked {
            args.push("--include-untracked");
        }
        let message = message.map(str::trim).filter(|m| !m.is_empty());
        if let Some(message) = message {
            args.extend(["-m", message]);
        }
        let out = String::from_utf8_lossy(&self.run_stash(&args)?).into_owned();
        // Git says so and still exits with 0.
        if out.contains("No local changes to save") {
            return Err(GitError::Failed {
                kind: FailureKind::NothingToStash,
                message: "There are no local changes to stash.".to_owned(),
            });
        }
        Ok(())
    }

    /// The stashes, newest first.
    pub fn stash_list(&self) -> Result<Vec<Stash>, GitError> {
        let out = self.text(&["stash", "list", "-z", "--format=%H%x1f%ct%x1f%gs"])?;
        Ok(parse_stash_list(&out))
    }

    /// The current position of the stash `id`.
    fn stash_ref(&self, id: &str) -> Result<String, GitError> {
        if !is_object_id(id) {
            return Err(not_found(id));
        }
        self.stash_list()?
            .into_iter()
            .find(|s| s.id == id)
            .map(|s| format!("stash@{{{}}}", s.index))
            .ok_or_else(|| not_found(id))
    }

    /// The files of a stash: the tracked changes, then the untracked files it
    /// holds.
    pub fn stash_files(&self, id: &str) -> Result<Vec<StashFile>, GitError> {
        self.stash_ref(id)?;
        let base = format!("{id}^1");
        let mut files = parse_name_status(&self.text(&[
            "diff",
            "--name-status",
            "-z",
            "--no-renames",
            &base,
            id,
        ])?);
        let untracked = format!("{id}^3");
        if self
            .run(&["rev-parse", "--verify", "-q", &untracked])
            .is_ok()
        {
            let listed = self.text(&["ls-tree", "-r", "--name-only", "-z", &untracked])?;
            files.extend(
                listed
                    .split('\0')
                    .filter(|p| !p.is_empty())
                    .map(|path| StashFile {
                        path: path.to_owned(),
                        kind: StashFileKind::Untracked,
                    }),
            );
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(files)
    }

    /// A file's text before the stash (where it was stashed from) and in it:
    /// `(old, new)`, `None` for a side where the file does not exist.
    pub fn stash_file_texts(
        &self,
        id: &str,
        path: &str,
        kind: StashFileKind,
    ) -> Result<(Option<String>, Option<String>), GitError> {
        self.stash_ref(id)?;
        Ok(match kind {
            StashFileKind::Untracked => (None, self.show(&format!("{id}^3:{path}"))?),
            StashFileKind::Added => (None, self.show(&format!("{id}:{path}"))?),
            StashFileKind::Deleted => (self.show(&format!("{id}^1:{path}"))?, None),
            StashFileKind::Modified => (
                self.show(&format!("{id}^1:{path}"))?,
                self.show(&format!("{id}:{path}"))?,
            ),
        })
    }

    /// Applies a stash to the working tree and keeps it. Git refuses when
    /// local changes would be overwritten ([`FailureKind::LocalChanges`]) and
    /// leaves conflicts in the files ([`FailureKind::Conflicts`]); the stash is
    /// kept either way.
    pub fn stash_apply(&self, id: &str) -> Result<(), GitError> {
        let at = self.stash_ref(id)?;
        self.run_stash(&["stash", "apply", &at])?;
        Ok(())
    }

    /// Applies a stash and drops it. With conflicts git keeps the stash, so
    /// nothing is lost.
    pub fn stash_pop(&self, id: &str) -> Result<(), GitError> {
        let at = self.stash_ref(id)?;
        self.run_stash(&["stash", "pop", &at])?;
        Ok(())
    }

    /// Drops a stash. It stays recoverable from git's object store until
    /// garbage collection, but not through any list.
    pub fn stash_drop(&self, id: &str) -> Result<(), GitError> {
        let at = self.stash_ref(id)?;
        self.run_stash(&["stash", "drop", &at])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    #[test]
    fn parses_the_list_with_branch_and_message() {
        let out = format!(
            "{A}\u{1f}1700000100\u{1f}On main: half done\0{B}\u{1f}1700000000\u{1f}WIP on feature/x: 1a2b3c4 Fix the thing\0"
        );
        let stashes = parse_stash_list(&out);
        assert_eq!(stashes.len(), 2);
        assert_eq!(
            (
                stashes[0].index,
                stashes[0].branch.as_str(),
                stashes[0].message.as_str()
            ),
            (0, "main", "half done")
        );
        assert_eq!(stashes[0].time, 1_700_000_100);
        assert_eq!(
            (
                stashes[1].index,
                stashes[1].branch.as_str(),
                stashes[1].message.as_str()
            ),
            (1, "feature/x", "1a2b3c4 Fix the thing")
        );
    }

    #[test]
    fn a_message_with_a_colon_and_a_subject_without_one_survive() {
        let out = format!(
            "{A}\u{1f}1\u{1f}On main: fix: the parser\0{B}\u{1f}2\u{1f}custom reflog text\0"
        );
        let stashes = parse_stash_list(&out);
        assert_eq!(stashes[0].message, "fix: the parser");
        assert_eq!(stashes[1].branch, "");
        assert_eq!(stashes[1].message, "custom reflog text");
    }

    #[test]
    fn junk_and_empty_lists_give_nothing() {
        assert!(parse_stash_list("").is_empty());
        assert!(parse_stash_list("\0\0").is_empty());
        assert!(parse_stash_list("not-an-id\u{1f}1\u{1f}On main: x\0").is_empty());
    }

    #[test]
    fn parses_name_status_with_odd_paths() {
        let out = "M\0src/a.ts\0A\0new file.ts\0D\0gone.ts\0M\0dir/ü ünï.ts\0";
        let files = parse_name_status(out);
        let got: Vec<_> = files.iter().map(|f| (f.path.as_str(), f.kind)).collect();
        assert_eq!(
            got,
            [
                ("src/a.ts", StashFileKind::Modified),
                ("new file.ts", StashFileKind::Added),
                ("gone.ts", StashFileKind::Deleted),
                ("dir/ü ünï.ts", StashFileKind::Modified),
            ]
        );
        assert!(parse_name_status("").is_empty());
        // A status without its path (cut off) is dropped, not misread.
        assert!(parse_name_status("M\0").is_empty());
    }

    #[test]
    fn only_full_hex_ids_are_accepted() {
        assert!(is_object_id(A));
        assert!(!is_object_id("stash@{0}"));
        assert!(!is_object_id("--all"));
        assert!(!is_object_id(&A[..39]));
        assert!(!is_object_id(&format!("{}g", &A[..39])));
    }
}
