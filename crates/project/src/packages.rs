//! The package model of a JavaScript project: its package manager, its
//! workspace packages and, for each package, the scripts and the declared
//! and installed versions of its dependencies.
//!
//! Everything is read from files: `package.json` files, lock file names and
//! `node_modules/<name>/package.json` for installed versions. Nothing is
//! installed and nothing touches the network.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::workspace::{
    Detected, LOCKFILES, MAX_DEPTH, MAX_RESULTS, PackagePatterns, SKIPPED_DIRS, detect_manager,
    package_json_workspaces, pnpm_workspace_packages,
};
use crate::{PackageManager, Project};

/// Which section of `package.json` a dependency is declared in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DependencyKind {
    /// `dependencies`.
    Dependencies,
    /// `devDependencies`.
    Dev,
    /// `peerDependencies`.
    Peer,
    /// `optionalDependencies`.
    Optional,
}

const SECTIONS: &[(&str, DependencyKind)] = &[
    ("dependencies", DependencyKind::Dependencies),
    ("devDependencies", DependencyKind::Dev),
    ("peerDependencies", DependencyKind::Peer),
    ("optionalDependencies", DependencyKind::Optional),
];

/// A declared dependency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependency {
    /// Package name.
    pub name: String,
    /// Section it is declared in.
    pub kind: DependencyKind,
    /// The declared range (`^18.2.0`, `workspace:*`, a URL...).
    pub range: String,
    /// The version found in `node_modules`, searched from the package's
    /// folder up to the project root; for a workspace package that is not
    /// linked there, its own `version`.
    pub installed: Option<String>,
    /// The dependency is one of the project's workspace packages.
    pub workspace: bool,
}

/// One `package.json`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PackageInfo {
    /// Project-relative folder, `/` separators; empty for the root.
    pub dir: String,
    /// `name`.
    pub name: Option<String>,
    /// `version`.
    pub version: Option<String>,
    /// `private`.
    pub private: bool,
    /// `scripts`, sorted by name.
    pub scripts: Vec<(String, String)>,
    /// Dependencies by section, then name.
    pub dependencies: Vec<Dependency>,
    /// Why the file could not be read, if it could not (the other fields
    /// are then empty).
    pub error: Option<String>,
}

/// How the workspace packages are declared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceKind {
    /// No workspaces: a single package.
    None,
    /// `workspaces` in the root `package.json` (npm, Yarn, Bun).
    PackageJson,
    /// `pnpm-workspace.yaml`.
    Pnpm,
    /// Both.
    Both,
}

/// The model of one project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageModel {
    /// The package manager and how it was found.
    pub manager: Option<Detected>,
    /// The lock file in the root, if any (by the same order as detection).
    pub lockfile: Option<String>,
    /// How workspaces are declared.
    pub workspace_kind: WorkspaceKind,
    /// The root package (always present, even without a `package.json`).
    pub root: PackageInfo,
    /// The workspace packages, sorted by folder.
    pub packages: Vec<PackageInfo>,
}

/// What a refresh changed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Refresh {
    /// Folders (`""` for the root) of packages that were added, removed or
    /// changed.
    pub packages: Vec<String>,
    /// The package manager or the lock file changed.
    pub manager_changed: bool,
}

impl Refresh {
    /// Whether nothing changed.
    pub fn is_empty(&self) -> bool {
        self.packages.is_empty() && !self.manager_changed
    }
}

fn read_json(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.kind().to_string())?;
    serde_json::from_str(&text).map_err(|e| format!("not valid JSON: {e}"))
}

/// `version` of the `package.json` in `dir`.
fn version_in(dir: &Path) -> Option<String> {
    read_json(&dir.join("package.json"))
        .ok()?
        .get("version")?
        .as_str()
        .map(str::to_owned)
}

/// The installed version of `name` as Node would find it from `from`:
/// `node_modules` of each folder up to `root`.
fn installed_version(root: &Path, from: &Path, name: &str) -> Option<String> {
    let mut dir = from;
    loop {
        if let Some(version) = version_in(&dir.join("node_modules").join(name)) {
            return Some(version);
        }
        if dir == root {
            return None;
        }
        dir = dir.parent()?;
        if !dir.starts_with(root) {
            return None;
        }
    }
}

