//! Stashes of the open project's repository: push (with a message, untracked
//! files optional), list, the files and a diff of each, apply, pop and drop.
//! Every Git call runs on a blocking thread; the status is refreshed after a
//! change.
//!
//! A stash is named by its commit id (see `ferrule_git::Repo::stash_list`).
//! Applying or popping is refused while a document the stash would change has
//! unsaved edits, so the stash never overwrites text the user has not saved;
//! git itself refuses when saved local changes are in the way. A pop that
//! conflicts keeps the stash. Dropping asks for no confirmation here: the view
//! asks the user before it calls `git_stash_drop`.

use ferrule_git::{FailureKind, GitError, Repo, StashFile, StashFileKind};
use ferrule_ipc::{self as ipc, IpcError, IpcErrorKind};

use crate::git::{diff_of_texts, git_error, seconds, to_project, to_repo};
use crate::session::{Session, blocking};

fn kind_to_ipc(kind: StashFileKind) -> ipc::GitFileKind {
    match kind {
        StashFileKind::Modified => ipc::GitFileKind::Modified,
        StashFileKind::Added => ipc::GitFileKind::Added,
        StashFileKind::Deleted => ipc::GitFileKind::Deleted,
        StashFileKind::Untracked => ipc::GitFileKind::Untracked,
    }
}

/// An error in the words of a stash: the generic text of a failed checkout
/// would be wrong here.
fn stash_error(err: GitError) -> IpcError {
    match err {
        GitError::Failed {
            kind: FailureKind::LocalChanges,
            message,
        } => IpcError::new(
            IpcErrorKind::Conflict,
            format!(
                "The stash would overwrite local changes. Commit, stash or roll them back \
                 first; the stash is kept.\n{message}"
            ),
        ),
        GitError::Failed {
            kind: FailureKind::Conflicts,
            ..
        } => IpcError::new(
            IpcErrorKind::Conflict,
            "Applying the stash left conflicts in your files. Resolve them in the Commit \
             window; the stash is kept.",
        ),
        GitError::Failed {
            kind: FailureKind::StashNotFound,
            message,
        } => IpcError::new(IpcErrorKind::NotFound, message),
        other => git_error(other),
    }
}

/// The files of a stash that lie inside the project, with project paths.
fn project_files(
    repo: &Repo,
    prefix: &str,
    id: &str,
) -> Result<Vec<(String, StashFile)>, IpcError> {
    Ok(repo
        .stash_files(id)
        .map_err(stash_error)?
        .into_iter()
        .filter_map(|f| to_project(prefix, &f.path).map(|p| (p, f)))
        .collect())
}

impl Session {
    /// A Git change on a blocking thread, with the status refreshed before
    /// it returns and errors in the words of a stash.
    async fn stash_write(
        &self,
        change: impl FnOnce(&Repo) -> Result<(), GitError> + Send + 'static,
    ) -> Result<(), IpcError> {
        let git = self.git()?;
        blocking(move || {
            let (repo, _) = git.repo()?;
            let result = change(&repo).map_err(stash_error);
            git.refresh_now();
            result
        })
        .await
    }

    /// Saves every unsaved document, then stashes the working changes (the
    /// untracked files too when asked). Without a message git writes its own.
    ///
    /// # Errors
    /// There is nothing to stash, or git refuses.
    pub async fn git_stash_push(
        &self,
        message: Option<String>,
        include_untracked: bool,
    ) -> Result<(), IpcError> {
        // Only saved text can be stashed; the editor keeps what it has.
        for doc in self.open_docs() {
            let dirty = doc.lock().is_ok_and(|s| s.dirty());
            if dirty && !doc.read_only {
                self.save_document(doc.id).await?;
            }
        }
        self.stash_write(move |repo| repo.stash_push(message.as_deref(), include_untracked))
            .await
    }

    /// The stashes, newest first.
    pub async fn git_stash_list(&self) -> Result<Vec<ipc::GitStash>, IpcError> {
        let git = self.git()?;
        blocking(move || {
            let (repo, _) = git.repo()?;
            Ok(repo
                .stash_list()
                .map_err(stash_error)?
                .into_iter()
                .map(|s| ipc::GitStash {
                    id: s.id,
                    index: u32::try_from(s.index).unwrap_or(u32::MAX),
                    branch: s.branch,
                    message: s.message,
                    time: seconds(s.time),
                })
                .collect())
        })
        .await
    }

