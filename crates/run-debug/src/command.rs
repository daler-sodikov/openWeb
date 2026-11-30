//! The exact command a configuration runs.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::config::{PackageManager, RunConfig, RunKind, TestFramework, TestScope};
use crate::detect::detect_package_manager;

/// The operating system family (how programs are started).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    /// Linux, macOS and other Unix systems.
    Unix,
    /// Windows.
    Windows,
}

impl Os {
    /// The OS this binary runs on.
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else {
            Self::Unix
        }
    }
}

/// What building a command needs from the environment.
pub struct Tools<'a> {
    /// Finds a program on `PATH` (on Windows also `PATHEXT` names).
    pub which: &'a dyn Fn(&str) -> Option<PathBuf>,
    /// The OS.
    pub os: Os,
}

/// A program with its arguments, working directory and extra environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandLine {
    /// The program.
    pub program: PathBuf,
    /// Its arguments.
    pub args: Vec<String>,
    /// The working directory.
    pub cwd: PathBuf,
    /// Variables added to the environment.
    pub env: Vec<(String, String)>,
}

impl CommandLine {
    /// The command as a person would type it (for the trust prompt and the
    /// run tab), environment first.
    pub fn display(&self) -> String {
        let mut parts: Vec<String> = self
            .env
            .iter()
            .map(|(key, value)| format!("{key}={}", quote(value)))
            .collect();
        parts.push(quote(&self.program.to_string_lossy()));
        parts.extend(self.args.iter().map(|a| quote(a)));
        parts.join(" ")
    }
}

fn quote(text: &str) -> String {
    let plain = !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_alphanumeric() || "-_./:=@%+,\\".contains(c));
    if plain {
        text.to_owned()
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

/// Why a configuration cannot run.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CommandError {
    /// A program is not installed or not on `PATH`.
    #[error("{program} was not found on PATH")]
    ProgramNotFound {
        /// The program.
        program: String,
    },
    /// A test framework is not installed in `node_modules`.
    #[error(
        "{package} is not installed (no node_modules/{package} from {cwd} upwards); install the project's dependencies"
    )]
    PackageNotFound {
        /// The package.
        package: String,
        /// Where the search started.
        cwd: String,
    },
    /// The package has no runnable `bin` entry.
    #[error("{package} has no `{bin}` entry in its package.json `bin`")]
    NoBin {
        /// The package.
        package: String,
        /// The bin's name.
        bin: String,
    },
    /// An argument cmd.exe would interpret (Windows package managers run
    /// through cmd.exe).
    #[error("on Windows, `{argument}` cannot be passed through cmd.exe safely")]
    UnsafeArgument {
        /// The argument.
        argument: String,
    },
    /// The working directory is missing.
    #[error("the working directory {0} does not exist")]
    NoWorkingDirectory(String),
    /// The run cannot be debugged; the message says why and what to do.
    #[error("{0}")]
    CannotDebug(String),
}