impl PackageInfo {
    fn read(project_root: &Path, rel: &str, workspace_versions: &BTreeMap<String, String>) -> Self {
        let dir_abs = if rel.is_empty() {
            project_root.to_path_buf()
        } else {
            project_root.join(rel)
        };
        let mut info = Self {
            dir: rel.to_owned(),
            ..Self::default()
        };
        let json = match read_json(&dir_abs.join("package.json")) {
            Ok(json) => json,
            // A root without a package.json is an empty package, not an error.
            Err(reason) if reason == "entity not found" && rel.is_empty() => return info,
            Err(reason) => {
                info.error = Some(format!("package.json: {reason}"));
                return info;
            }
        };
        info.name = json.get("name").and_then(Value::as_str).map(str::to_owned);
        info.version = json
            .get("version")
            .and_then(Value::as_str)
            .map(str::to_owned);
        info.private = json
            .get("private")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if let Some(scripts) = json.get("scripts").and_then(Value::as_object) {
            let sorted: BTreeMap<&String, &str> = scripts
                .iter()
                .filter_map(|(name, command)| Some((name, command.as_str()?)))
                .collect();
            info.scripts = sorted
                .into_iter()
                .map(|(name, command)| (name.clone(), command.to_owned()))
                .collect();
        }
        for (section, kind) in SECTIONS {
            let Some(map) = json.get(*section).and_then(Value::as_object) else {
                continue;
            };
            let sorted: BTreeMap<&String, &str> = map
                .iter()
                .filter_map(|(name, range)| Some((name, range.as_str()?)))
                .collect();
            for (name, range) in sorted {
                let workspace = workspace_versions.contains_key(name.as_str());
                let installed = installed_version(project_root, &dir_abs, name).or_else(|| {
                    workspace
                        .then(|| workspace_versions.get(name.as_str()).cloned())
                        .flatten()
                        .filter(|v| !v.is_empty())
                });
                info.dependencies.push(Dependency {
                    name: name.clone(),
                    kind: *kind,
                    range: range.to_owned(),
                    installed,
                    workspace,
                });
            }
        }
        info
    }
}

/// Workspace package folders and how they are declared.
fn discover(project: &Project, root_json: Option<&Value>) -> (Vec<String>, WorkspaceKind) {
    let root = project.root();
    let from_json = root_json.map(package_json_workspaces).unwrap_or_default();
    let from_pnpm = std::fs::read_to_string(root.join("pnpm-workspace.yaml"))
        .map(|text| pnpm_workspace_packages(&text))
        .unwrap_or_default();
    let kind = match (from_json.is_empty(), from_pnpm.is_empty()) {
        (true, true) => return (Vec::new(), WorkspaceKind::None),
        (false, true) => WorkspaceKind::PackageJson,
        (true, false) => WorkspaceKind::Pnpm,
        (false, false) => WorkspaceKind::Both,
    };
    let patterns: Vec<String> = from_json.into_iter().chain(from_pnpm).collect();
    let patterns = PackagePatterns::new(&patterns);
    let walker = ignore::WalkBuilder::new(root)
        .max_depth(Some(MAX_DEPTH))
        .hidden(true)
        .filter_entry(|entry| {
            !(entry.file_type().is_some_and(|t| t.is_dir())
                && SKIPPED_DIRS.contains(&entry.file_name().to_string_lossy().as_ref()))
        })
        .build();
    let mut dirs = Vec::new();
    for entry in walker.flatten() {
        if dirs.len() >= MAX_RESULTS {
            break;
        }
        if entry.file_name() != "package.json" || !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        if let Some(rel) = project.relativize(entry.path())
            && let Some((dir, _)) = rel.rsplit_once('/')
            && patterns.matches(dir)
        {
            dirs.push(dir.to_owned());
        }
    }
    dirs.sort();
    (dirs, kind)
}

fn lockfile(root: &Path) -> Option<String> {
    LOCKFILES
        .iter()
        .find(|(file, _)| root.join(file).is_file())
        .map(|(file, _)| (*file).to_owned())
}

