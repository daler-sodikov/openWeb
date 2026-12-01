import { describe, expect, it, vi } from "vitest";

// Only the pure functions are tested here; the section's own IPC calls are
// covered by the Playwright test.
vi.mock("../ipc/bindings", () => ({ commands: {} }));

const { stashRows, stashSummary } = await import("./stash-section");

const stash = (id: string, message: string, branch = "main") => ({
  id,
  index: 0,
  branch,
  message,
  time: 1_700_000_000,
});
const file = (path: string, kind: "modified" | "added" | "deleted" | "untracked" = "modified") => ({
  path,
  kind,
});

describe("stashRows", () => {
  const a = stash("a".repeat(40), "first");
  const b = stash("b".repeat(40), "second");

  it("lists one row per stash when none is open", () => {
    const rows = stashRows([a, b], new Map(), new Set(), null);
    expect(rows.map((r) => r.kind)).toEqual(["stash", "stash"]);
    expect(rows.every((r) => r.kind === "stash" && !r.expanded && !r.confirming)).toBe(true);
  });

  it("puts the files of an open stash right below it", () => {
    const files = new Map([[a.id, [file("src/a.ts"), file("b.txt", "untracked")]]]);
    const rows = stashRows([a, b], files, new Set([a.id]), null);
    expect(rows.map((r) => (r.kind === "stash" ? r.stash.message : r.file.path))).toEqual([
      "first",
      "src/a.ts",
      "b.txt",
      "second",
    ]);
    expect(rows[0]).toMatchObject({ kind: "stash", expanded: true });
  });

  it("shows an open stash without its files until they are known", () => {
    const rows = stashRows([a], new Map(), new Set([a.id]), null);
    expect(rows).toHaveLength(1);
    expect(rows[0]).toMatchObject({ expanded: true });
  });

  it("marks only the stash whose drop is waiting for an answer", () => {
    const rows = stashRows([a, b], new Map(), new Set(), b.id);
    expect(rows.map((r) => r.kind === "stash" && r.confirming)).toEqual([false, true]);
  });

  it("is empty for no stashes", () => {
    expect(stashRows([], new Map(), new Set(), null)).toEqual([]);
  });
});

describe("stashSummary", () => {
  it("names the message and where it was made", () => {
    const s = stashSummary(stash("c".repeat(40), "half done", "feature/x"));
    expect(s.title).toBe("half done");
    expect(s.meta.startsWith("on feature/x, ")).toBe(true);
  });

  it("copes with a missing branch and message", () => {
    const s = stashSummary(stash("d".repeat(40), "", ""));
    expect(s.title).toBe("(no message)");
    expect(s.meta.startsWith("on ")).toBe(false);
  });
});
