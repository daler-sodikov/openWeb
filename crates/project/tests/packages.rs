//! The package model on `fixtures/monorepo`: package manager detection,
//! workspace discovery, dependencies with installed versions, and refresh.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};

use ferrule_project::{
    DependencyKind, Detection, PackageManager, PackageModel, Project, Refresh, WorkspaceKind,
};

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// A scratch copy of the fixture. The root is the project's own (canonical)
/// one: `Project::open` canonicalizes, and the changed paths the refresh
/// tests build from it must start with that root. The temp dir is a symlink
/// on macOS (`/var` -> `/private/var`), so the raw path would not match.
fn fixture() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("monorepo");
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/monorepo"),
        &root,
    );
    let root = Project::open(&root).unwrap().root().to_path_buf();
    (dir, root)
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn model(root: &Path) -> PackageModel {
    PackageModel::build(&Project::open(root).unwrap())
}

fn only_lockfile(root: &Path, name: &str) {
    for old in [
        "bun.lock",
        "bun.lockb",
        "pnpm-lock.yaml",
        "yarn.lock",
        "package-lock.json",
        "npm-shrinkwrap.json",
    ] {
        let _ = fs::remove_file(root.join(old));
    }
    if !name.is_empty() {
        write(root, name, "");
    }
}

fn set_root_package_manager(root: &Path, field: &str) {
    let text = fs::read_to_string(root.join("package.json")).unwrap();
    let mut json: serde_json::Value = serde_json::from_str(&text).unwrap();
    json["packageManager"] = field.into();
    write(root, "package.json", &json.to_string());
}

// Detection ------------------------------------------------------------

#[test]
fn the_fixture_is_a_bun_workspace_by_its_lock_file() {
    let (_dir, root) = fixture();
    let model = model(&root);
    let detected = model.manager.unwrap();
    assert_eq!(detected.manager, PackageManager::Bun);
    assert_eq!(detected.by, Detection::Lockfile("bun.lock".into()));
    assert_eq!(model.lockfile.as_deref(), Some("bun.lock"));
}

#[test]
fn each_lock_file_names_its_package_manager() {
    let (_dir, root) = fixture();
    for (file, manager) in [
        ("bun.lock", PackageManager::Bun),
        ("bun.lockb", PackageManager::Bun),
        ("pnpm-lock.yaml", PackageManager::Pnpm),
        ("yarn.lock", PackageManager::Yarn),
        ("package-lock.json", PackageManager::Npm),
        ("npm-shrinkwrap.json", PackageManager::Npm),
    ] {
        only_lockfile(&root, file);
        let detected = model(&root).manager.unwrap();
        assert_eq!(detected.manager, manager, "{file}");
        assert_eq!(detected.by, Detection::Lockfile(file.into()), "{file}");
    }
}

#[test]
fn no_lock_file_and_no_field_means_unknown() {
    let (_dir, root) = fixture();
    only_lockfile(&root, "");
    let model = model(&root);
    assert_eq!(model.manager, None);
    assert_eq!(model.lockfile, None);
    assert_eq!(model.package_manager(), None);
}

#[test]
fn the_package_manager_field_wins_over_a_lock_file() {
    let (_dir, root) = fixture();
    only_lockfile(&root, "package-lock.json");
    for (field, manager) in [
        ("pnpm@9.1.0", PackageManager::Pnpm),
        ("yarn@4.2.2+sha512.abc", PackageManager::Yarn),
        ("npm@10.5.0", PackageManager::Npm),
        ("bun@1.1.0", PackageManager::Bun),
    ] {
        set_root_package_manager(&root, field);
        let detected = model(&root).manager.unwrap();
        assert_eq!(detected.manager, manager, "{field}");
        assert_eq!(detected.by, Detection::PackageManagerField, "{field}");
    }
    // A manager Ferrule does not know falls through to the lock file.
    set_root_package_manager(&root, "deno@2.0.0");
    let detected = model(&root).manager.unwrap();
    assert_eq!(detected.manager, PackageManager::Npm);
    assert_eq!(detected.by, Detection::Lockfile("package-lock.json".into()));
}

