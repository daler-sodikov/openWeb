import type { DirEntry } from "../ipc/bindings";

/** One visible row of the project tree. */
export interface TreeRow {
  entry: DirEntry;
  depth: number;
  expanded: boolean;
  /** The project's own row at the top: always open, not part of any listing. */
  root?: boolean;
}

/** The project shown as the first row of the tree. */
export interface TreeRoot {
  name: string;
  /** Where the project is on disk, shown muted next to the name. */
  path: string;
}

/** `node_modules` at the top of the project is labelled as a library root. */
export function isLibraryRoot(row: TreeRow): boolean {
  return row.entry.kind === "directory" && row.entry.path === "node_modules";
}

/**
 * Flattens the loaded part of the tree into visible rows. Children of an
 * expanded directory that have not been loaded yet are simply absent.
 */
export function flattenTree(
  root: readonly DirEntry[],
  children: ReadonlyMap<string, readonly DirEntry[]>,
  expanded: ReadonlySet<string>,
  project?: TreeRoot,
): TreeRow[] {
  const rows: TreeRow[] = [];
  if (project) {
    rows.push({
      entry: { name: project.name, path: "", kind: "directory", ignored: false },
      depth: 0,
      expanded: true,
      root: true,
    });
  }
  const base = project ? 1 : 0;
  const visit = (entries: readonly DirEntry[], depth: number) => {
    for (const entry of entries) {
      const isOpen = entry.kind === "directory" && expanded.has(entry.path);
      rows.push({ entry, depth, expanded: isOpen });
      const kids = isOpen ? children.get(entry.path) : undefined;
      if (kids) visit(kids, depth + 1);
    }
  };
  visit(root, base);
  return rows;
}

/** Index range of rows to render for a scroll position (with overscan). */
export function visibleRange(
  scrollTop: number,
  viewportHeight: number,
  rowHeight: number,
  rowCount: number,
  overscan = 8,
): { start: number; end: number } {
  const start = Math.max(0, Math.floor(scrollTop / rowHeight) - overscan);
  const end = Math.min(rowCount, Math.ceil((scrollTop + viewportHeight) / rowHeight) + overscan);
  return { start, end: Math.max(start, end) };
}