    /// The project files a stash holds, by path.
    pub async fn git_stash_files(&self, id: String) -> Result<Vec<ipc::GitStashFile>, IpcError> {
        let git = self.git()?;
        blocking(move || {
            let (repo, prefix) = git.repo()?;
            Ok(project_files(&repo, &prefix, &id)?
                .into_iter()
                .map(|(path, f)| ipc::GitStashFile {
                    path,
                    kind: kind_to_ipc(f.kind),
                })
                .collect())
        })
        .await
    }

    /// One file of a stash against the commit the stash was made on, ready
    /// to draw with the same view as a diff against HEAD.
    pub async fn git_stash_diff(
        &self,
        id: String,
        path: String,
        mode: ipc::GitDiffMode,
    ) -> Result<ipc::GitDiff, IpcError> {
        let git = self.git()?;
        blocking(move || {
            let (repo, prefix) = git.repo()?;
            let repo_path = to_repo(&prefix, &path);
            let file = repo
                .stash_files(&id)
                .map_err(stash_error)?
                .into_iter()
                .find(|f| f.path == repo_path)
                .ok_or_else(|| {
                    IpcError::new(
                        IpcErrorKind::NotFound,
                        format!("{path} is not in that stash"),
                    )
                })?;
            let (old, new) = repo
                .stash_file_texts(&id, &repo_path, file.kind)
                .map_err(stash_error)?;
            let normalize = |t: Option<String>| t.map(|t| t.replace("\r\n", "\n"));
            let (old, new) = (normalize(old), normalize(new));
            let short: String = id.chars().take(8).collect();
            let old_label = match &old {
                None => "(new file)".to_owned(),
                Some(_) => format!("Before stash {short}"),
            };
            let new_label = match &new {
                None => "Stash (deleted)".to_owned(),
                Some(_) => format!("Stash {short}"),
            };
            Ok(diff_of_texts(
                path,
                old_label,
                new_label,
                &old.unwrap_or_default(),
                &new.unwrap_or_default(),
                mode,
            ))
        })
        .await
    }

    /// Applies a stash to the working tree and keeps it. Refused while a
    /// document it would change has unsaved edits.
    ///
    /// # Errors
    /// Unsaved documents, local changes in the way (git refuses), conflicts
    /// (left in the files), or a stash that no longer exists.
    pub async fn git_stash_apply(&self, id: String) -> Result<(), IpcError> {
        self.refuse_over_unsaved(&id).await?;
        self.stash_write(move |repo| repo.stash_apply(&id)).await
    }

    /// Applies a stash and drops it; with conflicts the stash is kept.
    ///
    /// # Errors
    /// As [`Session::git_stash_apply`].
    pub async fn git_stash_pop(&self, id: String) -> Result<(), IpcError> {
        self.refuse_over_unsaved(&id).await?;
        self.stash_write(move |repo| repo.stash_pop(&id)).await
    }

    /// Drops a stash for good (git keeps the commit until garbage
    /// collection, but no list shows it). The view confirms with the user
    /// before calling this.
    ///
    /// # Errors
    /// A stash that no longer exists.
    pub async fn git_stash_drop(&self, id: String) -> Result<(), IpcError> {
        self.stash_write(move |repo| repo.stash_drop(&id)).await
    }

    /// Fails when a stash would change a document that has unsaved edits.
    async fn refuse_over_unsaved(&self, id: &str) -> Result<(), IpcError> {
        let dirty: Vec<String> = self
            .open_docs()
            .into_iter()
            .filter(|d| d.lock().is_ok_and(|s| s.dirty()))
            .map(|d| d.rel_path.clone())
            .collect();
        if dirty.is_empty() {
            return Ok(());
        }
        let git = self.git()?;
        let id = id.to_owned();
        let touched = blocking(move || {
            let (repo, prefix) = git.repo()?;
            Ok(project_files(&repo, &prefix, &id)?
                .into_iter()
                .map(|(path, _)| path)
                .collect::<Vec<_>>())
        })
        .await?;
        let in_the_way: Vec<&str> = dirty
            .iter()
            .filter(|p| touched.contains(p))
            .map(String::as_str)
            .collect();
        if in_the_way.is_empty() {
            return Ok(());
        }
        Err(IpcError::new(
            IpcErrorKind::Conflict,
            format!(
                "Save or roll back the unsaved changes first: {}.",
                in_the_way.join(", ")
            ),
        ))
    }
}
