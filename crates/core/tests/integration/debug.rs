//! Debug sessions (M5b-5). Most tests use the scripted debugger and the
//! in-memory run backend: trust, the event sequence with `seq`, refused
//! inspector flags, a failed attach, and the cleanup of Stop and
//! `close_project`, also while paused. The `real_node_*` tests start Node
//! on a real PTY, attach over CDP, and check the process list; they skip
//! with a message when `node` is not installed.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ferrule_core::fake_debug::FakeConnector;
use ferrule_core::{EventSink, Session, SessionConfig, SessionEvent};
use ferrule_ipc::{
    BreakpointInfo, BreakpointStatus, ChangeTransaction, DebugEvaluation, DebugEvent,
    DebugEventKind, DebugFrame, DebugPauseReason, DebugScope, DebugScopeKind, DebugVariable,
    EditKind, EditorSelection, IpcErrorKind, RunConfig, RunKind, SelectionRange, StartDebug,
    TerminalFrame, TerminalSize, TextEdit,
};
use ferrule_run_debug::fake::FakeRunBackend;
use ferrule_run_debug::fake_debug::{FakeDebug, ScriptItem};
use ferrule_run_debug::{
    DebugError, Frame, Location, PauseInfo, PauseReason, Scope, ScopeKind, Variable,
};

#[derive(Default)]
struct Events(Mutex<Vec<SessionEvent>>);

impl EventSink for Events {
    fn emit(&self, event: SessionEvent) {
        self.0.lock().unwrap().push(event);
    }
}

impl Events {
    fn debug(&self, session: u32) -> Vec<DebugEvent> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|e| match e {
                SessionEvent::Debug(d) if d.session == session => Some(d.clone()),
                _ => None,
            })
            .collect()
    }

    fn kinds(&self, session: u32) -> Vec<String> {
        self.debug(session)
            .iter()
            .map(|d| match &d.event {
                DebugEventKind::Started => "started".to_owned(),
                DebugEventKind::Resumed => "resumed".to_owned(),
                DebugEventKind::Ended { stopped, .. } => format!("ended(stopped={stopped})"),
                DebugEventKind::BreakpointsChanged { .. } => "breakpoints".to_owned(),
                DebugEventKind::Paused { reason, frames, .. } => format!(
                    "paused({},{})",
                    match reason {
                        DebugPauseReason::Entry => "entry",
                        DebugPauseReason::Step => "step",
                        DebugPauseReason::Pause => "pause",
                        DebugPauseReason::Breakpoint => "breakpoint",
                        DebugPauseReason::Exception { .. } => "exception",
                    },
                    frames[0].location.line
                ),
            })
            .collect()
    }

    /// Whether the run's process has ended.
    fn run_finished(&self, run: u32) -> bool {
        self.0
            .lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, SessionEvent::RunFinished(f) if f.id == run))
    }

    /// Every row text the run's frames showed.
    fn output(&self, run: u32) -> String {
        let mut out = String::new();
        for event in self.0.lock().unwrap().iter() {
            if let SessionEvent::TerminalFrame(TerminalFrame { id, rows, .. }) = event
                && *id == run
            {
                for row in rows {
                    out.extend(row.runs.iter().map(|r| r.text.as_str()));
                    out.push('\n');
                }
            }
        }
        out
    }
}

const SIZE: TerminalSize = TerminalSize {
    cols: 100,
    rows: 20,
};

fn stop(reason: PauseReason, line: u32) -> ScriptItem {
    ScriptItem::Stop(PauseInfo::new(
        reason,
        vec![Frame {
            id: format!("f{line}"),
            name: "main".to_owned(),
            location: Location {
                path_or_script: "main.js".to_owned(),
                line,
                column: 0,
                generated: None,
            },
            is_library: false,
            scopes: Vec::new(),
        }],
    ))
}

fn program() -> FakeDebug {
    FakeDebug::new(vec![
        stop(PauseReason::Entry, 0),
        ScriptItem::Output("hello".to_owned()),
        stop(PauseReason::Step, 3),
        stop(PauseReason::Step, 4),
        ScriptItem::Exit(Some(0)),
    ])
}

fn config(args: &[&str], env: &[(&str, &str)]) -> RunConfig {
    RunConfig {
        id: "adhoc:main".into(),
        name: "main".into(),
        kind: RunKind::Node {
            file: "main.js".into(),
        },
        cwd: String::new(),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
        env: env
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        package_manager: None,
    }
}

/// Node is only needed to build the command line; the fake backends never
/// start it.
fn node_available() -> bool {
    let found = ferrule_lsp_client::find_on_path("node").is_some();
    if !found {
        eprintln!("skipped: node is not on PATH");
    }
    found
}

/// The scripted debugger (or none) on in-memory runs.
async fn open(dir: &Path, debugger: bool) -> (Arc<Session>, Arc<Events>) {
    let connector = debugger
        .then(|| Arc::new(FakeConnector::new(program)) as Arc<dyn ferrule_core::DebugConnector>);
    open_with(
        dir,
        Arc::new(FakeRunBackend),
        connector,
        "console.log('hi');\n",
    )
    .await
}

/// A project holding `main.js` with `script`, opened with the given run
/// backend and debugger.
async fn open_with(
    dir: &Path,
    run_backend: Arc<dyn ferrule_terminal::Backend>,
    connector: Option<Arc<dyn ferrule_core::DebugConnector>>,
    script: &str,
) -> (Arc<Session>, Arc<Events>) {
    let root = dir.join("p");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("main.js"), script).unwrap();
    let events = Arc::new(Events::default());
    let mut config = SessionConfig::new(dir.join("data"));
    config.run_backend = Some(run_backend);
    config.debug_connector = connector;
    let s = Session::with_config(config, events.clone()).unwrap();
    s.open_project(root.to_string_lossy().into_owned())
        .await
        .unwrap();
    (s, events)
}

async fn started(s: &Session, config: RunConfig) -> u32 {
    match s.start_debug(config, SIZE).await.unwrap() {
        StartDebug::Started { session, .. } => session,
        other => panic!("expected a started session, got {other:?}"),
    }
}

/// Waits until the session's event kinds satisfy `ok`.
async fn wait_until(events: &Events, session: u32, what: &str, ok: impl Fn(&[String]) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if ok(&events.kinds(session)) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "waiting for {what}; the events are {:?}",
            events.kinds(session)
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Waits until the session's events are exactly `kinds`.
async fn wait_for<S: AsRef<str>>(events: &Events, session: u32, kinds: &[S]) {
    let want: Vec<&str> = kinds.iter().map(AsRef::as_ref).collect();
    wait_until(events, session, &format!("{want:?}"), |k| {
        k.iter().map(String::as_str).eq(want.iter().copied())
    })
    .await;
}

#[tokio::test]
async fn a_session_needs_trust_then_plays_start_pause_step_end() {
    if !node_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (s, events) = open(dir.path(), true).await;

    match s.start_debug(config(&[], &[]), SIZE).await.unwrap() {
        StartDebug::NeedsTrust { command, .. } => {
            assert!(command.contains("--inspect-brk=127.0.0.1:"), "{command}");
            assert!(!command.contains("0.0.0.0"), "{command}");
        }
        other => panic!("debugged without trust: {other:?}"),
    }
    assert!(s.runs().await.unwrap().is_empty(), "nothing may start");
    assert_eq!(s.debug_session_count().unwrap(), 0);

    s.trust_project().await.unwrap();
    let session = started(&s, config(&[], &[])).await;
    let mut seen = vec!["started", "paused(entry,0)"];
    wait_for(&events, session, &seen).await;

    assert_eq!(
        s.debug_pause(session).await.unwrap_err().kind,
        IpcErrorKind::Conflict,
        "pause is for a running program"
    );

    s.debug_resume(session).await.unwrap();
    seen.extend(["resumed", "paused(step,3)"]);
    wait_for(&events, session, &seen).await;

    s.debug_step_over(session).await.unwrap();
    seen.extend(["resumed", "paused(step,4)"]);
    wait_for(&events, session, &seen).await;

    s.debug_step_into(session).await.unwrap();
    seen.extend(["resumed", "ended(stopped=false)"]);
    wait_for(&events, session, &seen).await;

    let all = events.debug(session);
    let seqs: Vec<u32> = all.iter().map(|d| d.seq).collect();
    let expected: Vec<u32> = (1..=u32::try_from(all.len()).unwrap()).collect();
    assert_eq!(seqs, expected, "seq starts at 1 and grows by one");
    assert_eq!(
        all.last().unwrap().event,
        DebugEventKind::Ended {
            exit_code: Some(0),
            stopped: false,
            message: None
        }
    );

    let report = s.close_project().await.unwrap();
    assert!(report.still_running.is_empty(), "{report:?}");
}

#[tokio::test]
async fn inspector_flags_in_a_configuration_are_refused_before_anything_starts() {
    if !node_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (s, _events) = open(dir.path(), true).await;
    s.trust_project().await.unwrap();
    for bad in [
        config(&["--inspect"], &[]),
        config(&["--inspect-brk=0.0.0.0:9229"], &[]),
        config(&[], &[("NODE_OPTIONS", "--inspect-brk")]),
    ] {
        let err = s.start_debug(bad.clone(), SIZE).await.unwrap_err();
        assert_eq!(err.kind, IpcErrorKind::InvalidArgument, "{bad:?}: {err:?}");
    }
    assert!(s.runs().await.unwrap().is_empty(), "no run may start");
    assert_eq!(s.debug_session_count().unwrap(), 0);
    let report = s.close_project().await.unwrap();
    assert!(report.still_running.is_empty(), "{report:?}");
}

#[tokio::test]
async fn stop_while_paused_ends_the_session_and_leaves_nothing() {
    if !node_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (s, events) = open(dir.path(), true).await;
    s.trust_project().await.unwrap();
    let session = started(&s, config(&[], &[])).await;
    wait_for(&events, session, &["started", "paused(entry,0)"]).await;

    s.stop_debug(session).await.unwrap();
    assert_eq!(
        events.kinds(session),
        ["started", "paused(entry,0)", "ended(stopped=true)"],
        "a paused program is stopped, never resumed first"
    );
    assert_eq!(s.debug_session_count().unwrap(), 0, "no task is left");
    assert_eq!(
        s.stop_debug(session).await.unwrap_err().kind,
        IpcErrorKind::NotFound
    );
    assert_eq!(
        s.debug_resume(session).await.unwrap_err().kind,
        IpcErrorKind::NotFound
    );
    let report = s.close_project().await.unwrap();
    assert!(report.still_running.is_empty(), "{report:?}");
}

#[tokio::test]
async fn closing_the_project_ends_a_paused_session_first() {
    if !node_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (s, events) = open(dir.path(), true).await;
    s.trust_project().await.unwrap();
    let session = started(&s, config(&[], &[])).await;
    wait_for(&events, session, &["started", "paused(entry,0)"]).await;

    let report = s.close_project().await.unwrap();
    assert!(report.still_running.is_empty(), "{report:?}");
    assert_eq!(
        events.kinds(session),
        ["started", "paused(entry,0)", "ended(stopped=true)"],
        "Ended goes out before the runtime is dropped"
    );
}

/// A connector that cannot attach.
struct Failing;

impl ferrule_core::DebugConnector for Failing {
    fn connect(
        &self,
        _port: u16,
        _root: std::path::PathBuf,
        _cancel: tokio_util::sync::CancellationToken,
    ) -> ferrule_core::BoxFuture<'_, Result<ferrule_core::Connection, DebugError>> {
        Box::pin(async { Err(DebugError::Backend("nothing is listening".into())) })
    }
}

