//! The settings schema: every setting Ferrule reads is declared here once,
//! with its type, default, category, description, allowed values and the
//! layers it may be set in. Nothing reads a setting that is not declared.

/// Keys of the declared settings, for typed reads in code.
pub mod keys {
    /// The TypeScript language server executable.
    pub const TYPESCRIPT_SERVER_PATH: &str = "typescript.serverPath";
    /// The shell new terminals start.
    pub const TERMINAL_SHELL_PATH: &str = "terminal.shellPath";
    /// Arguments for `terminal.shellPath`.
    pub const TERMINAL_SHELL_ARGS: &str = "terminal.shellArgs";
    /// The git executable.
    pub const GIT_PATH: &str = "git.path";
    /// Regular expressions of TODO markers.
    pub const TODO_PATTERNS: &str = "todo.patterns";
    /// Whether TODO patterns are case sensitive.
    pub const TODO_CASE_SENSITIVE: &str = "todo.caseSensitive";
    /// Where the TODO view looks by default.
    pub const TODO_SCOPE: &str = "todo.scope";
    /// Whether local history takes snapshots.
    pub const LOCAL_HISTORY_ENABLED: &str = "localHistory.enabled";
    /// Age after which local history revisions are removed.
    pub const LOCAL_HISTORY_MAX_AGE_DAYS: &str = "localHistory.maxAgeDays";
    /// Size limit of all local history revisions together.
    pub const LOCAL_HISTORY_MAX_TOTAL_MB: &str = "localHistory.maxTotalMb";
    /// Size above which files are not snapshotted.
    pub const LOCAL_HISTORY_MAX_FILE_MB: &str = "localHistory.maxFileMb";
}

/// The type of a setting's value, with its allowed values or range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingKind {
    /// `true` or `false`.
    Bool,
    /// A whole number in `min..=max`.
    Integer {
        /// Smallest allowed value.
        min: u32,
        /// Largest allowed value.
        max: u32,
    },
    /// Any string.
    String,
    /// A path to a file; an empty or blank string counts as not set.
    Path,
    /// A list of strings.
    StringList,
    /// One of a fixed set of strings.
    Enum(&'static [&'static str]),
}

/// The layers a setting may be set in. Defaults always apply; EditorConfig
/// stays per document and is resolved when a document opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingScope {
    /// Only the user settings file. Used for everything that names a
    /// program to run, so a project folder cannot choose what Ferrule
    /// executes.
    User,
    /// Only the project settings file.
    Project,
    /// Either file; the project value wins.
    Both,
}

impl SettingScope {
    /// Whether a value in the user settings file applies.
    pub fn allows_user(self) -> bool {
        matches!(self, Self::User | Self::Both)
    }

    /// Whether a value in the project settings file applies.
    pub fn allows_project(self) -> bool {
        matches!(self, Self::Project | Self::Both)
    }
}

/// A setting's built-in default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DefaultValue {
    /// No value: the feature's own fallback applies (for example `git` on
    /// `PATH`).
    Unset,
    /// A boolean.
    Bool(bool),
    /// A whole number.
    Integer(u32),
    /// A string (also an enum value).
    Str(&'static str),
    /// An empty list.
    EmptyList,
}

/// One declared setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingDef {
    /// Dotted key; each part is a nested object in the settings files
    /// (`todo.scope` is `{ "todo": { "scope": … } }`).
    pub key: &'static str,
    /// The value's type and allowed values.
    pub kind: SettingKind,
    /// The built-in default.
    pub default: DefaultValue,
    /// Where the settings UI lists it.
    pub category: &'static str,
    /// One sentence for the settings UI.
    pub description: &'static str,
    /// The files it may be set in.
    pub scope: SettingScope,
}

const TODO_SCOPES: &[&str] = &["project", "openFiles", "currentFile"];

/// No upper limit beyond the value's type.
const ANY_U32: SettingKind = SettingKind::Integer {
    min: 0,
    max: u32::MAX,
};

/// Every setting, in the order the settings UI lists them.
pub const SCHEMA: &[SettingDef] = &[
    SettingDef {
        key: keys::TYPESCRIPT_SERVER_PATH,
        kind: SettingKind::Path,
        default: DefaultValue::Unset,
        category: "Languages & Frameworks",
        description: "The TypeScript language server executable, used when the project's node_modules/.bin has none (else PATH).",
        scope: SettingScope::User,
    },
    SettingDef {
        key: keys::TERMINAL_SHELL_PATH,
        kind: SettingKind::Path,
        default: DefaultValue::Unset,
        category: "Terminal",
        description: "The shell new terminals start (default: detected from the environment).",
        scope: SettingScope::User,
    },
    SettingDef {
        key: keys::TERMINAL_SHELL_ARGS,
        kind: SettingKind::StringList,
        default: DefaultValue::EmptyList,
        category: "Terminal",
        description: "Arguments passed to the shell set in terminal.shellPath.",
        scope: SettingScope::User,
    },
    SettingDef {
        key: keys::GIT_PATH,
        kind: SettingKind::Path,
        default: DefaultValue::Unset,
        category: "Version Control",
        description: "The git executable (default: git on PATH).",
        scope: SettingScope::User,
    },
    SettingDef {
        key: keys::TODO_PATTERNS,
        kind: SettingKind::StringList,
        default: DefaultValue::Unset,
        category: "TODO",
        description: "Regular expressions matched against the lines of comments (default: TODO and FIXME).",
        scope: SettingScope::Both,
    },
    SettingDef {
        key: keys::TODO_CASE_SENSITIVE,
        kind: SettingKind::Bool,
        default: DefaultValue::Bool(true),
        category: "TODO",
        description: "Whether the TODO patterns are case sensitive.",
        scope: SettingScope::Both,
    },
    SettingDef {
        key: keys::TODO_SCOPE,
        kind: SettingKind::Enum(TODO_SCOPES),
        default: DefaultValue::Str("project"),
        category: "TODO",
        description: "Where the TODO view looks when it opens: the project, the open files or the current file.",
        scope: SettingScope::Both,
    },
    SettingDef {
        key: keys::LOCAL_HISTORY_ENABLED,
        kind: SettingKind::Bool,
        default: DefaultValue::Bool(true),
        category: "Local History",
        description: "Take snapshots of files, independent of Git.",
        scope: SettingScope::User,
    },
    SettingDef {
        key: keys::LOCAL_HISTORY_MAX_AGE_DAYS,
        kind: ANY_U32,
        default: DefaultValue::Integer(30),
        category: "Local History",
        description: "Revisions older than this many days are removed (0: no limit).",
        scope: SettingScope::User,
    },
    SettingDef {
        key: keys::LOCAL_HISTORY_MAX_TOTAL_MB,
        kind: ANY_U32,
        default: DefaultValue::Integer(256),
        category: "Local History",
        description: "All revisions together stay under this many MB; the oldest go first (0: no limit).",
        scope: SettingScope::User,
    },
    SettingDef {
        key: keys::LOCAL_HISTORY_MAX_FILE_MB,
        kind: ANY_U32,
        default: DefaultValue::Integer(8),
        category: "Local History",
        description: "Files bigger than this many MB are not snapshotted (0: no limit).",
        scope: SettingScope::User,
    },
];

/// The declaration of `key`, if there is one.
pub fn setting(key: &str) -> Option<&'static SettingDef> {
    SCHEMA.iter().find(|def| def.key == key)
}
