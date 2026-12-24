//! Settings layers and their resolution against the schema.
//!
//! Layers, lowest first: the schema's defaults, the user settings file
//! (`settings.json` in the app config directory) and the project settings
//! file (`.ferrule/settings.json` in the project). EditorConfig stays per
//! document ([`crate::resolve_editorconfig`]). A setting's effective value
//! is the one of the highest layer that sets it, that it may be set in
//! ([`crate::SettingScope`]) and that is valid; every value that is ignored
//! on the way is reported with the reason.
//!
//! The files stay plain, human-editable JSON. Writing one setting
//! ([`set_in_text`], [`remove_in_text`]) changes only that key: unknown keys,
//! the order of keys and the other values are kept.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::schema::{DefaultValue, SCHEMA, SettingDef, SettingKind, setting};

/// A setting's value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingValue {
    /// No value (a default of [`DefaultValue::Unset`]).
    Unset,
    /// A boolean.
    Bool(bool),
    /// A whole number.
    Integer(u32),
    /// A string, a path or an enum value.
    String(String),
    /// A list of strings.
    StringList(Vec<String>),
}

impl SettingValue {
    /// The built-in default of `def`.
    pub fn default_of(def: &SettingDef) -> Self {
        match def.default {
            DefaultValue::Unset => Self::Unset,
            DefaultValue::Bool(value) => Self::Bool(value),
            DefaultValue::Integer(value) => Self::Integer(value),
            DefaultValue::Str(value) => Self::String(value.to_owned()),
            DefaultValue::EmptyList => Self::StringList(Vec::new()),
        }
    }

    fn to_json(&self) -> Value {
        match self {
            Self::Unset => Value::Null,
            Self::Bool(value) => Value::Bool(*value),
            Self::Integer(value) => Value::from(*value),
            Self::String(value) => Value::String(value.clone()),
            Self::StringList(items) => {
                Value::Array(items.iter().cloned().map(Value::String).collect())
            }
        }
    }
}

/// Where a value comes from, or which file is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Layer {
    /// The schema's default.
    Default,
    /// The user settings file.
    User,
    /// The project settings file.
    Project,
}

impl Layer {
    fn name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::User => "user",
            Self::Project => "project",
        }
    }
}

/// What a settings file holds.
#[derive(Debug, Clone, PartialEq)]
pub enum LayerContent {
    /// The file does not exist.
    Missing,
    /// The file's top-level object.
    Values(Map<String, Value>),
    /// The file cannot be read or is not a JSON object; the message says
    /// why. None of its values apply.
    Invalid(String),
}

/// One settings file and its contents.
#[derive(Debug, Clone, PartialEq)]
pub struct LayerFile {
    /// Where the file is.
    pub path: PathBuf,
    /// What it holds.
    pub content: LayerContent,
}

impl LayerFile {
    /// Reads the file at `path`. A missing file is [`LayerContent::Missing`].
    pub fn read(path: &Path) -> Self {
        let content = match std::fs::read_to_string(path) {
            Ok(text) => parse_content(&text, path),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => LayerContent::Missing,
            Err(err) => LayerContent::Invalid(format!("cannot read {}: {err}", path.display())),
        };
        Self {
            path: path.to_path_buf(),
            content,
        }
    }

    /// The file's contents from `text` (the file is at `path`).
    pub fn parse(text: &str, path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
            content: parse_content(text, path),
        }
    }

    /// A layer without a file.
    pub fn missing(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
            content: LayerContent::Missing,
        }
    }

    /// Why the file's values do not apply, if they do not.
    pub fn problem(&self) -> Option<&str> {
        match &self.content {
            LayerContent::Invalid(message) => Some(message),
            LayerContent::Missing | LayerContent::Values(_) => None,
        }
    }
}

fn parse_content(text: &str, path: &Path) -> LayerContent {
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(map)) => LayerContent::Values(map),
        Ok(_) => LayerContent::Invalid(format!(
            "{} is not valid settings JSON: the top level must be an object",
            path.display()
        )),
        Err(err) => LayerContent::Invalid(format!(
            "{} is not valid settings JSON: {err}",
            path.display()
        )),
    }
}

/// A setting's effective value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Effective {
    /// The declaration.
    pub def: &'static SettingDef,
    /// The value that applies.
    pub value: SettingValue,
    /// The layer it comes from.
    pub source: Layer,
    /// Values in the files that were ignored, and why.
    pub problems: Vec<String>,
}

/// Every setting's effective value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    values: Vec<Effective>,
    file_problems: Vec<(Layer, String)>,
}