/// The command `config` runs in the project at `root`. Test runs write
/// their JSON report to `report`.
pub fn command_line(
    config: &RunConfig,
    root: &Path,
    report: Option<&Path>,
    tools: &Tools<'_>,
) -> Result<CommandLine, CommandError> {
    let cwd = if config.cwd.is_empty() {
        root.to_path_buf()
    } else {
        root.join(&config.cwd)
    };
    if !cwd.is_dir() {
        return Err(CommandError::NoWorkingDirectory(
            cwd.to_string_lossy().into_owned(),
        ));
    }
    let mut env: Vec<(String, String)> = config
        .env
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let node = || {
        (tools.which)("node").ok_or_else(|| CommandError::ProgramNotFound {
            program: "node".into(),
        })
    };
    let (program, args) = match &config.kind {
        RunKind::Node { file } => {
            let mut args = vec![file.clone()];
            args.extend(config.args.iter().cloned());
            (node()?, args)
        }
        RunKind::NpmScript { script } => {
            let manager = config
                .package_manager
                .unwrap_or_else(|| detect_package_manager(&[cwd.as_path(), root]));
            let mut args = vec!["run".to_owned(), script.clone()];
            if manager == PackageManager::Npm && !config.args.is_empty() {
                args.push("--".into());
            }
            args.extend(config.args.iter().cloned());
            package_manager_command(manager, args, tools)?
        }
        RunKind::Test { framework, scope } => {
            let (package, bin) = framework.package();
            let script = find_bin(&cwd, package, bin)?;
            let mut args = vec![script.to_string_lossy().into_owned()];
            args.extend(test_args(*framework, scope, &cwd));
            args.extend(config.args.iter().cloned());
            if let Some(report) = report {
                let report = report.to_string_lossy().into_owned();
                match framework {
                    TestFramework::Vitest => args.extend([
                        "--reporter=default".to_owned(),
                        "--reporter=json".to_owned(),
                        format!("--outputFile.json={report}"),
                    ]),
                    TestFramework::Jest => args.extend([
                        "--json".to_owned(),
                        "--testLocationInResults".to_owned(),
                        format!("--outputFile={report}"),
                    ]),
                    TestFramework::Playwright => {
                        args.push("--reporter=list,json".to_owned());
                        env.push(("PLAYWRIGHT_JSON_OUTPUT_NAME".into(), report));
                    }
                }
            }
            (node()?, args)
        }
    };
    Ok(CommandLine {
        program,
        args,
        cwd,
        env,
    })
}

/// `<pm> <args>` as a program and its arguments; on Windows a `.cmd`/`.bat` shim (npm, pnpm and yarn
/// usually are) runs through `cmd.exe`, which interprets some characters,
/// so arguments containing them are refused rather than mangled.
pub fn package_manager_command(
    manager: PackageManager,
    args: Vec<String>,
    tools: &Tools<'_>,
) -> Result<(PathBuf, Vec<String>), CommandError> {
    let name = manager.program();
    let program = (tools.which)(name).ok_or_else(|| CommandError::ProgramNotFound {
        program: name.into(),
    })?;
    let shim = program
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
    if tools.os == Os::Windows && shim {
        if let Some(bad) = args
            .iter()
            .find(|a| a.is_empty() || a.chars().any(|c| "&|<>^%!\"() \t".contains(c)))
        {
            return Err(CommandError::UnsafeArgument {
                argument: bad.clone(),
            });
        }
        let mut cmd_args = vec!["/d".to_owned(), "/c".to_owned(), name.to_owned()];
        cmd_args.extend(args);
        return Ok((PathBuf::from("cmd.exe"), cmd_args));
    }
    Ok((program, args))
}

/// The script of `package`'s `bin` entry `bin`, found like Node finds
/// packages: `node_modules/<package>` in `start` or a parent directory.
fn find_bin(start: &Path, package: &str, bin: &str) -> Result<PathBuf, CommandError> {
    for dir in start.ancestors() {
        let package_dir = dir.join("node_modules").join(package);
        let Ok(text) = std::fs::read_to_string(package_dir.join("package.json")) else {
            continue;
        };
        let json: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let entry = match json.get("bin") {
            Some(Value::String(path)) => Some(path.as_str()),
            Some(Value::Object(map)) => map.get(bin).and_then(Value::as_str),
            _ => None,
        };
        return entry
            .map(|path| crate::paths::join_native(&package_dir, path))
            .ok_or_else(|| CommandError::NoBin {
                package: package.into(),
                bin: bin.into(),
            });
    }
    Err(CommandError::PackageNotFound {
        package: package.into(),
        cwd: start.to_string_lossy().into_owned(),
    })
}

/// The version of `package` installed for a project: the nearest
/// `node_modules/<package>/package.json` from `start` up, as Node finds it.
fn installed_version(start: &Path, package: &str) -> Option<String> {
    for dir in start.ancestors() {
        let path = dir.join("node_modules").join(package).join("package.json");
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        let json: Value = serde_json::from_str(&text).ok()?;
        return json.get("version")?.as_str().map(str::to_owned);
    }
    None
}

