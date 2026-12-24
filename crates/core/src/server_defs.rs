//! Language server definitions (`languages/servers/*.json`): which program
//! serves which file extensions, when it is needed in a project, and what to
//! tell the user when it is missing (`docs/ARCHITECTURE.md`, 4.7).
//!
//! The files are embedded at build time; adding a server is adding a file
//! there and to [`SOURCES`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::Deserialize;
use serde_json::Value;

/// The embedded definition files, by name (for error messages).
const SOURCES: &[(&str, &str)] = &[
    (
        "typescript.json",
        include_str!("../../../languages/servers/typescript.json"),
    ),
    (
        "tailwindcss.json",
        include_str!("../../../languages/servers/tailwindcss.json"),
    ),
];

/// One language server, as `languages/servers/<id>.json` describes it.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ServerDef {
    /// Stable identifier (`typescript`).
    pub id: String,
    /// Display name ("TypeScript").
    pub name: String,
    /// Lower comes first for a document.
    #[serde(default)]
    pub priority: i32,
    /// Executable name.
    pub program: String,
    /// Arguments.
    #[serde(default)]
    pub args: Vec<String>,
    /// Dotted settings key naming an explicit executable.
    #[serde(default)]
    pub setting: Option<String>,
    /// What to tell the user when the server is not installed.
    pub install_hint: String,
    /// File extension (lowercase) → LSP language id.
    pub languages: BTreeMap<String, String>,
    /// More extensions forwarded as watched-file changes.
    #[serde(default)]
    pub watch: Vec<String>,
    /// When the project needs the server; `None`: always.
    #[serde(default)]
    pub start_when: Option<StartWhen>,
    /// `initializationOptions`.
    #[serde(default)]
    pub initialization_options: Option<Value>,
    /// Answers to `workspace/configuration`, by section.
    #[serde(default)]
    pub settings: Option<Value>,
}

/// Start condition: any of the files exists, or any of the dependencies is
/// declared, at the project root or in a workspace package.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StartWhen {
    /// File names relative to the root or a package folder.
    #[serde(default)]
    pub files: Vec<String>,
    /// Package names in `dependencies`, `devDependencies`,
    /// `peerDependencies` or `optionalDependencies`.
    #[serde(default)]
    pub dependencies: Vec<String>,
}

const DEPENDENCY_FIELDS: &[&str] = &[
    "dependencies",
    "devDependencies",
    "peerDependencies",
    "optionalDependencies",
];

impl StartWhen {
    /// Whether the project (root `root`, workspace packages `packages`
    /// relative to it) needs the server. Blocking (file system).
    pub fn holds(&self, root: &Path, packages: &[String]) -> bool {
        let mut dirs: Vec<PathBuf> = vec![root.to_path_buf()];
        dirs.extend(packages.iter().map(|p| root.join(p)));
        dirs.iter().any(|dir| {
            self.files.iter().any(|name| dir.join(name).is_file())
                || (!self.dependencies.is_empty() && self.declared_in(&dir.join("package.json")))
        })
    }

    fn declared_in(&self, manifest: &Path) -> bool {
        let Ok(text) = std::fs::read_to_string(manifest) else {
            return false;
        };
        let Ok(json) = serde_json::from_str::<Value>(&text) else {
            return false;
        };
        DEPENDENCY_FIELDS.iter().any(|field| {
            json.get(field)
                .and_then(Value::as_object)
                .is_some_and(|deps| self.dependencies.iter().any(|d| deps.contains_key(d)))
        })
    }

    /// Whether a change of `path` may change [`StartWhen::holds`].
    pub fn affected_by(&self, path: &Path) -> bool {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            return false;
        };
        (name == "package.json" && !self.dependencies.is_empty())
            || self.files.iter().any(|f| f == name)
    }
}

impl ServerDef {
    /// The LSP language id for a file extension, if this server handles it.
    pub fn language_id(&self, extension: &str) -> Option<&str> {
        self.languages
            .get(&extension.to_ascii_lowercase())
            .map(String::as_str)
    }

    /// Whether this server serves documents of `language_id`.
    pub fn serves(&self, language_id: &str) -> bool {
        self.languages.values().any(|id| id == language_id)
    }

    /// Whether a change of a file with `extension` is forwarded to it.
    pub fn watches(&self, extension: &str) -> bool {
        self.language_id(extension).is_some()
            || self.watch.iter().any(|e| e.eq_ignore_ascii_case(extension))
    }

    /// The `workspace/configuration` answer for `section` (dotted).
    pub fn setting_section(&self, section: Option<&str>) -> Value {
        let Some(settings) = &self.settings else {
            return Value::Null;
        };
        let Some(section) = section else {
            return settings.clone();
        };
        section
            .split('.')
            .try_fold(settings, |value, key| value.get(key))
            .cloned()
            .unwrap_or(Value::Null)
    }
}

/// Every definition, lowest priority first. A file that does not parse is
/// left out (logged); they are embedded, so that is a build mistake.
pub(crate) fn server_defs() -> &'static [ServerDef] {
    static DEFS: OnceLock<Vec<ServerDef>> = OnceLock::new();
    DEFS.get_or_init(|| {
        let mut defs: Vec<ServerDef> = SOURCES
            .iter()
            .filter_map(
                |(file, text)| match serde_json::from_str::<ServerDef>(text) {
                    Ok(def) => Some(def),
                    Err(err) => {
                        tracing::error!(file, %err, "invalid language server definition");
                        None
                    }
                },
            )
            .collect();
        defs.sort_by_key(|def| def.priority);
        defs
    })
}

/// The LSP language id of a file: the first server (by priority) that
/// lists its extension decides.
pub(crate) fn language_id(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?;
    server_defs()
        .iter()
        .find_map(|def| def.language_id(extension))
}

/// An explicit executable from the user settings (`setting` is dotted:
/// `typescript.serverPath` reads `{"typescript": {"serverPath": …}}`).
/// A missing file or key is `None`; an unreadable or invalid file is an
/// error for the user.
pub(crate) fn configured_program(
    settings_file: &Path,
    setting: &str,
) -> Result<Option<PathBuf>, String> {
    // Validates the whole file the same way the other settings do.
    ferrule_settings::load_user_settings(settings_file)?;
    let text = match std::fs::read_to_string(settings_file) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(format!("cannot read {}: {err}", settings_file.display())),
    };
    let json: Value = serde_json::from_str(&text).map_err(|err| {
        format!(
            "{} is not valid settings JSON: {err}",
            settings_file.display()
        )
    })?;
    let nested = setting
        .split('.')
        .try_fold(&json, |value, key| value.get(key));
    let value = nested.or_else(|| json.get(setting));
    Ok(value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(PathBuf::from))
}
