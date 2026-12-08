//! Linux/X11 measurements. Everything is observed from outside the app:
//! window and pixels through X11, input through XTest, CPU and memory
//! through `/proc` for the whole process tree (app + WebKit processes).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask, ImageFormat, MapState, Window,
};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

use crate::Args;

/// Kernel clock ticks per second for `/proc/<pid>/stat` (USER_HZ, 100 on Linux).
const TICKS_PER_SEC: f64 = 100.0;
/// "Ready" = process-tree CPU below this share of one core for SETTLE_FOR.
const SETTLED_CPU_PERCENT: f64 = 5.0;
const SETTLE_FOR: Duration = Duration::from_secs(1);
const IDLE_SAMPLE: Duration = Duration::from_secs(10);
/// Pixels that must differ from every baseline frame to count as "typed".
const CHANGED_PIXELS: usize = 12;

// Window-relative layout of the Ferrule window (toolbar 37 px, tabs 30 px,
// sidebar 260 px). Used only to pick screen regions to watch.
const SIDEBAR: Rect = Rect {
    x: 10,
    y: 70,
    w: 230,
    h: 150,
};
const EDITOR_FIRST_LINE: Rect = Rect {
    x: 300,
    y: 68,
    w: 900,
    h: 24,
};
const CLICK_LINE_END: (i16, i16) = (1150, 80);
/// In `--only typing` runs: time for the language server to start and load
/// the project before typing (the same in every run, so runs compare).
const TYPING_WARMUP: Duration = Duration::from_secs(8);
/// Typing-path timings written by the app (`FERRULE_TYPING_TRACE`).
const TRACE_FILE: &str = "typing-trace.tsv";

#[derive(Debug, Clone, Copy)]
struct Rect {
    x: i16,
    y: i16,
    w: u16,
    h: u16,
}

struct X11 {
    conn: RustConnection,
    root: Window,
    net_wm_pid: u32,
    wm_protocols: u32,
    wm_delete: u32,
    key_x: u8,
    key_shift: u8,
    key_f9: u8,
    key_tab: u8,
    key_return: u8,
}

impl X11 {
    fn connect() -> anyhow::Result<Self> {
        let (conn, screen) =
            x11rb::connect(None).context("cannot connect to the X server (is DISPLAY set?)")?;
        let root = conn.setup().roots[screen].root;
        let atom = |name: &[u8]| -> anyhow::Result<u32> {
            Ok(conn.intern_atom(false, name)?.reply()?.atom)
        };
        let net_wm_pid = atom(b"_NET_WM_PID")?;
        let wm_protocols = atom(b"WM_PROTOCOLS")?;
        let wm_delete = atom(b"WM_DELETE_WINDOW")?;
        let setup = conn.setup();
        let (min, max) = (setup.min_keycode, setup.max_keycode);
        let mapping = conn.get_keyboard_mapping(min, max - min + 1)?.reply()?;
        let per = usize::from(mapping.keysyms_per_keycode);
        let keycode = |keysym: u32, name: &str| -> anyhow::Result<u8> {
            let index = mapping
                .keysyms
                .chunks(per.max(1))
                .position(|syms| syms.first() == Some(&keysym))
                .with_context(|| format!("no keycode for '{name}'"))?;
            Ok(min + u8::try_from(index)?)
        };
        let key_x = keycode(0x78, "x")?;
        let key_shift = keycode(0xffe1, "Shift_L")?;
        let key_f9 = keycode(0xffc6, "F9")?;
        let key_tab = keycode(0xff09, "Tab")?;
        let key_return = keycode(0xff0d, "Return")?;
        Ok(Self {
            conn,
            root,
            net_wm_pid,
            wm_protocols,
            wm_delete,
            key_x,
            key_shift,
            key_f9,
            key_tab,
            key_return,
        })
    }

