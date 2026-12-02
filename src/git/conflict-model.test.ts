import { describe, expect, test } from "vitest";

import type { GitConflictFile, GitConflictHunk } from "../ipc/bindings";
import { contextNear, manualMessage, ResolverState, resolverParts } from "./conflict-model";

function hunk(ours: string, theirs: string): GitConflictHunk {
  return {
    ours,
    theirs,
    base: null,
    oursLabel: "HEAD",
    theirsLabel: "feature",
    startLine: 0,
    endLine: 0,
  };
}

function file(overrides: Partial<GitConflictFile> = {}): GitConflictFile {
  return {
    path: "a.ts",
    kind: "text",
    manual: null,
    base: null,
    ours: null,
    theirs: null,
    parts: [
      { text: "top\n", hunk: null },
      { text: null, hunk: hunk("a1\n", "b1\n") },
      { text: "middle\n", hunk: null },
      { text: null, hunk: hunk("a2\n", "b2\n") },
    ],
    ...overrides,
  };
}

describe("resolverParts", () => {
  test("numbers the hunks in file order and keeps the text between them", () => {
    const parts = resolverParts(file());
    expect(parts.map((p) => p.kind)).toEqual(["text", "hunk", "text", "hunk"]);
    expect(parts.flatMap((p) => (p.kind === "hunk" ? [p.index] : []))).toEqual([0, 1]);
  });
});

describe("ResolverState", () => {
  test("starts with every hunk unresolved and sends nothing", () => {
    const state = new ResolverState(file());
    expect(state.count).toBe(2);
    expect(state.unresolved).toBe(2);
    expect(state.complete).toBe(false);
    expect(state.resolutions()).toBeNull();
    expect(state.result(0)).toBeNull();
  });

  test("accepts ours, theirs and both (ours first) per hunk", () => {
    const state = new ResolverState(file());
    state.accept(0, "ours");
    expect(state.result(0)).toBe("a1\n");
    state.accept(1, "both");
    expect(state.result(1)).toBe("a2\nb2\n");
    expect(state.acceptedAs(1)).toBe("both");
    state.accept(0, "theirs");
    expect(state.result(0)).toBe("b1\n");
    expect(state.acceptedAs(0)).toBe("theirs");
  });

  test("two hunks resolved differently produce one edited resolution each", () => {
    const state = new ResolverState(file());
    state.accept(0, "ours");
    expect(state.complete).toBe(false);
    state.accept(1, "theirs");
    expect(state.resolutions()).toEqual([
      { choice: "edited", text: "a1\n" },
      { choice: "edited", text: "b2\n" },
    ]);
  });

  test("editing the result settles the hunk with the typed text", () => {
    const state = new ResolverState(file());
    state.edit(0, "mine\n");
    expect(state.acceptedAs(0)).toBe("edited");
    expect(state.result(0)).toBe("mine\n");
    expect(state.unresolved).toBe(1);
  });

  test("an empty edit is a resolution, not an unresolved hunk", () => {
    const state = new ResolverState(file());
    state.edit(0, "");
    expect(state.unresolved).toBe(1);
    expect(state.result(0)).toBe("");
  });

  test("next and previous wrap around", () => {
    const state = new ResolverState(file());
    expect(state.step(1)).toBe(1);
    expect(state.step(1)).toBe(0);
    expect(state.step(-1)).toBe(1);
  });

  test("a file without hunks has nothing to step to", () => {
    const state = new ResolverState(file({ parts: [] }));
    expect(state.count).toBe(0);
    expect(state.step(1)).toBe(0);
    expect(state.complete).toBe(true);
  });
});

describe("manualMessage", () => {
  test("is null when the core could parse the file", () => {
    expect(manualMessage(file())).toBeNull();
  });

  test("says what to do for each manual kind", () => {
    for (const manual of [
      "addAdd",
      "deleteModify",
      "bothDeleted",
      "binary",
      "malformedMarkers",
    ] as const) {
      expect(manualMessage(file({ manual }))).toMatch(/stage/i);
    }
  });
});

describe("contextNear", () => {
  test("keeps short text whole", () => {
    expect(contextNear("a\nb\n", "before")).toEqual({ text: "a\nb\n", hidden: 0 });
  });

  test("keeps the lines nearest the conflict", () => {
    const text = "1\n2\n3\n4\n5\n";
    expect(contextNear(text, "before", 2)).toEqual({ text: "4\n5\n", hidden: 3 });
    expect(contextNear(text, "after", 2)).toEqual({ text: "1\n2\n", hidden: 3 });
  });

  test("counts a last line without a newline", () => {
    expect(contextNear("1\n2\n3", "before", 2)).toEqual({ text: "2\n3", hidden: 1 });
  });

  test("an empty text shows nothing", () => {
    expect(contextNear("", "after")).toEqual({ text: "", hidden: 0 });
  });
});