#[tokio::test]
async fn a_failed_attach_ends_the_session_with_the_reason() {
    if !node_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (s, events) = open_with(
        dir.path(),
        Arc::new(FakeRunBackend),
        Some(Arc::new(Failing)),
        "console.log('hi');\n",
    )
    .await;
    s.trust_project().await.unwrap();
    let session = started(&s, config(&[], &[])).await;
    let deadline = Instant::now() + Duration::from_secs(10);
    let ended = loop {
        if let Some(e) = events.debug(session).last().cloned() {
            break e;
        }
        assert!(Instant::now() < deadline, "no Ended after a failed attach");
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    let DebugEventKind::Ended {
        stopped, message, ..
    } = ended.event
    else {
        panic!("expected Ended, got {ended:?}");
    };
    assert!(!stopped);
    let message = message.expect("a failed attach must say why");
    assert!(message.contains("nothing is listening"), "{message}");
    assert_eq!(events.kinds(session), ["ended(stopped=false)"]);
    let report = s.close_project().await.unwrap();
    assert!(report.still_running.is_empty(), "{report:?}");
}

/// The real CDP connector pointed at a scripted inspector instead of the
/// port the session picked.
struct Scripted(u16);

impl ferrule_core::DebugConnector for Scripted {
    fn connect(
        &self,
        _port: u16,
        root: std::path::PathBuf,
        cancel: tokio_util::sync::CancellationToken,
    ) -> ferrule_core::BoxFuture<'_, Result<ferrule_core::Connection, DebugError>> {
        Box::pin(async move {
            ferrule_core::CdpConnector
                .connect(self.0, root, cancel)
                .await
        })
    }
}

#[tokio::test]
async fn a_paused_event_that_cannot_be_decoded_ends_the_session_with_the_reason() {
    use ferrule_cdp_client::testing::{FakeCdpServer, Reply};
    let server = FakeCdpServer::start(|request| {
        let answer = if request["method"] == "Debugger.enable" {
            serde_json::json!({ "debuggerId": "fake" })
        } else {
            serde_json::json!({})
        };
        let mut replies = vec![Reply::Result(answer)];
        if request["method"] == "Runtime.runIfWaitingForDebugger" {
            replies.push(Reply::Event {
                method: "Debugger.paused".into(),
                params: serde_json::json!({ "reason": 5 }),
            });
        }
        replies
    })
    .await
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (s, events) = open_with(
        dir.path(),
        Arc::new(FakeRunBackend),
        Some(Arc::new(Scripted(server.port()))),
        "console.log('hi');\n",
    )
    .await;
    s.trust_project().await.unwrap();
    let session = started(&s, config(&[], &[])).await;
    wait_until(&events, session, "the session to end", |k| {
        k.iter().any(|k| k.starts_with("ended"))
    })
    .await;
    let ended = events.debug(session).last().cloned().unwrap();
    let DebugEventKind::Ended {
        stopped, message, ..
    } = ended.event
    else {
        panic!("expected Ended, got {ended:?}");
    };
    assert!(!stopped);
    let message = message.expect("a decode failure must say why");
    assert!(message.contains("Debugger.paused"), "{message}");
    assert!(
        !events
            .kinds(session)
            .iter()
            .any(|k| k.starts_with("paused"))
    );
    let report = s.close_project().await.unwrap();
    assert!(report.still_running.is_empty(), "{report:?}");
}