    /// The viewable top-level window of `pid` (by `_NET_WM_PID`).
    fn find_window(&self, pid: u32) -> Option<Window> {
        let mut stack = vec![(self.root, 0)];
        while let Some((window, depth)) = stack.pop() {
            let tree = self.conn.query_tree(window).ok()?.reply().ok()?;
            for child in tree.children {
                let owner = self
                    .conn
                    .get_property(false, child, self.net_wm_pid, AtomEnum::CARDINAL, 0, 1)
                    .ok()
                    .and_then(|c| c.reply().ok())
                    .and_then(|r| r.value32().and_then(|mut v| v.next()));
                if owner == Some(pid) {
                    let viewable = self
                        .conn
                        .get_window_attributes(child)
                        .ok()
                        .and_then(|c| c.reply().ok())
                        .is_some_and(|a| a.map_state == MapState::VIEWABLE);
                    let wide = self
                        .conn
                        .get_geometry(child)
                        .ok()
                        .and_then(|c| c.reply().ok())
                        .is_some_and(|g| g.width > 400);
                    if viewable && wide {
                        return Some(child);
                    }
                }
                if depth < 3 {
                    stack.push((child, depth + 1));
                }
            }
        }
        None
    }

    fn image(&self, window: Window, r: Rect) -> Option<Vec<u8>> {
        let reply = self
            .conn
            .get_image(ImageFormat::Z_PIXMAP, window, r.x, r.y, r.w, r.h, !0)
            .ok()?
            .reply()
            .ok()?;
        Some(reply.data)
    }

    /// Whether a region shows more than one flat color (text was drawn).
    fn has_content(&self, window: Window, r: Rect) -> bool {
        let Some(data) = self.image(window, r) else {
            return false;
        };
        let mut counts: HashMap<&[u8], usize> = HashMap::new();
        for px in data.as_chunks::<4>().0 {
            *counts.entry(&px[..3]).or_default() += 1;
        }
        let total = data.len() / 4;
        let majority = counts.values().copied().max().unwrap_or(0);
        total - majority > 50
    }

    fn sync(&self) -> anyhow::Result<()> {
        self.conn.flush()?;
        // A round trip makes sure the server processed the requests.
        self.conn.get_input_focus()?.reply()?;
        Ok(())
    }

    fn click(&self, window: Window, (x, y): (i16, i16)) -> anyhow::Result<()> {
        let at = self
            .conn
            .translate_coordinates(window, self.root, x, y)?
            .reply()?;
        let (rx, ry) = (at.dst_x, at.dst_y);
        self.conn.xtest_fake_input(6, 0, 0, self.root, rx, ry, 0)?; // motion
        self.conn.xtest_fake_input(4, 1, 0, self.root, rx, ry, 0)?; // press
        self.conn.xtest_fake_input(5, 1, 0, self.root, rx, ry, 0)?; // release
        self.sync()
    }

    fn type_x(&self) -> anyhow::Result<()> {
        self.conn
            .xtest_fake_input(2, self.key_x, 0, self.root, 0, 0, 0)?;
        self.conn
            .xtest_fake_input(3, self.key_x, 0, self.root, 0, 0, 0)?;
        self.sync()
    }

    /// Presses the keys together and releases them in reverse order.
    fn chord(&self, keys: &[u8]) -> anyhow::Result<()> {
        for key in keys {
            self.conn.xtest_fake_input(2, *key, 0, self.root, 0, 0, 0)?;
        }
        for key in keys.iter().rev() {
            self.conn.xtest_fake_input(3, *key, 0, self.root, 0, 0, 0)?;
        }
        self.sync()
    }

    /// Shift+F9 (Debug, in the IntelliJ-style keymap on Linux and Windows).
    fn press_debug(&self) -> anyhow::Result<()> {
        self.chord(&[self.key_shift, self.key_f9])
    }