/// Resolves every setting of the schema. `project` is `None` when no
/// project is open.
pub fn resolve(user: &LayerFile, project: Option<&LayerFile>) -> Resolved {
    let mut file_problems = Vec::new();
    for (layer, file) in [(Layer::User, Some(user)), (Layer::Project, project)] {
        if let Some(problem) = file.and_then(LayerFile::problem) {
            file_problems.push((layer, problem.to_owned()));
        }
    }
    let values = SCHEMA
        .iter()
        .map(|def| resolve_one(def, user, project))
        .collect();
    Resolved {
        values,
        file_problems,
    }
}

fn resolve_one(
    def: &'static SettingDef,
    user: &LayerFile,
    project: Option<&LayerFile>,
) -> Effective {
    let mut chosen: Option<(SettingValue, Layer)> = None;
    let mut problems = Vec::new();
    let layers = [
        (Layer::Project, project, def.scope.allows_project()),
        (Layer::User, Some(user), def.scope.allows_user()),
    ];
    for (layer, file, allowed) in layers {
        let Some(file) = file else { continue };
        let LayerContent::Values(map) = &file.content else {
            continue;
        };
        let raw = match lookup(map, def.key) {
            Ok(Some(raw)) => raw,
            Ok(None) => continue,
            Err(message) => {
                problems.push(format!(
                    "{}: {message}, so {} is ignored",
                    file.path.display(),
                    def.key
                ));
                continue;
            }
        };
        if !allowed {
            problems.push(format!(
                "{}: {} can only be set in the {} settings; this value is ignored",
                file.path.display(),
                def.key,
                allowed_layers(def)
            ));
            continue;
        }
        match from_json(def, raw) {
            Ok(SettingValue::Unset) => {}
            Ok(value) => {
                if chosen.is_none() {
                    chosen = Some((value, layer));
                }
            }
            Err(message) => problems.push(format!(
                "{}: {} {message}; the value is ignored",
                file.path.display(),
                def.key
            )),
        }
    }
    let (value, source) = chosen.unwrap_or_else(|| (SettingValue::default_of(def), Layer::Default));
    Effective {
        def,
        value,
        source,
        problems,
    }
}

fn allowed_layers(def: &SettingDef) -> &'static str {
    match (def.scope.allows_user(), def.scope.allows_project()) {
        (true, true) => "user or project",
        (true, false) => "user",
        (false, true) => "project",
        (false, false) => "default",
    }
}

/// The value at the dotted `key`; `null` counts as not set.
fn lookup<'a>(map: &'a Map<String, Value>, key: &str) -> Result<Option<&'a Value>, String> {
    let parts: Vec<&str> = key.split('.').collect();
    let mut current = map;
    for (i, part) in parts.iter().enumerate() {
        let Some(value) = current.get(*part) else {
            return Ok(None);
        };
        if i + 1 == parts.len() {
            return Ok((!value.is_null()).then_some(value));
        }
        match value {
            Value::Object(next) => current = next,
            Value::Null => return Ok(None),
            _ => return Err(format!("`{}` is not an object", parts[..=i].join("."))),
        }
    }
    Ok(None)
}

/// What `kind` expects, for messages.
fn expected(kind: SettingKind) -> String {
    match kind {
        SettingKind::Bool => "true or false".to_owned(),
        SettingKind::Integer { min, max } => format!("a whole number from {min} to {max}"),
        SettingKind::String => "a string".to_owned(),
        SettingKind::Path => "a path (a string)".to_owned(),
        SettingKind::StringList => "a list of strings".to_owned(),
        SettingKind::Enum(values) => {
            let quoted: Vec<String> = values.iter().map(|v| format!("\"{v}\"")).collect();
            format!("one of {}", quoted.join(", "))
        }
    }
}

fn found(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "a list",
        Value::Object(_) => "an object",
    }
}

/// A file's JSON value as a setting value; a blank path is `Unset`.
fn from_json(def: &SettingDef, raw: &Value) -> Result<SettingValue, String> {
    let mismatch = || format!("must be {}, found {}", expected(def.kind), found(raw));
    let value = match (def.kind, raw) {
        (SettingKind::Bool, Value::Bool(value)) => SettingValue::Bool(*value),
        (SettingKind::Integer { .. }, Value::Number(number)) => number
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .map(SettingValue::Integer)
            .ok_or_else(|| format!("must be {}, found {number}", expected(def.kind)))?,
        (SettingKind::Path, Value::String(text)) if text.trim().is_empty() => {
            return Ok(SettingValue::Unset);
        }
        (SettingKind::String | SettingKind::Path | SettingKind::Enum(_), Value::String(text)) => {
            SettingValue::String(text.clone())
        }
        (SettingKind::StringList, Value::Array(items)) => SettingValue::StringList(
            items
                .iter()
                .map(|item| item.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| format!("must be {}", expected(def.kind)))?,
        ),
        _ => return Err(mismatch()),
    };
    check(def, value)
}

