//! Settings over IPC: the schema, every setting's effective value with the
//! layer it comes from, writing or resetting one setting in the user or
//! project file, and `settings-changed-event`.
//!
//! The schema, the resolution and the text edits are in `ferrule-settings`;
//! this module reads and writes the files and reports changes. Features
//! read their settings with [`read_settings`], so they see the same values
//! as the view.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use ferrule_ipc::{self as ipc, IpcError, IpcErrorKind};
use ferrule_settings::{
    DefaultValue, Effective, Layer, LayerFile, Resolved, SettingDef, SettingErrorKind, SettingKind,
    SettingScope, SettingValue,
};

use crate::events::{EventSink, SessionEvent};
use crate::session::{Session, blocking, lock};

/// The project settings file, `.ferrule/settings.json` (next to
/// `.ferrule/run.json`).
pub(crate) fn project_settings_file(root: &Path) -> PathBuf {
    root.join(".ferrule").join("settings.json")
}

/// Reads the user file and, with a project, the project file, and resolves
/// every setting. Blocking (file IO).
pub(crate) fn read_settings(user_file: &Path, project_root: Option<&Path>) -> Resolved {
    let user = LayerFile::read(user_file);
    let project = project_root.map(|root| LayerFile::read(&project_settings_file(root)));
    ferrule_settings::resolve_settings(&user, project.as_ref())
}

/// Logs the files whose values do not apply (the features fall back to
/// their defaults), as the features did before the schema.
pub(crate) fn warn_file_problems(resolved: &Resolved, what: &str) {
    for (_, problem) in resolved.file_problems() {
        tracing::warn!(error = %problem, "settings unreadable; {what} uses its defaults");
    }
}

/// What was last reported to the view.
struct Reported {
    values: Vec<ipc::SettingEffective>,
    file_problems: Vec<ipc::SettingsFileProblem>,
}

/// The session's settings: where the user file is, and the values last
/// reported, to send only what changed.
pub(crate) struct Settings {
    user_file: PathBuf,
    sink: Arc<dyn EventSink>,
    /// Held while a file is read, changed and written back.
    write: Mutex<()>,
    /// `None` until the first read: nothing is reported before the view
    /// has asked.
    last: Mutex<Option<Reported>>,
}

/// A change of one setting in one file.
enum Change {
    Set(SettingValue),
    Reset,
}

impl Settings {
    pub(crate) fn new(user_file: PathBuf, sink: Arc<dyn EventSink>) -> Self {
        Self {
            user_file,
            sink,
            write: Mutex::new(()),
            last: Mutex::new(None),
        }
    }

    /// Whether a changed `path` may change the settings: the user file,
    /// the project file or the project's `.ferrule` folder.
    pub(crate) fn is_settings_path(&self, path: &Path, project_root: &Path) -> bool {
        let project_dir = project_root.join(".ferrule");
        path == self.user_file
            || path == project_dir
            || path == project_settings_file(project_root)
            || same_file(path, &self.user_file)
    }

    /// The folder of the user file, to watch for edits by hand.
    pub(crate) fn user_dir(&self) -> Option<&Path> {
        self.user_file.parent()
    }

    /// Reads and resolves the files, and sends `settings-changed-event`
    /// with whatever changed since the last report. Blocking (file IO).
    pub(crate) fn refresh(&self, project_root: Option<&Path>) -> Resolved {
        // Held across the read so two refreshes cannot report out of order.
        let mut last = match self.last.lock() {
            Ok(last) => last,
            Err(poisoned) => poisoned.into_inner(),
        };
        let resolved = read_settings(&self.user_file, project_root);
        let values: Vec<ipc::SettingEffective> =
            resolved.values().iter().map(effective_to_ipc).collect();
        let file_problems = file_problems_to_ipc(&resolved);
        if let Some(previous) = last.as_ref() {
            let changed: Vec<ipc::SettingEffective> = values
                .iter()
                .filter(|value| !previous.values.contains(value))
                .cloned()
                .collect();
            if !changed.is_empty() || previous.file_problems != file_problems {
                self.sink
                    .emit(SessionEvent::SettingsChanged(ipc::SettingsChanged {
                        values: changed,
                        file_problems: file_problems.clone(),
                    }));
            }
        }
        *last = Some(Reported {
            values,
            file_problems,
        });
        resolved
    }