    /// Answers the trust question: it opens with Cancel focused, so
    /// Shift+Tab reaches "Trust this project and run" and Enter picks it.
    fn confirm_trust(&self) -> anyhow::Result<()> {
        self.chord(&[self.key_shift, self.key_tab])?;
        std::thread::sleep(Duration::from_millis(200));
        self.chord(&[self.key_return])
    }

    fn close(&self, window: Window) -> anyhow::Result<()> {
        let event =
            ClientMessageEvent::new(32, window, self.wm_protocols, [self.wm_delete, 0, 0, 0, 0]);
        self.conn
            .send_event(false, window, EventMask::NO_EVENT, event)?;
        self.sync()
    }
}

/// The process and all its descendants.
fn process_tree(root: u32) -> Vec<u32> {
    let mut parents: Vec<(u32, u32)> = Vec::new();
    if let Ok(entries) = fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
                continue;
            };
            if let Some(ppid) = stat_fields(pid).and_then(|f| f.get(1).and_then(|p| p.parse().ok()))
            {
                parents.push((pid, ppid));
            }
        }
    }
    let mut tree = vec![root];
    let mut seen: HashSet<u32> = HashSet::from([root]);
    let mut i = 0;
    while i < tree.len() {
        let parent = tree[i];
        for (pid, ppid) in &parents {
            if *ppid == parent && seen.insert(*pid) {
                tree.push(*pid);
            }
        }
        i += 1;
    }
    tree
}

/// Fields of `/proc/<pid>/stat` after the command name (field 3 onwards).
fn stat_fields(pid: u32) -> Option<Vec<String>> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let after = stat.rsplit_once(')')?.1;
    Some(after.split_whitespace().map(str::to_owned).collect())
}

/// Total CPU ticks (user + system) of the process tree.
fn cpu_ticks(root: u32) -> u64 {
    process_tree(root)
        .into_iter()
        .filter_map(stat_fields)
        .map(|f| {
            let get = |i: usize| f.get(i).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
            get(11) + get(12) // utime, stime (fields 14 and 15)
        })
        .sum()
}

/// CPU use of the tree over `window`, in percent of one core.
fn cpu_percent(root: u32, window: Duration) -> f64 {
    let before = cpu_ticks(root);
    std::thread::sleep(window);
    let after = cpu_ticks(root);
    (after.saturating_sub(before) as f64 / TICKS_PER_SEC) / window.as_secs_f64() * 100.0
}

/// (PSS, RSS) of the process tree in MiB.
fn memory_mib(root: u32) -> (f64, f64) {
    let mut pss = 0u64;
    let mut rss = 0u64;
    for pid in process_tree(root) {
        let Ok(text) = fs::read_to_string(format!("/proc/{pid}/smaps_rollup")) else {
            continue;
        };
        for line in text.lines() {
            let value = |l: &str| -> u64 {
                l.split_whitespace()
                    .nth(1)
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0)
            };
            if line.starts_with("Pss:") {
                pss += value(line);
            } else if line.starts_with("Rss:") {
                rss += value(line);
            }
        }
    }
    (pss as f64 / 1024.0, rss as f64 / 1024.0)
}

