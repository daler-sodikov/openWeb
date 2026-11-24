import { describe, expect, it } from "vitest";

import { countSeverities, indentLevels, leadingColumns, trackMarkers } from "./chrome-model";

describe("countSeverities", () => {
  it("counts errors and warnings and ignores the rest", () => {
    expect(
      countSeverities(["error", "warning", "error", "information", "hint", "warning", "warning"]),
    ).toEqual({ errors: 2, warnings: 3 });
    expect(countSeverities([])).toEqual({ errors: 0, warnings: 0 });
  });
});

describe("trackMarkers", () => {
  it("places a line proportionally from the first to the last line", () => {
    const markers = trackMarkers(
      [
        { line: 1, severity: "error" },
        { line: 11, severity: "warning" },
        { line: 21, severity: "error" },
      ],
      21,
    );
    expect(markers).toEqual([
      { percent: 0, severity: "error" },
      { percent: 100, severity: "error" },
      { percent: 50, severity: "warning" },
    ]);
  });
  it("keeps one marker per line, and the error wins over the warning", () => {
    const markers = trackMarkers(
      [
        { line: 5, severity: "warning" },
        { line: 5, severity: "error" },
        { line: 5, severity: "warning" },
      ],
      10,
    );
    expect(markers.map((m) => m.severity)).toEqual(["error"]);
  });
  it("drops lines outside the document and severities that are not drawn", () => {
    expect(
      trackMarkers(
        [
          { line: 0, severity: "error" },
          { line: 99, severity: "error" },
          { line: 2, severity: "hint" },
          { line: 2, severity: "information" },
        ],
        10,
      ),
    ).toEqual([]);
  });
  it("handles a one-line document and an empty one", () => {
    expect(trackMarkers([{ line: 1, severity: "error" }], 1)).toEqual([
      { percent: 0, severity: "error" },
    ]);
    expect(trackMarkers([{ line: 1, severity: "error" }], 0)).toEqual([]);
  });
  it("is limited, errors first", () => {
    const items = Array.from({ length: 50 }, (_, i) => ({
      line: i + 1,
      severity: i % 2 === 0 ? ("warning" as const) : ("error" as const),
    }));
    const markers = trackMarkers(items, 50, 10);
    expect(markers).toHaveLength(10);
    expect(markers.every((m) => m.severity === "error")).toBe(true);
  });
});

describe("indent guides", () => {
  it("measures leading white space, tabs to the next tab stop", () => {
    expect(leadingColumns("    x", 4)).toBe(4);
    expect(leadingColumns("\tx", 4)).toBe(4);
    expect(leadingColumns("  \tx", 4)).toBe(4);
    expect(leadingColumns("x", 4)).toBe(0);
  });
  it("gives one guide per whole indent unit", () => {
    expect(indentLevels("        return a;", 2, 2)).toBe(4);
    expect(indentLevels("   x", 2, 2)).toBe(1);
    expect(indentLevels("\t\tx", 4, 4)).toBe(2);
    expect(indentLevels("x", 2, 2)).toBe(0);
  });
  it("gives none to blank lines or a unit of zero", () => {
    expect(indentLevels("      ", 2, 2)).toBe(0);
    expect(indentLevels("", 2, 2)).toBe(0);
    expect(indentLevels("    x", 0, 4)).toBe(0);
  });
});
