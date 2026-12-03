// Virtualized project tree. Only rows inside the viewport (plus overscan)
// exist in the DOM; directory contents are loaded lazily from Rust.
import type { DirEntry } from "../ipc/bindings";
import { fileIcon, uiIcon } from "../ui/icons";
import { treeRow } from "../ui/primitives/rows";
import {
  flattenTree,
  isLibraryRoot,
  type TreeRoot,
  type TreeRow,
  visibleRange,
} from "./tree-model";
import "./tree-chrome.css";

/** Used when the stylesheet's `--ui-row-height` cannot be read (tests without CSS). */
const FALLBACK_ROW_HEIGHT = 24;

/** The row height of the design (`--ui-row-height`): rows are placed by index, so the code must use the CSS value, not a copy of it. */
function readRowHeight(): number {
  const value = Number.parseFloat(
    getComputedStyle(document.documentElement).getPropertyValue("--ui-row-height"),
  );
  return Number.isFinite(value) && value > 0 ? value : FALLBACK_ROW_HEIGHT;
}

export interface TreeHost {
  listDir(path: string): Promise<DirEntry[]>;
  openFile(path: string): void;
  onError(message: string): void;
  /** Git status class of a row (`modified`, `untracked`, `changed` folder…). */
  gitClass?(path: string, directory: boolean): string | null;
}

export class TreeView {
  private root: DirEntry[] = [];
  private readonly children = new Map<string, DirEntry[]>();
  private readonly expanded = new Set<string>();
  private rows: TreeRow[] = [];
  private project: TreeRoot | undefined;
  private selected: string | null = null;
  private readonly spacer: HTMLElement;
  private frame = 0;
  private readonly rowHeight = readRowHeight();

  constructor(
    private readonly element: HTMLElement,
    private readonly host: TreeHost,
  ) {
    element.setAttribute("role", "tree");
    element.tabIndex = 0;
    this.spacer = document.createElement("div");
    this.spacer.className = "tree-spacer";
    element.replaceChildren(this.spacer);
    element.addEventListener("scroll", () => {
      this.requestRender();
    });
    element.addEventListener("keydown", (event) => {
      this.onKey(event);
    });
    new ResizeObserver(() => {
      this.requestRender();
    }).observe(element);
  }

  /** `project` adds the project's own row (name, muted path) at the top. */
  setRoot(entries: DirEntry[], project?: TreeRoot): void {
    this.root = entries;
    this.project = project;
    this.children.clear();
    this.expanded.clear();
    this.selected = null;
    this.element.scrollTop = 0;
    this.refresh();
  }

  async toggle(path: string): Promise<void> {
    if (this.expanded.has(path)) {
      this.expanded.delete(path);
    } else {
      this.expanded.add(path);
      if (!this.children.has(path)) {
        try {
          this.children.set(path, await this.host.listDir(path));
        } catch (error: unknown) {
          this.expanded.delete(path);
          this.host.onError(error instanceof Error ? error.message : String(error));
        }
      }
    }
    this.refresh();
  }

  /**
   * Re-lists the parent directories of changed paths (only those already
   * loaded) and forgets removed directories.
   */
  async refreshPaths(paths: readonly string[], removed: readonly string[]): Promise<void> {
    for (const path of removed) {
      for (const key of [...this.children.keys()]) {
        if (key === path || key.startsWith(`${path}/`)) this.children.delete(key);
      }
      for (const key of [...this.expanded]) {
        if (key === path || key.startsWith(`${path}/`)) this.expanded.delete(key);
      }
    }
    const parents = new Set(
      paths.map((p) => (p.includes("/") ? p.slice(0, p.lastIndexOf("/")) : "")),
    );
    for (const dir of parents) {
      if (dir !== "" && !this.children.has(dir)) continue;
      try {
        const entries = await this.host.listDir(dir);
        if (dir === "") this.root = entries;
        else this.children.set(dir, entries);
      } catch {
        // The directory itself was removed; its parent's listing handles it.
        this.children.delete(dir);
      }
    }
    this.refresh();
  }

  private refresh(): void {
    this.rows = flattenTree(this.root, this.children, this.expanded, this.project);
    this.spacer.style.height = `${String(this.rows.length * this.rowHeight)}px`;
    this.render();
  }

  /** Redraws the visible rows (e.g. after a Git status change). */
  redraw(): void {
    this.requestRender();
  }

  private requestRender(): void {
    if (this.frame) return;
    this.frame = requestAnimationFrame(() => {
      this.frame = 0;
      this.render();
    });
  }