/// Checks a value against its declaration's type, range and allowed values.
fn check(def: &SettingDef, value: SettingValue) -> Result<SettingValue, String> {
    let ok = match (def.kind, &value) {
        (SettingKind::Bool, SettingValue::Bool(_))
        | (SettingKind::String, SettingValue::String(_))
        | (SettingKind::StringList, SettingValue::StringList(_)) => true,
        (SettingKind::Integer { min, max }, SettingValue::Integer(n)) => (min..=max).contains(n),
        (SettingKind::Path, SettingValue::String(text)) => !text.trim().is_empty(),
        (SettingKind::Enum(values), SettingValue::String(text)) => values.contains(&text.as_str()),
        _ => false,
    };
    if ok {
        return Ok(value);
    }
    Err(match (&value, def.kind) {
        (SettingValue::Integer(n), SettingKind::Integer { .. }) => {
            format!("must be {}, found {n}", expected(def.kind))
        }
        (SettingValue::String(text), SettingKind::Enum(_)) => {
            format!("must be {}, found \"{text}\"", expected(def.kind))
        }
        (SettingValue::String(_), SettingKind::Path) => {
            "must not be empty; reset the setting to remove it".to_owned()
        }
        _ => format!("must be {}", expected(def.kind)),
    })
}

impl Resolved {
    /// Every setting, in schema order.
    pub fn values(&self) -> &[Effective] {
        &self.values
    }

    /// The effective value of `key`, if it is declared.
    pub fn get(&self, key: &str) -> Option<&Effective> {
        self.values.iter().find(|e| e.def.key == key)
    }

    /// Files whose values do not apply at all (unreadable or not a JSON
    /// object), with the reason.
    pub fn file_problems(&self) -> &[(Layer, String)] {
        &self.file_problems
    }

    fn value(&self, key: &str) -> &SettingValue {
        debug_assert!(setting(key).is_some(), "undeclared setting {key}");
        self.get(key).map_or(&SettingValue::Unset, |e| &e.value)
    }

    /// A boolean setting (`None` if `key` is not a boolean).
    pub fn bool(&self, key: &str) -> Option<bool> {
        match self.value(key) {
            SettingValue::Bool(value) => Some(*value),
            _ => None,
        }
    }

    /// A whole-number setting.
    pub fn integer(&self, key: &str) -> Option<u32> {
        match self.value(key) {
            SettingValue::Integer(value) => Some(*value),
            _ => None,
        }
    }

    /// A string, path or enum setting.
    pub fn string(&self, key: &str) -> Option<&str> {
        match self.value(key) {
            SettingValue::String(value) => Some(value),
            _ => None,
        }
    }

    /// A path setting; `None` when not set.
    pub fn path(&self, key: &str) -> Option<PathBuf> {
        self.string(key).map(PathBuf::from)
    }

    /// A list setting; `None` when not set.
    pub fn list(&self, key: &str) -> Option<&[String]> {
        match self.value(key) {
            SettingValue::StringList(items) => Some(items),
            _ => None,
        }
    }
}

/// Why a setting cannot be written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingErrorKind {
    /// The key is not declared in the schema.
    UnknownKey,
    /// The value does not fit the setting's type, range or allowed values.
    InvalidValue,
    /// The setting cannot be set in that layer.
    WrongLayer,
    /// The file cannot be changed without losing what it holds (it is not
    /// valid JSON, or a parent of the key is not an object).
    FileConflict,
}

/// A setting that cannot be written, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingError {
    /// The category.
    pub kind: SettingErrorKind,
    /// A message for the user.
    pub message: String,
}