async fn wait_run_finished(events: &Events, run: u32) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !events.run_finished(run) {
        assert!(
            Instant::now() < deadline,
            "run {run} never ended; output:\n{}",
            events.output(run)
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn wait_output(events: &Events, run: u32, needle: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !events.output(run).contains(needle) {
        assert!(
            Instant::now() < deadline,
            "run {run} never printed {needle:?}; output:\n{}",
            events.output(run)
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Spawns a child, prints both pids, then idles: a tree to kill.
const TREE: &str = "const { spawn } = require(\"node:child_process\");\n\
const child = spawn(process.execPath, [\"-e\", \"setInterval(() => {}, 1000)\"], { stdio: \"ignore\" });\n\
console.log(`pids ${process.pid} ${child.pid}`);\n\
setInterval(() => {}, 1000);\n";

async fn open_real(dir: &Path, script: &str) -> (Arc<Session>, Arc<Events>) {
    open_with(
        dir,
        Arc::new(ferrule_terminal::native::NativeBackend),
        Some(Arc::new(ferrule_core::CdpConnector)),
        script,
    )
    .await
}

/// Whether a process still exists (a zombie does not count).
fn alive(pid: u32) -> bool {
    #[cfg(target_os = "linux")]
    {
        match fs::read_to_string(format!("/proc/{pid}/stat")) {
            Ok(stat) => !stat.rsplit(") ").next().unwrap_or("").starts_with('Z'),
            Err(_) => false,
        }
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }
    #[cfg(windows)]
    {
        std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .output()
            .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(&pid.to_string()))
    }
}

async fn wait_gone(pids: &[u32], what: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let left: Vec<u32> = pids.iter().copied().filter(|p| alive(*p)).collect();
        if left.is_empty() {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{what}: processes {left:?} are still running"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The two pids the program printed.
async fn wait_pids(events: &Events, run: u32) -> [u32; 2] {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let text = events.output(run);
        let found = text.lines().find_map(|line| {
            let mut words = line.trim().strip_prefix("pids ")?.split_whitespace();
            Some([words.next()?.parse().ok()?, words.next()?.parse().ok()?])
        });
        if let Some(pids) = found {
            return pids;
        }
        assert!(
            Instant::now() < deadline,
            "the program never printed its pids; output:\n{text}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Starts [`TREE`] under the debugger on real Node and steps past the line
/// that prints the pids: paused on line 3, both processes alive.
async fn real_tree_paused(s: &Session, events: &Events) -> (u32, u32, [u32; 2]) {
    s.trust_project().await.unwrap();
    let (session, run) = match s.start_debug(config(&[], &[]), SIZE).await.unwrap() {
        StartDebug::Started { session, run } => (session, run.id),
        other => panic!("expected a started session, got {other:?}"),
    };
    let mut seen: Vec<String> = vec!["started".into(), "paused(entry,0)".into()];
    wait_for(events, session, &seen).await;
    for line in 1..=3 {
        s.debug_step_over(session).await.unwrap();
        seen.push("resumed".into());
        seen.push(format!("paused(step,{line})"));
        wait_for(events, session, &seen).await;
    }
    let pids = wait_pids(events, run).await;
    assert!(pids.iter().all(|p| alive(*p)), "{pids:?} should be running");
    (session, run, pids)
}

#[tokio::test]
async fn real_node_steps_resumes_pauses_and_stop_kills_the_whole_tree() {
    if !node_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (s, events) = open_real(dir.path(), TREE).await;
    let (session, run, pids) = real_tree_paused(&s, &events).await;
    let mut seen = events.kinds(session);

    s.debug_resume(session).await.unwrap();
    seen.push("resumed".into());
    wait_for(&events, session, &seen).await;
    assert_eq!(
        s.debug_resume(session).await.unwrap_err().kind,
        IpcErrorKind::Conflict,
        "a running program cannot be resumed"
    );

    s.debug_pause(session).await.unwrap();
    wait_until(&events, session, "a user pause", |k| {
        k.len() == seen.len() + 1 && k.last().is_some_and(|l| l.starts_with("paused(pause,"))
    })
    .await;

    s.stop_debug(session).await.unwrap();
    assert_eq!(
        events.kinds(session).last().map(String::as_str),
        Some("ended(stopped=true)"),
        "{:?}",
        events.kinds(session)
    );
    wait_gone(&pids, "after Stop while paused").await;
    wait_run_finished(&events, run).await;
    assert_eq!(s.debug_session_count().unwrap(), 0, "no task is left");

    let report = s.close_project().await.unwrap();
    assert!(report.still_running.is_empty(), "{report:?}");
    crate::cleanup::remove_project_dir(&dir.path().join("p"), &report.still_running);
}

#[tokio::test]
async fn real_node_close_project_while_paused_leaves_no_process() {
    if !node_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (s, events) = open_real(dir.path(), TREE).await;
    let (session, _run, pids) = real_tree_paused(&s, &events).await;

    let report = s.close_project().await.unwrap();
    assert!(report.still_running.is_empty(), "{report:?}");
    assert_eq!(
        events.kinds(session).last().map(String::as_str),
        Some("ended(stopped=true)")
    );
    // The process list is the evidence; closing the project drops the
    // runtime, so no `RunFinished` is promised here.
    wait_gone(&pids, "after close_project while paused").await;
    crate::cleanup::remove_project_dir(&dir.path().join("p"), &report.still_running);
}

#[tokio::test]
async fn real_node_a_program_that_ends_by_itself_ends_the_session() {
    if !node_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (s, events) = open_real(dir.path(), "console.log('done');\n").await;
    s.trust_project().await.unwrap();
    let (session, run) = match s.start_debug(config(&[], &[]), SIZE).await.unwrap() {
        StartDebug::Started { session, run } => (session, run.id),
        other => panic!("expected a started session, got {other:?}"),
    };
    wait_for(&events, session, &["started", "paused(entry,0)"]).await;
    s.debug_resume(session).await.unwrap();
    wait_for(
        &events,
        session,
        &[
            "started",
            "paused(entry,0)",
            "resumed",
            "ended(stopped=false)",
        ],
    )
    .await;
    // Node waits for the debugger to disconnect; closing the connection
    // lets it exit.
    wait_run_finished(&events, run).await;
    wait_output(&events, run, "done").await;
    let report = s.close_project().await.unwrap();
    assert!(report.still_running.is_empty(), "{report:?}");
    crate::cleanup::remove_project_dir(&dir.path().join("p"), &report.still_running);
}

/// The frames of every stop of a session, in order: (path, is_library) of the
/// top frame and the whole list of paths.
fn stops(events: &Events, session: u32) -> Vec<Vec<(String, bool)>> {
    events
        .debug(session)
        .into_iter()
        .filter_map(|e| match e.event {
            DebugEventKind::Paused { frames, .. } => Some(
                frames
                    .into_iter()
                    .map(|f| (f.location.path_or_script, f.is_library))
                    .collect(),
            ),
            _ => None,
        })
        .collect()
}

/// A real Node session, no scripted debugger: Node reports absolute paths,
/// the frontend matches stops with open documents by project-relative path.
/// (The scripted debugger of the e2e tests reports relative paths itself,
/// which is why this was never seen there.) A file under the project root is
/// shown relative; a library and a file outside the root keep their absolute
/// path. The temporary folder also covers a root that is spelled through a
/// symlink (macOS `/var`).
#[tokio::test]
async fn real_node_stops_under_the_project_root_are_project_relative() {
    if !node_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let outside = dir.path().join("outside.js");
    fs::write(&outside, "debugger;\n").unwrap();
    let script = format!(
        "require('./lib/helper.js');\nrequire('./node_modules/pkg/index.js');\nrequire({});\n",
        serde_json::to_string(&outside.to_string_lossy()).unwrap()
    );
    let (s, events) = open_real(dir.path(), &script).await;
    let root = dir.path().join("p");
    for file in ["lib/helper.js", "node_modules/pkg/index.js"] {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "debugger;\n").unwrap();
    }
    s.trust_project().await.unwrap();
    let session = started(&s, config(&[], &[])).await;

    // The entry stop, then one stop per `debugger;`.
    let count = |k: &[String]| k.iter().filter(|e| e.starts_with("paused(")).count();
    for stop in 1..=4 {
        wait_until(&events, session, &format!("stop {stop}"), |k| {
            count(k) >= stop
        })
        .await;
        s.debug_resume(session).await.unwrap();
    }
    wait_for_end(&events, session).await;

    let stops = stops(&events, session);
    assert_eq!(stops.len(), 4, "{stops:?}");
    let top = |n: usize| stops[n][0].clone();
    assert_eq!(top(0), ("main.js".to_owned(), false), "the entry");
    assert_eq!(
        top(1),
        ("lib/helper.js".to_owned(), false),
        "a project file"
    );
    let (library, is_library) = top(2);
    assert!(is_library, "node_modules is a library");
    assert!(Path::new(&library).is_absolute(), "{library}");
    assert!(
        Path::new(&library).ends_with("node_modules/pkg/index.js"),
        "{library}"
    );
    let (elsewhere, is_library) = top(3);
    assert!(!is_library);
    assert!(Path::new(&elsewhere).is_absolute(), "{elsewhere}");
    assert_eq!(
        fs::canonicalize(&elsewhere).unwrap(),
        fs::canonicalize(&outside).unwrap()
    );
    // Further down the same stack: Node's own frames (past its module
    // loader) stay `node:...`, the entry file that required the helper is
    // relative too.
    assert!(
        stops[1].iter().any(|(path, lib)| path == "main.js" && !lib),
        "{:?}",
        stops[1]
    );
    assert!(
        stops[1]
            .iter()
            .filter(|(_, lib)| *lib)
            .all(|(path, _)| path.starts_with("node:")),
        "{:?}",
        stops[1]
    );

    let report = s.close_project().await.unwrap();
    assert!(report.still_running.is_empty(), "{report:?}");
    crate::cleanup::remove_project_dir(&root, &report.still_running);
}

#[tokio::test]
async fn a_build_without_a_debugger_says_so() {
    if !node_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (s, _events) = open(dir.path(), false).await;
    s.trust_project().await.unwrap();
    let err = s.start_debug(config(&[], &[]), SIZE).await.unwrap_err();
    assert_eq!(err.kind, IpcErrorKind::Internal);
    assert!(s.runs().await.unwrap().is_empty(), "no run may start");
}

// ---- frames, variables, evaluate and watches (M5b-7) ----

fn var(name: &str, value: &str, expandable: Option<&str>) -> Variable {
    Variable {
        name: name.to_owned(),
        value: value.to_owned(),
        type_name: "object".to_owned(),
        variables_ref: expandable.map(str::to_owned),
        evaluate_name: Some(name.to_owned()),
    }
}

/// A program that stops once, in a frame with one scope: `local` has
/// `obj` (expandable) and 250 numbers in `big`.
fn inspected() -> FakeDebug {
    let frame = |id: &str, scopes| Frame {
        id: id.to_owned(),
        name: id.to_owned(),
        location: Location {
            path_or_script: "main.js".to_owned(),
            line: 2,
            column: 0,
            generated: None,
        },
        is_library: false,
        scopes,
    };
    let local = Scope {
        kind: ScopeKind::Local,
        name: "Local".to_owned(),
        variables_ref: "local".to_owned(),
    };
    let global = Scope {
        kind: ScopeKind::Global,
        name: "Global".to_owned(),
        variables_ref: "global".to_owned(),
    };
    let mut info = PauseInfo::new(
        PauseReason::Entry,
        vec![frame("inner", vec![local]), frame("outer", vec![global])],
    );
    info.selected_frame = 0;
    FakeDebug::new(vec![ScriptItem::Stop(info), ScriptItem::Exit(Some(0))])
        .with_children(
            "local",
            vec![var("obj", "{a: 1}", Some("obj")), var("big", "Array(250)", Some("big"))],
        )
        .with_children("global", vec![var("process", "process", None)])
        // A cycle: `obj.self` is `obj`.
        .with_children(
            "obj",
            vec![var("a", "1", None), var("self", "{a: 1, self: …}", Some("obj"))],
        )
        .with_children(
            "big",
            (0..250).map(|i| var(&i.to_string(), &i.to_string(), None)).collect(),
        )
}

async fn open_inspected(dir: &Path) -> (Arc<Session>, Arc<Events>, u32) {
    let connector =
        Arc::new(FakeConnector::new(inspected)) as Arc<dyn ferrule_core::DebugConnector>;
    let (s, events) = open_with(
        dir,
        Arc::new(FakeRunBackend),
        Some(connector),
        "console.log('hi');\n",
    )
    .await;
    s.trust_project().await.unwrap();
    let session = started(&s, config(&[], &[])).await;
    wait_for(&events, session, &["started", "paused(entry,2)"]).await;
    (s, events, session)
}

fn value(evaluation: &DebugEvaluation) -> &DebugVariable {
    match evaluation {
        DebugEvaluation::Value { variable } => variable,
        DebugEvaluation::Error { message } => panic!("expected a value, got error {message}"),
    }
}

fn error(evaluation: &DebugEvaluation) -> &str {
    match evaluation {
        DebugEvaluation::Error { message } => message,
        DebugEvaluation::Value { variable } => panic!("expected an error, got {variable:?}"),
    }
}

#[tokio::test]
async fn frames_have_scopes_and_variables_come_in_pages_of_100() {
    if !node_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (s, _events, session) = open_inspected(dir.path()).await;

    let scopes = s.debug_select_frame(session, "inner".into()).await.unwrap();
    assert_eq!(scopes.len(), 1);
    assert_eq!(scopes[0].kind, DebugScopeKind::Local);
    let outer = s.debug_select_frame(session, "outer".into()).await.unwrap();
    assert_eq!(outer[0].kind, DebugScopeKind::Global);
    assert_eq!(
        s.debug_select_frame(session, "nope".into())
            .await
            .unwrap_err()
            .kind,
        IpcErrorKind::NotFound
    );

    let local = s
        .debug_variables(session, scopes[0].variables_ref.clone(), 0, 100)
        .await
        .unwrap();
    assert_eq!(local.total, 2);
    assert_eq!(local.variables[0].name, "obj");

    // Lazy and cycle safe: each expansion is one request and one level.
    let mut reference = "obj".to_owned();
    for _ in 0..3 {
        let page = s.debug_variables(session, reference, 0, 100).await.unwrap();
        assert_eq!(page.total, 2);
        reference = page.variables[1].variables_ref.clone().unwrap();
    }

    let first = s
        .debug_variables(session, "big".into(), 0, 100_000)
        .await
        .unwrap();
    assert_eq!(first.variables.len(), 100, "a page is at most 100");
    assert_eq!(first.total, 250);
    let tail = s
        .debug_variables(session, "big".into(), 200, 100)
        .await
        .unwrap();
    assert_eq!(tail.variables.len(), 50);
    assert_eq!(tail.variables[0].name, "200");
    let past = s
        .debug_variables(session, "big".into(), 900, 100)
        .await
        .unwrap();
    assert!(past.variables.is_empty());

    assert_eq!(
        s.debug_variables(session, "stale".into(), 0, 10)
            .await
            .unwrap_err()
            .kind,
        IpcErrorKind::Io,
        "a reference the debugger does not know is an error"
    );
    assert_eq!(
        s.debug_variables(99, "big".into(), 0, 10)
            .await
            .unwrap_err()
            .kind,
        IpcErrorKind::NotFound
    );

    s.stop_debug(session).await.unwrap();
    let report = s.close_project().await.unwrap();
    assert!(report.still_running.is_empty(), "{report:?}");
}

#[tokio::test]
async fn evaluate_and_watches_report_errors_as_text() {
    if !node_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (s, events, session) = open_inspected(dir.path()).await;

    let ok = s
        .debug_evaluate(session, "inner".into(), "42".into())
        .await
        .unwrap();
    assert_eq!(value(&ok).value, "42");
    let thrown = s
        .debug_evaluate(session, "inner".into(), "throw boom".into())
        .await
        .unwrap();
    assert_eq!(
        error(&thrown),
        "boom",
        "a thrown error is a result, not an IPC error"
    );

    assert!(s.watches().await.unwrap().is_empty());
    assert_eq!(
        s.add_watch("   ".into()).await.unwrap_err().kind,
        IpcErrorKind::InvalidArgument
    );
    let list = s.add_watch("7".into()).await.unwrap();
    assert_eq!(value(list[0].result.as_ref().unwrap()).value, "7");
    let list = s.add_watch("throw bad".into()).await.unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(error(list[1].result.as_ref().unwrap()), "bad");
    assert_eq!(
        s.remove_watch(5).await.unwrap_err().kind,
        IpcErrorKind::NotFound
    );
    let list = s.remove_watch(0).await.unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].expression, "throw bad");

    // A resumed program cannot be inspected; the watches keep their last values.
    s.debug_resume(session).await.unwrap();
    wait_for(
        &events,
        session,
        &[
            "started",
            "paused(entry,2)",
            "resumed",
            "ended(stopped=false)",
        ],
    )
    .await;
    assert_eq!(
        s.debug_evaluate(session, "inner".into(), "1".into())
            .await
            .unwrap_err()
            .kind,
        IpcErrorKind::Conflict,
        "the session is over"
    );
    let list = s.watches().await.unwrap();
    assert_eq!(error(list[0].result.as_ref().unwrap()), "bad");

    let report = s.close_project().await.unwrap();
    assert!(report.still_running.is_empty(), "{report:?}");
}

/// The last `Paused` event of a session.
fn last_pause(events: &Events, session: u32) -> (Vec<DebugFrame>, Vec<ferrule_ipc::DebugWatch>) {
    events
        .debug(session)
        .into_iter()
        .rev()
        .find_map(|d| match d.event {
            DebugEventKind::Paused {
                frames, watches, ..
            } => Some((frames, watches)),
            _ => None,
        })
        .expect("a pause")
}

const INSPECTED: &str = "function make(n) {\n\
  const counter = n * 2;\n\
  return function inner(x) {\n\
    const local = { a: 1, nested: { deep: \"yes\" }, list: [10, 20, 30] };\n\
    const cyc = { name: \"cyc\" };\n\
    cyc.self = cyc;\n\
    const big = Array.from({ length: 250 }, (_, i) => i);\n\
    debugger;\n\
    return local.a + counter + x + big.length;\n\
  };\n\
}\n\
make(3)(4);\n\
console.log(\"done\");\n";

fn find<'a>(variables: &'a [DebugVariable], name: &str) -> &'a DebugVariable {
    variables
        .iter()
        .find(|v| v.name == name)
        .unwrap_or_else(|| panic!("no variable {name} in {variables:?}"))
}

#[tokio::test]
async fn real_node_variables_expand_lazily_and_evaluate_uses_the_chosen_frame() {
    if !node_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (s, events) = open_real(dir.path(), INSPECTED).await;
    s.trust_project().await.unwrap();
    let (session, run) = match s.start_debug(config(&[], &[]), SIZE).await.unwrap() {
        StartDebug::Started { session, run } => (session, run.id),
        other => panic!("expected a started session, got {other:?}"),
    };
    wait_for(&events, session, &["started", "paused(entry,11)"]).await;

    // A watch added at the first line fails there (`counter` is not in
    // scope) and is evaluated again by Rust at the next stop.
    let list = s.add_watch("counter".into()).await.unwrap();
    assert!(error(list[0].result.as_ref().unwrap()).contains("ReferenceError"));
    let list = s.add_watch("nope.x".into()).await.unwrap();
    assert!(error(list[1].result.as_ref().unwrap()).contains("ReferenceError"));

    s.debug_resume(session).await.unwrap();
    wait_until(&events, session, "the debugger statement", |k| {
        k.last()
            .is_some_and(|l| l.starts_with("paused(breakpoint,"))
    })
    .await;
    let (frames, watches) = last_pause(&events, session);
    assert_eq!(frames[0].name, "inner");
    assert_eq!(
        value(watches[0].result.as_ref().unwrap()).value,
        "6",
        "{watches:?}"
    );
    assert!(error(watches[1].result.as_ref().unwrap()).contains("ReferenceError"));

    // Scopes: names and handles only; the contents are fetched on demand.
    let scopes: Vec<DebugScope> = s
        .debug_select_frame(session, frames[0].id.clone())
        .await
        .unwrap();
    let local = scopes
        .iter()
        .find(|s| s.kind == DebugScopeKind::Local)
        .unwrap();
    let closure = scopes
        .iter()
        .find(|s| s.kind == DebugScopeKind::Closure)
        .unwrap();
    assert!(scopes.iter().any(|s| s.kind == DebugScopeKind::Global));

    let page = s
        .debug_variables(session, local.variables_ref.clone(), 0, 100)
        .await
        .unwrap();
    assert_eq!(find(&page.variables, "x").value, "4");
    assert_eq!(
        find(&page.variables, "x").evaluate_name.as_deref(),
        Some("x")
    );
    let object = find(&page.variables, "local");
    assert!(object.value.starts_with("{a: 1"), "{}", object.value);
    let object_ref = object.variables_ref.clone().expect("an object expands");
    assert!(find(&page.variables, "x").variables_ref.is_none());

    let inner = s
        .debug_variables(session, object_ref, 0, 100)
        .await
        .unwrap();
    assert_eq!(find(&inner.variables, "a").value, "1");
    let nested = find(&inner.variables, "nested")
        .variables_ref
        .clone()
        .unwrap();
    let deep = s.debug_variables(session, nested, 0, 100).await.unwrap();
    assert_eq!(find(&deep.variables, "deep").value, "\"yes\"");
    let list_ref = find(&inner.variables, "list")
        .variables_ref
        .clone()
        .unwrap();
    assert_eq!(find(&inner.variables, "list").value, "Array(3)");
    let list = s.debug_variables(session, list_ref, 0, 100).await.unwrap();
    assert_eq!(
        list.variables
            .iter()
            .map(|v| v.value.as_str())
            .take(3)
            .collect::<Vec<_>>(),
        ["10", "20", "30"]
    );

    // A cycle is only as deep as it is expanded.
    let cyc = find(&page.variables, "cyc").variables_ref.clone().unwrap();
    let mut reference = cyc;
    for _ in 0..3 {
        let children = s.debug_variables(session, reference, 0, 100).await.unwrap();
        assert_eq!(find(&children.variables, "name").value, "\"cyc\"");
        reference = find(&children.variables, "self")
            .variables_ref
            .clone()
            .unwrap();
    }

    // 250 elements: pages of 100, the tail has the rest and `length`.
    let big = find(&page.variables, "big").variables_ref.clone().unwrap();
    let first = s
        .debug_variables(session, big.clone(), 0, 100_000)
        .await
        .unwrap();
    assert_eq!(first.variables.len(), 100);
    assert!(first.total >= 250);
    assert_eq!(first.variables[99].name, "99");
    let tail = s.debug_variables(session, big, 200, 100).await.unwrap();
    assert_eq!(tail.variables[0].value, "200");

    // The closure scope holds `counter`.
    let closed = s
        .debug_variables(session, closure.variables_ref.clone(), 0, 100)
        .await
        .unwrap();
    assert_eq!(find(&closed.variables, "counter").value, "6");

    // Evaluate in the chosen frame: `counter` exists in `inner`, not in the caller.
    let here = s
        .debug_evaluate(session, frames[0].id.clone(), "typeof counter".into())
        .await
        .unwrap();
    assert_eq!(value(&here).value, "\"number\"");
    let sum = s
        .debug_evaluate(
            session,
            frames[0].id.clone(),
            "local.a + counter + x".into(),
        )
        .await
        .unwrap();
    assert_eq!(value(&sum).value, "11");
    let caller = frames.get(1).expect("a caller frame");
    s.debug_select_frame(session, caller.id.clone())
        .await
        .unwrap();
    let there = s
        .debug_evaluate(session, caller.id.clone(), "typeof counter".into())
        .await
        .unwrap();
    assert_eq!(value(&there).value, "\"undefined\"");
    let object = s
        .debug_evaluate(session, frames[0].id.clone(), "({ k: [1, 2] })".into())
        .await
        .unwrap();
    let expandable = value(&object)
        .variables_ref
        .clone()
        .expect("an object result expands");
    let kids = s
        .debug_variables(session, expandable, 0, 100)
        .await
        .unwrap();
    assert_eq!(find(&kids.variables, "k").value, "Array(2)");

    // A throwing expression and a throwing watch: text, not an IPC error.
    let thrown = s
        .debug_evaluate(
            session,
            frames[0].id.clone(),
            "(() => { throw new Error('boom'); })()".into(),
        )
        .await
        .unwrap();
    assert!(error(&thrown).contains("boom"), "{thrown:?}");
    let list = s.watches().await.unwrap();
    assert!(error(list[1].result.as_ref().unwrap()).contains("ReferenceError"));

    // Resuming ends the stop: its handles are no longer served.
    s.debug_resume(session).await.unwrap();
    wait_until(&events, session, "the end", |k| {
        k.last().is_some_and(|l| l == "ended(stopped=false)")
    })
    .await;
    assert_eq!(
        s.debug_variables(session, local.variables_ref.clone(), 0, 10)
            .await
            .unwrap_err()
            .kind,
        IpcErrorKind::Conflict,
        "an ended session serves nothing"
    );
    wait_output(&events, run, "done").await;
    let report = s.close_project().await.unwrap();
    assert!(report.still_running.is_empty(), "{report:?}");
    crate::cleanup::remove_project_dir(&dir.path().join("p"), &report.still_running);
}

// ---- Breakpoints (M5b-6) ------------------------------------------------------

impl Events {
    /// The lists the project's own stream (session 0) sent, in order.
    fn breakpoint_lists(&self) -> Vec<Vec<BreakpointInfo>> {
        self.debug(0)
            .into_iter()
            .filter_map(|d| match d.event {
                DebugEventKind::BreakpointsChanged { breakpoints } => Some(breakpoints),
                _ => None,
            })
            .collect()
    }
}

fn caret(pos: u32) -> EditorSelection {
    EditorSelection {
        ranges: vec![SelectionRange {
            anchor: pos,
            head: pos,
        }],
        main: 0,
    }
}

fn typing(at: u32, text: &str) -> ChangeTransaction {
    let len = u32::try_from(text.encode_utf16().count()).unwrap();
    ChangeTransaction {
        edits: vec![TextEdit {
            from: at,
            to: at,
            insert: text.into(),
        }],
        kind: EditKind::Typing,
        selection_before: caret(at),
        selection_after: caret(at + len),
    }
}

/// Waits until the project's breakpoints satisfy `ok`.
async fn wait_breakpoints(
    s: &Session,
    what: &str,
    ok: impl Fn(&[BreakpointInfo]) -> bool,
) -> Vec<BreakpointInfo> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let now = s.breakpoints().await.unwrap();
        if ok(&now) {
            return now;
        }
        assert!(
            Instant::now() < deadline,
            "waiting for {what}; the breakpoints are {now:?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn lines(all: &[BreakpointInfo]) -> Vec<u32> {
    all.iter().map(|b| b.line).collect()
}

const FOUR_LINES: &str = "const a = 1;\nconst b = 2;\nconst c = 3;\nconsole.log(a + b + c);\n";

#[tokio::test]
async fn breakpoints_work_without_a_session_and_survive_a_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let (s, events) = open_with(dir.path(), Arc::new(FakeRunBackend), None, FOUR_LINES).await;

    assert!(s.breakpoints().await.unwrap().is_empty());
    let added = s
        .toggle_breakpoint("main.js".into(), 2)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (added.path.as_str(), added.line, added.enabled),
        ("main.js", 2, true)
    );
    assert!(
        matches!(added.status, BreakpointStatus::Unverified { .. }),
        "no session, so nothing is verified"
    );
    let edited = s
        .update_breakpoint(
            added.id,
            Some("a > 0".into()),
            Some("c is {c}".into()),
            true,
        )
        .await
        .unwrap();
    assert_eq!(edited.condition.as_deref(), Some("a > 0"));
    assert_eq!(edited.log_message.as_deref(), Some("c is {c}"));
    let other = s
        .toggle_breakpoint("main.js".into(), 0)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        lines(&s.breakpoints().await.unwrap()),
        [0, 2],
        "sorted by line"
    );

    // Every change was announced on the project's own stream, in order.
    let lists = events.breakpoint_lists();
    assert_eq!(lists.len(), 3, "{lists:?}");
    assert_eq!(lists[2].len(), 2);
    let seqs: Vec<u32> = events.debug(0).iter().map(|d| d.seq).collect();
    assert_eq!(seqs, [1, 2, 3]);

    // They are in Ferrule's data folder, not in the project.
    let projects = dir.path().join("data/projects");
    let stored: Vec<_> = fs::read_dir(&projects)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .ends_with(".breakpoints.json")
        })
        .collect();
    assert_eq!(stored.len(), 1, "one file per project");
    assert!(
        fs::read_dir(dir.path().join("p")).unwrap().all(|e| !e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .contains("breakpoint")),
        "nothing is written into the project"
    );

    s.close_project().await.unwrap();
    s.open_project(dir.path().join("p").to_string_lossy().into_owned())
        .await
        .unwrap();
    let again = s.breakpoints().await.unwrap();
    assert_eq!(lines(&again), [0, 2]);
    assert_eq!(again[1].condition.as_deref(), Some("a > 0"));
    assert_eq!(again[1].id, added.id, "ids are stable across sessions");

    s.remove_breakpoint(other.id).await.unwrap();
    assert_eq!(
        s.remove_breakpoint(other.id).await.unwrap_err().kind,
        IpcErrorKind::NotFound
    );
    assert!(
        s.toggle_breakpoint("main.js".into(), 2)
            .await
            .unwrap()
            .is_none()
    );
    assert!(s.breakpoints().await.unwrap().is_empty());
    s.toggle_breakpoint("gone.js".into(), 5).await.unwrap();
    s.remove_all_breakpoints().await.unwrap();
    assert!(s.breakpoints().await.unwrap().is_empty());
}