  private render(): void {
    const { start, end } = visibleRange(
      this.element.scrollTop,
      this.element.clientHeight || 600,
      this.rowHeight,
      this.rows.length,
    );
    const items: HTMLElement[] = [];
    for (let i = start; i < end; i++) {
      const row = this.rows[i];
      if (row) items.push(this.renderRow(row, i));
    }
    this.spacer.replaceChildren(...items);
    // The tree keeps the keyboard (its rows are not focusable), so the screen
    // reader is told which row is current instead.
    const current = items.find((item) => item.getAttribute("aria-selected") === "true");
    if (current) this.element.setAttribute("aria-activedescendant", current.id);
    else this.element.removeAttribute("aria-activedescendant");
  }

  private renderRow(row: TreeRow, index: number): HTMLElement {
    const { entry } = row;
    const isDirectory = entry.kind === "directory";
    // `exactOptionalPropertyTypes`: leave `suffix` out rather than pass undefined.
    const suffix = row.root ? this.project?.path : isLibraryRoot(row) ? "library root" : undefined;
    const handle = treeRow({
      label: entry.name,
      depth: row.depth,
      icon: fileIcon(entry.name, isDirectory, row.expanded),
      expandable: isDirectory && row.root !== true,
      expanded: row.expanded,
      selected: entry.path === this.selected,
      muted: entry.ignored,
      ...(suffix === undefined ? {} : { suffix }),
      onActivate: () => {
        if (row.root) return;
        this.selected = entry.path;
        this.activate(entry);
      },
      // The chevron toggles without selecting; the row's own click also
      // toggles a folder through `activate`, and the chevron stops its click
      // from reaching it.
      onToggle: () => {
        void this.toggle(entry.path);
      },
    });
    const el = handle.element;
    // Rows are never focused: a focused row would be thrown away by the next
    // render and the keyboard would drop to the page. The tree element keeps
    // focus and handles the keys once (`onKey`).
    el.removeAttribute("tabindex");
    el.id = `tree-row-${String(index)}`;
    if (isDirectory && !row.root) {
      el.querySelector(".ui-tree-chevron")?.replaceChildren(uiIcon("chevron-right"));
    }
    el.classList.add("tree-row", `tree-${entry.kind}`);
    el.querySelector(".ui-tree-label")?.classList.add("tree-label");
    if (row.root) {
      el.classList.add("tree-root");
      el.dataset.testid = "tree-root";
    } else {
      el.dataset.testid = "tree-row";
      el.dataset.path = entry.path;
    }
    if (isLibraryRoot(row)) el.dataset.library = "true";
    if (entry.path === this.selected) el.classList.add("selected");
    if (entry.ignored) {
      el.classList.add("ignored");
      el.dataset.ignored = "true";
    }
    const git = row.root ? null : this.host.gitClass?.(entry.path, isDirectory);
    if (git) {
      el.classList.add(`git-${git}`);
      el.dataset.git = git;
    }
    if (git === "conflicted") {
      // More than a color: a badge and a name for screen readers (P3R-T15).
      const badge = document.createElement("span");
      badge.className = "tree-badge";
      badge.dataset.testid = "tree-conflict";
      badge.textContent = "!";
      badge.title = "Merge conflict";
      el.setAttribute("aria-description", "Merge conflict");
      el.append(badge);
    }
    el.style.top = `${String(index * this.rowHeight)}px`;
    return el;
  }

  private activate(entry: DirEntry): void {
    // The project's own row is always open.
    if (entry.path === "") return;
    if (entry.kind === "directory") void this.toggle(entry.path);
    else {
      this.render();
      this.host.openFile(entry.path);
    }
  }

  private onKey(event: KeyboardEvent): void {
    const index = this.rows.findIndex((r) => r.entry.path === this.selected);
    const row = this.rows[index];
    const select = (i: number) => {
      const target = this.rows[Math.max(0, Math.min(i, this.rows.length - 1))];
      if (!target) return;
      this.selected = target.entry.path;
      const top = i * this.rowHeight;
      if (top < this.element.scrollTop) this.element.scrollTop = top;
      else if (top + this.rowHeight > this.element.scrollTop + this.element.clientHeight)
        this.element.scrollTop = top + this.rowHeight - this.element.clientHeight;
      this.render();
    };
    switch (event.key) {
      case "ArrowDown":
        select(index + 1);
        break;
      case "ArrowUp":
        select(index <= 0 ? 0 : index - 1);
        break;
      case "ArrowRight":
        if (row?.entry.kind === "directory" && !row.expanded) void this.toggle(row.entry.path);
        break;
      case "ArrowLeft":
        if (row?.expanded && !row.root) void this.toggle(row.entry.path);
        break;
      case "Enter":
        if (row) this.activate(row.entry);
        break;
      default:
        return;
    }
    event.preventDefault();
  }
}
