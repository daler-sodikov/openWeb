import { describe, expect, it } from "vitest";

import type { PackageDependency, PackageInfo } from "../ipc/bindings";
import {
  depRows,
  indexOutdated,
  installedView,
  outdatedView,
  packageTitle,
  parseNames,
} from "./npm-model";

function dep(
  name: string,
  kind: PackageDependency["kind"],
  installed: string | null = "1.0.0",
  workspace = false,
): PackageDependency {
  return { name, kind, range: "^1.0.0", installed, workspace };
}

function info(dependencies: PackageDependency[]): PackageInfo {
  return {
    dir: "packages/app",
    name: "@mono/app",
    version: "0.1.0",
    private: false,
    scripts: [],
    dependencies,
    error: null,
  };
}

describe("depRows", () => {
  it("puts one header before each non-empty section, in package.json order", () => {
    const rows = depRows(info([dep("a", "dev"), dep("b", "dependencies"), dep("c", "dev")]));
    expect(
      rows.map((r) => (r.type === "group" ? `# ${r.label} (${String(r.count)})` : r.dep.name)),
    ).toEqual(["# dependencies (1)", "b", "# devDependencies (2)", "a", "c"]);
  });

  it("is empty without a package or without dependencies", () => {
    expect(depRows(undefined)).toEqual([]);
    expect(depRows(info([]))).toEqual([]);
  });
});

describe("installedView", () => {
  it("shows the version, a missing install and a workspace package", () => {
    expect(installedView(dep("a", "dependencies", "2.1.0"))).toEqual({
      text: "2.1.0",
      state: "ok",
    });
    expect(installedView(dep("a", "dependencies", null))).toEqual({
      text: "not installed",
      state: "missing",
    });
    expect(installedView(dep("a", "dependencies", "1.2.0", true)).state).toBe("workspace");
  });
});

describe("outdatedView", () => {
  it("names the latest version and explains the rest in the title", () => {
    const view = outdatedView({
      name: "typescript",
      current: "5.4.0",
      wanted: "5.4.5",
      latest: "5.6.2",
      kind: "dev",
    });
    expect(view?.text).toBe("latest 5.6.2");
    expect(view?.title).toContain("update gives 5.4.5");
  });

  it("shows nothing for a package that is not in the report", () => {
    expect(outdatedView(undefined)).toBeNull();
    expect(indexOutdated(undefined).size).toBe(0);
  });
});

describe("names", () => {
  it("parses names separated by spaces or commas and keeps scopes and ranges", () => {
    expect(parseNames("  zod, @types/node@^20  react ")).toEqual([
      "zod",
      "@types/node@^20",
      "react",
    ]);
    expect(parseNames("   ")).toEqual([]);
  });

  it("falls back to the folder, then to the root", () => {
    expect(packageTitle({ ...info([]), name: null })).toBe("packages/app");
    expect(packageTitle({ ...info([]), name: null, dir: "" })).toBe("(root)");
  });
});