#[test]
fn several_lock_files_are_tried_in_a_fixed_order() {
    let (_dir, root) = fixture();
    only_lockfile(&root, "package-lock.json");
    write(&root, "yarn.lock", "");
    assert_eq!(model(&root).package_manager(), Some(PackageManager::Yarn));
    write(&root, "pnpm-lock.yaml", "");
    assert_eq!(model(&root).package_manager(), Some(PackageManager::Pnpm));
    write(&root, "bun.lock", "");
    assert_eq!(model(&root).package_manager(), Some(PackageManager::Bun));
}

// Workspaces -----------------------------------------------------------

#[test]
fn package_json_workspaces_find_the_two_packages_and_not_the_stray_one() {
    let (_dir, root) = fixture();
    let model = model(&root);
    assert_eq!(model.workspace_kind, WorkspaceKind::PackageJson);
    let dirs: Vec<&str> = model.packages.iter().map(|p| p.dir.as_str()).collect();
    assert_eq!(dirs, ["packages/app", "packages/core"]);
    assert_eq!(model.root.dir, "");
    assert_eq!(model.root.name.as_deref(), Some("monorepo-root"));
    assert!(model.root.private);
}

#[test]
fn a_pnpm_workspace_file_declares_packages_too() {
    let (_dir, root) = fixture();
    write(
        &root,
        "package.json",
        r#"{ "name": "root", "private": true }"#,
    );
    write(
        &root,
        "pnpm-workspace.yaml",
        "packages:\n  - 'packages/*'\n  - '!packages/app'\n",
    );
    let model = model(&root);
    assert_eq!(model.workspace_kind, WorkspaceKind::Pnpm);
    let dirs: Vec<&str> = model.packages.iter().map(|p| p.dir.as_str()).collect();
    assert_eq!(dirs, ["packages/core"]);
    // Both declarations together.
    write(&root, "package.json", r#"{ "workspaces": ["scratch"] }"#);
    let model = self::model(&root);
    assert_eq!(model.workspace_kind, WorkspaceKind::Both);
    let dirs: Vec<&str> = model.packages.iter().map(|p| p.dir.as_str()).collect();
    assert_eq!(dirs, ["packages/core", "scratch"]);
}

#[test]
fn a_project_without_workspaces_is_a_single_package() {
    let (_dir, root) = fixture();
    write(
        &root,
        "package.json",
        r#"{ "name": "solo", "version": "2.0.0" }"#,
    );
    let model = model(&root);
    assert_eq!(model.workspace_kind, WorkspaceKind::None);
    assert!(model.packages.is_empty());
    assert_eq!(model.root.version.as_deref(), Some("2.0.0"));
    // Not even a package.json: an empty root, no error.
    fs::remove_file(root.join("package.json")).unwrap();
    let model = self::model(&root);
    assert_eq!(model.root.name, None);
    assert_eq!(model.root.error, None);
}

// The model of a package -----------------------------------------------

#[test]
fn a_package_has_scripts_and_dependencies_by_section() {
    let (_dir, root) = fixture();
    let model = model(&root);
    let app = model.package("packages/app").unwrap();
    assert_eq!(app.name.as_deref(), Some("@mono/app"));
    assert_eq!(app.version.as_deref(), Some("0.1.0"));
    assert!(app.private);
    let scripts: Vec<&str> = app.scripts.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(scripts, ["build", "dev", "test"]);
    assert_eq!(app.scripts[1].1, "vite");
    let deps: Vec<(DependencyKind, &str, &str)> = app
        .dependencies
        .iter()
        .map(|d| (d.kind, d.name.as_str(), d.range.as_str()))
        .collect();
    assert_eq!(
        deps,
        [
            (DependencyKind::Dependencies, "@mono/core", "workspace:*"),
            (DependencyKind::Dependencies, "react", "^18.2.0"),
            (DependencyKind::Dev, "typescript", "^5.4.0"),
            (DependencyKind::Dev, "vitest", "^2.0.0"),
            (DependencyKind::Peer, "react-dom", ">=18"),
            (DependencyKind::Optional, "fsevents", "^2.3.0"),
        ]
    );
}

#[test]
fn installed_versions_come_from_the_nearest_node_modules_without_the_network() {
    let (_dir, root) = fixture();
    // Nothing installed: unknown, except the workspace package.
    let before = model(&root);
    let app = before.package("packages/app").unwrap();
    let react = app.dependencies.iter().find(|d| d.name == "react").unwrap();
    assert_eq!(react.installed, None);
    let core = app
        .dependencies
        .iter()
        .find(|d| d.name == "@mono/core")
        .unwrap();
    assert!(core.workspace);
    assert_eq!(
        core.installed.as_deref(),
        Some("1.2.0"),
        "the workspace package's own version"
    );
    assert!(!react.workspace);

    // Hoisted to the root, and one nested version for the app.
    write(
        &root,
        "node_modules/react/package.json",
        r#"{ "name": "react", "version": "18.2.0" }"#,
    );
    write(
        &root,
        "node_modules/typescript/package.json",
        r#"{ "version": "5.4.5" }"#,
    );
    write(
        &root,
        "packages/app/node_modules/react/package.json",
        r#"{ "version": "18.3.1" }"#,
    );
    write(
        &root,
        "node_modules/@mono/core/package.json",
        r#"{ "version": "1.2.0-linked" }"#,
    );
    let after = model(&root);
    let app = after.package("packages/app").unwrap();
    let installed = |name: &str| {
        app.dependencies
            .iter()
            .find(|d| d.name == name)
            .unwrap()
            .installed
            .clone()
    };
    assert_eq!(
        installed("react").as_deref(),
        Some("18.3.1"),
        "nearest wins"
    );
    assert_eq!(installed("typescript").as_deref(), Some("5.4.5"), "hoisted");
    assert_eq!(installed("vitest"), None);
    assert_eq!(
        installed("@mono/core").as_deref(),
        Some("1.2.0-linked"),
        "a link wins"
    );
    let core = after.package("packages/core").unwrap();
    assert_eq!(core.dependencies[0].installed, None);
    assert_eq!(
        after.root.dependencies[0].installed.as_deref(),
        Some("5.4.5")
    );
}

#[test]
fn a_package_json_that_is_not_json_is_an_error_on_that_package_only() {
    let (_dir, root) = fixture();
    write(&root, "packages/core/package.json", "{ nope");
    let model = model(&root);
    let core = model.package("packages/core").unwrap();
    assert!(
        core.error
            .as_deref()
            .unwrap()
            .starts_with("package.json: not valid JSON")
    );
    assert!(core.dependencies.is_empty());
    assert!(model.package("packages/app").unwrap().error.is_none());
}

// Refresh --------------------------------------------------------------

fn refresh(model: &mut PackageModel, root: &Path, changed: &[&str]) -> Refresh {
    let project = Project::open(root).unwrap();
    let paths: Vec<PathBuf> = changed.iter().map(|p| root.join(p)).collect();
    model.refresh(&project, &paths)
}

#[test]
fn editing_a_package_json_updates_only_that_package() {
    let (_dir, root) = fixture();
    let mut model = model(&root);
    let core_before = model.package("packages/core").unwrap().clone();

    write(
        &root,
        "packages/app/package.json",
        r#"{ "name": "@mono/app", "version": "0.2.0", "scripts": { "dev": "vite --open" },
             "dependencies": { "react": "^19.0.0" } }"#,
    );
    let report = refresh(&mut model, &root, &["packages/app/package.json"]);
    assert_eq!(report.packages, ["packages/app"]);
    assert!(!report.manager_changed);
    let app = model.package("packages/app").unwrap();
    assert_eq!(app.version.as_deref(), Some("0.2.0"));
    assert_eq!(app.dependencies.len(), 1);
    assert_eq!(app.dependencies[0].range, "^19.0.0");
    assert_eq!(model.package("packages/core").unwrap(), &core_before);
    assert_eq!(model, self::model(&root).clone());
}

