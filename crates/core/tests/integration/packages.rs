//! The package model through the session, on a copy of `fixtures/monorepo`:
//! the first read, the types, and refresh events when files change.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ferrule_core::{EventSink, Session, SessionConfig, SessionEvent};
use ferrule_ipc::{
    DependencyKind, IpcErrorKind, PackageManager, PackageManagerSource, PackageModel,
    PackagesChanged, SearchTab, WorkspaceKind,
};

#[derive(Default)]
struct Events(Mutex<Vec<SessionEvent>>);

impl EventSink for Events {
    fn emit(&self, event: SessionEvent) {
        self.0.lock().unwrap().push(event);
    }
}

impl Events {
    fn packages_changed(&self) -> Vec<PackagesChanged> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|e| match e {
                SessionEvent::PackagesChanged(c) => Some(c.clone()),
                _ => None,
            })
            .collect()
    }
}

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

async fn open(dir: &Path) -> (Arc<Session>, Arc<Events>) {
    let root = dir.join("monorepo");
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/monorepo"),
        &root,
    );
    let events = Arc::new(Events::default());
    let session =
        Session::with_config(SessionConfig::new(dir.join("data")), events.clone()).unwrap();
    session
        .open_project(root.to_string_lossy().into_owned())
        .await
        .unwrap();
    wait_for_index(&session).await;
    (session, events)
}

/// Waits until the index is built. The file watcher starts at that moment
/// (under the index lock, before the index becomes visible), and
/// `open_project` returns before it: a file changed earlier is never
/// reported, so the model would stay as it was first read.
pub(crate) async fn wait_for_index(session: &Session) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let found = session
            .search_everywhere(String::new(), SearchTab::Files)
            .await
            .unwrap();
        if !found.indexing {
            return;
        }
        assert!(Instant::now() < deadline, "the index never became ready");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

/// Waits until `check` accepts the model.
async fn model_where(session: &Session, check: impl Fn(&PackageModel) -> bool) -> PackageModel {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let model = session.package_model().await.unwrap();
        if check(&model) {
            return model;
        }
        assert!(
            Instant::now() < deadline,
            "the model never changed: {model:?}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn the_model_has_the_manager_the_workspace_and_the_dependencies() {
    let dir = tempfile::tempdir().unwrap();
    let (session, _) = open(dir.path()).await;
    let model = session.package_model().await.unwrap();
    assert_eq!(model.manager, Some(PackageManager::Bun));
    assert_eq!(model.manager_source, Some(PackageManagerSource::Lockfile));
    assert_eq!(model.lockfile.as_deref(), Some("bun.lock"));
    assert_eq!(model.workspace_kind, WorkspaceKind::PackageJson);
    let dirs: Vec<&str> = model.packages.iter().map(|p| p.dir.as_str()).collect();
    assert_eq!(dirs, ["packages/app", "packages/core"]);
    let app = &model.packages[0];
    assert_eq!(app.name.as_deref(), Some("@mono/app"));
    let core = app
        .dependencies
        .iter()
        .find(|d| d.name == "@mono/core")
        .unwrap();
    assert!(core.workspace);
    assert_eq!(core.range, "workspace:*");
    assert_eq!(core.installed.as_deref(), Some("1.2.0"));
    assert!(
        app.dependencies
            .iter()
            .any(|d| d.kind == DependencyKind::Peer && d.name == "react-dom")
    );
    assert_eq!(
        app.scripts
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        ["build", "dev", "test"]
    );
}

#[tokio::test]
async fn no_project_is_an_error() {
    let session = Session::with_config(
        SessionConfig::new(tempfile::tempdir().unwrap().path()),
        Arc::new(Events::default()),
    )
    .unwrap();
    assert_eq!(
        session.package_model().await.unwrap_err().kind,
        IpcErrorKind::Conflict
    );
}

#[tokio::test]
async fn editing_a_package_json_updates_the_model_and_sends_an_event() {
    let dir = tempfile::tempdir().unwrap();
    let (session, events) = open(dir.path()).await;
    session.package_model().await.unwrap();
    // Let the first watcher batches settle before changing anything.
    tokio::time::sleep(Duration::from_millis(300)).await;

    fs::write(
        dir.path().join("monorepo/packages/core/package.json"),
        r#"{ "name": "@mono/core", "version": "1.3.0", "dependencies": { "zod": "^3.23.0" } }"#,
    )
    .unwrap();
    let model = model_where(&session, |m| {
        m.packages
            .iter()
            .any(|p| p.version.as_deref() == Some("1.3.0"))
    })
    .await;
    let core = model
        .packages
        .iter()
        .find(|p| p.dir == "packages/core")
        .unwrap();
    assert_eq!(core.dependencies[0].range, "^3.23.0");
    // The app's view of the core follows (its installed version).
    let deadline = Instant::now() + Duration::from_secs(15);
    while !events
        .packages_changed()
        .iter()
        .any(|c| c.packages.contains(&"packages/core".to_owned()))
    {
        assert!(Instant::now() < deadline, "no event");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn switching_the_lock_file_changes_the_manager() {
    let dir = tempfile::tempdir().unwrap();
    let (session, events) = open(dir.path()).await;
    session.package_model().await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;

    let root = dir.path().join("monorepo");
    fs::remove_file(root.join("bun.lock")).unwrap();
    fs::write(root.join("pnpm-lock.yaml"), "").unwrap();
    let model = model_where(&session, |m| m.manager == Some(PackageManager::Pnpm)).await;
    assert_eq!(model.lockfile.as_deref(), Some("pnpm-lock.yaml"));
    // The model is updated under its lock and the event is emitted after
    // that, so the model can show the new manager a moment before the event
    // exists. Wait for the event instead of reading it once.
    let deadline = Instant::now() + Duration::from_secs(15);
    while !events.packages_changed().iter().any(|c| c.manager_changed) {
        assert!(Instant::now() < deadline, "no manager_changed event");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn a_model_nobody_asked_for_is_not_built_on_file_changes() {
    let dir = tempfile::tempdir().unwrap();
    let (_session, events) = open(dir.path()).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    fs::write(
        dir.path().join("monorepo/packages/core/package.json"),
        r#"{ "name": "@mono/core", "version": "9.9.9" }"#,
    )
    .unwrap();
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert!(events.packages_changed().is_empty());
}
