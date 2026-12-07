// Bookmarks tool window: every bookmark of the project (virtualized), jump on
// Enter or click, F2 to edit the description, Delete to remove, with the keys
// shown in the toolbar. It draws the list Rust sent.
import type { BookmarkInfo } from "../ipc/bindings";
import { VirtualList } from "../ui/virtual-list";
import { locationLabel, markerGlyph, sortedBookmarks } from "./bookmarks-model";

export interface BookmarksWindowHost {
  /** Open the bookmark's file at its line. */
  jump(bookmark: BookmarkInfo): void;
  /** Save a new description (empty clears it). */
  describe(id: number, description: string): void;
  /** Delete the bookmark. */
  remove(id: number): void;
  /** The window hid itself. */
  onHide(): void;
}

const ROW_HEIGHT = 24;

function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className: string,
  testid?: string,
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  node.className = className;
  if (testid) node.dataset.testid = testid;
  return node;
}

export class BookmarksWindow {
  readonly element: HTMLElement;
  private readonly list: VirtualList<BookmarkInfo>;
  private readonly empty: HTMLElement;
  private readonly editor: HTMLInputElement;
  private readonly editButton: HTMLButtonElement;
  private readonly deleteButton: HTMLButtonElement;
  private editing: BookmarkInfo | null = null;

  constructor(private readonly host: BookmarksWindowHost) {
    this.element = el("section", "bookmarks-window", "bookmarks-window");
    this.element.hidden = true;
    this.element.setAttribute("aria-label", "Bookmarks");

    const toolbar = el("div", "run-toolbar");
    const title = el("span", "bookmarks-title");
    title.textContent = "Bookmarks";
    this.editButton = this.button("Edit description", "bookmark-edit", "Edit the description (F2)");
    this.editButton.addEventListener("click", () => {
      this.beginEdit();
    });
    this.deleteButton = this.button("Delete", "bookmark-delete", "Delete the bookmark (Delete)");
    this.deleteButton.addEventListener("click", () => {
      this.removeSelected();
    });
    const close = this.button("×", "bookmarks-close", "Hide (Escape)");
    close.setAttribute("aria-label", "Hide the Bookmarks window");
    close.addEventListener("click", () => {
      this.hide();
    });
    toolbar.append(title, this.editButton, this.deleteButton, close);

    this.editor = el("input", "bookmark-editor", "bookmark-description");
    this.editor.type = "text";
    this.editor.hidden = true;
    this.editor.setAttribute("aria-label", "Bookmark description");
    this.editor.addEventListener("keydown", (event) => {
      if (event.key === "Enter") {
        event.preventDefault();
        this.commitEdit();
      } else if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        this.endEdit();
      }
    });
    this.editor.addEventListener("blur", () => {
      if (this.editing) this.commitEdit();
    });

    this.empty = el("div", "bookmarks-empty", "bookmarks-empty");
    this.empty.textContent = "No bookmarks. Press F11 (Cmd+F3 on Mac: F3) in an editor to add one.";

    this.list = new VirtualList<BookmarkInfo>(
      ROW_HEIGHT,
      (bookmark) => this.renderRow(bookmark),
      (bookmark) => {
        this.host.jump(bookmark);
      },
      "bookmarks-list",
    );
    this.list.element.tabIndex = 0;
    this.list.element.dataset.ownKeys = "F2";
    this.list.element.setAttribute("aria-label", "Bookmarks");
    this.list.element.addEventListener("keydown", (event) => {
      this.onKey(event);
    });
    this.element.append(toolbar, this.editor, this.empty, this.list.element);
    this.setBookmarks([]);
  }

  get visible(): boolean {
    return !this.element.hidden;
  }

  show(): void {
    this.element.hidden = false;
  }

  hide(): void {
    this.element.hidden = true;
    this.host.onHide();
  }

  focus(): void {
    this.list.element.focus();
  }

  hasFocus(): boolean {
    return this.element.contains(document.activeElement);
  }

  setBookmarks(all: readonly BookmarkInfo[]): void {
    const keep = this.list.selectedItem()?.id;
    this.list.setItems(sortedBookmarks(all));
    this.empty.hidden = all.length > 0;
    this.list.element.hidden = all.length === 0;
    this.editButton.disabled = all.length === 0;
    this.deleteButton.disabled = all.length === 0;
    if (keep !== undefined) {
      const index = sortedBookmarks(all).findIndex((b) => b.id === keep);
      if (index > 0) this.list.move(index);
    }
  }

  private button(label: string, testid: string, title: string): HTMLButtonElement {
    const b = el("button", "run-action", testid);
    b.type = "button";
    b.textContent = label;
    b.title = title;
    return b;
  }

  private renderRow(bookmark: BookmarkInfo): HTMLElement {
    const row = el("div", `bookmark-row${bookmark.stale ? " bookmark-stale" : ""}`);
    row.dataset.testid = "bookmark-row";
    row.dataset.id = String(bookmark.id);
    row.dataset.path = bookmark.path;
    row.dataset.line = String(bookmark.line);
    const glyph = el("span", "bookmark-row-glyph");
    glyph.textContent = markerGlyph(bookmark);
    const where = el("span", "bookmark-row-where");
    where.textContent = locationLabel(bookmark);
    const note = el("span", "bookmark-row-note");
    note.textContent = bookmark.stale
      ? `${bookmark.description} (line is gone)`
      : bookmark.description;
    row.append(glyph, where, note);
    return row;
  }

  private onKey(event: KeyboardEvent): void {
    switch (event.key) {
      case "ArrowDown":
        this.list.move(1);
        break;
      case "ArrowUp":
        this.list.move(-1);
        break;
      case "Enter":
        this.list.activateSelected();
        break;
      case "F2":
        this.beginEdit();
        break;
      case "Delete":
      case "Backspace":
        this.removeSelected();
        break;
      case "Escape":
        this.hide();
        break;
      default:
        return;
    }
    event.preventDefault();
  }

  private beginEdit(): void {
    const bookmark = this.list.selectedItem();
    if (!bookmark) return;
    this.editing = bookmark;
    this.editor.value = bookmark.description;
    this.editor.hidden = false;
    this.editor.focus();
    this.editor.select();
  }

  private commitEdit(): void {
    const bookmark = this.editing;
    if (!bookmark) return;
    this.editing = null;
    const description = this.editor.value.trim();
    this.editor.hidden = true;
    if (description !== bookmark.description) this.host.describe(bookmark.id, description);
    this.list.element.focus();
  }

  private endEdit(): void {
    this.editing = null;
    this.editor.hidden = true;
    this.list.element.focus();
  }

  private removeSelected(): void {
    const bookmark = this.list.selectedItem();
    if (bookmark) this.host.remove(bookmark.id);
  }
}