/// What a test run needs so that its tests execute in the process the
/// debugger attaches to. Checked against the real tools, see
/// `docs/ARCHITECTURE.md`, 4.10.7.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebugFlags {
    /// Start Node itself with `--inspect-brk=127.0.0.1:<port>` (Jest runs
    /// its tests in that process).
    pub node_inspector: bool,
    /// Arguments for the framework, after its other arguments. Vitest opens
    /// the inspector itself, in the process that runs the tests.
    pub tool_args: Vec<String>,
}

/// The flags that keep the tests of `framework` in the debugged process, for
/// the installed version (`None` when it could not be read).
///
/// # Errors
/// [`CommandError::CannotDebug`] for Playwright, and for a version that was
/// not verified (older than the oldest checked one).
pub fn debug_flags(
    framework: TestFramework,
    installed: Option<&str>,
    port: u16,
) -> Result<DebugFlags, CommandError> {
    // Vitest 5 is the oldest version these flags were checked on. (How older
    // Vitest joins names for `-t` is a separate matter: `name_separator`.)
    let (name, needs, flags) = match framework {
        TestFramework::Vitest => (
            "Vitest",
            5,
            DebugFlags {
                node_inspector: false,
                tool_args: vec![
                    format!("--inspectBrk=127.0.0.1:{port}"),
                    "--no-file-parallelism".to_owned(),
                ],
            },
        ),
        TestFramework::Jest => (
            "Jest",
            29,
            DebugFlags {
                node_inspector: true,
                tool_args: vec!["--runInBand".to_owned()],
            },
        ),
        TestFramework::Playwright => {
            return Err(CommandError::CannotDebug(
                "Playwright tests cannot be debugged yet: Playwright runs them in worker \
                 processes, and Ferrule attaches only to the process it starts (checked with \
                 Playwright 1.65). Run them without the debugger."
                    .into(),
            ));
        }
    };
    let Some(found) = installed else {
        return Err(CommandError::CannotDebug(format!(
            "could not read the installed {name} version; debugging a test needs {name} {needs} or newer"
        )));
    };
    let major = found.split('.').next().and_then(|m| m.parse::<u32>().ok());
    if major.is_none_or(|m| m < needs) {
        return Err(CommandError::CannotDebug(format!(
            "debugging a test needs {name} {needs} or newer; this project has {name} {found}"
        )));
    }
    Ok(flags)
}

/// Like [`command_line`], for a debug run whose inspector listens on
/// `127.0.0.1:<port>` and waits for the debugger. Always an explicit
/// loopback address, never the bare flag (which listens on the fixed port
/// 9229).
///
/// # Errors
/// Everything [`command_line`] refuses, and [`CommandError::CannotDebug`]
/// for a configuration that cannot be debugged (npm scripts, several test
/// files, Playwright, an unverified framework version). Nothing is started
/// by this function.
pub fn debug_command_line(
    config: &RunConfig,
    root: &Path,
    report: Option<&Path>,
    tools: &Tools<'_>,
    port: u16,
) -> Result<CommandLine, CommandError> {
    let mut line = command_line(config, root, report, tools)?;
    let inspector = format!("--inspect-brk=127.0.0.1:{port}");
    match &config.kind {
        RunKind::Node { .. } => line.args.insert(0, inspector),
        RunKind::NpmScript { .. } => {
            return Err(CommandError::CannotDebug(
                "only a Node file or a single test can be debugged for now (npm scripts come later)"
                    .into(),
            ));
        }
        RunKind::Test { framework, scope } => {
            // One file: Vitest starts a worker per file, and a second worker
            // would find the port taken and run its tests undebugged.
            let mut files: Vec<&str> = scope.files.iter().map(String::as_str).collect();
            files.extend(scope.tests.iter().map(|t| t.file.as_str()));
            files.sort_unstable();
            files.dedup();
            if files.len() != 1 {
                return Err(CommandError::CannotDebug(
                    "debugging runs one test file at a time: choose a test or a file".into(),
                ));
            }
            let (package, _) = framework.package();
            let version = installed_version(&line.cwd, package);
            let flags = debug_flags(*framework, version.as_deref(), port)?;
            if flags.node_inspector {
                line.args.insert(0, inspector);
            }
            line.args.extend(flags.tool_args);
        }
    }
    Ok(line)
}

