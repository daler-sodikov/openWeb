import { describe, expect, it } from "vitest";

import type { TodoFile } from "../ipc/bindings";
import { itemCount, patternChoices, todoRows } from "./todo-model";

const item = (line: number, tag: string, pattern: number) => ({
  line,
  column: 3,
  tag,
  text: `${tag} text`,
  pattern,
});

const files: TodoFile[] = [
  { path: "a.ts", items: [item(1, "TODO", 0), item(5, "FIXME", 1)] },
  { path: "b.ts", items: [item(2, "FIXME", 1)] },
  { path: "c.ts", items: [] },
];

describe("todoRows", () => {
  it("groups markers under their file and skips files without any", () => {
    const rows = todoRows(files, null);
    expect(rows.map((r) => r.kind)).toEqual(["file", "item", "item", "file", "item"]);
    expect(rows[0]).toEqual({ kind: "file", path: "a.ts", count: 2 });
    expect(itemCount(rows)).toBe(3);
  });

  it("keeps only the chosen pattern and drops files left empty", () => {
    const rows = todoRows(files, 0);
    expect(rows).toHaveLength(2);
    expect(rows[0]).toEqual({ kind: "file", path: "a.ts", count: 1 });
    expect(todoRows(files, 7)).toEqual([]);
  });
});

describe("patternChoices", () => {
  it("lists each pattern once, labelled by its tag, in settings order", () => {
    expect(patternChoices(files)).toEqual([
      { pattern: 0, label: "TODO" },
      { pattern: 1, label: "FIXME" },
    ]);
  });
});
