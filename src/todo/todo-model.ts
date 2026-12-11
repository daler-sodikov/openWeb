// The TODO window's rows. Rust finds and orders the markers; this only
// filters them by pattern and lays them out as file rows and item rows.
import type { TodoFile, TodoItem } from "../ipc/bindings";

export type TodoRow =
  { kind: "file"; path: string; count: number } | { kind: "item"; path: string; item: TodoItem };

/** A pattern of the settings, labelled with the first tag it matched. */
export interface PatternChoice {
  pattern: number;
  label: string;
}

/** Patterns that have at least one marker, in settings order. */
export function patternChoices(files: readonly TodoFile[]): PatternChoice[] {
  const labels = new Map<number, string>();
  for (const file of files) {
    for (const item of file.items) {
      if (!labels.has(item.pattern)) labels.set(item.pattern, item.tag);
    }
  }
  return [...labels]
    .map(([pattern, label]) => ({ pattern, label }))
    .sort((a, b) => a.pattern - b.pattern);
}

/** Rows grouped by file; `pattern` keeps only that pattern's markers (null keeps all). */
export function todoRows(files: readonly TodoFile[], pattern: number | null): TodoRow[] {
  const rows: TodoRow[] = [];
  for (const file of files) {
    const items = pattern === null ? file.items : file.items.filter((i) => i.pattern === pattern);
    if (items.length === 0) continue;
    rows.push({ kind: "file", path: file.path, count: items.length });
    for (const item of items) rows.push({ kind: "item", path: file.path, item });
  }
  return rows;
}

/** Markers among the rows. */
export function itemCount(rows: readonly TodoRow[]): number {
  return rows.filter((row) => row.kind === "item").length;
}
