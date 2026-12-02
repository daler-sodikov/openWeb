import { describe, expect, it } from "vitest";

import type { DirEntry } from "../ipc/bindings";
import { TreeView } from "./tree-view";

const entry = (name: string, kind: "file" | "directory"): DirEntry => ({
  name,
  path: name,
  kind,
  ignored: false,
});

function mount(): { element: HTMLElement; tree: TreeView } {
  const element = document.createElement("div");
  document.body.append(element);
  const tree = new TreeView(element, {
    listDir: () => Promise.resolve([]),
    openFile: () => undefined,
    onError: () => undefined,
  });
  return { element, tree };
}

const suffixes = (element: HTMLElement): (string | null)[] =>
  [
    ...element.querySelectorAll<HTMLElement>("[data-testid='tree-row'], [data-testid='tree-root']"),
  ].map((row) => row.querySelector(".ui-tree-suffix")?.textContent ?? null);

describe("TreeView row suffix", () => {
  it("shows the project path on the project row and 'library root' on node_modules only", () => {
    const { element, tree } = mount();
    tree.setRoot(
      [entry("node_modules", "directory"), entry("src", "directory"), entry("a.ts", "file")],
      { name: "demo", path: "~/work/demo" },
    );
    // Project row, node_modules, src, a.ts.
    expect(suffixes(element)).toEqual(["~/work/demo", "library root", null, null]);
  });

  it("has no suffix at all without a project row", () => {
    const { element, tree } = mount();
    tree.setRoot([entry("node_modules", "directory"), entry("a.ts", "file")]);
    expect(suffixes(element)).toEqual(["library root", null]);
    expect(element.querySelectorAll(".ui-tree-suffix")).toHaveLength(1);
  });
});
