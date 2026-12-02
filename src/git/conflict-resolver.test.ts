import { beforeEach, describe, expect, it, vi } from "vitest";

import type { GitConflictFile } from "../ipc/bindings";

const calls: string[] = [];
let file: GitConflictFile;
const gitConflict = vi.fn(() => Promise.resolve({ status: "ok", data: file }));
const gitResolveConflict = vi.fn((path: string, resolutions: unknown): Promise<unknown> => {
  calls.push(`resolve ${path} ${JSON.stringify(resolutions)}`);
  return Promise.resolve({ status: "ok", data: null });
});
const gitStage = vi.fn((paths: string[]) => {
  calls.push(`stage ${paths.join(",")}`);
  return Promise.resolve({ status: "ok", data: null });
});
vi.mock("../ipc/bindings", () => ({
  commands: { gitConflict, gitResolveConflict, gitStage },
}));

const { ConflictResolver } = await import("./conflict-resolver");

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

function hunk(ours: string, theirs: string) {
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

function conflicted(overrides: Partial<GitConflictFile> = {}): GitConflictFile {
  return {
    path: "src/a.ts",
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
      { text: "bottom\n", hunk: null },
    ],
    ...overrides,
  };
}

async function open(host: Partial<ConstructorParameters<typeof ConflictResolver>[1]> = {}) {
  const resolver = new ConflictResolver("src/a.ts", {
    notify: () => undefined,
    openFile: () => undefined,
    reloadOpen: () => undefined,
    ...host,
  });
  resolver.open();
  await resolver.load();
  await settle();
  const q = (testid: string, index = 0): HTMLElement => {
    const el = resolver.element.querySelectorAll<HTMLElement>(`[data-testid="${testid}"]`)[index];
    if (!el) throw new Error(`no ${testid} ${String(index)}`);
    return el;
  };
  const btn = (testid: string, index = 0) => q(testid, index) as HTMLButtonElement;
  const area = (testid: string, index = 0) => q(testid, index) as HTMLTextAreaElement;
  return { resolver, q, btn, area };
}

beforeEach(() => {
  calls.length = 0;
  file = conflicted();
  document.body.replaceChildren();
});

describe("ConflictResolver", () => {
  it("shows every conflict in three panes and keeps Mark resolved off", async () => {
    const { q, btn, area } = await open();
    expect(document.querySelectorAll('[data-testid="cr-hunk"]')).toHaveLength(2);
    expect(q("cr-ours").textContent).toBe("a1\n");
    expect(q("cr-theirs").textContent).toBe("b1\n");
    expect(area("cr-result").value).toBe("");
    expect(q("cr-status").textContent).toContain("2 unresolved");
    expect(btn("cr-resolve").disabled).toBe(true);
  });

  it("resolves two hunks differently, then writes and stages only on the button", async () => {
    const reloaded: string[] = [];
    const { resolver, q, btn, area } = await open({ reloadOpen: (p) => reloaded.push(p) });
    btn("cr-accept-ours", 0).click();
    expect(area("cr-result", 0).value).toBe("a1\n");
    expect(btn("cr-resolve").disabled).toBe(true);
    btn("cr-accept-theirs", 1).click();
    expect(q("cr-status").textContent).toContain("all resolved");
    expect(calls).toEqual([]);

    btn("cr-resolve").click();
    await settle();
    expect(calls).toEqual([
      `resolve src/a.ts ${JSON.stringify([
        { choice: "edited", text: "a1\n" },
        { choice: "edited", text: "b2\n" },
      ])}`,
      "stage src/a.ts",
    ]);
    expect(reloaded).toEqual(["src/a.ts"]);
    expect(resolver.isClosed).toBe(true);
  });

  it("takes what the user types in the result", async () => {
    const { btn, area } = await open();
    const first = area("cr-result", 0);
    first.value = "mine\n";
    first.dispatchEvent(new Event("input"));
    btn("cr-accept-both", 1).click();
    expect(area("cr-result", 1).value).toBe("a2\nb2\n");
    btn("cr-resolve").click();
    await settle();
    expect(calls[0]).toContain(JSON.stringify({ choice: "edited", text: "mine\n" }));
  });

  it("moves between conflicts with Alt+Down and Alt+Up, and settles with Alt+1", async () => {
    const { resolver, q, area } = await open();
    expect(q("cr-status").textContent).toContain("Conflict 1 of 2");
    resolver.element.dispatchEvent(
      new KeyboardEvent("keydown", { key: "ArrowDown", altKey: true, bubbles: true }),
    );
    expect(q("cr-status").textContent).toContain("Conflict 2 of 2");
    resolver.element.dispatchEvent(
      new KeyboardEvent("keydown", { key: "1", code: "Digit1", altKey: true, bubbles: true }),
    );
    expect(area("cr-result", 1).value).toBe("a2\n");
    resolver.element.dispatchEvent(
      new KeyboardEvent("keydown", { key: "ArrowUp", altKey: true, bubbles: true }),
    );
    expect(q("cr-status").textContent).toContain("Conflict 1 of 2");
  });

  it("keeps the dialog open and says why when Rust refuses", async () => {
    gitResolveConflict.mockImplementationOnce(() =>
      Promise.resolve({ status: "error", error: { kind: "conflict", message: "stale" } }),
    );
    const { resolver, q, btn } = await open();
    btn("cr-accept-ours", 0).click();
    btn("cr-accept-ours", 1).click();
    btn("cr-resolve").click();
    await settle();
    expect(resolver.isClosed).toBe(false);
    expect(q("cr-error").hidden).toBe(false);
    expect(calls).toEqual([]);
  });

  it("explains a file the core says to resolve by hand, and does not offer to stage it", async () => {
    file = conflicted({ manual: "binary", parts: [] });
    const opened: string[] = [];
    const { q, btn } = await open({ openFile: (p) => opened.push(p) });
    expect(q("cr-manual").textContent).toContain("binary file");
    expect(btn("cr-resolve").disabled).toBe(true);
    btn("cr-open-file").click();
    expect(opened).toEqual(["src/a.ts"]);
  });
});
