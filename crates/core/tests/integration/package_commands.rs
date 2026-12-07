//! Package manager commands through the session: a fake manager (a script
//! with scripted output) for each operation, cancel and failure, and one
//! real Bun against a local package so it works offline.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]

use std::fs;
#[cfg(unix)]
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ferrule_core::{EventSink, Session, SessionConfig, SessionEvent};
#[cfg(unix)]
use ferrule_ipc::IpcErrorKind;
use ferrule_ipc::{
    DependencyKind, PackageOperation, RunFinished, RunInfo, StartRun, TerminalFrame, TerminalSize,
};

#[derive(Default)]
struct Events(Mutex<Vec<SessionEvent>>);

impl EventSink for Events {
    fn emit(&self, event: SessionEvent) {
        self.0.lock().unwrap().push(event);
    }
}

impl Events {
    fn finished(&self, id: u32) -> Option<RunFinished> {
        self.0.lock().unwrap().iter().find_map(|e| match e {
            SessionEvent::RunFinished(f) if f.id == id => Some(f.clone()),
            _ => None,
        })
    }

    fn output(&self, id: u32) -> String {
        let frames: Vec<TerminalFrame> = self
            .0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|e| match e {
                SessionEvent::TerminalFrame(f) if f.id == id => Some(f.clone()),
                _ => None,
            })
            .collect();
        let mut out = String::new();
        for frame in frames {
            for row in &frame.rows {
                out.extend(row.runs.iter().map(|r| r.text.as_str()));
                out.push('\n');
            }
        }
        out
    }
}

const SIZE: TerminalSize = TerminalSize {
    cols: 120,
    rows: 30,
};

/// Only the fake-manager tests (Unix) copy a fixture.
#[cfg(unix)]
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

fn started(start: StartRun) -> RunInfo {
    match start {
        StartRun::Started { run } => run,
        other => panic!("expected a started run, got {other:?}"),
    }
}

async fn wait_finished(events: &Events, id: u32) -> RunFinished {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(finished) = events.finished(id) {
            return finished;
        }
        assert!(
            Instant::now() < deadline,
            "run {id} did not finish; output:\n{}",
            events.output(id)
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Waits until the run's frames showed `needle` (they follow the exit by a
/// frame interval). Only the fake-manager tests (Unix) use it.
#[cfg(unix)]
async fn wait_output(events: &Events, id: u32, needle: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !events.output(id).contains(needle) {
        assert!(
            Instant::now() < deadline,
            "run {id} never printed {needle:?}; output:\n{}",
            events.output(id)
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn native() -> Arc<dyn ferrule_terminal::Backend> {
    Arc::new(ferrule_terminal::native::NativeBackend)
}

fn add(names: &[&str], kind: DependencyKind) -> PackageOperation {
    PackageOperation::Add {
        names: names.iter().map(|n| (*n).to_owned()).collect(),
        kind,
    }
}

#[cfg(unix)]
mod fake {
    use super::*;

    /// A manager that logs its folder and arguments, and behaves as the
    /// `mode` file next to it says.
    const SCRIPT: &str = r#"#!/bin/sh
dir=$(dirname "$0")
echo "$PWD|$*" >> "$dir/calls.log"
mode=$(cat "$dir/mode" 2>/dev/null || echo ok)
case "$mode" in
  offline) echo "error: getaddrinfo ENOTFOUND registry.npmjs.org" >&2; exit 1;;
  fail) echo "error: something broke"; exit 3;;
  hang) echo started; sleep 30; exit 0;;
esac
case "$1" in
  install) echo "installed 3 packages"; exit 0;;
  add|remove|update) echo "done: $*"
    # Rewrites the manifest of a package, never a workspace root's: losing
    # `workspaces` would make the model forget the packages once the file
    # watcher reports it (macOS reports quickly), and the next command
    # would not find its package.
    grep -q '"workspaces"' package.json 2>/dev/null ||
      printf '{ "name": "@mono/app", "version": "0.1.0", "dependencies": { "zod": "^3.0.0" } }\n' > package.json
    exit 0;;
  outdated) cat "$dir/outdated.txt"; exit 0;;