#[tokio::test]
async fn breakpoints_follow_typing_enter_undo_and_redo() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _events) = open_with(dir.path(), Arc::new(FakeRunBackend), None, FOUR_LINES).await;
    let doc = s.open_document("main.js".into()).await.unwrap();
    s.toggle_breakpoint("main.js".into(), 2).await.unwrap();
    let at = |s: &Arc<Session>| {
        let s = s.clone();
        async move { lines(&s.breakpoints().await.unwrap()) }
    };

    // A line inserted above (Enter at the start of the file).
    let status = s
        .apply_changes(doc.doc_id, 0, vec![typing(0, "\n")])
        .await
        .unwrap();
    assert_eq!(at(&s).await, [3]);
    // Typing in the breakpoint's own line keeps it.
    let l: Vec<&str> = FOUR_LINES.lines().collect();
    let end_of_line_3 = 1 + l[0].len() + 1 + l[1].len() + 1 + l[2].len();
    let status = s
        .apply_changes(
            doc.doc_id,
            status.version,
            vec![typing(u32::try_from(end_of_line_3).unwrap(), "x")],
        )
        .await
        .unwrap();
    assert_eq!(at(&s).await, [3]);
    // Enter at the end of a line above pushes it down by one.
    let end_of_line_1 = u32::try_from(1 + l[0].len()).unwrap();
    let status = s
        .apply_changes(
            doc.doc_id,
            status.version,
            vec![typing(end_of_line_1, "\n")],
        )
        .await
        .unwrap();
    assert_eq!(at(&s).await, [4]);

    // Undo and redo move it back and forth (the typing path users hit).
    let undo = s.undo(doc.doc_id, status.version).await.unwrap().unwrap();
    assert_eq!(at(&s).await, [3], "undo of the Enter");
    let redo = s
        .redo(doc.doc_id, undo.status.version)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(at(&s).await, [4], "redo of the Enter");
    assert!(redo.status.dirty);

    // Deleting the line removes the breakpoint.
    let current = s.open_document("main.js".into()).await.unwrap().text;
    let start = current
        .find("const c = 3;x\n")
        .unwrap_or_else(|| panic!("text is {current:?}"));
    let del = ChangeTransaction {
        edits: vec![TextEdit {
            from: u32::try_from(start).unwrap(),
            to: u32::try_from(start + "const c = 3;x\n".len()).unwrap(),
            insert: String::new(),
        }],
        kind: EditKind::Deleting,
        selection_before: caret(0),
        selection_after: caret(0),
    };
    s.apply_changes(doc.doc_id, redo.status.version, vec![del])
        .await
        .unwrap();
    assert!(
        at(&s).await.is_empty(),
        "the line is gone, so is its breakpoint"
    );
}

