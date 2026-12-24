//! Typed views of the settings Ferrule's features read, and the user
//! settings file (`settings.json` in the app config directory).
//!
//! Every key is declared in [`crate::SCHEMA`]; unknown keys are ignored
//! when reading and kept when a setting is written, so the file can grow
//! without breaking older builds:
//!
//! ```json
//! {
//!   "typescript": { "serverPath": "/opt/tools/typescript-language-server" },
//!   "terminal": { "shellPath": "/bin/bash", "shellArgs": ["-l"] },
//!   "git": { "path": "/usr/local/bin/git" },
//!   "todo": { "patterns": ["\\bTODO\\b", "\\bFIXME\\b"], "caseSensitive": true, "scope": "project" },
//!   "localHistory": { "enabled": true, "maxAgeDays": 30, "maxTotalMb": 256, "maxFileMb": 8 }
//! }
//! ```

use std::path::{Path, PathBuf};

use crate::layers::{LayerFile, Resolved, resolve};
use crate::schema::keys;

/// The typed settings Ferrule's features read ([`Resolved::user_settings`];
/// [`load_user_settings`] for the user file alone).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UserSettings {
    /// `typescript.serverPath`: the TypeScript language server executable.
    pub typescript_server_path: Option<PathBuf>,
    /// `terminal.shellPath` and `terminal.shellArgs`: the shell new
    /// terminals start (default: detected from the environment).
    pub terminal_shell: Option<(PathBuf, Vec<String>)>,
    /// `git.path`: the git executable (default: `git` on `PATH`).
    pub git_path: Option<PathBuf>,
    /// `todo.*`: which markers the TODO view looks for and where.
    pub todo: TodoSettings,
    /// `localHistory.*`: snapshots of files independent of Git.
    pub local_history: LocalHistorySettings,
}

/// Where the TODO view looks (`todo.scope`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TodoScope {
    /// Every indexed file of the project.
    #[default]
    Project,
    /// The open documents (their unsaved text).
    OpenFiles,
    /// The current document only.
    CurrentFile,
}

/// TODO view settings. `None` patterns mean the built-in `TODO` and `FIXME`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TodoSettings {
    /// `todo.patterns`: regular expressions matched against the lines of
    /// comments.
    pub patterns: Option<Vec<String>>,
    /// `todo.caseSensitive` (default `true`).
    pub case_sensitive: bool,
    /// `todo.scope` (`"project"`, `"openFiles"` or `"currentFile"`).
    pub scope: TodoScope,
}

impl Default for TodoSettings {
    fn default() -> Self {
        Self {
            patterns: None,
            case_sensitive: true,
            scope: TodoScope::Project,
        }
    }
}

/// Local history limits (`localHistory` in the settings file). A size or an
/// age of `0` means no limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalHistorySettings {
    /// `localHistory.enabled` (default `true`): take snapshots at all.
    pub enabled: bool,
    /// `localHistory.maxAgeDays` (default 30): older revisions are removed.
    pub max_age_days: u32,
    /// `localHistory.maxTotalMb` (default 256): the contents of all revisions
    /// together stay under this; the oldest revisions go first.
    pub max_total_mb: u32,
    /// `localHistory.maxFileMb` (default 8): bigger files are not snapshotted.
    pub max_file_mb: u32,
}

impl Default for LocalHistorySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            max_age_days: 30,
            max_total_mb: 256,
            max_file_mb: 8,
        }
    }
}

impl Resolved {
    /// The typed settings Ferrule's features read, from the effective
    /// values.
    pub fn user_settings(&self) -> UserSettings {
        UserSettings {
            typescript_server_path: self.path(keys::TYPESCRIPT_SERVER_PATH),
            terminal_shell: self.path(keys::TERMINAL_SHELL_PATH).map(|path| {
                let args = self
                    .list(keys::TERMINAL_SHELL_ARGS)
                    .map(<[String]>::to_vec)
                    .unwrap_or_default();
                (path, args)
            }),
            git_path: self.path(keys::GIT_PATH),
            todo: self.todo(),
            local_history: self.local_history(),
        }
    }

    /// `todo.*`.
    pub fn todo(&self) -> TodoSettings {
        let defaults = TodoSettings::default();
        TodoSettings {
            patterns: self.list(keys::TODO_PATTERNS).map(<[String]>::to_vec),
            case_sensitive: self
                .bool(keys::TODO_CASE_SENSITIVE)
                .unwrap_or(defaults.case_sensitive),
            scope: match self.string(keys::TODO_SCOPE) {
                Some("openFiles") => TodoScope::OpenFiles,
                Some("currentFile") => TodoScope::CurrentFile,
                _ => TodoScope::Project,
            },
        }
    }

