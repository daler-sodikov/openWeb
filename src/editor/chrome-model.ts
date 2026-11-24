// The numbers behind the editor chrome (M6-5), without a DOM: the counts of
// the inspection widget, the places of the scrollbar markers and the indent
// levels of the guides. Diagnostics come from Rust; nothing is analysed here.
import type { Severity } from "../ipc/bindings";

/** Counts shown by the inspection widget at the top right. */
export interface InspectionCounts {
  errors: number;
  warnings: number;
}

/** Counts errors and warnings; information and hints are not counted. */
export function countSeverities(severities: readonly Severity[]): InspectionCounts {
  let errors = 0;
  let warnings = 0;
  for (const severity of severities) {
    if (severity === "error") errors += 1;
    else if (severity === "warning") warnings += 1;
  }
  return { errors, warnings };
}

/** A tick on the scrollbar track. */
export interface TrackMarker {
  /** Distance from the top of the track, 0 to 100. */
  percent: number;
  severity: "error" | "warning";
}

/**
 * Scrollbar markers for diagnostics given as `(line, severity)`, line numbers
 * starting at 1. One marker per line and severity; an error hides the warning
 * on the same line. At most `limit` markers, errors first, so a file with
 * thousands of warnings does not build thousands of elements.
 */
export function trackMarkers(
  items: readonly { line: number; severity: Severity }[],
  totalLines: number,
  limit = 400,
): TrackMarker[] {
  if (totalLines < 1) return [];
  const byLine = new Map<number, "error" | "warning">();
  for (const { line, severity } of items) {
    if (severity !== "error" && severity !== "warning") continue;
    if (line < 1 || line > totalLines) continue;
    if (byLine.get(line) === "error") continue;
    byLine.set(line, severity);
  }
  const markers: TrackMarker[] = [...byLine.entries()]
    .map(([line, severity]) => ({
      percent: totalLines === 1 ? 0 : ((line - 1) / (totalLines - 1)) * 100,
      severity,
    }))
    .sort(
      (a, b) =>
        (a.severity === b.severity ? 0 : a.severity === "error" ? -1 : 1) || a.percent - b.percent,
    );
  return markers.slice(0, limit);
}

/** Width in columns of the leading white space of `text` (a tab counts as `tabSize`). */
export function leadingColumns(text: string, tabSize: number): number {
  let columns = 0;
  for (const char of text) {
    if (char === " ") columns += 1;
    else if (char === "\t") columns += tabSize - (columns % tabSize);
    else break;
  }
  return columns;
}

/**
 * How many indent guides a line gets: whole indent units of leading white
 * space. A line with no text (white space only) gets none, so blank lines do
 * not break the guides into pieces by themselves.
 */
export function indentLevels(text: string, unitColumns: number, tabSize: number): number {
  if (unitColumns < 1 || text.trim() === "") return 0;
  return Math.floor(leadingColumns(text, tabSize) / unitColumns);
}
