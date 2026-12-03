import { describe, expect, it } from "vitest";

import type { GitGraphRow } from "../ipc/bindings";
import { graphColumns, LANE_COLORS, laneClass, laneX, ROW_HEIGHT, rowSegments } from "./graph";

function row(partial: Partial<GitGraphRow>): GitGraphRow {
  return {
    id: "a".repeat(40),
    shortId: "aaaaaaaa",
    author: "Ada",
    email: "ada@example.com",
    time: 1,
    subject: "x",
    parents: 1,
    refs: [],
    lane: 0,
    passing: [],
    incoming: [],
    outgoing: [],
    width: 1,
    ...partial,
  };
}

describe("rowSegments", () => {
  it("draws a plain commit as a dot with a line below it", () => {
    const { lines, dot } = rowSegments(row({ outgoing: [0] }));
    expect(dot).toEqual({ x: laneX(0), y: ROW_HEIGHT / 2, lane: 0, merge: false });
    expect(lines).toEqual([
      { x1: laneX(0), y1: ROW_HEIGHT / 2, x2: laneX(0), y2: ROW_HEIGHT, lane: 0 },
    ]);
  });

  it("joins the line from above to the dot and sends one line to each parent", () => {
    const { lines, dot } = rowSegments(
      row({ lane: 0, incoming: [0], outgoing: [0, 1], parents: 2 }),
    );
    expect(dot.merge).toBe(true);
    expect(lines).toHaveLength(3);
    // From above: straight into the dot.
    expect(lines[0]).toMatchObject({ x1: laneX(0), y1: 0, x2: laneX(0), y2: ROW_HEIGHT / 2 });
    // To the second parent: bends right into lane 1.
    expect(lines[2]).toMatchObject({
      x1: laneX(0),
      y1: ROW_HEIGHT / 2,
      x2: laneX(1),
      y2: ROW_HEIGHT,
    });
  });

  it("lets other lanes run straight through the row", () => {
    const { lines } = rowSegments(row({ lane: 1, passing: [0, 2], incoming: [1], outgoing: [1] }));
    const through = lines.filter((l) => l.y1 === 0 && l.y2 === ROW_HEIGHT);
    expect(through.map((l) => l.lane)).toEqual([0, 2]);
  });

  it("bends a merged branch's line into the commit from its own lane", () => {
    // A commit in lane 0 that two lanes ended at: lane 1's line comes in
    // from the top right.
    const { lines } = rowSegments(row({ lane: 0, incoming: [0, 1], outgoing: [0] }));
    expect(lines.find((l) => l.lane === 1)).toMatchObject({
      x1: laneX(1),
      y1: 0,
      x2: laneX(0),
      y2: ROW_HEIGHT / 2,
    });
  });
});

describe("graphColumns and laneClass", () => {
  it("is as wide as the widest row, and at least one column", () => {
    expect(graphColumns([])).toBe(1);
    expect(graphColumns([row({ width: 2 }), row({ width: 5 }), row({ width: 3 })])).toBe(5);
  });

  it("repeats lane colors after the palette", () => {
    expect(laneClass(0)).toBe("graph-lane-0");
    expect(laneClass(LANE_COLORS)).toBe("graph-lane-0");
    expect(laneClass(LANE_COLORS + 3)).toBe("graph-lane-3");
  });
});