    /// `localHistory.*`.
    pub fn local_history(&self) -> LocalHistorySettings {
        let defaults = LocalHistorySettings::default();
        LocalHistorySettings {
            enabled: self
                .bool(keys::LOCAL_HISTORY_ENABLED)
                .unwrap_or(defaults.enabled),
            max_age_days: self
                .integer(keys::LOCAL_HISTORY_MAX_AGE_DAYS)
                .unwrap_or(defaults.max_age_days),
            max_total_mb: self
                .integer(keys::LOCAL_HISTORY_MAX_TOTAL_MB)
                .unwrap_or(defaults.max_total_mb),
            max_file_mb: self
                .integer(keys::LOCAL_HISTORY_MAX_FILE_MB)
                .unwrap_or(defaults.max_file_mb),
        }
    }
}

/// Reads the user settings file alone (no project layer) through the
/// schema. A missing file gives the defaults; an unreadable file, or one
/// that is not a JSON object, is an error with a message for the user. A
/// single value of the wrong type or out of range is ignored (its default
/// applies) and logged; [`resolve`] reports it with the reason.
pub fn load_user_settings(path: &Path) -> Result<UserSettings, String> {
    let file = LayerFile::read(path);
    if let Some(problem) = file.problem() {
        return Err(problem.to_owned());
    }
    let resolved = resolve(&file, None);
    for effective in resolved.values() {
        for problem in &effective.problems {
            tracing::debug!(%problem, "setting ignored");
        }
    }
    Ok(resolved.user_settings())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_known_keys_and_ignores_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        assert_eq!(load_user_settings(&path), Ok(UserSettings::default()));
        std::fs::write(
            &path,
            r#"{ "editor": { "x": 1 }, "typescript": { "serverPath": "/opt/ts-ls", "other": true } }"#,
        )
        .unwrap();
        assert_eq!(
            load_user_settings(&path).unwrap().typescript_server_path,
            Some(PathBuf::from("/opt/ts-ls"))
        );
        std::fs::write(&path, r#"{ "typescript": { "serverPath": "  " } }"#).unwrap();
        assert_eq!(
            load_user_settings(&path).unwrap().typescript_server_path,
            None
        );
    }

    #[test]
    fn reads_the_terminal_shell() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(
            &path,
            r#"{ "terminal": { "shellPath": "/bin/bash", "shellArgs": ["-l", "-i"] } }"#,
        )
        .unwrap();
        assert_eq!(
            load_user_settings(&path).unwrap().terminal_shell,
            Some((PathBuf::from("/bin/bash"), vec!["-l".into(), "-i".into()]))
        );
        std::fs::write(&path, r#"{ "terminal": { "shellArgs": ["-l"] } }"#).unwrap();
        assert_eq!(load_user_settings(&path).unwrap().terminal_shell, None);
    }

    #[test]
    fn todo_settings_have_defaults_and_read_overrides() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        assert_eq!(
            load_user_settings(&path).unwrap().todo,
            TodoSettings::default()
        );
        std::fs::write(
            &path,
            r#"{ "todo": { "patterns": ["\\bHACK\\b"], "caseSensitive": false, "scope": "openFiles" } }"#,
        )
        .unwrap();
        assert_eq!(
            load_user_settings(&path).unwrap().todo,
            TodoSettings {
                patterns: Some(vec![r"\bHACK\b".to_owned()]),
                case_sensitive: false,
                scope: TodoScope::OpenFiles,
            }
        );
        std::fs::write(&path, r#"{ "todo": { "scope": "nonsense" } }"#).unwrap();
        assert_eq!(
            load_user_settings(&path).unwrap().todo.scope,
            TodoScope::Project
        );
    }

    #[test]
    fn local_history_has_defaults_and_reads_overrides() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        assert_eq!(
            load_user_settings(&path).unwrap().local_history,
            LocalHistorySettings {
                enabled: true,
                max_age_days: 30,
                max_total_mb: 256,
                max_file_mb: 8,
            }
        );
        std::fs::write(
            &path,
            r#"{ "localHistory": { "enabled": false, "maxAgeDays": 7, "maxTotalMb": 0 } }"#,
        )
        .unwrap();
        assert_eq!(
            load_user_settings(&path).unwrap().local_history,
            LocalHistorySettings {
                enabled: false,
                max_age_days: 7,
                max_total_mb: 0,
                max_file_mb: 8,
            }
        );
    }

    #[test]
    fn reports_invalid_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, "{ not json").unwrap();
        let err = load_user_settings(&path).unwrap_err();
        assert!(err.contains("not valid settings JSON"), "{err}");
    }
}