    /// Sets or resets `key` in the file of `target`, keeping everything
    /// else in the file, then reports the change. Blocking (file IO).
    fn change(
        &self,
        project_root: Option<&Path>,
        target: ipc::SettingTarget,
        key: &str,
        change: Change,
    ) -> Result<ipc::SettingEffective, IpcError> {
        let layer = match target {
            ipc::SettingTarget::User => Layer::User,
            ipc::SettingTarget::Project => Layer::Project,
        };
        // Checked before the file is touched.
        let change = match change {
            Change::Set(value) => Change::Set(
                ferrule_settings::validate(key, layer, value)
                    .map_err(setting_error)?
                    .1,
            ),
            Change::Reset => {
                ferrule_settings::writable(key, layer).map_err(setting_error)?;
                Change::Reset
            }
        };
        let path = match target {
            ipc::SettingTarget::User => self.user_file.clone(),
            ipc::SettingTarget::Project => project_settings_file(
                project_root
                    .ok_or_else(|| IpcError::new(IpcErrorKind::Conflict, "no project is open"))?,
            ),
        };
        {
            let _writing = lock(&self.write)?;
            let text = match std::fs::read_to_string(&path) {
                Ok(text) => Some(text),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
                Err(err) => {
                    return Err(IpcError::new(
                        IpcErrorKind::Io,
                        format!("cannot read {}: {err}", path.display()),
                    ));
                }
            };
            let new_text = match &change {
                Change::Set(value) => Some(
                    ferrule_settings::set_in_text(text.as_deref(), &path, key, value)
                        .map_err(setting_error)?,
                ),
                Change::Reset => ferrule_settings::remove_in_text(text.as_deref(), &path, key)
                    .map_err(setting_error)?,
            };
            if let Some(new_text) = new_text {
                let io_error = |err: std::io::Error| {
                    IpcError::new(
                        IpcErrorKind::Io,
                        format!("cannot write {}: {err}", path.display()),
                    )
                };
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir).map_err(io_error)?;
                }
                ferrule_vfs::write_atomic(&path, new_text.as_bytes()).map_err(io_error)?;
                tracing::info!(key, file = ?path, "setting written");
            }
        }
        let resolved = self.refresh(project_root);
        resolved
            .get(key)
            .map(effective_to_ipc)
            .ok_or_else(|| IpcError::new(IpcErrorKind::Internal, format!("{key} is not declared")))
    }
}

/// Whether `a` and `b` name the same file, also when one of them reaches
/// it through a symbolic link (the watcher may report resolved paths).
fn same_file(a: &Path, b: &Path) -> bool {
    a.file_name() == b.file_name()
        && match (a.parent(), b.parent()) {
            (Some(pa), Some(pb)) => match (pa.canonicalize(), pb.canonicalize()) {
                (Ok(ca), Ok(cb)) => ca == cb,
                _ => false,
            },
            _ => false,
        }
}

fn setting_error(err: ferrule_settings::SettingError) -> IpcError {
    let kind = match err.kind {
        SettingErrorKind::UnknownKey => IpcErrorKind::NotFound,
        SettingErrorKind::InvalidValue | SettingErrorKind::WrongLayer => {
            IpcErrorKind::InvalidArgument
        }
        SettingErrorKind::FileConflict => IpcErrorKind::Conflict,
    };
    IpcError::new(kind, err.message)
}

fn value_to_ipc(value: &SettingValue) -> ipc::SettingValue {
    match value {
        SettingValue::Unset => ipc::SettingValue::Unset,
        SettingValue::Bool(value) => ipc::SettingValue::Bool { value: *value },
        SettingValue::Integer(value) => ipc::SettingValue::Integer { value: *value },
        SettingValue::String(value) => ipc::SettingValue::String {
            value: value.clone(),
        },
        SettingValue::StringList(value) => ipc::SettingValue::StringList {
            value: value.clone(),
        },
    }
}

fn value_from_ipc(value: ipc::SettingValue) -> SettingValue {
    match value {
        ipc::SettingValue::Unset => SettingValue::Unset,
        ipc::SettingValue::Bool { value } => SettingValue::Bool(value),
        ipc::SettingValue::Integer { value } => SettingValue::Integer(value),
        ipc::SettingValue::String { value } => SettingValue::String(value),
        ipc::SettingValue::StringList { value } => SettingValue::StringList(value),
    }
}

fn layer_to_ipc(layer: Layer) -> ipc::SettingLayer {
    match layer {
        Layer::Default => ipc::SettingLayer::Default,
        Layer::User => ipc::SettingLayer::User,
        Layer::Project => ipc::SettingLayer::Project,
    }
}

fn effective_to_ipc(effective: &Effective) -> ipc::SettingEffective {
    ipc::SettingEffective {
        key: effective.def.key.to_owned(),
        value: value_to_ipc(&effective.value),
        source: layer_to_ipc(effective.source),
        problems: effective.problems.clone(),
    }
}

