//! The user settings file (`settings.json` in the app config directory).
//!
//! Only the keys used so far are read; unknown keys are ignored so the file
//! can grow without breaking older builds:
//!
//! ```json
//! {
//!   "typescript": { "serverPath": "/opt/tools/typescript-language-server" },
//!   "terminal": { "shellPath": "/bin/bash", "shellArgs": ["-l"] },
//!   "git": { "path": "/usr/local/bin/git" },
//!   "todo": { "patterns": ["\\bTODO\\b", "\\bFIXME\\b"], "caseSensitive": true, "scope": "project" }
//!   "localHistory": { "enabled": true, "maxAgeDays": 30, "maxTotalMb": 256, "maxFileMb": 8 }
//! }
//! ```

use std::path::{Path, PathBuf};

use serde::Deserialize;

/// Settings from the user settings file.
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

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct File {
    typescript: TypeScript,
    terminal: Terminal,
    git: GitSettings,
    todo: TodoFile,
    local_history: LocalHistoryFile,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct TodoFile {
    patterns: Option<Vec<String>>,
    case_sensitive: Option<bool>,
    scope: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct LocalHistoryFile {
    enabled: Option<bool>,
    max_age_days: Option<u32>,
    max_total_mb: Option<u32>,
    max_file_mb: Option<u32>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct GitSettings {
    path: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct TypeScript {
    server_path: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Terminal {
    shell_path: Option<String>,
    shell_args: Vec<String>,
}

/// Reads the settings file. A missing file gives the defaults; an unreadable
/// or invalid file is an error with a message for the user.
pub fn load_user_settings(path: &Path) -> Result<UserSettings, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(UserSettings::default());
        }
        Err(err) => return Err(format!("cannot read {}: {err}", path.display())),
    };
    let file: File = serde_json::from_str(&text)
        .map_err(|err| format!("{} is not valid settings JSON: {err}", path.display()))?;
    Ok(UserSettings {
        typescript_server_path: file
            .typescript
            .server_path
            .filter(|p| !p.trim().is_empty())
            .map(PathBuf::from),
        terminal_shell: file
            .terminal
            .shell_path
            .filter(|p| !p.trim().is_empty())
            .map(|p| (PathBuf::from(p), file.terminal.shell_args)),
        git_path: file
            .git
            .path
            .filter(|p| !p.trim().is_empty())
            .map(PathBuf::from),
        todo: TodoSettings {
            patterns: file.todo.patterns,
            case_sensitive: file.todo.case_sensitive.unwrap_or(true),
            scope: match file.todo.scope.as_deref() {
                Some("openFiles") => TodoScope::OpenFiles,
                Some("currentFile") => TodoScope::CurrentFile,
                // Unknown values fall back to the default.
                _ => TodoScope::Project,
            },
        },
        local_history: {
            let defaults = LocalHistorySettings::default();
            LocalHistorySettings {
                enabled: file.local_history.enabled.unwrap_or(defaults.enabled),
                max_age_days: file
                    .local_history
                    .max_age_days
                    .unwrap_or(defaults.max_age_days),
                max_total_mb: file
                    .local_history
                    .max_total_mb
                    .unwrap_or(defaults.max_total_mb),
                max_file_mb: file
                    .local_history
                    .max_file_mb
                    .unwrap_or(defaults.max_file_mb),
            }
        },
    })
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
