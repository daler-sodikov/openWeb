import { describe, expect, it } from "vitest";

import { isOverflowing, overflowEntries, type TabItem } from "./tab-model";

const item = (path: string, dirty = false): TabItem => ({
  path,
  name: path.split("/").pop() ?? path,
  dirty,
  readOnly: false,
  active: false,
});

describe("isOverflowing", () => {
  it("is false when the tabs fit, or the width is not known yet", () => {
    expect(isOverflowing(300, 300)).toBe(false);
    expect(isOverflowing(301, 300)).toBe(false);
    expect(isOverflowing(500, 0)).toBe(false);
  });
  it("is true when the strip scrolls", () => {
    expect(isOverflowing(302, 300)).toBe(true);
  });
});

describe("overflowEntries", () => {
  it("lists every tab in order and marks the modified ones", () => {
    const entries = overflowEntries([item("src/a.ts"), item("src/b.ts", true)]);
    expect(entries).toEqual([
      { label: "a.ts", index: 0 },
      { label: "b.ts", index: 1, shortcut: "●" },
    ]);
  });
  it("adds the folder to names that appear twice", () => {
    const entries = overflowEntries([item("a/index.ts"), item("b/index.ts"), item("main.ts")]);
    expect(entries.map((e) => e.label)).toEqual(["index.ts — a", "index.ts — b", "main.ts"]);
  });
});