#[test]
fn a_save_that_changes_nothing_reports_nothing() {
    let (_dir, root) = fixture();
    let mut model = model(&root);
    let text = fs::read_to_string(root.join("packages/core/package.json")).unwrap();
    write(&root, "packages/core/package.json", &text);
    assert!(refresh(&mut model, &root, &["packages/core/package.json"]).is_empty());
    // Files that do not matter, and node_modules, are ignored.
    write(&root, "node_modules/x/package.json", "{}");
    assert!(
        refresh(
            &mut model,
            &root,
            &["README.md", "node_modules/x/package.json"]
        )
        .is_empty()
    );
}

#[test]
fn adding_and_removing_a_package_rediscovers_the_workspace() {
    let (_dir, root) = fixture();
    let mut model = model(&root);
    write(
        &root,
        "packages/extra/package.json",
        r#"{ "name": "@mono/extra", "version": "3.0.0" }"#,
    );
    let report = refresh(&mut model, &root, &["packages/extra/package.json"]);
    assert_eq!(report.packages, ["packages/extra"]);
    assert_eq!(model.packages.len(), 3);

    fs::remove_dir_all(root.join("packages/extra")).unwrap();
    let report = refresh(&mut model, &root, &["packages/extra/package.json"]);
    assert_eq!(report.packages, ["packages/extra"]);
    assert_eq!(model.packages.len(), 2);
}

