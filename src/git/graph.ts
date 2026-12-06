// Drawing of the commit graph's lanes. Rust decides which lane every commit
// is in and which lines enter and leave its row (`GitGraphRow`); this only
// turns those columns into coordinates.
import type { GitGraphRow } from "../ipc/bindings";

/** Width of a lane and height of a row, in pixels. */
export const LANE_WIDTH = 12;
export const ROW_HEIGHT = 22;
/** Lane colors repeat after this many lanes (see `.graph-lane-N` in the styles). */
export const LANE_COLORS = 8;

export interface Segment {
  x1: number;
  y1: number;
  x2: number;
  y2: number;
  /** The lane whose color the line has. */
  lane: number;
}

export interface RowDrawing {
  lines: Segment[];
  dot: { x: number; y: number; lane: number; merge: boolean };
}

/** Horizontal center of a column. */
export function laneX(column: number): number {
  return column * LANE_WIDTH + LANE_WIDTH / 2;
}

/** CSS class of a lane's color. */
export function laneClass(column: number): string {
  return `graph-lane-${String(column % LANE_COLORS)}`;
}

/**
 * The lines of a row: straight lines through it, lines from the row above that
 * end at the commit's dot (the top half), and lines from the dot to its parents
 * in the row below (the bottom half).
 */
export function rowSegments(row: GitGraphRow, height = ROW_HEIGHT): RowDrawing {
  const mid = height / 2;
  const dotX = laneX(row.lane);
  const lines: Segment[] = [];
  for (const c of row.passing) {
    lines.push({ x1: laneX(c), y1: 0, x2: laneX(c), y2: height, lane: c });
  }
  for (const c of row.incoming) {
    lines.push({ x1: laneX(c), y1: 0, x2: dotX, y2: mid, lane: c });
  }
  for (const c of row.outgoing) {
    lines.push({ x1: dotX, y1: mid, x2: laneX(c), y2: height, lane: c });
  }
  return { lines, dot: { x: dotX, y: mid, lane: row.lane, merge: row.parents > 1 } };
}

/** Columns the graph column needs for `rows` (at least one). */
export function graphColumns(rows: readonly GitGraphRow[]): number {
  let width = 1;
  for (const row of rows) width = Math.max(width, row.width);
  return width;
}
