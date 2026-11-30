//! The commands of the package managers (install, add, remove, update,
//! outdated) as arguments, and what `outdated` prints as typed data. Pure
//! logic: nothing here starts a process or reads the network.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::{DependencyKind, PackageManager};

/// What to do with the dependencies of a package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackageOp {
    /// Install what `package.json` and the lock file declare.
    Install,
    /// Add packages (`name` or `name@range`) to a dependency section.
    Add {
        /// The packages.
        names: Vec<String>,
        /// The section they go to.
        kind: DependencyKind,
    },
    /// Remove packages.
    Remove {
        /// The packages.
        names: Vec<String>,
    },
    /// Update the given packages, or all of them when empty.
    Update {
        /// The packages.
        names: Vec<String>,
    },
    /// List the packages with a newer version (reads the registry).
    Outdated,
}

/// The package a command applies to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageTarget {
    /// Project-relative folder, `/` separators; empty for the root.
    pub dir: String,
    /// Its `name`, which workspace selectors need.
    pub name: Option<String>,
    /// The project declares workspaces.
    pub workspaces: bool,
    /// Yarn 2 and later (`.yarnrc.yml`), which names some commands
    /// differently from Yarn 1.
    pub yarn_berry: bool,
}

/// A command ready to start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedCommand {
    /// Arguments after the manager's program name.
    pub args: Vec<String>,
    /// Project-relative folder to run in, `/` separators, empty for the root.
    pub cwd: String,
}

/// Why a command cannot be planned.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlanError {
    /// A package name is empty, has a space or looks like an option.
    #[error("`{0}` is not a package name")]
    BadName(String),
    /// Add and remove need at least one package.
    #[error("name at least one package")]
    NoPackages,
    /// The manager cannot do it.
    #[error("{0}")]
    Unsupported(String),
    /// A workspace package without a `name` cannot be selected.
    #[error("the package in `{0}` has no name, so {1} cannot select it")]
    NoPackageName(String, &'static str),
}

fn check_names(names: &[String]) -> Result<(), PlanError> {
    if names.is_empty() {
        return Err(PlanError::NoPackages);
    }
    check_optional_names(names)
}

fn check_optional_names(names: &[String]) -> Result<(), PlanError> {
    for name in names {
        // A leading dash would be read as an option, a space as two words.
        if name.is_empty() || name.starts_with('-') || name.chars().any(char::is_whitespace) {
            return Err(PlanError::BadName(name.clone()));
        }
    }
    Ok(())
}