fn wait_for<T>(timeout: Duration, mut probe: impl FnMut() -> Option<T>) -> anyhow::Result<T> {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if let Some(value) = probe() {
            return Ok(value);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    bail!("timed out after {timeout:?}")
}

#[derive(Debug, Default)]
struct Run {
    window_ms: f64,
    ready_ms: f64,
    pss_mib: f64,
    rss_mib: f64,
    idle_cpu: f64,
    typing_ms: Vec<f64>,
    quit_ms: f64,
}

struct AppProcess(Child);

impl Drop for AppProcess {
    fn drop(&mut self) {
        // Never leave a benchmark app running if a measurement fails.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Why there is no window: whether the app still runs, and what it printed.
fn no_window(app: &mut Child, log: &Path) -> String {
    let state = match app.try_wait() {
        Ok(Some(status)) => format!("the app exited ({status})"),
        Ok(None) => "the app is still running".to_owned(),
        Err(error) => format!("the app's state is unknown ({error})"),
    };
    let output = fs::read_to_string(log).unwrap_or_default();
    let lines: Vec<&str> = output.lines().collect();
    let tail = lines[lines.len().saturating_sub(40)..].join("\n");
    format!("no window: {state}\n{tail}")
}

fn launch(args: &Args, project: &Path, data: &Path, x: &X11, full: bool) -> anyhow::Result<Run> {
    launch_file(args, project, data, x, full, "main.ts", None)
}

/// Starts the app on `file`; `during` runs after the app is ready (with the
/// window and the app's pid) instead of the usual measurements.
fn launch_file(
    args: &Args,
    project: &Path,
    data: &Path,
    x: &X11,
    full: bool,
    file: &str,
    during: Option<&mut dyn FnMut(Window, u32) -> anyhow::Result<()>>,
) -> anyhow::Result<Run> {
    let mut run = Run::default();
    // Kept to explain a start without a window (tracing writes to stdout).
    let log = data.join("app.log");
    let output = fs::File::create(&log).context("cannot create the app log")?;
    let start = Instant::now();
    let mut app = AppProcess(
        Command::new(&args.app)
            .arg(project)
            .arg(file)
            .env("XDG_DATA_HOME", data)
            .env("FERRULE_TYPING_TRACE", data.join(TRACE_FILE))
            .env("GDK_BACKEND", "x11")
            .env_remove("WAYLAND_DISPLAY")
            .stdout(output.try_clone()?)
            .stderr(output)
            .spawn()
            .with_context(|| format!("cannot start {}", args.app.display()))?,
    );
    let pid = app.0.id();
    let window = wait_for(Duration::from_secs(30), || x.find_window(pid))
        .with_context(|| no_window(&mut app.0, &log))?;
    wait_for(Duration::from_secs(30), || {
        x.has_content(window, SIDEBAR).then_some(())
    })
    .context("the project tree never appeared")?;
    run.window_ms = start.elapsed().as_secs_f64() * 1000.0;

    if args.only_typing {
        std::thread::sleep(TYPING_WARMUP);
        run.typing_ms = typing_latency(x, window, args.keys)?;
        // Let the view flush its last timings (it does so every second).
        std::thread::sleep(Duration::from_millis(1500));
        x.close(window)?;
        wait_for(Duration::from_secs(10), || app.0.try_wait().ok().flatten())
            .context("the app did not quit")?;
        return Ok(run);
    }

    // Ready: CPU settled for SETTLE_FOR (sampled in 100 ms steps).
    let step = Duration::from_millis(100);
    let needed = (SETTLE_FOR.as_millis() / step.as_millis()) as usize;
    let mut calm = 0;
    let deadline = Instant::now() + Duration::from_secs(60);
    while calm < needed && Instant::now() < deadline {
        if cpu_percent(pid, step) < SETTLED_CPU_PERCENT {
            calm += 1;
        } else {
            calm = 0;
        }
    }
    // The settled second itself is not part of the startup work.
    run.ready_ms = (start.elapsed() - SETTLE_FOR).as_secs_f64() * 1000.0;

    if let Some(during) = during {
        during(window, pid)?;
    } else if full {
        (run.pss_mib, run.rss_mib) = memory_mib(pid);
        run.idle_cpu = cpu_percent(pid, IDLE_SAMPLE);
        run.typing_ms = typing_latency(x, window, args.keys)?;
        std::thread::sleep(Duration::from_millis(1500));
    }

    let quit = Instant::now();
    x.close(window)?;
    wait_for(Duration::from_secs(10), || app.0.try_wait().ok().flatten())
        .context("the app did not quit")?;
    run.quit_ms = quit.elapsed().as_secs_f64() * 1000.0;
    Ok(run)
}

fn differing(a: &[u8], b: &[u8]) -> usize {
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .filter(|(p, q)| p[..3] != q[..3])
        .count()
}

/// Key press (XTest) until the glyph is on screen, per keystroke. Baseline
/// frames cover both caret-blink states, so blinking is not mistaken for
/// the glyph.
fn typing_latency(x: &X11, window: Window, keys: usize) -> anyhow::Result<Vec<f64>> {
    wait_for(Duration::from_secs(20), || {
        x.has_content(window, EDITOR_FIRST_LINE).then_some(())
    })
    .context("the editor never showed main.ts")?;
    x.click(window, CLICK_LINE_END)?;
    std::thread::sleep(Duration::from_millis(500));
    let mut samples = Vec::with_capacity(keys);
    for _ in 0..keys {
        let mut baselines: Vec<Vec<u8>> = Vec::new();
        let until = Instant::now() + Duration::from_millis(1300);
        while Instant::now() < until {
            if let Some(frame) = x.image(window, EDITOR_FIRST_LINE)
                && !baselines.iter().any(|b| differing(b, &frame) == 0)
            {
                baselines.push(frame);
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        let sent = Instant::now();
        x.type_x()?;
        let latency = wait_for(Duration::from_secs(1), || {
            let frame = x.image(window, EDITOR_FIRST_LINE)?;
            baselines
                .iter()
                .all(|b| differing(b, &frame) > CHANGED_PIXELS)
                .then(|| sent.elapsed())
        })
        .context("a keystroke never appeared on screen")?;
        samples.push(latency.as_secs_f64() * 1000.0);
    }
    Ok(samples)
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return f64::NAN;
    }
    let index = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[index.min(sorted.len() - 1)]
}

fn machine() -> String {
    let cpu = fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|c| {
            c.lines()
                .find(|l| l.starts_with("model name"))
                .map(|l| l.split(':').nth(1).unwrap_or("").trim().to_owned())
        })
        .unwrap_or_default();
    let cores = std::thread::available_parallelism().map_or(0, |n| n.get());
    let mem = fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|m| {
            m.lines().next().map(|l| {
                l.split_whitespace()
                    .nth(1)
                    .unwrap_or("0")
                    .parse::<f64>()
                    .unwrap_or(0.0)
                    / 1024.0
                    / 1024.0
            })
        })
        .unwrap_or(0.0);
    let kernel = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    let display = std::env::var("DISPLAY").unwrap_or_default();
    format!(
        "{cpu}, {cores} threads, {mem:.1} GiB RAM, Linux {}, DISPLAY={display}",
        kernel.trim()
    )
}

/// Runs the benchmark and prints a Markdown report to stdout.
/// Processes started with the inspector (`--inspect-brk`) whose working
/// directory is `project` (the debuggee runs there; any parent).
fn inspector_processes(project: &Path) -> Vec<u32> {
    let Ok(entries) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    let project = fs::canonicalize(project).unwrap_or_else(|_| project.to_path_buf());
    entries
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter(|pid| {
            let inspector = fs::read(format!("/proc/{pid}/cmdline"))
                .is_ok_and(|raw| String::from_utf8_lossy(&raw).contains("--inspect-brk"));
            inspector && fs::read_link(format!("/proc/{pid}/cwd")).is_ok_and(|cwd| cwd == project)
        })
        .collect()
}

/// One launch: idle numbers before and with a paused debug session (Shift+F9
/// on `paused.js`), then the window is closed and any debuggee left behind
/// is listed.
fn debug_measure(
    args: &Args,
    project: &Path,
    data: &Path,
    x: &X11,
    out: &mut impl Write,
) -> anyhow::Result<()> {
    let mut rows: Vec<(String, String)> = Vec::new();
    let mut during = |window: Window, pid: u32| -> anyhow::Result<()> {
        wait_for(Duration::from_secs(20), || {
            x.has_content(window, EDITOR_FIRST_LINE).then_some(())
        })
        .context("the editor never showed paused.js")?;
        let (pss, rss) = memory_mib(pid);
        let idle = cpu_percent(pid, IDLE_SAMPLE);
        rows.push((
            "No session (editor open)".into(),
            format!("{pss:.0} MiB (RSS {rss:.0} MiB) | {idle:.1} %"),
        ));
        x.click(window, CLICK_LINE_END)?;
        std::thread::sleep(Duration::from_millis(300));
        x.press_debug()?;
        // A project that is not trusted yet asks before anything runs.
        std::thread::sleep(Duration::from_secs(1));
        x.confirm_trust()?;
        let found = wait_for(Duration::from_secs(30), || {
            (!inspector_processes(project).is_empty()).then_some(())
        });
        if found.is_err() {
            bail!(
                "no `node --inspect-brk` process appeared after Shift+F9 (is Node on PATH, \
                 and the project trusted?)"
            );
        }
        // The debuggee runs to its first line and waits there.
        std::thread::sleep(Duration::from_secs(5));
        let (pss, rss) = memory_mib(pid);
        let idle = cpu_percent(pid, IDLE_SAMPLE);
        rows.push((
            "Paused session (5 s after the debuggee appeared)".to_string(),
            format!("{pss:.0} MiB (RSS {rss:.0} MiB) | {idle:.1} %"),
        ));
        Ok(())
    };
    launch_file(
        args,
        project,
        data,
        x,
        false,
        "paused.js",
        Some(&mut during),
    )?;
    writeln!(
        out,
        "| State | Memory, PSS of all processes | Idle CPU (10 s average) |"
    )?;
    writeln!(out, "| --- | --- | --- |")?;
    for (state, cells) in rows {
        writeln!(out, "| {state} | {cells} |")?;
    }
    writeln!(out)?;
    // The window was closed with the session still paused.
    std::thread::sleep(Duration::from_secs(2));
    let left = inspector_processes(project);
    writeln!(
        out,
        "Debuggee processes alive 2 s after the window closed with the session paused: {}",
        if left.is_empty() {
            "none".to_string()
        } else {
            format!("{left:?}")
        }
    )?;
    Ok(())
}

pub fn run(args: &Args) -> anyhow::Result<()> {
    let x = X11::connect()?;
    let dir = tempfile::tempdir()?;
    let project = dir.path().join("bench-project");
    let files = crate::generate::generate(&project, args.files, args.target)?;
    let data = dir.path().join("data");
    fs::create_dir_all(&data)?;

    if args.only_debug {
        let mut out = std::io::stdout().lock();
        writeln!(out, "Machine: {}", machine())?;
        writeln!(
            out,
            "Project: {files} generated files; app: {}; debugging paused.js",
            args.app.display()
        )?;
        writeln!(out)?;
        return debug_measure(args, &project, &data, &x, &mut out);
    }

    if args.only_typing {
        let run = launch(args, &project, &data, &x, true)?;
        let mut out = std::io::stdout().lock();
        writeln!(out, "Machine: {}", machine())?;
        writeln!(
            out,
            "Project: {files} generated files; app: {}; typing into {:?}",
            args.app.display(),
            args.target
        )?;
        writeln!(out)?;
        report_typing(&mut out, &run.typing_ms, &data.join(TRACE_FILE))?;
        return Ok(());
    }

    let cold = launch(args, &project, &data, &x, false)?;
    // Only the warm run's typing goes into the trace breakdown.
    let _ = fs::remove_file(data.join(TRACE_FILE));
    let warm = launch(args, &project, &data, &x, true)?;

    let mut typing = warm.typing_ms.clone();
    typing.sort_by(f64::total_cmp);
    let mut out = std::io::stdout().lock();
    writeln!(out, "Machine: {}", machine())?;
    writeln!(
        out,
        "Project: {files} generated files; app: {}",
        args.app.display()
    )?;
    writeln!(out)?;
    writeln!(out, "| Metric | Measured | Budget |")?;
    writeln!(out, "| --- | --- | --- |")?;
    writeln!(
        out,
        "| Window with project, cold (no index cache) | {:.0} ms | < 1 s |",
        cold.window_ms
    )?;
    writeln!(
        out,
        "| Window with project, warm | {:.0} ms | < 1 s |",
        warm.window_ms
    )?;
    writeln!(
        out,
        "| Ready (CPU settled), cold | {:.0} ms | < 2 s |",
        cold.ready_ms
    )?;
    writeln!(
        out,
        "| Ready (CPU settled), warm | {:.0} ms | < 2 s |",
        warm.ready_ms
    )?;
    writeln!(
        out,
        "| Memory, PSS of all processes | {:.0} MiB (RSS {:.0} MiB) | < 250 MB |",
        warm.pss_mib, warm.rss_mib
    )?;
    writeln!(
        out,
        "| Idle CPU (10 s average) | {:.1} % of a core | < 5 % |",
        warm.idle_cpu
    )?;
    writeln!(
        out,
        "| Typing latency ({} keys) | median {:.1} ms, p95 {:.1} ms, max {:.1} ms | < 8 ms |",
        typing.len(),
        percentile(&typing, 0.5),
        percentile(&typing, 0.95),
        typing.last().copied().unwrap_or(f64::NAN)
    )?;
    writeln!(out, "| Quit | {:.0} ms | < 0.5 s |", warm.quit_ms)?;
    writeln!(out)?;
    report_typing(&mut out, &warm.typing_ms, &data.join(TRACE_FILE))?;
    Ok(())
}

/// The external key-to-glyph latency and the app's own typing-path stages.
fn report_typing(out: &mut impl Write, typing: &[f64], trace: &Path) -> anyhow::Result<()> {
    let mut stages: Vec<(String, Vec<f64>)> = Vec::new();
    for line in fs::read_to_string(trace).unwrap_or_default().lines() {
        let Some((stage, ms)) = line.split_once('\t') else {
            continue;
        };
        let Ok(ms) = ms.parse::<f64>() else { continue };
        match stages.iter_mut().find(|(name, _)| name == stage) {
            Some((_, values)) => values.push(ms),
            None => stages.push((stage.to_owned(), vec![ms])),
        }
    }
    let mut typing = typing.to_vec();
    typing.sort_by(f64::total_cmp);
    writeln!(out, "| Typing path | Samples | Median | p95 |")?;
    writeln!(out, "| --- | --- | --- | --- |")?;
    writeln!(
        out,
        "| Key → glyph on screen (external, XTest + GetImage) | {} | {:.1} ms | {:.1} ms |",
        typing.len(),
        percentile(&typing, 0.5),
        percentile(&typing, 0.95)
    )?;
    let order = [
        ("view.dispatch", "Key event → local edit dispatched (view)"),
        (
            "view.echo_frame",
            "Key event → frame with the local echo (view)",
        ),
        (
            "view.rust_confirmed",
            "Key event → edit confirmed by Rust (view)",
        ),
        (
            "view.highlight_frame",
            "Key event → frame with fresh highlights (view)",
        ),
        (
            "rust.apply_changes",
            "apply_changes in Rust (buffer, syntax, LSP queue)",
        ),
        (
            "rust.highlights",
            "highlights in Rust (tree-sitter, viewport)",
        ),
    ];
    for (stage, label) in order {
        let Some((_, values)) = stages.iter_mut().find(|(name, _)| name == stage) else {
            writeln!(out, "| {label} | 0 | – | – |")?;
            continue;
        };
        values.sort_by(f64::total_cmp);
        writeln!(
            out,
            "| {label} | {} | {:.2} ms | {:.2} ms |",
            values.len(),
            percentile(values, 0.5),
            percentile(values, 0.95)
        )?;
    }
    Ok(())
}
