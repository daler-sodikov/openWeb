// The Stashes section of the Commit window: stash the changes (with a message,
// untracked files optional), list the stashes, expand one to see its files,
// open a file's diff, Apply, Pop and Drop (which asks first). All Git work is
// in Rust; this shows what it answers.
import { commands, type GitStash, type GitStashFile } from "../ipc/bindings";
import { errorMessage, unwrap } from "../ipc/result";
import { VirtualList } from "../ui/virtual-list";

const ROW = 24;
const LIST_HEIGHT = "150px";

export type StashRow =
  | { kind: "stash"; stash: GitStash; expanded: boolean; confirming: boolean }
  | { kind: "file"; stash: GitStash; file: GitStashFile };

/**
 * Rows of the list: each stash, followed by its files when it is expanded
 * and they are known. `confirming` is the id of the stash whose Drop waits
 * for the user's answer.
 */
export function stashRows(
  stashes: readonly GitStash[],
  files: ReadonlyMap<string, readonly GitStashFile[]>,
  expanded: ReadonlySet<string>,
  confirming: string | null,
): StashRow[] {
  const rows: StashRow[] = [];
  for (const stash of stashes) {
    const open = expanded.has(stash.id);
    rows.push({ kind: "stash", stash, expanded: open, confirming: confirming === stash.id });
    if (!open) continue;
    for (const file of files.get(stash.id) ?? []) rows.push({ kind: "file", stash, file });
  }
  return rows;
}

/** What a stash row says: the message, and where and when it was made. */
export function stashSummary(stash: GitStash): { title: string; meta: string } {
  const when = new Date(stash.time * 1000).toLocaleString();
  const branch = stash.branch === "" ? "" : `on ${stash.branch}, `;
  return { title: stash.message === "" ? "(no message)" : stash.message, meta: `${branch}${when}` };
}

const LETTERS: Record<GitStashFile["kind"], string> = {
  conflicted: "C",
  modified: "M",
  added: "A",
  deleted: "D",
  renamed: "R",
  untracked: "U",
  ignored: "I",
};

export interface StashHost {
  showDiff(id: string, path: string): void;
  notify(message: string): void;
}

function button(label: string, testid: string, onClick: () => void): HTMLButtonElement {
  const el = document.createElement("button");
  el.type = "button";
  el.className = "toolbar-button";
  el.dataset.testid = testid;
  el.textContent = label;
  // A row selects on mousedown, which draws the list again; let the button
  // take its own click.
  el.addEventListener("mousedown", (event) => {
    event.stopPropagation();
  });
  el.addEventListener("click", (event) => {
    event.stopPropagation();
    onClick();
  });
  return el;
}

export class StashSection {
  readonly element = document.createElement("div");
  private readonly list: VirtualList<StashRow>;
  private readonly title = document.createElement("div");
  private readonly empty = document.createElement("div");
  private readonly message = document.createElement("input");
  private readonly untracked = document.createElement("input");
  private readonly stashButton = document.createElement("button");
  private readonly error = document.createElement("div");
  private stashes: GitStash[] = [];
  private readonly files = new Map<string, GitStashFile[]>();
  private readonly expanded = new Set<string>();
  private confirming: string | null = null;
  private busy = false;
  private timer: ReturnType<typeof setTimeout> | undefined;

  constructor(private readonly host: StashHost) {
    this.element.className = "commit-stashes";
    this.element.dataset.testid = "stashes";
    this.title.className = "commit-group";
    this.title.dataset.testid = "stashes-title";

    const form = document.createElement("div");
    form.className = "commit-actions";
    this.message.type = "text";
    this.message.className = "commit-message";
    this.message.style.minHeight = "0";
    this.message.style.flex = "1";
    this.message.dataset.testid = "stash-message";
    this.message.placeholder = "Stash message";
    this.message.setAttribute("aria-label", "Stash message");
    this.message.addEventListener("keydown", (event) => {
      if (event.key === "Enter") {
        event.preventDefault();
        void this.push();
      }
    });
    const untrackedLabel = document.createElement("label");
    this.untracked.type = "checkbox";
    this.untracked.dataset.testid = "stash-untracked";
    untrackedLabel.append(this.untracked, " Untracked");
    this.stashButton.type = "button";
    this.stashButton.className = "toolbar-button";
    this.stashButton.dataset.testid = "stash-button";
    this.stashButton.textContent = "Stash";
    this.stashButton.addEventListener("click", () => {
      void this.push();
    });
    form.append(this.message, untrackedLabel, this.stashButton);

    this.list = new VirtualList<StashRow>(
      ROW,
      (row) => this.renderRow(row),
      () => undefined,
      "stash-rows",
    );
    this.list.element.style.height = LIST_HEIGHT;
    this.empty.className = "tool-window-empty";
    this.empty.dataset.testid = "stash-empty";
    this.empty.textContent = "No stashes.";
    this.error.className = "commit-error";
    this.error.dataset.testid = "stash-error";
    this.error.setAttribute("role", "alert");
    this.error.hidden = true;
    this.element.append(this.title, form, this.list.element, this.empty, this.error);
    this.render();
  }

