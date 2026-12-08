import { describe, expect, it } from "vitest";

import type { BookmarkInfo } from "../ipc/bindings";
import {
  bookmarksOf,
  digitOfKey,
  gotoDigit,
  locationLabel,
  markerGlyph,
  sortedBookmarks,
} from "./bookmarks-model";

function bm(id: number, path: string, line: number, mnemonic: number | null = null): BookmarkInfo {
  return { id, path, line, mnemonic, description: "", stale: false };
}

describe("bookmarks model", () => {
  it("reads the digit of a goto action", () => {
    expect(gotoDigit("gotoBookmark0")).toBe(0);
    expect(gotoDigit("gotoBookmark9")).toBe(9);
    expect(gotoDigit("nextBookmark")).toBeNull();
  });

  it("filters one file in line order and sorts all by file then line", () => {
    const all = [bm(1, "b.ts", 5), bm(2, "a.ts", 9), bm(3, "a.ts", 2)];
    expect(bookmarksOf(all, "a.ts").map((b) => b.id)).toEqual([3, 2]);
    expect(sortedBookmarks(all).map((b) => b.id)).toEqual([3, 2, 1]);
    expect(all.map((b) => b.id)).toEqual([1, 2, 3]);
  });

  it("labels with a one-based line and shows the mnemonic", () => {
    expect(locationLabel(bm(1, "src/a.ts", 11))).toBe("src/a.ts:12");
    expect(markerGlyph(bm(1, "a", 0))).toBe("⚑");
    expect(markerGlyph(bm(1, "a", 0, 0))).toBe("0");
    expect(markerGlyph(bm(1, "a", 0, 7))).toBe("7");
  });

  it("recognizes digit keys only", () => {
    expect(digitOfKey("3")).toBe(3);
    expect(digitOfKey("a")).toBeNull();
    expect(digitOfKey("10")).toBeNull();
    expect(digitOfKey("Escape")).toBeNull();
  });
});