#[tokio::test]
async fn a_running_session_gets_breakpoints_and_follows_edits() {
    if !node_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (s, events) = open(dir.path(), true).await;
    s.trust_project().await.unwrap();
    let before = s
        .toggle_breakpoint("main.js".into(), 4)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(before.status, BreakpointStatus::Unverified { .. }));

    let session = started(&s, config(&[], &[])).await;
    wait_for(&events, session, &["started", "paused(entry,0)"]).await;
    // Given to the debugger when it attached, and verified.
    wait_breakpoints(&s, "the stored breakpoint verified", |b| {
        b[0].status == BreakpointStatus::Verified { line: 4 }
    })
    .await;
    // One set while the session runs.
    s.toggle_breakpoint("main.js".into(), 7).await.unwrap();
    wait_breakpoints(&s, "the new one verified", |b| {
        b.len() == 2 && b[1].status == BreakpointStatus::Verified { line: 7 }
    })
    .await;
    // An edit above moves both, and the debugger is given the new lines.
    let doc = s.open_document("main.js".into()).await.unwrap();
    s.apply_changes(doc.doc_id, 0, vec![typing(0, "\n")])
        .await
        .unwrap();
    wait_breakpoints(&s, "both moved down and verified again", |b| {
        b.len() == 2
            && b[0].status == BreakpointStatus::Verified { line: 5 }
            && b[1].status == BreakpointStatus::Verified { line: 8 }
    })
    .await;

    // Without a session nothing is verified.
    s.stop_debug(session).await.unwrap();
    wait_breakpoints(&s, "states back to no session", |b| {
        b.iter()
            .all(|b| matches!(b.status, BreakpointStatus::Unverified { .. }))
    })
    .await;
    s.close_project().await.unwrap();
}