/// The arguments and folder of `op` for `manager` on `target`.
///
/// Workspace packages are selected the way each manager does it: npm
/// `--workspace <name>`, pnpm `--filter <name>`, Yarn `workspace <name>`,
/// Bun by running in the package's folder. The root of a pnpm workspace
/// needs `--workspace-root`.
pub fn plan(
    manager: PackageManager,
    op: &PackageOp,
    target: &PackageTarget,
) -> Result<PlannedCommand, PlanError> {
    let child = !target.dir.is_empty();
    let mut args: Vec<String> = Vec::new();
    let mut cwd = String::new();
    let name = || {
        target
            .name
            .clone()
            .ok_or_else(|| PlanError::NoPackageName(target.dir.clone(), manager.program()))
    };

    // The part before the verb.
    match manager {
        PackageManager::Yarn if child && target.workspaces => {
            args.extend(["workspace".to_owned(), name()?]);
        }
        PackageManager::Bun if child => cwd.clone_from(&target.dir),
        _ => {}
    }

    // The verb and what depends on it.
    let mut tail: Vec<String> = Vec::new();
    match op {
        PackageOp::Install => args.push("install".into()),
        PackageOp::Add { names, kind } => {
            check_names(names)?;
            match manager {
                PackageManager::Npm => {
                    args.push("install".into());
                    tail.push(
                        match kind {
                            DependencyKind::Dependencies => "--save-prod",
                            DependencyKind::Dev => "--save-dev",
                            DependencyKind::Optional => "--save-optional",
                            DependencyKind::Peer => "--save-peer",
                        }
                        .into(),
                    );
                }
                PackageManager::Pnpm | PackageManager::Yarn | PackageManager::Bun => {
                    args.push("add".into());
                    let flag = match (manager, kind) {
                        (_, DependencyKind::Dependencies) => None,
                        (PackageManager::Bun, DependencyKind::Dev) => Some("--dev"),
                        (PackageManager::Bun, DependencyKind::Optional) => Some("--optional"),
                        (PackageManager::Bun, DependencyKind::Peer) => Some("--peer"),
                        (_, DependencyKind::Dev) => Some("-D"),
                        (_, DependencyKind::Optional) => Some("-O"),
                        (_, DependencyKind::Peer) => Some("-P"),
                    };
                    tail.extend(flag.map(str::to_owned));
                }
            }
            tail.extend(names.iter().cloned());
        }
        PackageOp::Remove { names } => {
            check_names(names)?;
            args.push(
                match manager {
                    PackageManager::Npm => "uninstall",
                    _ => "remove",
                }
                .into(),
            );
            tail.extend(names.iter().cloned());
        }
        PackageOp::Update { names } => {
            check_optional_names(names)?;
            args.push(
                match manager {
                    PackageManager::Yarn if !target.yarn_berry => "upgrade",
                    PackageManager::Yarn => "up",
                    _ => "update",
                }
                .into(),
            );
            tail.extend(names.iter().cloned());
        }
        PackageOp::Outdated => {
            match manager {
                PackageManager::Npm => args.extend(["outdated".into(), "--json".into()]),
                PackageManager::Pnpm => {
                    args.extend(["outdated".into(), "--format".into(), "json".into()]);
                }
                PackageManager::Yarn if target.yarn_berry => {
                    return Err(PlanError::Unsupported(
                        "Yarn 2 and later has no `outdated` command".into(),
                    ));
                }
                PackageManager::Yarn => args.extend(["outdated".into(), "--json".into()]),
                PackageManager::Bun => args.push("outdated".into()),
            };
        }
    }

    // The workspace selector, after the verb.
    if child {
        match manager {
            PackageManager::Npm if target.workspaces => {
                args.extend(["--workspace".to_owned(), name()?]);
            }
            PackageManager::Pnpm if target.workspaces => {
                args.extend(["--filter".to_owned(), name()?]);
            }
            _ => {}
        }
    } else if manager == PackageManager::Pnpm
        && target.workspaces
        && matches!(op, PackageOp::Add { .. } | PackageOp::Remove { .. })
    {
        // pnpm refuses to add to the root of a workspace without this.
        args.push("--workspace-root".into());
    }
    args.extend(tail);
    Ok(PlannedCommand { args, cwd })
}

/// A package with a newer version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutdatedPackage {
    /// Package name.
    pub name: String,
    /// The installed version, if installed.
    pub current: Option<String>,
    /// The newest version the declared range allows.
    pub wanted: Option<String>,
    /// The newest version.
    pub latest: Option<String>,
    /// The section it is declared in, when the manager says.
    pub kind: Option<DependencyKind>,
}

/// Why `outdated` printed nothing usable.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the output of `{program} outdated` could not be read: {reason}")]
pub struct OutdatedParseError {
    /// The manager's program.
    pub program: &'static str,
    /// What was wrong.
    pub reason: String,
}

fn text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)?
        .as_str()
        .filter(|s| !s.is_empty() && *s != "N/A" && *s != "-")
        .map(str::to_owned)
}

fn kind_named(name: &str) -> Option<DependencyKind> {
    match name {
        "dependencies" => Some(DependencyKind::Dependencies),
        "devDependencies" => Some(DependencyKind::Dev),
        "peerDependencies" => Some(DependencyKind::Peer),
        "optionalDependencies" => Some(DependencyKind::Optional),
        _ => None,
    }
}