/// The separator Vitest of this `version` uses to join the titles of a test
/// name when it matches `-t`. Verified against the real tools: Vitest 3.2
/// and 4.1 match `"math adds"` (and skip every test for `"math > adds"`),
/// Vitest 5.1 matches `"math > adds"` (and skips every test for the space).
/// An unreadable version keeps the newest behaviour.
fn vitest_separator(version: Option<&str>) -> &'static str {
    let major = version
        .and_then(|v| v.split(['.', '-', '+']).next())
        .and_then(|m| m.parse::<u32>().ok());
    match major {
        Some(major) if major < 5 => " ",
        Some(_) => " > ",
        None => {
            tracing::warn!(
                version,
                "the installed Vitest version could not be read; matching test names with \" > \" (Vitest 5)"
            );
            " > "
        }
    }
}

/// How a framework joins the titles of a full test name when it matches
/// `-t`: Jest and Playwright with a space, Vitest by its installed version
/// (see [`vitest_separator`]).
fn name_separator(framework: TestFramework, cwd: &Path) -> &'static str {
    match framework {
        TestFramework::Vitest => vitest_separator(installed_version(cwd, "vitest").as_deref()),
        TestFramework::Jest | TestFramework::Playwright => " ",
    }
}

/// A JavaScript regular expression for `-t` matching these tests or suites
/// (a suite's name also matches every test below it). Placeholders of
/// parameterized titles (`%s`, `$name`) match anything.
pub fn test_name_pattern(names: &[Vec<String>], separator: &str) -> String {
    let below = js_escape(separator);
    let alternatives: Vec<String> = names
        .iter()
        .map(|name| {
            let escaped = js_escape(&name.join(separator));
            let open = match placeholders() {
                Some(re) => re.replace_all(&escaped, ".*").into_owned(),
                None => escaped,
            };
            format!("{open}(?:{below}.*)?")
        })
        .collect();
    format!("^(?:{})$", alternatives.join("|"))
}

fn placeholders() -> Option<&'static regex::Regex> {
    static RE: std::sync::LazyLock<Option<regex::Regex>> = std::sync::LazyLock::new(|| {
        // `%s`, `%d`, ... (printf-style) and `\$name`, `\$\{expr\}` (as
        // escaped by js_escape).
        regex::Regex::new(r"%[sdifjoOpc#%]|\\\$[A-Za-z_][\w.]*|\\\$\\\{[^}]*\\\}").ok()
    });
    RE.as_ref()
}