/// What a TypeScript program under the debugger needs: the fixture's
/// sources, and a `main.js` that loads its compiled file a little after the
/// debugger attached (so its breakpoints are Unverified until then).
const LAZY_MAIN: &str = "console.log('main ready');\n\
setTimeout(() => require('./dist/app.js'), 700);\n";

fn copy_fixture(project: &Path) {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/debug-app");
    for file in ["src/app.ts", "dist/app.js", "dist/app.js.map"] {
        let to = project.join(file);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(fixture.join(file), to).unwrap();
    }
}

#[tokio::test]
async fn real_node_a_ts_breakpoint_hits_with_a_condition_and_a_log_point_prints() {
    if !node_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (s, events) = open_real(dir.path(), LAZY_MAIN).await;
    copy_fixture(&dir.path().join("p"));

    // `sum += item.price` (line 9) stops only for the book: 12 > 5. The log
    // point on `return sum;` (line 12) prints and never stops.
    let hit = s
        .toggle_breakpoint("src/app.ts".into(), 9)
        .await
        .unwrap()
        .unwrap();
    s.update_breakpoint(hit.id, Some("item.price > 5".into()), None, true)
        .await
        .unwrap();
    let log = s
        .toggle_breakpoint("src/app.ts".into(), 12)
        .await
        .unwrap()
        .unwrap();
    s.update_breakpoint(log.id, None, Some("sum is {sum}".into()), true)
        .await
        .unwrap();

    s.trust_project().await.unwrap();
    let (session, run) = match s.start_debug(config(&[], &[]), SIZE).await.unwrap() {
        StartDebug::Started { session, run } => (session, run.id),
        other => panic!("expected a started session, got {other:?}"),
    };
    wait_for(&events, session, &["started", "paused(entry,0)"]).await;

    // The script is not loaded yet: set, but not verified, and says why.
    let waiting = wait_breakpoints(&s, "breakpoints waiting for their script", |b| {
        b.iter().all(|b| {
            matches!(&b.status, BreakpointStatus::Unverified { reason }
                if reason.contains("not loaded yet"))
        })
    })
    .await;
    assert_eq!(lines(&waiting), [9, 12]);

    // The program loads dist/app.js (whose code runs right away, so the
    // breakpoints must already be set when it does).
    s.debug_resume(session).await.unwrap();
    wait_until(&events, session, "the breakpoint to hit", |k| {
        k.iter().any(|k| k.starts_with("paused(breakpoint,"))
    })
    .await;
    // The stop and the breakpoints' new state come from different tasks, so
    // the state may follow the stop by a moment: wait for it.
    let verified = wait_breakpoints(&s, "both breakpoints verified", |b| {
        b.iter()
            .all(|b| matches!(b.status, BreakpointStatus::Verified { .. }))
    })
    .await;
    assert_eq!(
        verified
            .iter()
            .map(|b| b.status.clone())
            .collect::<Vec<_>>(),
        [
            BreakpointStatus::Verified { line: 9 },
            BreakpointStatus::Verified { line: 12 }
        ],
        "resolved through the source map, in the original file's lines"
    );
    let pauses: Vec<String> = events
        .kinds(session)
        .into_iter()
        .filter(|k| k.starts_with("paused(breakpoint,"))
        .collect();
    assert_eq!(
        pauses,
        ["paused(breakpoint,9)"],
        "only the book (12 > 5) stopped, at its original line"
    );
    // The stop and the call stack are in the original file: the generated
    // line was 4 (B-T24). The caller is main.js, which has no map.
    let frames: Vec<(String, u32)> = events
        .debug(session)
        .into_iter()
        .rev()
        .find_map(|e| match e.event {
            DebugEventKind::Paused { frames, .. } => Some(
                frames
                    .into_iter()
                    .map(|f| (f.location.path_or_script, f.location.line))
                    .collect(),
            ),
            _ => None,
        })
        .unwrap();
    assert_eq!(frames[0], ("src/app.ts".to_owned(), 9), "{frames:?}");
    assert_eq!(
        frames[1],
        ("src/app.ts".to_owned(), 20),
        "the call of total(cart): {frames:?}"
    );
    assert!(
        frames
            .iter()
            .any(|(path, line)| path == "main.js" && *line == 1),
        "a frame with no map keeps its position: {frames:?}"
    );

    assert!(
        !events.output(run).contains("sum is"),
        "the log point has not run yet:\n{}",
        events.output(run)
    );

    s.debug_resume(session).await.unwrap();
    wait_output(&events, run, "sum is 14").await;
    wait_for_end(&events, session).await;
    let stops = events
        .kinds(session)
        .iter()
        .filter(|k| k.starts_with("paused(breakpoint,"))
        .count();
    assert_eq!(stops, 1, "the log point never stopped the program");
    wait_output(&events, run, "total 14").await;
    wait_breakpoints(&s, "back to no session", |b| {
        b.iter()
            .all(|b| matches!(b.status, BreakpointStatus::Unverified { .. }))
    })
    .await;

    let report = s.close_project().await.unwrap();
    assert!(report.still_running.is_empty(), "{report:?}");
    crate::cleanup::remove_project_dir(&dir.path().join("p"), &report.still_running);
}

