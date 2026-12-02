import { describe, expect, it } from "vitest";

import type { DirEntry } from "../ipc/bindings";
import { flattenTree, isLibraryRoot, visibleRange } from "./tree-model";

const dir = (path: string): DirEntry => ({
  name: path.split("/").pop() ?? path,
  path,
  kind: "directory",
  ignored: false,
});
const file = (path: string): DirEntry => ({
  name: path.split("/").pop() ?? path,
  path,
  kind: "file",
  ignored: false,
});

describe("flattenTree", () => {
  const root = [dir("src"), dir("docs"), file("README.md")];
  const children = new Map<string, DirEntry[]>([
    ["src", [dir("src/lib"), file("src/main.ts")]],
    ["src/lib", [file("src/lib/a.ts")]],
  ]);

  it("shows only the root when nothing is expanded", () => {
    expect(flattenTree(root, children, new Set()).map((r) => r.entry.path)).toEqual([
      "src",
      "docs",
      "README.md",
    ]);
  });

  it("nests expanded, loaded directories with depth", () => {
    const rows = flattenTree(root, children, new Set(["src", "src/lib", "docs"]));
    expect(rows.map((r) => [r.entry.path, r.depth, r.expanded])).toEqual([
      ["src", 0, true],
      ["src/lib", 1, true],
      ["src/lib/a.ts", 2, false],
      ["src/main.ts", 1, false],
      ["docs", 0, true], // expanded but not loaded yet
      ["README.md", 0, false],
    ]);
  });

  it("hides children of collapsed parents", () => {
    const rows = flattenTree(root, children, new Set(["src/lib"]));
    expect(rows.map((r) => r.entry.path)).toEqual(["src", "docs", "README.md"]);
  });
});

describe("visibleRange", () => {
  it("covers the viewport plus overscan, clamped", () => {
    expect(visibleRange(0, 100, 20, 1000, 2)).toEqual({ start: 0, end: 7 });
    expect(visibleRange(2000, 100, 20, 1000, 2)).toEqual({ start: 98, end: 107 });
    expect(visibleRange(19_990, 100, 20, 1000, 2)).toEqual({ start: 997, end: 1000 });
    expect(visibleRange(0, 100, 20, 0)).toEqual({ start: 0, end: 0 });
  });
});

describe("the project root row", () => {
  const entries = [dir("node_modules"), dir("src"), file("a.ts")];
  const kids = new Map<string, DirEntry[]>([["src", [file("src/b.ts")]]]);

  it("comes first, is open, and pushes every row one level in", () => {
    const rows = flattenTree(entries, kids, new Set(["src"]), { name: "app", path: "/work/app" });
    expect(rows.map((r) => [r.entry.path, r.depth, r.root === true])).toEqual([
      ["", 0, true],
      ["node_modules", 1, false],
      ["src", 1, false],
      ["src/b.ts", 2, false],
      ["a.ts", 1, false],
    ]);
    expect(rows[0]?.expanded).toBe(true);
    expect(rows[0]?.entry.name).toBe("app");
  });

  it("is absent when no project is given", () => {
    const rows = flattenTree(entries, kids, new Set());
    expect(rows.some((r) => r.root)).toBe(false);
    expect(rows[0]?.depth).toBe(0);
  });
});

describe("isLibraryRoot", () => {
  const row = (entry: DirEntry) => ({ entry, depth: 1, expanded: false });
  it("is true for the top-level node_modules only", () => {
    expect(isLibraryRoot(row(dir("node_modules")))).toBe(true);
    expect(isLibraryRoot(row(dir("packages/a/node_modules")))).toBe(false);
    expect(isLibraryRoot(row(file("node_modules")))).toBe(false);
    expect(isLibraryRoot(row(dir("src")))).toBe(false);
  });
});
