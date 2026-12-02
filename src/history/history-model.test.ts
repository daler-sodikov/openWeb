import { describe, expect, it } from "vitest";

import type { HistoryRevision } from "../ipc/bindings";
import { previousRevision, revisionTitle, sizeLabel } from "./history-model";

const rev = (id: number, path: string, over: Partial<HistoryRevision> = {}): HistoryRevision => ({
  id,
  path,
  timeMs: id,
  size: 10,
  trigger: "save",
  label: null,
  ...over,
});

function at(list: HistoryRevision[], index: number): HistoryRevision {
  const item = list[index];
  if (!item) throw new Error(`no revision at ${String(index)}`);
  return item;
}

describe("history rows", () => {
  it("shows the label, else why the revision was taken", () => {
    expect(revisionTitle(rev(1, "a", { label: "before refactor" }))).toBe("before refactor");
    expect(revisionTitle(rev(1, "a"))).toBe("Saved");
    expect(revisionTitle(rev(1, "a", { trigger: "rollback" }))).toBe("Rollback");
  });

  it("formats sizes", () => {
    expect(sizeLabel(10)).toBe("10 B");
    expect(sizeLabel(2048)).toBe("2.0 KB");
  });

  it("finds the previous revision of the same file in a newest-first list", () => {
    const list = [rev(5, "a"), rev(4, "b"), rev(3, "a"), rev(2, "b")];
    expect(previousRevision(list, at(list, 0))?.id).toBe(3);
    expect(previousRevision(list, at(list, 1))?.id).toBe(2);
    expect(previousRevision(list, at(list, 3))).toBeNull();
  });
});
