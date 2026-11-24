//! A gutter-style single-test run, a suite run and "rerun failed" against
//! the real Vitest 3, 4 and 5 (B-T22): each must run exactly the chosen
//! tests and skip the rest. Vitest 3 and 4 match `-t` against names joined
//! with a space, Vitest 5 against names joined with " > ".
//!
//! The tools come from `fixtures/test-runners/variants/vitest-<major>`
//! (`bun install --cwd fixtures/test-runners/variants/vitest-3`, and 4, 5).
//! A test whose variant or Node is missing says so and passes without
//! running anything.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ferrule_run_debug::{
    NodeKind, Os, RunConfig, RunKind, TestFramework, TestNode, TestRef, TestReport, TestScope,
    TestStatus, Tools, command_line, parse_jest_report,
};

const FILE: &str = "src/math.test.ts";

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/test-runners")
}

fn on_path(name: &str) -> Option<PathBuf> {
    let file = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(&file))
        .find(|path| path.is_file())
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// A copy of the fixture's sources inside the variant, so Node finds the
/// variant's `node_modules` in a parent folder. `None` (with a message)
/// when the tools are not installed.
fn project(major: u32) -> Option<(tempfile::TempDir, String)> {
    if on_path("node").is_none() {
        eprintln!("skipped: node is not on PATH");
        return None;
    }
    let variant = fixture().join(format!("variants/vitest-{major}"));
    let installed = variant.join("node_modules/vitest/package.json");
    let Ok(text) = std::fs::read_to_string(&installed) else {
        eprintln!(
            "skipped: Vitest {major} is not installed (bun install --cwd fixtures/test-runners/variants/vitest-{major})"
        );
        return None;
    };
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    let version = json["version"].as_str().unwrap().to_owned();
    assert!(
        version.starts_with(&format!("{major}.")),
        "variant vitest-{major} has Vitest {version}"
    );
    let dir = tempfile::Builder::new()
        .prefix(".run-")
        .tempdir_in(&variant)
        .unwrap();
    copy_dir(&fixture().join("src"), &dir.path().join("src"));
    std::fs::copy(
        fixture().join("vitest.config.ts"),
        dir.path().join("vitest.config.ts"),
    )
    .unwrap();
    std::fs::write(dir.path().join("package.json"), r#"{ "type": "module" }"#).unwrap();
    Some((dir, version))
}

/// Runs Vitest the way Ferrule does and parses its report.
fn run(dir: &Path, scope: TestScope, label: &str) -> TestReport {
    let config = RunConfig {
        id: "t".into(),
        name: "t".into(),
        kind: RunKind::Test {
            framework: TestFramework::Vitest,
            scope,
        },
        cwd: String::new(),
        args: Vec::new(),
        env: BTreeMap::new(),
        package_manager: None,
    };
    let report = dir.join("report.json");
    let tools = Tools {
        which: &on_path,
        os: if cfg!(windows) { Os::Windows } else { Os::Unix },
    };
    let line = command_line(&config, dir, Some(&report), &tools).unwrap();
    let output = std::process::Command::new(&line.program)
        .args(&line.args)
        .envs(line.env.iter().cloned())
        .current_dir(&line.cwd)
        .output()
        .unwrap();
    let json = std::fs::read_to_string(&report).unwrap_or_else(|e| {
        panic!(
            "{label}: no report ({e}) from {}\n{}\n{}",
            line.display(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    parse_jest_report(&json).unwrap_or_else(|e| panic!("{label}: bad report: {e}"))
}

fn tests_with(report: &TestReport, status: TestStatus) -> Vec<Vec<String>> {
    fn walk(node: &TestNode, status: TestStatus, out: &mut Vec<Vec<String>>) {
        if node.kind == NodeKind::Test && node.status == status {
            out.push(node.full_name.clone());
        }
        for child in &node.children {
            walk(child, status, out);
        }
    }
    let mut out = Vec::new();
    for file in &report.files {
        walk(file, status, &mut out);
    }
    out.sort();
    out
}

fn name(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|p| (*p).to_owned()).collect()
}

fn tests(names: &[&[&str]]) -> TestScope {
    TestScope {
        files: Vec::new(),
        tests: names
            .iter()
            .map(|n| TestRef {
                file: FILE.into(),
                name: name(n),
                line: None,
            })
            .collect(),
    }
}

fn check(major: u32) {
    let Some((dir, version)) = project(major) else {
        return;
    };
    let dir = dir.path();
    let label = |what: &str| format!("Vitest {version}, {what}");

    // A gutter run of one test.
    let report = run(dir, tests(&[&["math", "adds"]]), &label("one test"));
    assert_eq!(
        tests_with(&report, TestStatus::Passed),
        [name(&["math", "adds"])],
        "{}",
        label("one test: passed")
    );
    assert!(
        tests_with(&report, TestStatus::Failed).is_empty(),
        "{}",
        label("one test: failed")
    );
    assert_eq!(report.counts(), (1, 0, 4), "{}", label("one test: counts"));

    // A gutter run of a suite runs every test below it, and only those.
    let report = run(dir, tests(&[&["math", "tables"]]), &label("a suite"));
    assert_eq!(report.counts(), (2, 0, 3), "{}", label("a suite: counts"));

    // The whole file, then "rerun failed" with what its report says failed.
    let report = run(
        dir,
        TestScope {
            files: vec![FILE.into()],
            tests: Vec::new(),
        },
        &label("the file"),
    );
    assert_eq!(report.counts(), (3, 1, 1), "{}", label("the file: counts"));
    let failed = report.failed_tests(dir);
    assert_eq!(failed.len(), 1, "{failed:?}");
    let report = run(
        dir,
        TestScope {
            files: Vec::new(),
            tests: failed,
        },
        &label("rerun failed"),
    );
    assert_eq!(
        tests_with(&report, TestStatus::Failed),
        [name(&["math", "divides"])],
        "{}",
        label("rerun failed")
    );
    assert_eq!(
        report.counts(),
        (0, 1, 4),
        "{}",
        label("rerun failed: counts")
    );
}

#[test]
fn vitest_3_runs_exactly_the_chosen_tests() {
    check(3);
}

#[test]
fn vitest_4_runs_exactly_the_chosen_tests() {
    check(4);
}

#[test]
fn vitest_5_runs_exactly_the_chosen_tests() {
    check(5);
}