#[test]
fn changing_the_workspace_declaration_updates_the_package_list() {
    let (_dir, root) = fixture();
    let mut model = model(&root);
    write(
        &root,
        "package.json",
        r#"{ "name": "monorepo-root", "workspaces": ["packages/core"] }"#,
    );
    let report = refresh(&mut model, &root, &["package.json"]);
    assert!(
        report.packages.contains(&"packages/app".to_owned()),
        "{report:?}"
    );
    assert!(
        report.packages.contains(&String::new()),
        "the root changed too"
    );
    assert_eq!(model.packages.len(), 1);

    write(
        &root,
        "pnpm-workspace.yaml",
        "packages:\n  - 'packages/*'\n",
    );
    let report = refresh(&mut model, &root, &["pnpm-workspace.yaml"]);
    assert_eq!(model.workspace_kind, WorkspaceKind::Both);
    assert!(report.packages.contains(&String::new()));
    assert_eq!(model.packages.len(), 2);
}

#[test]
fn a_lock_file_change_updates_the_manager_and_the_installed_versions() {
    let (_dir, root) = fixture();
    let mut model = model(&root);
    assert_eq!(model.package_manager(), Some(PackageManager::Bun));

    // The user switches to pnpm and installs.
    only_lockfile(&root, "pnpm-lock.yaml");
    write(
        &root,
        "node_modules/typescript/package.json",
        r#"{ "version": "5.5.0" }"#,
    );
    let report = refresh(&mut model, &root, &["pnpm-lock.yaml", "bun.lock"]);
    assert!(report.manager_changed);
    assert_eq!(model.package_manager(), Some(PackageManager::Pnpm));
    assert!(report.packages.contains(&String::new()), "{report:?}");
    assert_eq!(
        model.root.dependencies[0].installed.as_deref(),
        Some("5.5.0")
    );

    // An install that only rewrites the lock file and node_modules.
    write(
        &root,
        "node_modules/typescript/package.json",
        r#"{ "version": "5.6.0" }"#,
    );
    let report = refresh(&mut model, &root, &["pnpm-lock.yaml"]);
    assert!(!report.manager_changed);
    assert_eq!(
        model.root.dependencies[0].installed.as_deref(),
        Some("5.6.0")
    );
    assert!(report.packages.contains(&String::new()));
}

#[test]
fn the_packagemanager_field_edit_is_noticed_through_the_root_package_json() {
    let (_dir, root) = fixture();
    let mut model = model(&root);
    set_root_package_manager(&root, "yarn@4.0.0");
    let report = refresh(&mut model, &root, &["package.json"]);
    assert!(report.manager_changed);
    assert_eq!(model.package_manager(), Some(PackageManager::Yarn));
}
