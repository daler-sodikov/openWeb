// Show History: the revisions of a file (or of a folder), newest first, in a
// virtualized list. Enter or "Diff with Current" opens the diff; "Diff with
// Previous", "Revert" and "Put Label…" are buttons, all reachable by Tab.
import type { HistoryRevision } from "../ipc/bindings";
import { errorMessage } from "../ipc/result";
import { bindListKeys, Popup } from "../popup/popup";
import { VirtualList } from "../ui/virtual-list";
import { previousRevision, revisionTitle, sizeLabel } from "./history-model";

const ROW = 24;

export type DiffAgainst = "current" | "previous";

/** What the popup asks of the window around it. */
export interface HistoryActions {
  load(): Promise<HistoryRevision[]>;
  diff(revision: HistoryRevision, against: DiffAgainst): Promise<void>;
  /** Puts the revision into its file's buffer; the popup closes after it. */
  revert(revision: HistoryRevision): Promise<void>;
  /** Labels the current text of the file; `null` when there is no such file. */
  putLabel: ((label: string) => Promise<void>) | null;
}

export class HistoryPopup extends Popup {
  private readonly list: VirtualList<HistoryRevision>;
  private readonly message = document.createElement("div");
  private readonly labelField = document.createElement("input");
  private readonly buttons: HTMLButtonElement[] = [];
  private revisions: HistoryRevision[] = [];

  constructor(
    title: string,
    private readonly showPath: boolean,
    private readonly actions: HistoryActions,
  ) {
    super("history-popup", "history", `Local History of ${title}`);
    const header = document.createElement("div");
    header.className = "popup-title";
    header.dataset.testid = "history-title";
    header.textContent = `Local History: ${title}`;
    this.list = new VirtualList(
      ROW,
      (item, selected) => this.renderRow(item, selected),
      () => {
        this.diffSelected("current");
      },
      "history-list",
    );
    this.list.element.tabIndex = 0;
    this.list.element.setAttribute("aria-label", "Revisions");
    bindListKeys(this.list.element, this.list);
    this.message.className = "popup-footer";
    this.message.dataset.testid = "history-message";

    const bar = document.createElement("div");
    bar.className = "hunk-actions";
    const add = (label: string, testid: string, run: () => void): void => {
      const button = document.createElement("button");
      button.type = "button";
      button.className = "toolbar-button";
      button.dataset.testid = testid;
      button.textContent = label;
      button.addEventListener("click", run);
      this.buttons.push(button);
      bar.append(button);
    };
    add("Diff with Current", "history-diff-current", () => {
      this.diffSelected("current");
    });
    add("Diff with Previous", "history-diff-previous", () => {
      this.diffSelected("previous");
    });
    add("Revert", "history-revert", () => {
      void this.revertSelected();
    });
    if (actions.putLabel) {
      this.labelField.type = "text";
      this.labelField.className = "popup-input";
      this.labelField.dataset.testid = "history-label";
      this.labelField.placeholder = "Label for the current text";
      this.labelField.setAttribute("aria-label", "Label");
      this.labelField.addEventListener("keydown", (event) => {
        if (event.key === "Enter") {
          event.preventDefault();
          void this.putLabel();
        }
      });
      add("Put Label", "history-put-label", () => {
        void this.putLabel();
      });
      bar.prepend(this.labelField);
    }
    this.element.append(header, this.list.element, bar, this.message);
  }

  override open(): void {
    super.open();
    this.list.element.focus();
    void this.refresh();
  }

  private renderRow(item: HistoryRevision, selected: boolean): HTMLElement {
    const row = document.createElement("div");
    row.className = `vlist-row history-row${selected ? " selected" : ""}`;
    row.dataset.testid = "history-row";
    row.dataset.id = String(item.id);
    row.setAttribute("role", "option");
    row.setAttribute("aria-selected", String(selected));
    const time = document.createElement("span");
    time.className = "se-detail";
    time.textContent = new Date(item.timeMs ?? 0).toLocaleString();
    const name = document.createElement("span");
    name.className = "se-name";
    name.textContent = this.showPath
      ? `${revisionTitle(item)} · ${item.path}`
      : revisionTitle(item);
    const size = document.createElement("span");
    size.className = "se-detail";
    size.textContent = sizeLabel(item.size);
    row.append(time, name, size);
    return row;
  }

  private async refresh(): Promise<void> {
    try {
      this.revisions = await this.actions.load();
      if (this.isClosed) return;
      this.list.setItems(this.revisions);
      this.message.textContent =
        this.revisions.length === 0
          ? "No revisions yet. Revisions are taken when a file is saved."
          : `${String(this.revisions.length)} revision${this.revisions.length === 1 ? "" : "s"}`;
    } catch (error: unknown) {
      this.message.textContent = errorMessage(error);
    }
  }

  private selected(): HistoryRevision | null {
    const item = this.list.selectedItem() ?? null;
    if (!item) this.message.textContent = "Select a revision first.";
    return item;
  }

  private diffSelected(against: DiffAgainst): void {
    const item = this.selected();
    if (!item) return;
    if (against === "previous" && !previousRevision(this.revisions, item)) {
      this.message.textContent = "This is the oldest revision of the file: nothing before it.";
      return;
    }
    this.actions.diff(item, against).catch((error: unknown) => {
      this.message.textContent = errorMessage(error);
    });
  }

  private async revertSelected(): Promise<void> {
    const item = this.selected();
    if (!item) return;
    try {
      await this.actions.revert(item);
      this.close();
    } catch (error: unknown) {
      this.message.textContent = errorMessage(error);
    }
  }

  private async putLabel(): Promise<void> {
    const label = this.labelField.value.trim();
    if (!label || !this.actions.putLabel) {
      this.message.textContent = "Type a label first.";
      return;
    }
    try {
      await this.actions.putLabel(label);
      this.labelField.value = "";
      await this.refresh();
      this.message.textContent = `Labelled "${label}".`;
    } catch (error: unknown) {
      this.message.textContent = errorMessage(error);
    }
  }
}
