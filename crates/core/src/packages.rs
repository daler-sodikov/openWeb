//! The package model of the open project (`ferrule_project::PackageModel`)
//! for the frontend: built on first use, then kept up to date from the
//! file watcher's batches. Nothing is installed and nothing touches the
//! network.

use std::path::PathBuf;
use std::sync::Mutex;

use ferrule_ipc::{self as ipc, DocId, IpcError};
use ferrule_project::{
    Dependency, DependencyKind, Detection, PackageInfo, PackageManager, PackageModel, Project,
    Refresh, WorkspaceKind,
};

use crate::session::{Session, blocking, lock};

/// The project's model, once someone asked for it.
#[derive(Default)]
pub(crate) struct Packages {
    pub(crate) model: Mutex<Option<PackageModel>>,
    /// The flag that cancels the `outdated` check in progress.
    pub(crate) outdated: Mutex<Option<std::sync::Arc<std::sync::atomic::AtomicBool>>>,
}

impl Packages {
    /// Brings a built model up to date after `paths` changed; `None` when
    /// nobody asked for the model yet (it is read fresh when they do).
    pub fn refresh(&self, project: &Project, paths: &[PathBuf]) -> Option<Refresh> {
        let mut guard = self.model.lock().ok()?;
        let model = guard.as_mut()?;
        let report = model.refresh(project, paths);
        (!report.is_empty()).then_some(report)
    }
}

fn manager_to_ipc(manager: PackageManager) -> ipc::PackageManager {
    match manager {
        PackageManager::Npm => ipc::PackageManager::Npm,
        PackageManager::Yarn => ipc::PackageManager::Yarn,
        PackageManager::Pnpm => ipc::PackageManager::Pnpm,
        PackageManager::Bun => ipc::PackageManager::Bun,
    }
}

fn dependency_to_ipc(dependency: &Dependency) -> ipc::PackageDependency {
    ipc::PackageDependency {
        name: dependency.name.clone(),
        kind: match dependency.kind {
            DependencyKind::Dependencies => ipc::DependencyKind::Dependencies,
            DependencyKind::Dev => ipc::DependencyKind::Dev,
            DependencyKind::Peer => ipc::DependencyKind::Peer,
            DependencyKind::Optional => ipc::DependencyKind::Optional,
        },
        range: dependency.range.clone(),
        installed: dependency.installed.clone(),
        workspace: dependency.workspace,
    }
}

fn package_to_ipc(package: &PackageInfo) -> ipc::PackageInfo {
    ipc::PackageInfo {
        dir: package.dir.clone(),
        name: package.name.clone(),
        version: package.version.clone(),
        private: package.private,
        scripts: package
            .scripts
            .iter()
            .map(|(name, command)| ipc::PackageScript {
                name: name.clone(),
                command: command.clone(),
            })
            .collect(),
        dependencies: package.dependencies.iter().map(dependency_to_ipc).collect(),
        error: package.error.clone(),
    }
}

pub(crate) fn model_to_ipc(model: &PackageModel) -> ipc::PackageModel {
    ipc::PackageModel {
        manager: model.package_manager().map(manager_to_ipc),
        manager_source: model.manager.as_ref().map(|d| match d.by {
            Detection::PackageManagerField => ipc::PackageManagerSource::Field,
            Detection::Lockfile(_) => ipc::PackageManagerSource::Lockfile,
        }),
        lockfile: model.lockfile.clone(),
        workspace_kind: match model.workspace_kind {
            WorkspaceKind::None => ipc::WorkspaceKind::None,
            WorkspaceKind::PackageJson => ipc::WorkspaceKind::PackageJson,
            WorkspaceKind::Pnpm => ipc::WorkspaceKind::Pnpm,
            WorkspaceKind::Both => ipc::WorkspaceKind::Both,
        },
        root: package_to_ipc(&model.root),
        packages: model.packages.iter().map(package_to_ipc).collect(),
    }
}

/// A `package.json` bigger than this gets no run icons (parsing it on every
/// edit would cost more than the icons are worth).
const MARKS_TEXT_LIMIT: usize = 1024 * 1024;

impl Session {
    /// The scripts of an open `package.json`, read from the buffer (unsaved
    /// edits included), with the package's folder: where the editor draws
    /// run icons. Empty for any other document.
    pub fn package_script_marks(
        &self,
        doc_id: DocId,
    ) -> Result<Vec<ipc::PackageScriptMark>, IpcError> {
        let (text, _version, rel) = self.doc_text(doc_id)?;
        let (dir, file) = rel.rsplit_once('/').unwrap_or(("", rel.as_str()));
        if file != "package.json" || text.len() > MARKS_TEXT_LIMIT {
            return Ok(Vec::new());
        }
        Ok(ferrule_lang_js::package_script_marks(&text)
            .into_iter()
            .map(|mark| ipc::PackageScriptMark {
                line: mark.line,
                name: mark.name,
                dir: dir.to_owned(),
            })
            .collect())
    }

    /// The package model of the open project: package manager, workspace
    /// packages, scripts and dependencies with declared and installed
    /// versions. Read from files on the first call, then kept current; a
    /// `PackagesChanged` event says when to ask again.
    pub async fn package_model(&self) -> Result<ipc::PackageModel, IpcError> {
        let runtime = self.runtime()?;
        blocking(move || {
            let mut guard = lock(&runtime.packages.model)?;
            let model = guard.get_or_insert_with(|| PackageModel::build(&runtime.project));
            Ok(model_to_ipc(model))
        })
        .await
    }
}