fn file_problems_to_ipc(resolved: &Resolved) -> Vec<ipc::SettingsFileProblem> {
    resolved
        .file_problems()
        .iter()
        .map(|(layer, message)| ipc::SettingsFileProblem {
            layer: match layer {
                Layer::Project => ipc::SettingTarget::Project,
                Layer::User | Layer::Default => ipc::SettingTarget::User,
            },
            message: message.clone(),
        })
        .collect()
}

fn descriptor_to_ipc(def: &SettingDef) -> ipc::SettingDescriptor {
    ipc::SettingDescriptor {
        key: def.key.to_owned(),
        kind: match def.kind {
            SettingKind::Bool => ipc::SettingKind::Bool,
            SettingKind::Integer { min, max } => ipc::SettingKind::Integer { min, max },
            SettingKind::String => ipc::SettingKind::String,
            SettingKind::Path => ipc::SettingKind::Path,
            SettingKind::StringList => ipc::SettingKind::StringList,
            SettingKind::Enum(values) => ipc::SettingKind::Enum {
                values: values.iter().map(|v| (*v).to_owned()).collect(),
            },
        },
        default: match def.default {
            DefaultValue::Unset => ipc::SettingValue::Unset,
            DefaultValue::Bool(value) => ipc::SettingValue::Bool { value },
            DefaultValue::Integer(value) => ipc::SettingValue::Integer { value },
            DefaultValue::Str(value) => ipc::SettingValue::String {
                value: value.to_owned(),
            },
            DefaultValue::EmptyList => ipc::SettingValue::StringList { value: Vec::new() },
        },
        category: def.category.to_owned(),
        description: def.description.to_owned(),
        scope: match def.scope {
            SettingScope::User => ipc::SettingScope::User,
            SettingScope::Project => ipc::SettingScope::Project,
            SettingScope::Both => ipc::SettingScope::Both,
        },
    }
}

/// Every declared setting, in the order the settings UI lists them.
pub fn settings_schema() -> Vec<ipc::SettingDescriptor> {
    ferrule_settings::SCHEMA
        .iter()
        .map(descriptor_to_ipc)
        .collect()
}

impl Session {
    /// The open project's root, if a project is open.
    fn settings_root(&self) -> Option<PathBuf> {
        self.runtime()
            .ok()
            .map(|runtime| runtime.project.root().to_path_buf())
    }

    /// Re-reads the settings and reports what changed (after a project
    /// opened or closed: its settings file starts or stops applying).
    pub(crate) async fn settings_layers_changed(&self) {
        let settings = self.settings.clone();
        let root = self.settings_root();
        let result = blocking(move || {
            settings.refresh(root.as_deref());
            Ok(())
        })
        .await;
        if let Err(err) = result {
            tracing::warn!(%err, "settings not re-read");
        }
    }

    /// Every setting's effective value and the layer it comes from.
    pub async fn settings_values(&self) -> Result<ipc::SettingsValues, IpcError> {
        let settings = self.settings.clone();
        let root = self.settings_root();
        blocking(move || {
            let resolved = settings.refresh(root.as_deref());
            Ok(ipc::SettingsValues {
                values: resolved.values().iter().map(effective_to_ipc).collect(),
                file_problems: file_problems_to_ipc(&resolved),
                user_file: settings.user_file.to_string_lossy().into_owned(),
                project_file: root
                    .as_deref()
                    .map(|root| project_settings_file(root).to_string_lossy().into_owned()),
            })
        })
        .await
    }

    /// Sets one setting in the user or project file. Refused with a reason
    /// when the key is unknown, the value does not fit, the setting may not
    /// be set in that file, or the file cannot be changed without losing
    /// what it holds. Returns the setting's new effective value.
    pub async fn settings_set(
        &self,
        write: ipc::SettingWrite,
    ) -> Result<ipc::SettingEffective, IpcError> {
        let settings = self.settings.clone();
        let root = self.settings_root();
        blocking(move || {
            settings.change(
                root.as_deref(),
                write.target,
                &write.key,
                Change::Set(value_from_ipc(write.value)),
            )
        })
        .await
    }

    /// Removes one setting from the user or project file, so the next layer
    /// down applies. Returns the setting's new effective value.
    pub async fn settings_reset(
        &self,
        reset: ipc::SettingReset,
    ) -> Result<ipc::SettingEffective, IpcError> {
        let settings = self.settings.clone();
        let root = self.settings_root();
        blocking(move || settings.change(root.as_deref(), reset.target, &reset.key, Change::Reset))
            .await
    }
}