async fn wait_for_end(events: &Events, session: u32) {
    wait_until(events, session, "the session to end", |k| {
        k.last().is_some_and(|l| l.starts_with("ended("))
    })
    .await;
}

#[tokio::test]
async fn real_node_a_js_breakpoint_by_url_is_verified_when_its_script_loads() {
    if !node_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (s, events) = open_real(dir.path(), LAZY_MAIN).await;
    copy_fixture(&dir.path().join("p"));
    // The compiled file itself, no map involved: line 4 is `sum += item.price`.
    s.toggle_breakpoint("dist/app.js".into(), 4).await.unwrap();
    s.trust_project().await.unwrap();
    let session = started(&s, config(&[], &[])).await;
    wait_for(&events, session, &["started", "paused(entry,0)"]).await;
    wait_breakpoints(&s, "waiting for the script", |b| {
        matches!(&b[0].status, BreakpointStatus::Unverified { reason } if reason.contains("not loaded yet"))
    })
    .await;
    s.debug_resume(session).await.unwrap();
    wait_breakpoints(&s, "verified once the script loaded", |b| {
        b[0].status == BreakpointStatus::Verified { line: 4 }
    })
    .await;
    wait_until(&events, session, "the hit", |k| {
        k.iter().any(|k| k == "paused(breakpoint,9)")
    })
    .await;
    s.stop_debug(session).await.unwrap();
    let report = s.close_project().await.unwrap();
    assert!(report.still_running.is_empty(), "{report:?}");
    crate::cleanup::remove_project_dir(&dir.path().join("p"), &report.still_running);
}

// ---- Every edit path moves breakpoints (B-T17) ------------------------------

const SIX_LINES: &str = "const a = 1;\nconst b = 2;\nconst c = 3;\nconst d = 4;\nconst e = 5;\nconsole.log(a, b, c, d, e);\n";

/// UTF-16 offset of the start of `line` (the text is ASCII).
fn line_start(text: &str, line: usize) -> u32 {
    let offset: usize = text.split('\n').take(line).map(|l| l.len() + 1).sum();
    u32::try_from(offset).unwrap()
}

/// A transaction from `(from, to, insert)` edits, as the view sends them.
fn edit_tx(edits: &[(u32, u32, &str)]) -> ChangeTransaction {
    ChangeTransaction {
        edits: edits
            .iter()
            .map(|(from, to, insert)| TextEdit {
                from: *from,
                to: *to,
                insert: (*insert).to_owned(),
            })
            .collect(),
        kind: EditKind::Other,
        selection_before: caret(0),
        selection_after: caret(0),
    }
}

/// An open `main.js` with `text` and breakpoints on `lines`.
async fn open_with_breakpoints(
    dir: &Path,
    text: &str,
    lines: &[u32],
) -> (Arc<Session>, ferrule_ipc::OpenedDocument) {
    let (s, _events) = open_with(dir, Arc::new(FakeRunBackend), None, text).await;
    let doc = s.open_document("main.js".into()).await.unwrap();
    for line in lines {
        s.toggle_breakpoint("main.js".into(), *line).await.unwrap();
    }
    (s, doc)
}

async fn breakpoint_lines(s: &Session) -> Vec<u32> {
    lines(&s.breakpoints().await.unwrap())
}

#[tokio::test]
async fn enter_in_the_core_moves_breakpoints_below_the_caret() {
    let dir = tempfile::tempdir().unwrap();
    let (s, doc) = open_with_breakpoints(dir.path(), SIX_LINES, &[1, 3]).await;
    // Enter at the end of line 0 (a line is added below it).
    let end_of_0 = line_start(SIX_LINES, 0) + 12;
    let update = s.new_line(doc.doc_id, 0, caret(end_of_0)).await.unwrap();
    assert_eq!(
        breakpoint_lines(&s).await,
        [2, 4],
        "both are below the new line"
    );
    // Enter at the end of a breakpoint's own line keeps it, moves the one below.
    let end_of_2 = end_of_0 + 1 + 13 + 12;
    let update = s
        .new_line(doc.doc_id, update.status.version, caret(end_of_2))
        .await
        .unwrap();
    assert_eq!(breakpoint_lines(&s).await, [2, 5]);
    // Enter at the start of the breakpoint's line pushes the line, and it, down.
    let start_of_2 = line_start(SIX_LINES, 1) + 1;
    s.new_line(doc.doc_id, update.status.version, caret(start_of_2 + 1))
        .await
        .unwrap();
    assert_eq!(breakpoint_lines(&s).await.len(), 2);
}

#[tokio::test]
async fn a_multi_line_paste_above_moves_breakpoints_by_its_lines() {
    let dir = tempfile::tempdir().unwrap();
    let (s, doc) = open_with_breakpoints(dir.path(), SIX_LINES, &[3]).await;
    let at = line_start(SIX_LINES, 1);
    s.apply_changes(doc.doc_id, 0, vec![edit_tx(&[(at, at, "x\ny\nz\n")])])
        .await
        .unwrap();
    assert_eq!(breakpoint_lines(&s).await, [6]);
}

#[tokio::test]
async fn deleting_lines_moves_or_removes_breakpoints() {
    let dir = tempfile::tempdir().unwrap();
    let (s, doc) = open_with_breakpoints(dir.path(), SIX_LINES, &[1, 3, 4]).await;
    // Delete line 0 whole: everything moves up.
    let (from, to) = (line_start(SIX_LINES, 0), line_start(SIX_LINES, 1));
    let status = s
        .apply_changes(doc.doc_id, 0, vec![edit_tx(&[(from, to, "")])])
        .await
        .unwrap();
    assert_eq!(breakpoint_lines(&s).await, [0, 2, 3]);
    // Delete the line that has a breakpoint (line 2 now): that one goes.
    let text = s.open_document("main.js".into()).await.unwrap().text;
    let (from, to) = (line_start(&text, 2), line_start(&text, 3));
    s.apply_changes(doc.doc_id, status.version, vec![edit_tx(&[(from, to, "")])])
        .await
        .unwrap();
    assert_eq!(breakpoint_lines(&s).await, [0, 2]);
}

#[tokio::test]
async fn duplicating_a_line_above_moves_breakpoints_and_moving_one_keeps_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    let (s, doc) = open_with_breakpoints(dir.path(), SIX_LINES, &[4]).await;
    // Duplicate line 1 (a copy goes below it).
    let at = line_start(SIX_LINES, 2);
    let status = s
        .apply_changes(doc.doc_id, 0, vec![edit_tx(&[(at, at, "const b = 2;\n")])])
        .await
        .unwrap();
    assert_eq!(breakpoint_lines(&s).await, [5]);
    // Move line 0 below line 1: one edit that swaps the two lines.
    let text = s.open_document("main.js".into()).await.unwrap().text;
    let (from, to) = (line_start(&text, 0), line_start(&text, 2));
    s.apply_changes(
        doc.doc_id,
        status.version,
        vec![edit_tx(&[(from, to, "const b = 2;\nconst a = 1;\n")])],
    )
    .await
    .unwrap();
    assert_eq!(breakpoint_lines(&s).await, [5], "lines below a swap stay");
}

#[tokio::test]
async fn several_carets_in_one_transaction_move_breakpoints_once_each() {
    let dir = tempfile::tempdir().unwrap();
    let (s, doc) = open_with_breakpoints(dir.path(), SIX_LINES, &[3, 5]).await;
    // Enter at the end of lines 0 and 1 in one transaction.
    let (a, b) = (line_start(SIX_LINES, 0) + 12, line_start(SIX_LINES, 1) + 12);
    s.apply_changes(doc.doc_id, 0, vec![edit_tx(&[(a, a, "\n"), (b, b, "\n")])])
        .await
        .unwrap();
    assert_eq!(breakpoint_lines(&s).await, [5, 7]);
}

