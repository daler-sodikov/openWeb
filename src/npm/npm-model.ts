// What the Dependencies window shows, derived from the package model Rust
// sends. Only arranging and wording: Rust reads package.json, finds the
// installed versions, detects the package manager and asks the registry.
import type {
  DependencyKind,
  OutdatedPackage,
  OutdatedReport,
  PackageDependency,
  PackageInfo,
  PackageModel,
} from "../ipc/bindings";

/** The sections of package.json in the order the window lists them. */
export const KIND_ORDER: readonly DependencyKind[] = ["dependencies", "dev", "peer", "optional"];

export const KIND_LABEL: Record<DependencyKind, string> = {
  dependencies: "dependencies",
  dev: "devDependencies",
  peer: "peerDependencies",
  optional: "optionalDependencies",
};

/** One row of the dependency list: a section header or a dependency. */
export type DepRow =
  | { type: "group"; kind: DependencyKind; label: string; count: number }
  | { type: "dep"; dep: PackageDependency };

/** The dependencies of a package under one header per non-empty section. */
export function depRows(info: PackageInfo | undefined): DepRow[] {
  if (!info) return [];
  const rows: DepRow[] = [];
  for (const kind of KIND_ORDER) {
    const deps = info.dependencies.filter((d) => d.kind === kind);
    if (deps.length === 0) continue;
    rows.push({ type: "group", kind, label: KIND_LABEL[kind], count: deps.length });
    for (const dep of deps) rows.push({ type: "dep", dep });
  }
  return rows;
}

/** Every package of the project: the root first, then the workspace packages. */
export function allPackages(model: PackageModel): PackageInfo[] {
  return [model.root, ...model.packages];
}

/** The name of a package, or its folder when it has none. */
export function packageTitle(info: PackageInfo): string {
  return info.name ?? (info.dir === "" ? "(root)" : info.dir);
}

/** The package in `dir`, or the root. */
export function packageIn(model: PackageModel, dir: string): PackageInfo {
  return allPackages(model).find((p) => p.dir === dir) ?? model.root;
}

export type InstalledState = "ok" | "missing" | "workspace";

/** The installed version of a dependency, as the row shows it. */
export function installedView(dep: PackageDependency): { text: string; state: InstalledState } {
  if (dep.workspace) return { text: dep.installed ?? "workspace", state: "workspace" };
  if (dep.installed === null || dep.installed === undefined) {
    return { text: "not installed", state: "missing" };
  }
  return { text: dep.installed, state: "ok" };
}

/** The packages of an outdated report by name. */
export function indexOutdated(report: OutdatedReport | undefined): Map<string, OutdatedPackage> {
  return new Map((report?.packages ?? []).map((p) => [p.name, p]));
}

/** The badge of an outdated package: what is newer, and what an update gives. */
export function outdatedView(
  entry: OutdatedPackage | undefined,
): { text: string; title: string } | null {
  if (!entry) return null;
  const current = entry.current ?? "?";
  const wanted = entry.wanted ?? null;
  const latest = entry.latest ?? null;
  if (latest === null && wanted === null) return null;
  const text = latest === null ? `update ${wanted ?? ""}` : `latest ${latest}`;
  const title = `installed ${current}; update gives ${wanted ?? "no change"}; latest ${latest ?? "unknown"}`;
  return { text, title };
}

/** Package names typed in the add field: separated by spaces or commas. */
export function parseNames(text: string): string[] {
  return text
    .split(/[\s,]+/)
    .map((n) => n.trim())
    .filter((n) => n.length > 0);
}

/** The manager line of the header. */
export function managerText(model: PackageModel): string {
  if (!model.manager) return "no package manager found";
  const name = model.manager;
  if (model.managerSource === "field") return `${name} (packageManager field)`;
  return model.lockfile ? `${name} (${model.lockfile})` : name;
}
