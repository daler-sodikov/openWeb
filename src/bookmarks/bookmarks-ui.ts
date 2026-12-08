// Bookmarks from the editor: the gutter, the key actions (toggle, mnemonic,
// jump, next/previous) and the Bookmarks window. Rust stores the bookmarks and
// keeps them on their lines while the text changes; this routes commands and
// events.
import type { DocModel } from "../editor/doc-model";
import type { EditorPane } from "../editor/editor-pane";
import {
  type BookmarkInfo,
  type BookmarksChanged,
  commands,
  type KeyAction,
} from "../ipc/bindings";
import { errorMessage } from "../ipc/result";
import { BookmarksWindow } from "./bookmarks-window";
import { bookmarksOf, digitOfKey, gotoDigit } from "./bookmarks-model";

export { BOOKMARK_ACTIONS } from "./bookmarks-model";

export interface BookmarksHost {
  notify(message: string): void;
  activePane(): EditorPane | null;
  docs(): Iterable<DocModel>;
  /** Opens the file and puts the caret on a zero-based line. */
  showLocation(path: string, line: number, column: number): Promise<void>;
  showBottom(element: HTMLElement | null): void;
  focusEditor(): void;
}

/** How long Ctrl+F11 waits for a digit. */
const MNEMONIC_WAIT_MS = 8000;

export class BookmarksUi {
  readonly window: BookmarksWindow;
  private bookmarks: readonly BookmarkInfo[] = [];
  private stopMnemonic: (() => void) | null = null;

  constructor(private readonly host: BookmarksHost) {
    this.window = new BookmarksWindow({
      jump: (bookmark) => {
        void this.jump(bookmark);
      },
      describe: (id, description) => {
        void this.call(commands.bookmarkSetDescription(id, description));
      },
      remove: (id) => {
        void this.call(commands.bookmarkRemove(id));
      },
      onHide: () => {
        this.host.focusEditor();
      },
    });
  }

  /** Loads the project's bookmarks (a project was opened). */
  async load(): Promise<void> {
    const result = await commands.bookmarks();
    if (result.status === "ok") this.apply(result.data);
  }

  /** `bookmarks-changed-event`. */
  onChanged(event: BookmarksChanged): void {
    this.apply(event.bookmarks);
  }

  /** The bookmarks of a file, for a document that was just opened. */
  marksFor(path: string): BookmarkInfo[] {
    return bookmarksOf(this.bookmarks, path);
  }

  /** The gutter was clicked on a zero-based line of `pane`. */
  toggleAt(pane: EditorPane, line: number): void {
    void this.toggle(pane.doc, line);
  }

  run(action: KeyAction): void {
    const digit = gotoDigit(action);
    if (digit !== null) {
      void this.gotoMnemonic(digit);
      return;
    }
    const pane = this.host.activePane();
    switch (action) {
      case "toggleBookmark":
        if (pane) void this.toggle(pane.doc, caretLine(pane));
        return;
      case "toggleBookmarkMnemonic":
        if (pane) void this.addWithMnemonic(pane);
        return;
      case "nextBookmark":
        void this.step(pane, true);
        return;
      case "previousBookmark":
        void this.step(pane, false);
        return;
      case "toggleBookmarksWindow":
        this.toggleWindow();
        return;
      default:
        return;
    }
  }

  private toggleWindow(): void {
    if (this.window.visible && this.window.hasFocus()) {
      this.window.hide();
      return;
    }
    this.host.showBottom(this.window.element);
    this.window.show();
    this.window.focus();
  }

  private apply(bookmarks: readonly BookmarkInfo[]): void {
    this.bookmarks = bookmarks;
    this.window.setBookmarks(bookmarks);
    for (const doc of this.host.docs()) doc.setBookmarks(bookmarksOf(bookmarks, doc.path));
  }

  private async call<T>(
    pending: Promise<{ status: "ok"; data: T } | { status: "error"; error: { message: string } }>,
  ): Promise<T | null> {
    try {
      const result = await pending;
      if (result.status === "error") {
        this.host.notify(result.error.message);
        return null;
      }
      return result.data;
    } catch (error) {
      this.host.notify(errorMessage(error));
      return null;
    }
  }

  /** Adds or removes the bookmark of a line; returns it (the one added or removed). */
  private async toggle(doc: DocModel, line: number): Promise<BookmarkInfo | null> {
    await doc.flush();
    const toggled = await this.call(commands.bookmarkToggle(doc.path, line));
    return toggled?.bookmark ?? null;
  }

  private async addWithMnemonic(pane: EditorPane): Promise<void> {
    const doc = pane.doc;
    const line = caretLine(pane);
    this.stopMnemonic?.();
    this.host.notify("Bookmark mnemonic: press 0-9 (Escape cancels).");
    const digit = await this.waitForDigit();
    if (digit === null) {
      this.host.notify("");
      return;
    }
    await doc.flush();
    // A line that is already bookmarked keeps its bookmark; one that is not gets one.
    const existing = this.bookmarks.find((b) => b.path === doc.path && b.line === line);
    let bookmark: BookmarkInfo | null = existing ?? null;
    if (!bookmark) {
      const toggled = await this.call(commands.bookmarkToggle(doc.path, line));
      bookmark = toggled?.bookmark ?? null;
    }
    if (!bookmark) return;
    const updated = await this.call(commands.bookmarkSetMnemonic(bookmark.id, digit));
    if (updated) this.host.notify(`Bookmark ${String(digit)} set.`);
  }

  /** The next digit key press (capture phase, so no editor sees it), or null on Escape or timeout. */
  private waitForDigit(): Promise<number | null> {
    return new Promise((resolve) => {
      const finish = (value: number | null): void => {
        window.removeEventListener("keydown", onKey, true);
        clearTimeout(timer);
        this.stopMnemonic = null;
        resolve(value);
      };
      const onKey = (event: KeyboardEvent): void => {
        if (["Control", "Shift", "Alt", "Meta"].includes(event.key)) return;
        event.preventDefault();
        event.stopPropagation();
        finish(digitOfKey(event.key));
      };
      const timer = setTimeout(() => {
        finish(null);
      }, MNEMONIC_WAIT_MS);
      this.stopMnemonic = () => {
        finish(null);
      };
      window.addEventListener("keydown", onKey, true);
    });
  }

  private async gotoMnemonic(digit: number): Promise<void> {
    const bookmark = await this.call(commands.bookmarkByMnemonic(digit));
    if (bookmark) await this.jump(bookmark);
    else this.host.notify(`No bookmark ${String(digit)}.`);
  }

  private async step(pane: EditorPane | null, forward: boolean): Promise<void> {
    const path = pane?.path ?? "";
    const line = pane ? caretLine(pane) : 0;
    const bookmark = await this.call(
      forward ? commands.bookmarkNext(path, line) : commands.bookmarkPrevious(path, line),
    );
    if (bookmark) await this.jump(bookmark);
    else this.host.notify("No bookmarks.");
  }

  private async jump(bookmark: BookmarkInfo): Promise<void> {
    await this.host.showLocation(bookmark.path, bookmark.line, 0);
  }
}

/** The caret's line, zero-based. */
function caretLine(pane: EditorPane): number {
  const state = pane.view.state;
  return state.doc.lineAt(state.selection.main.head).number - 1;
}
