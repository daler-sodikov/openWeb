//! Package manager commands of the open project: install, add, remove and
//! update run like any run (their output in the Run window, stoppable,
//! after the project is trusted); `outdated` runs only when asked, reads
//! the registry through the manager and returns typed data.
//!
//! The manager is the one the package model detected, started in the folder
//! of the package or with the manager's own workspace selector (see
//! `ferrule_project::plan`). Files the commands change (`package.json`, the
//! lock file) reach open editors through the usual file watcher path: the
//! view asks `disk_changed` and `reload_document`, which applies the change
//! to the buffer as one undoable edit.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ferrule_ipc::{self as ipc, IpcError, IpcErrorKind};
use ferrule_project::{
    DependencyKind, OutdatedPackage, PackageManager, PackageModel, PackageOp, PackageTarget,
    WorkspaceKind, parse_outdated, plan,
};
use ferrule_run_debug as rd;

use crate::runs::{looks_offline, start_package_command};
use crate::session::{Session, blocking, lock};

/// How long `outdated` may take before it is given up (a slow registry).
const OUTDATED_TIMEOUT: Duration = Duration::from_secs(120);
/// At most this much of a command's output is kept.
const OUTPUT_LIMIT: u64 = 4 * 1024 * 1024;
/// How often the running command is looked at.
const POLL: Duration = Duration::from_millis(20);

fn op_from_ipc(op: ipc::PackageOperation) -> PackageOp {
    match op {
        ipc::PackageOperation::Install => PackageOp::Install,
        ipc::PackageOperation::Add { names, kind } => PackageOp::Add {
            names,
            kind: kind_from_ipc(kind),
        },
        ipc::PackageOperation::Remove { names } => PackageOp::Remove { names },
        ipc::PackageOperation::Update { names } => PackageOp::Update { names },
    }
}

fn kind_from_ipc(kind: ipc::DependencyKind) -> DependencyKind {
    match kind {
        ipc::DependencyKind::Dependencies => DependencyKind::Dependencies,
        ipc::DependencyKind::Dev => DependencyKind::Dev,
        ipc::DependencyKind::Peer => DependencyKind::Peer,
        ipc::DependencyKind::Optional => DependencyKind::Optional,
    }
}

fn kind_to_ipc(kind: DependencyKind) -> ipc::DependencyKind {
    match kind {
        DependencyKind::Dependencies => ipc::DependencyKind::Dependencies,
        DependencyKind::Dev => ipc::DependencyKind::Dev,
        DependencyKind::Peer => ipc::DependencyKind::Peer,
        DependencyKind::Optional => ipc::DependencyKind::Optional,
    }
}