esac
exit 2
"#;

    const OUTDATED: &str = "\
┌──────────────────┬─────────┬─────────┬─────────┐
│ Package          │ Current │ Update  │ Latest  │
├──────────────────┼─────────┼─────────┼─────────┤
│ typescript (dev) │ 5.4.0   │ 5.4.5   │ 5.6.2   │
└──────────────────┴─────────┴─────────┴─────────┘
";

    struct Fixture {
        session: Arc<Session>,
        events: Arc<Events>,
        root: PathBuf,
        bin: PathBuf,
        _dir: tempfile::TempDir,
    }

    impl Fixture {
        fn calls(&self) -> Vec<String> {
            fs::read_to_string(self.bin.join("calls.log"))
                .map(|t| t.lines().map(str::to_owned).collect())
                .unwrap_or_default()
        }

        fn mode(&self, mode: &str) {
            fs::write(self.bin.join("mode"), mode).unwrap();
        }
    }

    /// `fixtures/monorepo` (a Bun workspace) with a fake `bun` first on
    /// the manager search path.
    async fn open(with_manager: bool) -> Fixture {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("monorepo");
        copy_dir(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/monorepo"),
            &root,
        );
        let bin = dir.path().join("bin");
        fs::create_dir_all(&bin).unwrap();
        if with_manager {
            let script = bin.join("bun");
            fs::write(&script, SCRIPT).unwrap();
            fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
            fs::write(bin.join("outdated.txt"), OUTDATED).unwrap();
        }
        let events = Arc::new(Events::default());
        let mut config = SessionConfig::new(dir.path().join("data"));
        config.run_backend = Some(native());
        config.tool_path = Some(bin.clone().into_os_string());
        let session = Session::with_config(config, events.clone()).unwrap();
        session
            .open_project(root.to_string_lossy().into_owned())
            .await
            .unwrap();
        // The file watcher starts when the index is ready, after
        // `open_project` returns. The manager runs rewrite `package.json`,
        // and the model (built when the command starts) only learns of that
        // from the watcher: a change made before it runs is never reported.
        crate::packages::wait_for_index(&session).await;
        Fixture {
            session,
            events,
            root,
            bin,
            _dir: dir,
        }
    }

    #[tokio::test]
    async fn nothing_runs_until_the_project_is_trusted() {
        let f = open(true).await;
        match f
            .session
            .package_command(PackageOperation::Install, String::new(), SIZE)
            .await
            .unwrap()
        {
            StartRun::NeedsTrust { command, cwd } => {
                assert!(command.ends_with("bun install"), "{command}");
                // Core reports the canonical folder; the temp dir is a symlink
                // on macOS (`/var` -> `/private/var`), so compare canonical paths.
                assert_eq!(
                    fs::canonicalize(PathBuf::from(cwd)).unwrap(),
                    fs::canonicalize(&f.root).unwrap()
                );
            }
            other => panic!("expected NeedsTrust, got {other:?}"),
        }
        assert!(f.calls().is_empty());
        let err = f.session.package_outdated(String::new()).await.unwrap_err();
        assert_eq!(err.kind, IpcErrorKind::Conflict);
        assert!(f.calls().is_empty());
    }

    #[tokio::test]
    async fn nothing_touches_the_manager_in_the_background() {
        let f = open(true).await;
        f.session.trust_project().await.unwrap();
        f.session.package_model().await.unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(f.calls().is_empty(), "{:?}", f.calls());
    }

    #[tokio::test]
    async fn install_streams_its_output_and_finishes() {
        let f = open(true).await;
        f.session.trust_project().await.unwrap();
        let run = started(
            f.session
                .package_command(PackageOperation::Install, String::new(), SIZE)
                .await
                .unwrap(),
        );
        assert_eq!(run.name, "bun install");
        assert!(!run.tests);
        let finished = wait_finished(&f.events, run.id).await;
        assert_eq!(finished.exit_code, Some(0));
        assert!(!finished.stopped);
        assert_eq!(finished.failure, None);
        wait_output(&f.events, run.id, "installed 3 packages").await;
        let calls = f.calls();
        assert_eq!(calls.len(), 1);
        assert!(calls[0].ends_with("monorepo|install"), "{calls:?}");
    }

    #[tokio::test]
    async fn add_runs_in_the_workspace_package_and_the_open_editor_follows() {
        let f = open(true).await;
        f.session.trust_project().await.unwrap();
        let opened = f
            .session
            .open_document("packages/app/package.json".into())
            .await
            .unwrap();
        assert!(!opened.text.contains("zod"));

        let run = started(
            f.session
                .package_command(
                    add(&["zod"], DependencyKind::Dependencies),
                    "packages/app".into(),
                    SIZE,
                )
                .await
                .unwrap(),
        );
        assert_eq!(run.name, "bun add zod");
        let finished = wait_finished(&f.events, run.id).await;
        assert_eq!(finished.exit_code, Some(0), "{}", f.events.output(run.id));
        let calls = f.calls();
        assert!(calls[0].ends_with("packages/app|add zod"), "{calls:?}");

        // The file changed on disk; the buffer takes the change as an edit
        // and the document is clean again.
        assert!(f.session.disk_changed(opened.doc_id).await.unwrap());
        let reload = f
            .session
            .reload_document(opened.doc_id, opened.version)
            .await
            .unwrap();
        assert!(!reload.updates.is_empty());
        assert!(!reload.status.dirty);
        assert!(!f.session.disk_changed(opened.doc_id).await.unwrap());

        // And the package model sees the new dependency.
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let model = f.session.package_model().await.unwrap();
            let app = model
                .packages
                .iter()
                .find(|p| p.dir == "packages/app")
                .unwrap();
            if app.dependencies.iter().any(|d| d.name == "zod") {
                break;
            }
            assert!(Instant::now() < deadline, "the model never saw zod");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    #[tokio::test]
    async fn dev_dependencies_remove_and_update_use_the_managers_words() {
        let f = open(true).await;
        f.session.trust_project().await.unwrap();
        for (operation, dir, expect) in [
            (
                add(&["vitest@^3", "zod"], DependencyKind::Dev),
                "",
                "monorepo|add --dev vitest@^3 zod",
            ),
            (
                PackageOperation::Remove {
                    names: vec!["zod".into()],
                },
                "packages/core",
                "packages/core|remove zod",
            ),
            (
                PackageOperation::Update { names: vec![] },
                "",
                "monorepo|update",
            ),
        ] {
            let run = started(
                f.session
                    .package_command(operation, dir.into(), SIZE)
                    .await
                    .unwrap(),
            );
            let finished = wait_finished(&f.events, run.id).await;
            assert_eq!(finished.exit_code, Some(0));
            let calls = f.calls();
            assert!(calls.last().unwrap().ends_with(expect), "{calls:?}");
            // The manager ran in the workspace root: that package.json must
            // still declare the workspaces, or the next operation cannot find
            // its package once the file watcher has reported the change.
            let root = fs::read_to_string(f.root.join("package.json")).unwrap();
            assert!(
                root.contains("\"workspaces\""),
                "root manifest clobbered: {root}"
            );
        }
    }

    #[tokio::test]
    async fn bad_requests_are_refused_before_anything_starts() {
        let f = open(true).await;
        f.session.trust_project().await.unwrap();
        let flag = f
            .session
            .package_command(
                add(&["--registry=http://example.invalid"], DependencyKind::Dev),
                String::new(),
                SIZE,
            )
            .await
            .unwrap_err();
        assert_eq!(flag.kind, IpcErrorKind::InvalidArgument);
        let none = f
            .session
            .package_command(
                PackageOperation::Remove { names: vec![] },
                String::new(),
                SIZE,
            )
            .await
            .unwrap_err();
        assert_eq!(none.kind, IpcErrorKind::InvalidArgument);
        let unknown = f
            .session
            .package_command(PackageOperation::Install, "packages/nope".into(), SIZE)
            .await
            .unwrap_err();
        assert_eq!(unknown.kind, IpcErrorKind::NotFound);
        assert!(f.calls().is_empty());
    }

    #[tokio::test]
    async fn a_missing_manager_says_which_one() {
        let f = open(false).await;
        f.session.trust_project().await.unwrap();
        let err = f
            .session
            .package_command(PackageOperation::Install, String::new(), SIZE)
            .await
            .unwrap_err();
        assert_eq!(err.kind, IpcErrorKind::NotFound);
        assert!(err.message.contains("bun was not found"), "{}", err.message);
        let err = f.session.package_outdated(String::new()).await.unwrap_err();
        assert!(err.message.contains("bun was not found"), "{}", err.message);
    }

    #[tokio::test]
    async fn a_failed_install_reports_the_exit_and_why() {
        let f = open(true).await;
        f.session.trust_project().await.unwrap();

        f.mode("fail");
        let run = started(
            f.session
                .package_command(PackageOperation::Install, String::new(), SIZE)
                .await
                .unwrap(),
        );
        let finished = wait_finished(&f.events, run.id).await;
        assert_eq!(finished.exit_code, Some(3));
        let failure = finished.failure.expect("a failure");
        assert!(failure.contains("exit code 3"), "{failure}");

        f.mode("offline");
        let run = started(
            f.session
                .package_command(PackageOperation::Install, String::new(), SIZE)
                .await
                .unwrap(),
        );
        let finished = wait_finished(&f.events, run.id).await;
        assert_eq!(finished.exit_code, Some(1));
        let failure = finished.failure.expect("a failure");
        assert!(
            failure.contains("registry could not be reached"),
            "{failure}"
        );
    }

    #[tokio::test]
    async fn stopping_a_command_ends_it_and_is_not_a_failure() {
        let f = open(true).await;
        f.session.trust_project().await.unwrap();
        f.mode("hang");
        let run = started(
            f.session
                .package_command(PackageOperation::Install, String::new(), SIZE)
                .await
                .unwrap(),
        );
        let began = Instant::now();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !f.events.output(run.id).contains("started") {
            assert!(Instant::now() < deadline, "never started");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        f.session.stop_run(run.id).await.unwrap();
        let finished = wait_finished(&f.events, run.id).await;
        assert!(finished.stopped);
        assert_eq!(finished.failure, None);
        assert!(began.elapsed() < Duration::from_secs(20));
    }

    #[tokio::test]
    async fn a_package_run_cannot_be_run_again_as_a_script() {
        let f = open(true).await;
        f.session.trust_project().await.unwrap();
        let run = started(
            f.session
                .package_command(PackageOperation::Install, String::new(), SIZE)
                .await
                .unwrap(),
        );
        wait_finished(&f.events, run.id).await;
        let err = f.session.rerun(run.id, SIZE).await.unwrap_err();
        assert_eq!(err.kind, IpcErrorKind::Conflict);
        let err = f
            .session
            .start_run(run.config.clone(), SIZE)
            .await
            .unwrap_err();
        assert_eq!(err.kind, IpcErrorKind::Conflict);
        assert_eq!(f.calls().len(), 1);
    }

    #[tokio::test]
    async fn outdated_returns_typed_packages_on_request() {
        let f = open(true).await;
        f.session.trust_project().await.unwrap();
        let report = f.session.package_outdated(String::new()).await.unwrap();
        assert_eq!(report.manager, ferrule_ipc::PackageManager::Bun);
        assert_eq!(report.packages.len(), 1);
        let ts = &report.packages[0];
        assert_eq!(ts.name, "typescript");
        assert_eq!(ts.current.as_deref(), Some("5.4.0"));
        assert_eq!(ts.wanted.as_deref(), Some("5.4.5"));
        assert_eq!(ts.latest.as_deref(), Some("5.6.2"));
        assert_eq!(ts.kind, Some(DependencyKind::Dev));
        assert_eq!(f.calls().len(), 1);
        assert!(f.calls()[0].ends_with("monorepo|outdated"));
    }

    #[tokio::test]
    async fn outdated_offline_is_an_error_not_an_empty_list() {
        let f = open(true).await;
        f.session.trust_project().await.unwrap();
        f.mode("offline");
        let err = f.session.package_outdated(String::new()).await.unwrap_err();
        assert!(
            err.message.contains("registry could not be reached"),
            "{}",
            err.message
        );
        // The check can be asked again afterwards.
        f.mode("ok");
        assert_eq!(
            f.session
                .package_outdated(String::new())
                .await
                .unwrap()
                .packages
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn outdated_can_be_cancelled() {
        let f = open(true).await;
        f.session.trust_project().await.unwrap();
        f.mode("hang");
        let session = f.session.clone();
        let check = tokio::spawn(async move { session.package_outdated(String::new()).await });
        let deadline = Instant::now() + Duration::from_secs(10);
        while f.calls().is_empty() {
            assert!(Instant::now() < deadline, "never started");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let began = Instant::now();
        f.session.cancel_package_outdated().await.unwrap();
        let err = check.await.unwrap().unwrap_err();
        assert_eq!(err.kind, IpcErrorKind::Cancelled);
        assert!(began.elapsed() < Duration::from_secs(5));
    }
}

/// The real Bun, offline: a project whose only dependency is a folder on
/// disk. Skips when Bun is not installed.
#[tokio::test]
async fn real_bun_adds_and_removes_a_local_package() {
    if ferrule_lsp_client::find_on_path("bun").is_none() {
        eprintln!("skipped: bun is not on PATH");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("app");
    fs::create_dir_all(root.join("vendor/tiny")).unwrap();
    fs::write(
        root.join("package.json"),
        r#"{ "name": "app", "version": "1.0.0", "packageManager": "bun@1.4.5" }"#,
    )
    .unwrap();
    fs::write(
        root.join("vendor/tiny/package.json"),
        r#"{ "name": "tiny", "version": "1.0.0", "main": "index.js" }"#,
    )
    .unwrap();
    fs::write(root.join("vendor/tiny/index.js"), "module.exports = 1;\n").unwrap();

    let events = Arc::new(Events::default());
    let mut config = SessionConfig::new(dir.path().join("data"));
    config.run_backend = Some(native());
    let session = Session::with_config(config, events.clone()).unwrap();
    session
        .open_project(root.to_string_lossy().into_owned())
        .await
        .unwrap();
    // Bun rewrites package.json and bun.lock within moments of starting; the
    // file watcher that reports them only runs once the index is ready.
    super::packages::wait_for_index(&session).await;
    session.trust_project().await.unwrap();

    let run = started(
        session
            .package_command(
                add(&["file:./vendor/tiny"], DependencyKind::Dependencies),
                String::new(),
                SIZE,
            )
            .await
            .unwrap(),
    );
    let finished = wait_finished(&events, run.id).await;
    assert_eq!(finished.exit_code, Some(0), "{}", events.output(run.id));
    assert!(root.join("node_modules/tiny/package.json").is_file());
    let manifest = fs::read_to_string(root.join("package.json")).unwrap();
    assert!(manifest.contains("tiny"), "{manifest}");

    // The file watcher brings the model up to date.
    let deadline = Instant::now() + Duration::from_secs(15);
    let tiny = loop {
        let model = session.package_model().await.unwrap();
        if let Some(tiny) = model.root.dependencies.iter().find(|d| d.name == "tiny") {
            break tiny.clone();
        }
        assert!(Instant::now() < deadline, "tiny never appeared: {model:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(tiny.installed.as_deref(), Some("1.0.0"));

    // A project with only a local dependency has nothing to look up, so the
    // real `bun outdated` answers without the network.
    let report = session.package_outdated(String::new()).await.unwrap();
    assert!(report.packages.is_empty(), "{report:?}");

    let run = started(
        session
            .package_command(
                PackageOperation::Remove {
                    names: vec!["tiny".into()],
                },
                String::new(),
                SIZE,
            )
            .await
            .unwrap(),
    );
    let finished = wait_finished(&events, run.id).await;
    assert_eq!(finished.exit_code, Some(0), "{}", events.output(run.id));
    let manifest = fs::read_to_string(root.join("package.json")).unwrap();
    assert!(!manifest.contains("tiny"), "{manifest}");
}