/// Reads what `outdated` printed on stdout. Empty output is an empty list
/// (npm and pnpm print nothing, or `{}`, when everything is current).
pub fn parse_outdated(
    manager: PackageManager,
    stdout: &str,
) -> Result<Vec<OutdatedPackage>, OutdatedParseError> {
    let fail = |reason: String| OutdatedParseError {
        program: manager.program(),
        reason,
    };
    let mut found: BTreeMap<String, OutdatedPackage> = BTreeMap::new();
    match manager {
        PackageManager::Npm | PackageManager::Pnpm => {
            if stdout.trim().is_empty() {
                return Ok(Vec::new());
            }
            let json: Value = serde_json::from_str(stdout).map_err(|e| fail(e.to_string()))?;
            let Some(map) = json.as_object() else {
                return Err(fail("not a JSON object".into()));
            };
            // npm prints `{"error": {"code", "summary", "detail"}}` when it
            // could not ask the registry.
            if let Some(error) = map.get("error").filter(|e| e.get("code").is_some()) {
                let said = ["summary", "detail"]
                    .iter()
                    .filter_map(|k| error.get(k).and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join(" ");
                let code = error.get("code").and_then(Value::as_str).unwrap_or("error");
                return Err(fail(format!("{code} {said}").trim().to_owned()));
            }
            for (name, entry) in map {
                // npm lists one entry per dependent package in a workspace;
                // the first is enough for the name's versions.
                let entry = match entry {
                    Value::Array(items) => items.first(),
                    other => Some(other),
                };
                let Some(entry) = entry else { continue };
                found.insert(
                    name.clone(),
                    OutdatedPackage {
                        name: name.clone(),
                        current: text(entry, "current"),
                        wanted: text(entry, "wanted"),
                        latest: text(entry, "latest"),
                        kind: text(entry, "dependencyType")
                            .as_deref()
                            .and_then(kind_named),
                    },
                );
            }
        }
        PackageManager::Yarn => {
            // Newline-delimited JSON; the `table` line has the packages.
            for line in stdout.lines().filter(|l| !l.trim().is_empty()) {
                let json: Value = serde_json::from_str(line).map_err(|e| fail(e.to_string()))?;
                if json.get("type").and_then(Value::as_str) != Some("table") {
                    continue;
                }
                let head: Vec<&str> = json
                    .pointer("/data/head")
                    .and_then(Value::as_array)
                    .map(|h| h.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                let column = |name: &str| head.iter().position(|h| h.eq_ignore_ascii_case(name));
                let (Some(package), Some(current), Some(wanted), Some(latest)) = (
                    column("Package"),
                    column("Current"),
                    column("Wanted"),
                    column("Latest"),
                ) else {
                    return Err(fail(
                        "the table has no Package/Current/Wanted/Latest".into(),
                    ));
                };
                let kind = column("Package Type");
                for row in json
                    .pointer("/data/body")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let cell = |i: usize| {
                        row.get(i)
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty() && *s != "exotic")
                            .map(str::to_owned)
                    };
                    let Some(name) = cell(package) else { continue };
                    found.insert(
                        name.clone(),
                        OutdatedPackage {
                            name,
                            current: cell(current),
                            wanted: cell(wanted),
                            latest: cell(latest),
                            kind: kind.and_then(cell).as_deref().and_then(kind_named),
                        },
                    );
                }
            }
        }
        PackageManager::Bun => {
            // A table drawn with box characters: Package, Current, Update,
            // Latest; a `(dev)`-like suffix marks the section.
            for line in stdout.lines() {
                let cells: Vec<&str> = line
                    .split('│')
                    .map(str::trim)
                    .filter(|c| !c.is_empty())
                    .collect();
                if cells.len() != 4 || cells[0] == "Package" || !line.trim_start().starts_with('│')
                {
                    continue;
                }
                let (name, kind) = match cells[0].split_once(" (") {
                    Some((name, rest)) => (
                        name,
                        match rest.trim_end_matches(')') {
                            "dev" => Some(DependencyKind::Dev),
                            "peer" => Some(DependencyKind::Peer),
                            "optional" => Some(DependencyKind::Optional),
                            _ => None,
                        },
                    ),
                    None => (cells[0], Some(DependencyKind::Dependencies)),
                };
                let version = |i: usize| Some(cells[i].to_owned()).filter(|v| v != "-");
                found.insert(
                    name.to_owned(),
                    OutdatedPackage {
                        name: name.to_owned(),
                        current: version(1),
                        wanted: version(2),
                        latest: version(3),
                        kind,
                    },
                );
            }
        }
    }
    Ok(found.into_values().collect())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    fn target(dir: &str, name: Option<&str>) -> PackageTarget {
        PackageTarget {
            dir: dir.into(),
            name: name.map(str::to_owned),
            workspaces: true,
            yarn_berry: false,
        }
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|n| (*n).to_owned()).collect()
    }

    fn args(manager: PackageManager, op: &PackageOp, t: &PackageTarget) -> (Vec<String>, String) {
        let planned = plan(manager, op, t).unwrap();
        (planned.args, planned.cwd)
    }

    fn add(list: &[&str], kind: DependencyKind) -> PackageOp {
        PackageOp::Add {
            names: names(list),
            kind,
        }
    }

    #[test]
    fn add_in_the_root_uses_each_managers_words() {
        let root = target("", Some("mono"));
        let dev = add(&["vitest@^3", "zod"], DependencyKind::Dev);
        assert_eq!(
            args(PackageManager::Npm, &dev, &root).0,
            ["install", "--save-dev", "vitest@^3", "zod"]
        );
        assert_eq!(
            args(PackageManager::Pnpm, &dev, &root).0,
            ["add", "--workspace-root", "-D", "vitest@^3", "zod"]
        );
        assert_eq!(
            args(PackageManager::Yarn, &dev, &root).0,
            ["add", "-D", "vitest@^3", "zod"]
        );
        assert_eq!(
            args(PackageManager::Bun, &dev, &root).0,
            ["add", "--dev", "vitest@^3", "zod"]
        );
        let prod = add(&["zod"], DependencyKind::Dependencies);
        assert_eq!(
            args(PackageManager::Npm, &prod, &root).0,
            ["install", "--save-prod", "zod"]
        );
        assert_eq!(args(PackageManager::Bun, &prod, &root).0, ["add", "zod"]);
    }

    #[test]
    fn a_workspace_package_is_selected_the_way_each_manager_does() {
        let app = target("packages/app", Some("@mono/app"));
        let op = add(&["zod"], DependencyKind::Dependencies);
        assert_eq!(
            args(PackageManager::Npm, &op, &app).0,
            ["install", "--workspace", "@mono/app", "--save-prod", "zod"]
        );
        assert_eq!(
            args(PackageManager::Pnpm, &op, &app).0,
            ["add", "--filter", "@mono/app", "zod"]
        );
        assert_eq!(
            args(PackageManager::Yarn, &op, &app).0,
            ["workspace", "@mono/app", "add", "zod"]
        );
        assert_eq!(
            args(PackageManager::Bun, &op, &app),
            (names(&["add", "zod"]), "packages/app".to_owned())
        );
    }

    #[test]
    fn remove_update_and_install() {
        let root = target("", None);
        let remove = PackageOp::Remove {
            names: names(&["zod"]),
        };
        assert_eq!(
            args(PackageManager::Npm, &remove, &root).0,
            ["uninstall", "zod"]
        );
        assert_eq!(
            args(PackageManager::Pnpm, &remove, &root).0,
            ["remove", "--workspace-root", "zod"]
        );
        let all = PackageOp::Update { names: vec![] };
        assert_eq!(args(PackageManager::Npm, &all, &root).0, ["update"]);
        assert_eq!(args(PackageManager::Yarn, &all, &root).0, ["upgrade"]);
        let berry = PackageTarget {
            yarn_berry: true,
            ..root.clone()
        };
        assert_eq!(args(PackageManager::Yarn, &all, &berry).0, ["up"]);
        let some = PackageOp::Update {
            names: names(&["zod"]),
        };
        assert_eq!(args(PackageManager::Bun, &some, &root).0, ["update", "zod"]);
        assert_eq!(
            args(PackageManager::Bun, &PackageOp::Install, &root).0,
            ["install"]
        );
    }

    #[test]
    fn without_workspaces_nothing_selects_a_package() {
        let single = PackageTarget {
            workspaces: false,
            ..target("", Some("solo"))
        };
        let op = add(&["zod"], DependencyKind::Dependencies);
        assert_eq!(args(PackageManager::Pnpm, &op, &single).0, ["add", "zod"]);
    }

    #[test]
    fn names_that_could_be_options_are_refused() {
        let root = target("", None);
        for bad in ["--registry=http://evil", "-D", "", "a b"] {
            let op = add(&[bad], DependencyKind::Dependencies);
            assert_eq!(
                plan(PackageManager::Npm, &op, &root),
                Err(PlanError::BadName(bad.to_owned()))
            );
        }
        let none = PackageOp::Remove { names: vec![] };
        assert_eq!(
            plan(PackageManager::Npm, &none, &root),
            Err(PlanError::NoPackages)
        );
        let named = PackageOp::Update {
            names: names(&["--force"]),
        };
        assert!(plan(PackageManager::Npm, &named, &root).is_err());
    }

    #[test]
    fn a_nameless_workspace_package_cannot_be_selected() {
        let nameless = target("packages/x", None);
        let op = add(&["zod"], DependencyKind::Dependencies);
        assert!(matches!(
            plan(PackageManager::Npm, &op, &nameless),
            Err(PlanError::NoPackageName(..))
        ));
        // Bun runs in the folder and needs no name.
        assert!(plan(PackageManager::Bun, &op, &nameless).is_ok());
    }

    #[test]
    fn outdated_asks_for_machine_readable_output() {
        let root = target("", None);
        assert_eq!(
            args(PackageManager::Npm, &PackageOp::Outdated, &root).0,
            ["outdated", "--json"]
        );
        assert_eq!(
            args(PackageManager::Pnpm, &PackageOp::Outdated, &root).0,
            ["outdated", "--format", "json"]
        );
        assert_eq!(
            args(PackageManager::Yarn, &PackageOp::Outdated, &root).0,
            ["outdated", "--json"]
        );
        let berry = PackageTarget {
            yarn_berry: true,
            ..root
        };
        assert!(matches!(
            plan(PackageManager::Yarn, &PackageOp::Outdated, &berry),
            Err(PlanError::Unsupported(_))
        ));
    }

    #[test]
    fn parses_npm_and_pnpm_json() {
        let npm = r#"{
          "lodash": {"current": "4.17.20", "wanted": "4.17.21", "latest": "4.17.21", "dependent": "app"},
          "left-pad": [{"current": "1.0.0", "wanted": "1.0.0", "latest": "1.3.0"}],
          "missing": {"wanted": "1.0.0", "latest": "2.0.0"}
        }"#;
        let parsed = parse_outdated(PackageManager::Npm, npm).unwrap();
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].name, "left-pad");
        assert_eq!(parsed[0].latest.as_deref(), Some("1.3.0"));
        assert_eq!(parsed[1].name, "lodash");
        assert_eq!(parsed[1].current.as_deref(), Some("4.17.20"));
        assert_eq!(parsed[2].current, None);

        let pnpm = r#"{"typescript":{"current":"5.4.0","latest":"5.6.2","wanted":"5.4.5","isDeprecated":false,"dependencyType":"devDependencies"}}"#;
        let parsed = parse_outdated(PackageManager::Pnpm, pnpm).unwrap();
        assert_eq!(parsed[0].kind, Some(DependencyKind::Dev));
        assert_eq!(parsed[0].wanted.as_deref(), Some("5.4.5"));
    }

    #[test]
    fn nothing_outdated_is_an_empty_list() {
        assert!(parse_outdated(PackageManager::Npm, "").unwrap().is_empty());
        assert!(
            parse_outdated(PackageManager::Pnpm, "{}\n")
                .unwrap()
                .is_empty()
        );
        assert!(parse_outdated(PackageManager::Bun, "").unwrap().is_empty());
        assert!(parse_outdated(PackageManager::Yarn, "").unwrap().is_empty());
    }

    #[test]
    fn an_error_object_is_an_error_with_its_words() {
        let out = r#"{"error":{"code":"ENOTFOUND","summary":"request to https://registry.npmjs.org/x failed","detail":"getaddrinfo ENOTFOUND registry.npmjs.org"}}"#;
        let err = parse_outdated(PackageManager::Npm, out).unwrap_err();
        assert!(err.reason.contains("ENOTFOUND"), "{}", err.reason);
        assert!(err.reason.contains("getaddrinfo"), "{}", err.reason);
        // A package that happens to be called `error` is not one.
        let package = r#"{"error":{"current":"1.0.0","wanted":"1.0.1","latest":"1.0.1"}}"#;
        assert_eq!(
            parse_outdated(PackageManager::Npm, package).unwrap().len(),
            1
        );
    }

    #[test]
    fn unreadable_output_is_an_error_not_an_empty_list() {
        let err = parse_outdated(PackageManager::Npm, "npm ERR! something").unwrap_err();
        assert_eq!(err.program, "npm");
        assert!(parse_outdated(PackageManager::Npm, "[1,2]").is_err());
        assert!(parse_outdated(PackageManager::Yarn, "not json").is_err());
    }

    #[test]
    fn parses_yarn_classic_ndjson() {
        let out = concat!(
            r#"{"type":"info","data":"Color legend"}"#,
            "\n",
            r#"{"type":"table","data":{"head":["Package","Current","Wanted","Latest","Package Type","URL"],"body":[["lodash","4.17.20","4.17.21","4.17.21","dependencies","https://lodash.com"],["jest","29.0.0","29.7.0","30.0.0","devDependencies","https://jestjs.io"]]}}"#,
            "\n"
        );
        let parsed = parse_outdated(PackageManager::Yarn, out).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].name, "jest");
        assert_eq!(parsed[0].kind, Some(DependencyKind::Dev));
        assert_eq!(parsed[1].wanted.as_deref(), Some("4.17.21"));
    }

    #[test]
    fn parses_the_bun_table() {
        let out = "\
┌──────────────────┬─────────┬─────────┬─────────┐
│ Package          │ Current │ Update  │ Latest  │
├──────────────────┼─────────┼─────────┼─────────┤
│ lodash           │ 4.17.20 │ 4.17.21 │ 4.17.21 │
├──────────────────┼─────────┼─────────┼─────────┤
│ typescript (dev) │ 5.4.0   │ 5.4.5   │ 5.6.2   │
└──────────────────┴─────────┴─────────┴─────────┘
";
        let parsed = parse_outdated(PackageManager::Bun, out).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].name, "lodash");
        assert_eq!(parsed[0].kind, Some(DependencyKind::Dependencies));
        assert_eq!(parsed[1].name, "typescript");
        assert_eq!(parsed[1].kind, Some(DependencyKind::Dev));
        assert_eq!(parsed[1].latest.as_deref(), Some("5.6.2"));
    }
}