fn js_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if "\\^$.*+?()[]{}|/-".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn test_args(framework: TestFramework, scope: &TestScope, cwd: &Path) -> Vec<String> {
    match framework {
        TestFramework::Vitest | TestFramework::Jest => {
            let mut args = Vec::new();
            if framework == TestFramework::Vitest {
                args.push("run".to_owned());
            } else if !scope.files.is_empty() || !scope.tests.is_empty() {
                // Exact paths, not path patterns.
                args.push("--runTestsByPath".to_owned());
            }
            let mut files: Vec<String> = scope.files.clone();
            for test in &scope.tests {
                if !files.contains(&test.file) {
                    files.push(test.file.clone());
                }
            }
            args.extend(files);
            if !scope.tests.is_empty() {
                let names: Vec<Vec<String>> = scope.tests.iter().map(|t| t.name.clone()).collect();
                args.push("-t".to_owned());
                args.push(test_name_pattern(&names, name_separator(framework, cwd)));
            }
            args
        }
        TestFramework::Playwright => {
            let mut args = vec!["test".to_owned()];
            args.extend(scope.files.iter().cloned());
            for test in &scope.tests {
                args.push(match test.line {
                    Some(line) => format!("{}:{line}", test.file),
                    None => test.file.clone(),
                });
            }
            args
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use std::collections::BTreeMap;

    use super::*;
    use crate::config::TestRef;

    fn config(kind: RunKind) -> RunConfig {
        RunConfig {
            id: "c".into(),
            name: "c".into(),
            kind,
            cwd: String::new(),
            args: Vec::new(),
            env: BTreeMap::new(),
            package_manager: None,
        }
    }

    fn which_all(name: &str) -> Option<PathBuf> {
        Some(PathBuf::from(format!("/usr/bin/{name}")))
    }

    fn project() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let write = |rel: &str, text: &str| {
            let path = dir.path().join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        // Hoisted install one level up, as in a monorepo.
        write(
            "node_modules/vitest/package.json",
            r#"{ "bin": { "vitest": "./vitest.mjs" } }"#,
        );
        write(
            "node_modules/jest/package.json",
            r#"{ "bin": "./bin/jest.js" }"#,
        );
        write(
            "node_modules/@playwright/test/package.json",
            r#"{ "bin": { "playwright": "cli.js" } }"#,
        );
        write("app/package.json", "{}");
        dir
    }

    #[test]
    fn the_vitest_separator_follows_the_installed_major_version() {
        assert_eq!(vitest_separator(Some("3.2.7")), " ");
        assert_eq!(vitest_separator(Some("4.1.12")), " ");
        assert_eq!(vitest_separator(Some("5.1.1")), " > ");
        assert_eq!(vitest_separator(Some("5.0.0-beta.3")), " > ");
        assert_eq!(vitest_separator(Some("4.0.0-rc.1")), " ");
        assert_eq!(vitest_separator(Some("10.0.0")), " > ");
        // Unreadable: the behaviour of the newest version.
        assert_eq!(vitest_separator(None), " > ");
        assert_eq!(vitest_separator(Some("")), " > ");
        assert_eq!(vitest_separator(Some("next")), " > ");
    }

    /// The `-t` pattern of a single-test run of `math > adds` in `cwd`.
    fn single_test_pattern(root: &Path, cwd: &str) -> String {
        let tools = Tools {
            which: &which_all,
            os: Os::Unix,
        };
        let mut c = config(RunKind::Test {
            framework: TestFramework::Vitest,
            scope: TestScope {
                files: Vec::new(),
                tests: vec![TestRef {
                    file: "src/math.test.ts".into(),
                    name: vec!["math".into(), "adds".into()],
                    line: None,
                }],
            },
        });
        c.cwd = cwd.into();
        let line = command_line(&c, root, None, &tools).unwrap();
        let at = line.args.iter().position(|a| a == "-t").unwrap();
        line.args[at + 1].clone()
    }

    #[test]
    fn single_test_runs_use_the_separator_of_the_installed_vitest() {
        let dir = project();
        let vitest = dir.path().join("node_modules/vitest/package.json");
        for (version, pattern) in [
            ("3.2.7", r"^(?:math adds(?: .*)?)$"),
            ("4.1.12", r"^(?:math adds(?: .*)?)$"),
            ("5.1.1", r"^(?:math > adds(?: > .*)?)$"),
        ] {
            std::fs::write(
                &vitest,
                format!(r#"{{ "version": "{version}", "bin": {{ "vitest": "./vitest.mjs" }} }}"#),
            )
            .unwrap();
            assert_eq!(single_test_pattern(dir.path(), ""), pattern, "{version}");
        }
        // No version in the file: the Vitest 5 form.
        std::fs::write(&vitest, r#"{ "bin": { "vitest": "./vitest.mjs" } }"#).unwrap();
        assert_eq!(
            single_test_pattern(dir.path(), ""),
            r"^(?:math > adds(?: > .*)?)$"
        );
    }

    #[test]
    fn the_nearest_vitest_decides_in_a_workspace() {
        let dir = project();
        let write = |rel: &str, text: &str| {
            let path = dir.path().join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        // The root has Vitest 5; the package `app` has its own Vitest 3.
        write(
            "node_modules/vitest/package.json",
            r#"{ "version": "5.1.1", "bin": { "vitest": "./vitest.mjs" } }"#,
        );
        write(
            "app/node_modules/vitest/package.json",
            r#"{ "version": "3.2.7", "bin": { "vitest": "./vitest.mjs" } }"#,
        );
        write("other/package.json", "{}");
        assert_eq!(
            single_test_pattern(dir.path(), "app"),
            r"^(?:math adds(?: .*)?)$"
        );
        assert_eq!(
            single_test_pattern(dir.path(), "other"),
            r"^(?:math > adds(?: > .*)?)$"
        );
    }

    #[test]
    fn npm_scripts_use_the_detected_package_manager() {
        let dir = project();
        let tools = Tools {
            which: &which_all,
            os: Os::Unix,
        };
        let mut c = config(RunKind::NpmScript {
            script: "dev".into(),
        });
        c.args = vec!["--port".into(), "4000".into()];
        let line = command_line(&c, dir.path(), None, &tools).unwrap();
        assert_eq!(line.program, PathBuf::from("/usr/bin/npm"));
        assert_eq!(line.args, ["run", "dev", "--", "--port", "4000"]);
        std::fs::write(dir.path().join("bun.lock"), "").unwrap();
        let line = command_line(&c, dir.path(), None, &tools).unwrap();
        assert_eq!(line.program, PathBuf::from("/usr/bin/bun"));
        assert_eq!(line.args, ["run", "dev", "--port", "4000"]);
        c.package_manager = Some(PackageManager::Pnpm);
        c.env.insert("NODE_ENV".into(), "test".into());
        let line = command_line(&c, dir.path(), None, &tools).unwrap();
        assert_eq!(
            line.display(),
            "NODE_ENV=test /usr/bin/pnpm run dev --port 4000"
        );
    }

    #[test]
    fn windows_shims_run_through_cmd_and_refuse_unsafe_arguments() {
        let dir = project();
        let which = |name: &str| Some(PathBuf::from(format!(r"C:\nodejs\{name}.cmd")));
        let tools = Tools {
            which: &which,
            os: Os::Windows,
        };
        let mut c = config(RunKind::NpmScript {
            script: "build".into(),
        });
        let line = command_line(&c, dir.path(), None, &tools).unwrap();
        assert_eq!(line.program, PathBuf::from("cmd.exe"));
        assert_eq!(line.args, ["/d", "/c", "npm", "run", "build"]);
        c.args = vec!["a&b".into()];
        assert!(matches!(
            command_line(&c, dir.path(), None, &tools),
            Err(CommandError::UnsafeArgument { .. })
        ));
    }

    #[test]
    fn test_runs_use_node_with_the_framework_bin_and_a_json_report() {
        let dir = project();
        let tools = Tools {
            which: &which_all,
            os: Os::Unix,
        };
        let report = Path::new("/data/report.json");
        let mut c = config(RunKind::Test {
            framework: TestFramework::Vitest,
            scope: TestScope {
                files: Vec::new(),
                tests: vec![TestRef {
                    file: "src/math.test.ts".into(),
                    name: vec!["math".into(), "adds 1 + 2".into()],
                    line: Some(4),
                }],
            },
        });
        c.cwd = "app".into();
        let line = command_line(&c, dir.path(), Some(report), &tools).unwrap();
        assert_eq!(line.program, PathBuf::from("/usr/bin/node"));
        assert_eq!(line.cwd, dir.path().join("app"));
        // The bin entry is "./vitest.mjs": joined per component, no "./".
        assert_eq!(
            Path::new(&line.args[0]),
            dir.path()
                .join("node_modules")
                .join("vitest")
                .join("vitest.mjs")
        );
        assert_eq!(
            &line.args[1..],
            [
                "run",
                "src/math.test.ts",
                "-t",
                r"^(?:math > adds 1 \+ 2(?: > .*)?)$",
                "--reporter=default",
                "--reporter=json",
                "--outputFile.json=/data/report.json"
            ]
        );

        if let RunKind::Test { framework, .. } = &mut c.kind {
            *framework = TestFramework::Jest;
        }
        let line = command_line(&c, dir.path(), Some(report), &tools).unwrap();
        // Path::ends_with compares components, so this holds on every OS.
        assert!(Path::new(&line.args[0]).ends_with(Path::new("bin").join("jest.js")));
        assert_eq!(
            &line.args[1..4],
            ["--runTestsByPath", "src/math.test.ts", "-t"]
        );
        assert!(line.args.contains(&"--testLocationInResults".to_owned()));

        if let RunKind::Test { framework, .. } = &mut c.kind {
            *framework = TestFramework::Playwright;
        }
        let line = command_line(&c, dir.path(), Some(report), &tools).unwrap();
        assert!(Path::new(&line.args[0]).ends_with("cli.js"));
        assert_eq!(
            &line.args[1..],
            ["test", "src/math.test.ts:4", "--reporter=list,json"]
        );
        assert_eq!(
            line.env,
            [(
                "PLAYWRIGHT_JSON_OUTPUT_NAME".to_owned(),
                "/data/report.json".to_owned()
            )]
        );
    }

    #[test]
    fn missing_tools_are_explained() {
        let dir = tempfile::tempdir().unwrap();
        let none = |_: &str| None;
        let tools = Tools {
            which: &none,
            os: Os::Unix,
        };
        let vitest = config(RunKind::Test {
            framework: TestFramework::Vitest,
            scope: TestScope::default(),
        });
        let err = command_line(&vitest, dir.path(), None, &tools).unwrap_err();
        assert!(matches!(err, CommandError::PackageNotFound { .. }), "{err}");
        let node = config(RunKind::Node {
            file: "main.js".into(),
        });
        assert_eq!(
            command_line(&node, dir.path(), None, &tools).unwrap_err(),
            CommandError::ProgramNotFound {
                program: "node".into()
            }
        );
    }

    /// A project whose installed frameworks have the given versions.
    fn versioned(vitest: &str, jest: &str) -> tempfile::TempDir {
        let dir = project();
        let write = |rel: &str, text: String| {
            std::fs::write(dir.path().join(rel), text).unwrap();
        };
        write(
            "node_modules/vitest/package.json",
            format!(r#"{{ "version": "{vitest}", "bin": {{ "vitest": "./vitest.mjs" }} }}"#),
        );
        write(
            "node_modules/jest/package.json",
            format!(r#"{{ "version": "{jest}", "bin": "./bin/jest.js" }}"#),
        );
        dir
    }

    fn one_test(framework: TestFramework) -> RunConfig {
        config(RunKind::Test {
            framework,
            scope: TestScope {
                files: Vec::new(),
                tests: vec![TestRef {
                    file: "src/math.test.ts".into(),
                    name: vec!["math".into(), "adds".into()],
                    line: Some(6),
                }],
            },
        })
    }

    #[test]
    fn vitest_5_opens_its_own_inspector_and_runs_in_one_worker() {
        let flags = debug_flags(TestFramework::Vitest, Some("5.1.1"), 4242).unwrap();
        // Node's own flag would debug the runner, not the worker with the tests.
        assert!(!flags.node_inspector);
        assert_eq!(
            flags.tool_args,
            ["--inspectBrk=127.0.0.1:4242", "--no-file-parallelism"]
        );
    }

    #[test]
    fn jest_runs_in_band_under_nodes_inspector() {
        for version in ["29.7.0", "30.5.2"] {
            let flags = debug_flags(TestFramework::Jest, Some(version), 1).unwrap();
            assert!(flags.node_inspector, "{version}");
            assert_eq!(flags.tool_args, ["--runInBand"], "{version}");
        }
    }

    #[test]
    fn unverified_versions_and_playwright_are_refused_with_a_reason() {
        let refused = |framework, version: Option<&str>| {
            debug_flags(framework, version, 1).unwrap_err().to_string()
        };
        assert!(refused(TestFramework::Vitest, Some("4.1.12")).contains("Vitest 5 or newer"));
        assert!(refused(TestFramework::Vitest, Some("4.1.12")).contains("4.1.12"));
        assert!(refused(TestFramework::Jest, Some("28.1.0")).contains("Jest 29 or newer"));
        assert!(refused(TestFramework::Jest, None).contains("could not read"));
        assert!(refused(TestFramework::Vitest, Some("next")).contains("Vitest 5 or newer"));
        let playwright = refused(TestFramework::Playwright, Some("1.65.1"));
        assert!(playwright.contains("worker processes"), "{playwright}");
    }

    #[test]
    fn a_debug_command_line_has_the_inspector_in_the_right_place() {
        let tools = Tools {
            which: &which_all,
            os: Os::Unix,
        };
        // Vitest: no Node flag, the tool's own flags after its arguments.
        let dir = versioned("5.1.1", "30.5.2");
        let line = debug_command_line(
            &one_test(TestFramework::Vitest),
            dir.path(),
            None,
            &tools,
            777,
        )
        .unwrap();
        assert!(line.args.iter().all(|a| !a.starts_with("--inspect-brk")));
        assert!(line.args.contains(&"--inspectBrk=127.0.0.1:777".to_owned()));
        assert!(line.args.contains(&"--no-file-parallelism".to_owned()));
        assert_eq!(line.args[1], "run");
        // Jest: Node's flag first, then --runInBand.
        let line = debug_command_line(
            &one_test(TestFramework::Jest),
            dir.path(),
            None,
            &tools,
            777,
        )
        .unwrap();
        assert_eq!(line.args[0], "--inspect-brk=127.0.0.1:777");
        assert!(line.args.contains(&"--runInBand".to_owned()));
        // A plain Node file: Node's flag first.
        let node = config(RunKind::Node {
            file: "main.js".into(),
        });
        let line = debug_command_line(&node, dir.path(), None, &tools, 777).unwrap();
        assert_eq!(line.args, ["--inspect-brk=127.0.0.1:777", "main.js"]);
    }

    #[test]
    fn a_debug_command_line_refuses_what_cannot_be_debugged() {
        let tools = Tools {
            which: &which_all,
            os: Os::Unix,
        };
        let old = versioned("4.1.12", "30.5.2");
        let err = debug_command_line(
            &one_test(TestFramework::Vitest),
            old.path(),
            None,
            &tools,
            1,
        )
        .unwrap_err();
        assert!(matches!(err, CommandError::CannotDebug(_)), "{err}");
        let dir = versioned("5.1.1", "30.5.2");
        let cannot = |c: &RunConfig| {
            matches!(
                debug_command_line(c, dir.path(), None, &tools, 1),
                Err(CommandError::CannotDebug(_))
            )
        };
        assert!(cannot(&one_test(TestFramework::Playwright)));
        assert!(cannot(&config(RunKind::NpmScript {
            script: "dev".into()
        })));
        // No file, or two files: one worker per file would find the port taken.
        assert!(cannot(&config(RunKind::Test {
            framework: TestFramework::Vitest,
            scope: TestScope::default(),
        })));
        assert!(cannot(&config(RunKind::Test {
            framework: TestFramework::Vitest,
            scope: TestScope {
                files: vec!["a.test.ts".into(), "b.test.ts".into()],
                tests: Vec::new(),
            },
        })));
        // The same file named twice is still one file.
        assert!(!cannot(&config(RunKind::Test {
            framework: TestFramework::Vitest,
            scope: TestScope {
                files: vec!["a.test.ts".into()],
                tests: vec![TestRef {
                    file: "a.test.ts".into(),
                    name: vec!["x".into()],
                    line: None,
                }],
            },
        })));
    }

    #[test]
    fn name_patterns_escape_and_keep_placeholders_open() {
        assert_eq!(
            test_name_pattern(&[vec!["a (b)".into(), "c.d".into()], vec!["x".into()]], " "),
            r"^(?:a \(b\) c\.d(?: .*)?|x(?: .*)?)$"
        );
        assert_eq!(
            test_name_pattern(&[vec!["math".into(), "adds %d and $b".into()]], " > "),
            r"^(?:math > adds .* and .*(?: > .*)?)$"
        );
    }
}