fn manager_to_rd(manager: PackageManager) -> rd::PackageManager {
    match manager {
        PackageManager::Npm => rd::PackageManager::Npm,
        PackageManager::Yarn => rd::PackageManager::Yarn,
        PackageManager::Pnpm => rd::PackageManager::Pnpm,
        PackageManager::Bun => rd::PackageManager::Bun,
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

fn outdated_to_ipc(package: OutdatedPackage) -> ipc::OutdatedPackage {
    ipc::OutdatedPackage {
        name: package.name,
        current: package.current,
        wanted: package.wanted,
        latest: package.latest,
        kind: package.kind.map(kind_to_ipc),
    }
}

/// A command ready to start.
struct Prepared {
    manager: PackageManager,
    /// The package's project-relative working folder.
    cwd_relative: String,
    command: rd::CommandLine,
}

/// The command of `op` for the package in `dir` of the project of `model`.
fn prepare(
    model: &PackageModel,
    root: &Path,
    tool_path: Option<&std::ffi::OsString>,
    op: &PackageOp,
    dir: &str,
) -> Result<Prepared, IpcError> {
    let invalid = |message: String| IpcError::new(IpcErrorKind::InvalidArgument, message);
    let Some(manager) = model.package_manager() else {
        return Err(IpcError::new(
            IpcErrorKind::Conflict,
            "No package manager was found for this project: there is no lock file and \
             package.json has no packageManager field.",
        ));
    };
    let package = model
        .package(dir)
        .ok_or_else(|| IpcError::new(IpcErrorKind::NotFound, format!("no package in `{dir}`")))?;
    let target = PackageTarget {
        dir: package.dir.clone(),
        name: package.name.clone(),
        workspaces: model.workspace_kind != WorkspaceKind::None,
        yarn_berry: root.join(".yarnrc.yml").is_file(),
    };
    let planned = plan(manager, op, &target).map_err(|e| invalid(e.to_string()))?;
    let cwd = planned
        .cwd
        .split('/')
        .filter(|part| !part.is_empty())
        .fold(root.to_path_buf(), |path, part| path.join(part));
    if !cwd.is_dir() {
        return Err(IpcError::new(
            IpcErrorKind::NotFound,
            format!("the folder {} does not exist", cwd.display()),
        ));
    }
    let which = |name: &str| match tool_path {
        Some(list) => ferrule_lsp_client::find_in_path_list(name, list.clone()),
        None => ferrule_lsp_client::find_on_path(name),
    };
    let tools = rd::Tools {
        which: &which,
        os: rd::Os::current(),
    };
    let (program, args) = rd::package_manager_command(manager_to_rd(manager), planned.args, &tools)
        .map_err(|err| match err {
            rd::CommandError::ProgramNotFound { program } => IpcError::new(
                IpcErrorKind::NotFound,
                format!(
                    "{program} was not found on PATH. Install {}, or make sure it is on the PATH \
                     Ferrule was started with.",
                    manager.name()
                ),
            ),
            other => invalid(other.to_string()),
        })?;
    Ok(Prepared {
        manager,
        cwd_relative: planned.cwd,
        command: rd::CommandLine {
            program,
            args,
            cwd,
            env: Vec::new(),
        },
    })
}

impl Session {
    /// The command of `op` for the package in `dir`, with the package model
    /// built if nobody asked for it yet.
    fn prepare_package_command(&self, op: PackageOp, dir: String) -> Result<Prepared, IpcError> {
        let runtime = self.runtime()?;
        let mut guard = lock(&runtime.packages.model)?;
        let model = guard.get_or_insert_with(|| PackageModel::build(&runtime.project));
        prepare(
            model,
            runtime.project.root(),
            self.tool_path.as_ref(),
            &op,
            &dir,
        )
    }

    /// Runs install, add, remove or update with the project's package
    /// manager for the package in `dir` (`""` for the root), as a run: its
    /// output goes to the Run window and `stop_run` cancels it. Like any
    /// run it asks for trust first; the exit is reported by `RunFinished`,
    /// with the reason in `failure` when it failed.
    pub async fn package_command(
        &self,
        operation: ipc::PackageOperation,
        dir: String,
        size: ipc::TerminalSize,
    ) -> Result<ipc::StartRun, IpcError> {
        let runtime = self.runtime()?;
        let op = op_from_ipc(operation);
        let session = self.self_arc()?;
        blocking(move || {
            let prepared = session.prepare_package_command(op, dir)?;
            let name = format!(
                "{} {}",
                prepared.manager.program(),
                prepared.command.args.join(" ")
            );
            start_package_command(
                &runtime.runs,
                name,
                manager_to_rd(prepared.manager),
                prepared.cwd_relative,
                prepared.command,
                runtime.trusted(),
                size,
            )
        })
        .await
    }

    /// Asks the project's package manager which packages of the package in
    /// `dir` have a newer version. This reads the registry, so it runs only
    /// when called (never in the background), needs the project to be
    /// trusted, and can be cancelled with [`Session::cancel_package_outdated`].
    pub async fn package_outdated(&self, dir: String) -> Result<ipc::OutdatedReport, IpcError> {
        let runtime = self.runtime()?;
        if !runtime.trusted() {
            return Err(IpcError::new(
                IpcErrorKind::Conflict,
                "Trust the project first: the package manager reads its configuration and may \
                 run its scripts.",
            ));
        }
        let session = self.self_arc()?;
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut slot = lock(&runtime.packages.outdated)?;
            if slot.is_some() {
                return Err(IpcError::new(
                    IpcErrorKind::Conflict,
                    "An outdated check is already running.",
                ));
            }
            *slot = Some(cancel.clone());
        }
        let result = blocking({
            let cancel = cancel.clone();
            move || {
                let prepared = session.prepare_package_command(PackageOp::Outdated, dir.clone())?;
                let captured = capture(&prepared.command, &cancel, OUTDATED_TIMEOUT)?;
                let packages = outdated_from(prepared.manager, &captured)?;
                Ok(ipc::OutdatedReport {
                    manager: manager_to_ipc(prepared.manager),
                    dir,
                    packages: packages.into_iter().map(outdated_to_ipc).collect(),
                })
            }
        })
        .await;
        if let Ok(mut slot) = runtime.packages.outdated.lock() {
            *slot = None;
        }
        result
    }

    /// Ends the `outdated` check in progress (it then fails as cancelled).
    pub async fn cancel_package_outdated(&self) -> Result<(), IpcError> {
        let runtime = self.runtime()?;
        if let Some(flag) = lock(&runtime.packages.outdated)?.as_ref() {
            flag.store(true, Ordering::SeqCst);
        }
        Ok(())
    }
}

/// What a finished command printed.
struct Captured {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

/// Reads a pipe to its end, keeping at most [`OUTPUT_LIMIT`] bytes.
fn drain(mut pipe: impl Read + Send + 'static) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.by_ref().take(OUTPUT_LIMIT).read_to_end(&mut bytes);
        // Keep the pipe emptied so the program never blocks on a full one.
        let _ = std::io::copy(&mut pipe, &mut std::io::sink());
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

/// Runs `command` to its end with its output captured. Ends it (and what it
/// started) when `cancel` is set or `timeout` passes.
fn capture(
    command: &rd::CommandLine,
    cancel: &AtomicBool,
    timeout: Duration,
) -> Result<Captured, IpcError> {
    let mut process = Command::new(&command.program);
    process
        .args(&command.args)
        .current_dir(&command.cwd)
        .envs(command.env.iter().map(|(k, v)| (k, v)))
        // Output meant for a program, not a person.
        .env("NO_COLOR", "1")
        .env("NO_UPDATE_NOTIFIER", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut process, 0);
    let mut child = process.spawn().map_err(|e| {
        IpcError::new(
            IpcErrorKind::Io,
            format!("{} could not be started: {e}", command.program.display()),
        )
    })?;
    #[cfg(unix)]
    let tree = ferrule_process::ProcessTree::group(child.id());
    #[cfg(windows)]
    let tree =
        ferrule_process::ProcessTree::job(std::os::windows::io::AsRawHandle::as_raw_handle(&child));
    let stdout = child.stdout.take().map(drain);
    let stderr = child.stderr.take().map(drain);
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {}
            Err(e) => break Err(IpcError::new(IpcErrorKind::Io, e.to_string())),
        }
        let ended = if cancel.load(Ordering::SeqCst) {
            Some(IpcError::new(IpcErrorKind::Cancelled, "Cancelled."))
        } else if Instant::now() >= deadline {
            Some(IpcError::new(
                IpcErrorKind::Io,
                "The check took too long and was stopped.",
            ))
        } else {
            None
        };
        if let Some(error) = ended {
            match &tree {
                Some(tree) => tree.kill(),
                None => {
                    let _ = child.kill();
                }
            }
            let _ = child.wait();
            break Err(error);
        }
        std::thread::sleep(POLL);
    };
    let join = |handle: Option<std::thread::JoinHandle<String>>| {
        handle.and_then(|h| h.join().ok()).unwrap_or_default()
    };
    let (stdout, stderr) = (join(stdout), join(stderr));
    let status = status?;
    Ok(Captured {
        code: status.code(),
        stdout,
        stderr,
    })
}

/// The last few lines of what a command said, for an error message.
fn tail(text: &str) -> String {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let from = lines.len().saturating_sub(5);
    lines[from..].join("\n")
}

/// The packages of what `outdated` printed, or why there is no answer. The
/// managers exit with 1 when something is outdated, which is not a failure.
fn outdated_from(
    manager: PackageManager,
    captured: &Captured,
) -> Result<Vec<OutdatedPackage>, IpcError> {
    let failed = |message: String| {
        let said = format!("{message}\n{}", captured.stderr);
        if looks_offline(&said) {
            IpcError::new(
                IpcErrorKind::Io,
                "The package registry could not be reached. Check the network connection or \
                 the registry setting and try again.",
            )
        } else {
            IpcError::new(IpcErrorKind::Io, message)
        }
    };
    let program = manager.program();
    // No list and a complaint: a failure whatever the exit code (Bun says
    // `error: missing lockfile` and exits with 0).
    let no_list = captured.stdout.trim().is_empty();
    let complaint = captured.stderr.lines().any(|line| {
        let line = line.trim_start().to_lowercase();
        line.starts_with("err") || line.starts_with("npm err")
    });
    let silent_failure = no_list && (captured.code != Some(0) || complaint);
    if silent_failure || captured.code.is_none_or(|code| code > 1) {
        let said = tail(&captured.stderr);
        let code = captured.code.map_or_else(
            || "ended by a signal".to_owned(),
            |c| format!("exit code {c}"),
        );
        return Err(failed(if said.is_empty() {
            format!("`{program} outdated` failed ({code}).")
        } else {
            format!("`{program} outdated` failed ({code}): {said}")
        }));
    }
    parse_outdated(manager, &captured.stdout).map_err(|e| failed(e.to_string()))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    fn captured(code: Option<i32>, stdout: &str, stderr: &str) -> Captured {
        Captured {
            code,
            stdout: stdout.to_owned(),
            stderr: stderr.to_owned(),
        }
    }

    #[test]
    fn exit_code_one_with_a_list_is_not_a_failure() {
        let out = r#"{"lodash":{"current":"1.0.0","wanted":"1.0.1","latest":"2.0.0"}}"#;
        let packages = outdated_from(PackageManager::Npm, &captured(Some(1), out, "")).unwrap();
        assert_eq!(packages.len(), 1);
        assert!(
            outdated_from(PackageManager::Npm, &captured(Some(0), "", ""))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_failure_with_no_output_is_never_an_empty_list() {
        let err = outdated_from(
            PackageManager::Bun,
            &captured(Some(1), "", "error: lockfile missing"),
        )
        .unwrap_err();
        assert!(err.message.contains("lockfile missing"), "{}", err.message);
        let err = outdated_from(PackageManager::Npm, &captured(Some(1), "", "")).unwrap_err();
        assert!(err.message.contains("exit code 1"), "{}", err.message);
        assert!(outdated_from(PackageManager::Npm, &captured(None, "", "")).is_err());
    }

    #[test]
    fn a_complaint_with_exit_zero_and_no_list_is_a_failure() {
        // What Bun 1.4 prints without a lock file.
        let err = outdated_from(
            PackageManager::Bun,
            &captured(
                Some(0),
                "",
                "bun outdated v1.4.5\nerror: missing lockfile, nothing outdated\nnote: run 'bun install' first\n",
            ),
        )
        .unwrap_err();
        assert!(err.message.contains("missing lockfile"), "{}", err.message);
        // A banner alone is not one.
        assert!(
            outdated_from(
                PackageManager::Bun,
                &captured(Some(0), "", "bun outdated v1.4.5\n")
            )
            .unwrap()
            .is_empty()
        );
    }

    #[test]
    fn an_unreachable_registry_is_said_plainly() {
        let err = outdated_from(
            PackageManager::Pnpm,
            &captured(
                Some(1),
                "",
                "ERR_PNPM_META_FETCH_FAIL GET https://registry.npmjs.org/x: getaddrinfo ENOTFOUND registry.npmjs.org",
            ),
        )
        .unwrap_err();
        assert!(
            err.message.contains("could not be reached"),
            "{}",
            err.message
        );
        let err = outdated_from(
            PackageManager::Npm,
            &captured(
                Some(1),
                r#"{"error":{"code":"ENOTFOUND","summary":"request failed","detail":"getaddrinfo ENOTFOUND registry.npmjs.org"}}"#,
                "",
            ),
        )
        .unwrap_err();
        assert!(
            err.message.contains("could not be reached"),
            "{}",
            err.message
        );
    }

    #[test]
    fn a_package_called_offline_is_not_an_offline_error() {
        let out = r#"{"offline-plugin":{"current":"1.0.0","wanted":"1.0.1","latest":"2.0.0"}}"#;
        let packages = outdated_from(PackageManager::Npm, &captured(Some(1), out, "")).unwrap();
        assert_eq!(packages[0].name, "offline-plugin");
    }

    #[test]
    fn failed_installs_say_why() {
        use crate::runs::package_failure_message;
        assert!(package_failure_message("npm ERR! code ENOTFOUND", Some(1)).contains("registry"));
        assert_eq!(
            package_failure_message("error: no matching version", Some(1)),
            "The command failed (exit code 1). See the output above."
        );
    }
}