impl PackageModel {
    /// Reads the model of `project`.
    pub fn build(project: &Project) -> Self {
        let root = project.root();
        let root_json = read_json(&root.join("package.json")).ok();
        let manager = detect_manager(root, root_json.as_ref());
        let (dirs, workspace_kind) = discover(project, root_json.as_ref());
        // Names and versions of the workspace packages, for `workspace` and
        // for packages that are not linked in node_modules.
        let mut versions: BTreeMap<String, String> = BTreeMap::new();
        for dir in &dirs {
            if let Ok(json) = read_json(&root.join(dir).join("package.json"))
                && let Some(name) = json.get("name").and_then(Value::as_str)
            {
                let version = json.get("version").and_then(Value::as_str).unwrap_or("");
                versions.insert(name.to_owned(), version.to_owned());
            }
        }
        Self {
            manager,
            lockfile: lockfile(root),
            workspace_kind,
            root: PackageInfo::read(root, "", &versions),
            packages: dirs
                .iter()
                .map(|dir| PackageInfo::read(root, dir, &versions))
                .collect(),
        }
    }

    /// The package manager, if known.
    pub fn package_manager(&self) -> Option<PackageManager> {
        self.manager.as_ref().map(|d| d.manager)
    }

    /// The package in `dir` (`""` for the root).
    pub fn package(&self, dir: &str) -> Option<&PackageInfo> {
        if dir.is_empty() {
            Some(&self.root)
        } else {
            self.packages.iter().find(|p| p.dir == dir)
        }
    }

    /// Brings the model up to date after the given absolute paths changed.
    /// Only the files that matter are looked at: `package.json` files,
    /// `pnpm-workspace.yaml` and the lock files of the root. A changed
    /// `package.json` of a known package re-reads only that package; a new or
    /// removed one, or a change to the workspace declaration, re-discovers
    /// the packages; a lock file re-reads the installed versions.
    pub fn refresh(&mut self, project: &Project, changed: &[PathBuf]) -> Refresh {
        let root = project.root();
        let mut rediscover = false;
        let mut reread_all = false;
        let mut reread: Vec<String> = Vec::new();
        for path in changed {
            let Some(rel) = project.relativize(path) else {
                continue;
            };
            if rel.split('/').any(|part| part == "node_modules") {
                continue;
            }
            let name = rel.rsplit('/').next().unwrap_or(&rel);
            if name == "package.json" {
                let dir = rel
                    .strip_suffix("package.json")
                    .map_or("", |d| d.trim_end_matches('/'));
                if dir.is_empty() {
                    // The root declares the workspaces and the manager.
                    rediscover = true;
                } else if self.package(dir).is_some() && path.is_file() {
                    reread.push(dir.to_owned());
                } else {
                    rediscover = true;
                }
            } else if rel == "pnpm-workspace.yaml" {
                rediscover = true;
            } else if LOCKFILES.iter().any(|(file, _)| *file == rel) {
                reread_all = true;
            }
        }
        if !rediscover && !reread_all && reread.is_empty() {
            return Refresh::default();
        }
        let fresh = if rediscover || reread_all {
            Self::build(project)
        } else {
            // Only the named packages: reuse the rest as they are.
            let mut next = self.clone();
            let versions: BTreeMap<String, String> = self
                .packages
                .iter()
                .filter_map(|p| Some((p.name.clone()?, p.version.clone().unwrap_or_default())))
                .collect();
            for dir in &reread {
                let info = PackageInfo::read(root, dir, &versions);
                if let Some(slot) = next.packages.iter_mut().find(|p| &p.dir == dir) {
                    *slot = info;
                }
            }
            next
        };
        let mut report = Refresh {
            manager_changed: fresh.manager != self.manager || fresh.lockfile != self.lockfile,
            ..Refresh::default()
        };
        let mut dirs: Vec<&str> = std::iter::once("")
            .chain(self.packages.iter().map(|p| p.dir.as_str()))
            .chain(fresh.packages.iter().map(|p| p.dir.as_str()))
            .collect();
        dirs.sort_unstable();
        dirs.dedup();
        for dir in dirs {
            if self.package(dir) != fresh.package(dir) {
                report.packages.push(dir.to_owned());
            }
        }
        if fresh.workspace_kind != self.workspace_kind && !report.packages.contains(&String::new())
        {
            report.packages.push(String::new());
        }
        *self = fresh;
        report
    }
}