  /** Reads the stashes again (soon: several calls in a row make one read). */
  refreshSoon(): void {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => {
      void this.refresh();
    }, 150);
  }

  async refresh(): Promise<void> {
    try {
      this.stashes = unwrap(await commands.gitStashList());
    } catch {
      // No repository: nothing to list, and the Commit window says why.
      this.stashes = [];
      this.render();
      return;
    }
    const known = new Set(this.stashes.map((s) => s.id));
    for (const id of [...this.files.keys()]) if (!known.has(id)) this.files.delete(id);
    for (const id of [...this.expanded]) if (!known.has(id)) this.expanded.delete(id);
    if (this.confirming !== null && !known.has(this.confirming)) this.confirming = null;
    // Files of the stashes that are open, in case a stash was replaced.
    await Promise.all([...this.expanded].map((id) => this.loadFiles(id)));
    this.render();
  }

  private render(): void {
    this.title.textContent = `Stashes (${String(this.stashes.length)})`;
    const rows = stashRows(this.stashes, this.files, this.expanded, this.confirming);
    const keep = this.list.element.scrollTop;
    this.list.setItems(rows);
    this.list.element.scrollTop = keep;
    this.empty.hidden = this.stashes.length > 0;
    this.list.element.hidden = this.stashes.length === 0;
  }

  private showError(message: string): void {
    this.error.textContent = message;
    this.error.hidden = message === "";
  }

  private async loadFiles(id: string): Promise<void> {
    try {
      this.files.set(id, unwrap(await commands.gitStashFiles(id)));
    } catch (error: unknown) {
      this.showError(errorMessage(error));
    }
  }

  private async toggle(stash: GitStash): Promise<void> {
    if (this.expanded.has(stash.id)) {
      this.expanded.delete(stash.id);
    } else {
      this.expanded.add(stash.id);
      await this.loadFiles(stash.id);
    }
    this.render();
  }

  private renderRow(row: StashRow): HTMLElement {
    const el = document.createElement("div");
    if (row.kind === "file") {
      el.className = `commit-file git-${row.file.kind}`;
      el.dataset.testid = "stash-file";
      el.dataset.path = row.file.path;
      const letter = document.createElement("span");
      letter.className = "commit-letter";
      letter.textContent = LETTERS[row.file.kind];
      letter.title = row.file.kind;
      const name = document.createElement("span");
      name.className = "commit-path";
      name.textContent = row.file.path;
      el.append(letter, name);
      el.addEventListener("dblclick", () => {
        this.host.showDiff(row.stash.id, row.file.path);
      });
      return el;
    }
    const { stash } = row;
    const summary = stashSummary(stash);
    el.className = "commit-file";
    el.dataset.testid = "stash-row";
    el.dataset.id = stash.id;
    el.style.paddingLeft = "8px";
    const arrow = document.createElement("span");
    arrow.textContent = row.expanded ? "▾" : "▸";
    arrow.dataset.testid = "stash-toggle";
    arrow.style.cursor = "pointer";
    arrow.setAttribute("aria-label", row.expanded ? "Hide files" : "Show files");
    arrow.addEventListener("mousedown", (event) => {
      event.stopPropagation();
    });
    arrow.addEventListener("click", (event) => {
      event.stopPropagation();
      void this.toggle(stash);
    });
    const title = document.createElement("span");
    title.className = "commit-path";
    title.dataset.testid = "stash-title";
    title.textContent = summary.title;
    title.title = summary.meta;
    el.append(arrow, title);
    if (row.confirming) {
      const ask = document.createElement("span");
      ask.textContent = "Drop this stash?";
      ask.dataset.testid = "stash-drop-ask";
      el.append(
        ask,
        button("Drop", "stash-drop-confirm", () => {
          void this.act(stash, "drop");
        }),
        button("Cancel", "stash-drop-cancel", () => {
          this.confirming = null;
          this.render();
        }),
      );
      return el;
    }
    el.append(
      button("Apply", "stash-apply", () => {
        void this.act(stash, "apply");
      }),
      button("Pop", "stash-pop", () => {
        void this.act(stash, "pop");
      }),
      button("Drop", "stash-drop", () => {
        this.confirming = stash.id;
        this.render();
      }),
    );
    return el;
  }

  private async push(): Promise<void> {
    if (this.busy) return;
    this.busy = true;
    this.stashButton.disabled = true;
    try {
      const text = this.message.value.trim();
      unwrap(await commands.gitStashPush(text === "" ? null : text, this.untracked.checked));
      this.message.value = "";
      this.showError("");
      this.host.notify("Changes stashed.");
    } catch (error: unknown) {
      this.showError(errorMessage(error));
    } finally {
      this.busy = false;
      this.stashButton.disabled = false;
      await this.refresh();
    }
  }

  private async act(stash: GitStash, action: "apply" | "pop" | "drop"): Promise<void> {
    if (this.busy) return;
    this.busy = true;
    this.confirming = null;
    try {
      if (action === "apply") unwrap(await commands.gitStashApply(stash.id));
      else if (action === "pop") unwrap(await commands.gitStashPop(stash.id));
      else unwrap(await commands.gitStashDrop(stash.id));
      this.showError("");
      this.host.notify(
        action === "apply"
          ? "Stash applied."
          : action === "pop"
            ? "Stash applied and dropped."
            : "Stash dropped.",
      );
    } catch (error: unknown) {
      this.showError(errorMessage(error));
    } finally {
      this.busy = false;
      await this.refresh();
    }
  }
}