#[tokio::test]
async fn a_format_style_edit_that_splits_a_line_moves_breakpoints_below() {
    let dir = tempfile::tempdir().unwrap();
    let text = "const a = 1; const b = 2;\nconst c = 3;\nconst d = 4;\n";
    let (s, doc) = open_with_breakpoints(dir.path(), text, &[0, 2]).await;
    // A formatter replaces the space between the statements by a line break.
    s.apply_changes(doc.doc_id, 0, vec![edit_tx(&[(12, 13, "\n")])])
        .await
        .unwrap();
    assert_eq!(breakpoint_lines(&s).await, [0, 3]);
}

#[tokio::test]
async fn replace_all_in_an_open_document_moves_breakpoints() {
    let dir = tempfile::tempdir().unwrap();
    let (s, doc) = open_with_breakpoints(dir.path(), SIX_LINES, &[4]).await;
    // Replace in Files hands the edits of an open document to the view,
    // which applies them as one transaction.
    let search = ferrule_ipc::TextSearch {
        pattern: "const a".into(),
        regex: false,
        case_sensitive: true,
        whole_word: false,
        replacement: None,
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    let replaced = loop {
        match s
            .replace_in_files(search.clone(), "let z = 0;\nlet y = 0;\nconst a".into())
            .await
        {
            Ok(done) => break done,
            Err(err) if err.kind == IpcErrorKind::Conflict && Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(err) => panic!("replace in files failed: {err:?}"),
        }
    };
    let replace = &replaced.open_documents[0];
    assert_eq!(replace.doc_id, doc.doc_id);
    let edits: Vec<(u32, u32, &str)> = replace
        .edits
        .iter()
        .map(|e| (e.from, e.to, e.insert.as_str()))
        .collect();
    s.apply_changes(doc.doc_id, replace.version, vec![edit_tx(&edits)])
        .await
        .unwrap();
    assert_eq!(breakpoint_lines(&s).await, [6]);
}

#[tokio::test]
async fn saving_with_editorconfig_edits_keeps_breakpoints_on_their_lines() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _events) = open_with(
        dir.path(),
        Arc::new(FakeRunBackend),
        None,
        "const a = 1;   \nconst b = 2;\nconst c = 3;",
    )
    .await;
    fs::write(
        dir.path().join("p/.editorconfig"),
        "root = true\n[*]\ntrim_trailing_whitespace = true\ninsert_final_newline = true\n",
    )
    .unwrap();
    let doc = s.open_document("main.js".into()).await.unwrap();
    for line in [0, 2] {
        s.toggle_breakpoint("main.js".into(), line).await.unwrap();
    }
    let saved = s.save_document(doc.doc_id).await.unwrap();
    assert!(
        !saved.updates.is_empty(),
        "the editorconfig edits were applied"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("p/main.js")).unwrap(),
        "const a = 1;\nconst b = 2;\nconst c = 3;\n"
    );
    assert_eq!(breakpoint_lines(&s).await, [0, 2]);
}

#[tokio::test]
async fn reloading_from_disk_keeps_breakpoints_on_their_lines() {
    let dir = tempfile::tempdir().unwrap();
    let (s, doc) = open_with_breakpoints(dir.path(), SIX_LINES, &[3]).await;
    // A Git checkout puts two lines at the top of the file.
    fs::write(
        dir.path().join("p/main.js"),
        format!("// one\n// two\n{SIX_LINES}"),
    )
    .unwrap();
    s.reload_document(doc.doc_id, 0).await.unwrap();
    assert_eq!(
        breakpoint_lines(&s).await,
        [3],
        "an external change does not move breakpoints (ARCHITECTURE 4.10.5)"
    );
}

#[tokio::test]
async fn a_session_is_given_the_moved_breakpoint_after_enter() {
    if !node_available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (s, events) = open(dir.path(), true).await;
    s.trust_project().await.unwrap();
    s.toggle_breakpoint("main.js".into(), 4).await.unwrap();
    let session = started(&s, config(&[], &[])).await;
    wait_for(&events, session, &["started", "paused(entry,0)"]).await;
    wait_breakpoints(&s, "verified", |b| {
        b[0].status == BreakpointStatus::Verified { line: 4 }
    })
    .await;
    let doc = s.open_document("main.js".into()).await.unwrap();
    s.new_line(doc.doc_id, 0, caret(0)).await.unwrap();
    wait_breakpoints(&s, "moved and verified again", |b| {
        b[0].status == BreakpointStatus::Verified { line: 5 }
    })
    .await;
    s.stop_debug(session).await.unwrap();
}

/// Runs Replace in Files, waiting out the index that is still being built.
async fn replace_when_indexed(
    s: &Session,
    pattern: &str,
    replacement: &str,
) -> ferrule_ipc::ReplaceResult {
    let search = ferrule_ipc::TextSearch {
        pattern: pattern.into(),
        regex: false,
        case_sensitive: true,
        whole_word: false,
        replacement: None,
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        match s.replace_in_files(search.clone(), replacement.into()).await {
            Ok(done) => return done,
            Err(err) if err.kind == IpcErrorKind::Conflict && Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(err) => panic!("replace in files failed: {err:?}"),
        }
    }
}

#[tokio::test]
async fn replace_in_files_on_a_closed_crlf_file_moves_breakpoints_and_keeps_the_line_endings() {
    let dir = tempfile::tempdir().unwrap();
    let crlf = SIX_LINES.replace('\n', "\r\n");
    let (s, _events) = open_with(dir.path(), Arc::new(FakeRunBackend), None, &crlf).await;
    s.toggle_breakpoint("main.js".into(), 4).await.unwrap();
    s.toggle_breakpoint("main.js".into(), 0).await.unwrap();
    let replaced = replace_when_indexed(&s, "const b", "let x = 0;\nlet y = 0;\nconst b").await;
    assert_eq!(replaced.files_written, 1);
    // The file keeps its CRLF endings and the new lines got them too.
    assert!(
        fs::read_to_string(dir.path().join("p/main.js"))
            .unwrap()
            .starts_with("const a = 1;\r\nlet x = 0;\r\nlet y = 0;\r\nconst b"),
    );
    // The same lines as for an LF file: two lines were added above line 4.
    assert_eq!(breakpoint_lines(&s).await, [0, 6]);
}

/// The debugger is given the moved breakpoint after Replace in Files on a
/// file that has no document: the store moves it, and only the push to the
/// session verifies it on its new line (a moved breakpoint is Unverified
/// until then).
#[tokio::test]
async fn replace_in_files_gives_a_running_session_the_moved_breakpoint() {
    let dir = tempfile::tempdir().unwrap();
    let connector = Arc::new(FakeConnector::new(program)) as Arc<dyn ferrule_core::DebugConnector>;
    let (s, events) = open_with(
        dir.path(),
        Arc::new(FakeRunBackend),
        Some(connector),
        SIX_LINES,
    )
    .await;
    s.trust_project().await.unwrap();
    s.toggle_breakpoint("main.js".into(), 4).await.unwrap();
    let session = started(&s, config(&[], &[])).await;
    wait_for(&events, session, &["started", "paused(entry,0)"]).await;
    wait_breakpoints(&s, "the breakpoint verified", |b| {
        b[0].status == BreakpointStatus::Verified { line: 4 }
    })
    .await;

    replace_when_indexed(&s, "const b", "let x = 0;\nlet y = 0;\nconst b").await;
    wait_breakpoints(&s, "the moved breakpoint verified by the session", |b| {
        b[0].line == 6 && b[0].status == BreakpointStatus::Verified { line: 6 }
    })
    .await;
    s.stop_debug(session).await.unwrap();
}

#[tokio::test]
async fn replace_in_files_on_a_closed_file_moves_its_stored_breakpoints() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _events) = open_with(dir.path(), Arc::new(FakeRunBackend), None, SIX_LINES).await;
    // Not opened: the file has no document, only stored breakpoints.
    s.toggle_breakpoint("main.js".into(), 4).await.unwrap();
    s.toggle_breakpoint("main.js".into(), 0).await.unwrap();
    let search = ferrule_ipc::TextSearch {
        pattern: "const b".into(),
        regex: false,
        case_sensitive: true,
        whole_word: false,
        replacement: None,
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    let replaced = loop {
        match s
            .replace_in_files(search.clone(), "let x = 0;\nlet y = 0;\nconst b".into())
            .await
        {
            Ok(done) => break done,
            Err(err) if err.kind == IpcErrorKind::Conflict && Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(err) => panic!("replace in files failed: {err:?}"),
        }
    };
    assert_eq!(replaced.files_written, 1);
    assert!(replaced.open_documents.is_empty());
    assert!(
        fs::read_to_string(dir.path().join("p/main.js"))
            .unwrap()
            .starts_with("const a = 1;\nlet x = 0;\nlet y = 0;\nconst b")
    );
    // Two lines were added above line 4; line 0 is above the replacement.
    assert_eq!(breakpoint_lines(&s).await, [0, 6]);
}