impl SettingError {
    fn new(kind: SettingErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for SettingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SettingError {}

/// The declaration of `key`, if `layer` may hold it.
pub fn writable(key: &str, layer: Layer) -> Result<&'static SettingDef, SettingError> {
    let def = setting(key).ok_or_else(|| {
        SettingError::new(
            SettingErrorKind::UnknownKey,
            format!("unknown setting {key}"),
        )
    })?;
    let allowed = match layer {
        Layer::Default => false,
        Layer::User => def.scope.allows_user(),
        Layer::Project => def.scope.allows_project(),
    };
    if !allowed {
        return Err(SettingError::new(
            SettingErrorKind::WrongLayer,
            format!(
                "{key} cannot be set in the {} settings, only in the {} settings",
                layer.name(),
                allowed_layers(def)
            ),
        ));
    }
    Ok(def)
}

/// Checks `value` for `key` in `layer`.
pub fn validate(
    key: &str,
    layer: Layer,
    value: SettingValue,
) -> Result<(&'static SettingDef, SettingValue), SettingError> {
    let def = writable(key, layer)?;
    if value == SettingValue::Unset {
        return Err(SettingError::new(
            SettingErrorKind::InvalidValue,
            format!("{key} needs a value; reset it to go back to the default"),
        ));
    }
    let value = check(def, value).map_err(|message| {
        SettingError::new(SettingErrorKind::InvalidValue, format!("{key} {message}"))
    })?;
    Ok((def, value))
}

/// The top-level object of a file about to be changed. A missing or blank
/// file is empty; a file that is not a JSON object is not touched.
fn editable(text: Option<&str>, path: &Path) -> Result<Map<String, Value>, SettingError> {
    let Some(text) = text.filter(|t| !t.trim().is_empty()) else {
        return Ok(Map::new());
    };
    match parse_content(text, path) {
        LayerContent::Values(map) => Ok(map),
        LayerContent::Invalid(message) => Err(SettingError::new(
            SettingErrorKind::FileConflict,
            format!("{message}. Fix the file first; it was not changed"),
        )),
        LayerContent::Missing => Ok(Map::new()),
    }
}

/// The file's new text: indented by two spaces, one key per line, so it
/// stays easy to edit by hand.
fn to_text(map: Map<String, Value>) -> Result<String, SettingError> {
    let mut text = serde_json::to_string_pretty(&Value::Object(map)).map_err(|err| {
        SettingError::new(
            SettingErrorKind::FileConflict,
            format!("cannot write the settings: {err}"),
        )
    })?;
    text.push('\n');
    Ok(text)
}

/// The text of the settings file at `path` (`None`: it does not exist)
/// after setting `key` to `value`, which [`validate`] accepted. Only that key
/// changes.
pub fn set_in_text(
    text: Option<&str>,
    path: &Path,
    key: &str,
    value: &SettingValue,
) -> Result<String, SettingError> {
    let mut root = editable(text, path)?;
    let parts: Vec<&str> = key.split('.').collect();
    let Some((leaf, parents)) = parts.split_last() else {
        return Err(SettingError::new(
            SettingErrorKind::UnknownKey,
            "empty setting key",
        ));
    };
    let mut current = &mut root;
    for (i, part) in parents.iter().enumerate() {
        let slot = current
            .entry((*part).to_owned())
            .or_insert_with(|| Value::Object(Map::new()));
        if slot.is_null() {
            *slot = Value::Object(Map::new());
        }
        current = match slot {
            Value::Object(next) => next,
            _ => {
                return Err(SettingError::new(
                    SettingErrorKind::FileConflict,
                    format!(
                        "{}: `{}` is not an object, so {key} cannot be written. Fix the file first; it was not changed",
                        path.display(),
                        parts[..=i].join(".")
                    ),
                ));
            }
        };
    }
    current.insert((*leaf).to_owned(), value.to_json());
    to_text(root)
}

/// The text of the settings file at `path` after removing `key`, or `None`
/// when the file does not set it (nothing to write). Objects left empty by
/// the removal go too.
pub fn remove_in_text(
    text: Option<&str>,
    path: &Path,
    key: &str,
) -> Result<Option<String>, SettingError> {
    if text.is_none() {
        return Ok(None);
    }
    let mut root = editable(text, path)?;
    let parts: Vec<&str> = key.split('.').collect();
    if !remove_path(&mut root, &parts) {
        return Ok(None);
    }
    to_text(root).map(Some)
}

/// Removes the value at `parts`; `true` if there was one.
fn remove_path(map: &mut Map<String, Value>, parts: &[&str]) -> bool {
    match parts {
        [] => false,
        [leaf] => map.remove(*leaf).is_some(),
        [head, rest @ ..] => {
            let Some(Value::Object(child)) = map.get_mut(*head) else {
                return false;
            };
            let removed = remove_path(child, rest);
            if removed && child.is_empty() {
                map.remove(*head);
            }
            removed
        }
    }
}
