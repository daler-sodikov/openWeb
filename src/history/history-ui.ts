// Show History from the action "showHistory": the active file's local history,
// or the whole project's when no file is open.
import type { DocModel } from "../editor/doc-model";
import type { EditorPane } from "../editor/editor-pane";
import { commands, type KeyAction } from "../ipc/bindings";
import { unwrap } from "../ipc/result";
import type { Popup } from "../popup/popup";
import type { DiffLoader } from "../git/diff-view";
import { HistoryPopup } from "./history-popup";

export const HISTORY_ACTIONS: ReadonlySet<KeyAction> = new Set<KeyAction>(["showHistory"]);

/** How long Revert waits for a file it had to open. */
const OPEN_WAIT_MS = 5000;

export interface HistoryHost {
  notify(message: string): void;
  showPopup(popup: Popup): void;
  activePane(): EditorPane | null;
  docs(): Iterable<DocModel>;
  /** Starts opening a project file in an editor tab (it appears in `docs()` soon after). */
  openFile(path: string): void;
  /** Shows a diff whose rows `load` gets from Rust. */
  showDiff(path: string, load: DiffLoader): void;
}

export class HistoryUi {
  constructor(private readonly host: HistoryHost) {}

  run(action: KeyAction): void {
    if (action === "showHistory") this.show();
  }

  private docFor(path: string): DocModel | undefined {
    for (const doc of this.host.docs()) if (doc.path === path) return doc;
    return undefined;
  }

  /** The open document of `path`, opening the file when needed. */
  private async docOpened(path: string): Promise<DocModel> {
    const open = this.docFor(path);
    if (open) return open;
    this.host.openFile(path);
    const deadline = Date.now() + OPEN_WAIT_MS;
    while (Date.now() < deadline) {
      await new Promise((resolve) => setTimeout(resolve, 50));
      const doc = this.docFor(path);
      if (doc) return doc;
    }
    throw new Error(`${path} could not be opened.`);
  }

  private show(): void {
    const doc = this.host.activePane()?.doc ?? null;
    const path = doc?.path ?? "";
    const folder = doc === null;
    const popup = new HistoryPopup(folder ? "project" : path, folder, {
      load: async () => unwrap(await commands.localHistoryList(path, folder)),
      diff: async (revision, against) => {
        // The current text lives in the open document: open the file first.
        const target = await this.docOpened(revision.path);
        this.host.showDiff(revision.path, (mode) =>
          commands.localHistoryDiff(target.docId, revision.id, against, mode),
        );
      },
      revert: async (revision) => {
        // A revision of another file (project history) opens that file first.
        const target = await this.docOpened(revision.path);
        await target.restoreRevision(revision.id);
        this.host.notify("Reverted from local history. Undo restores the previous text.");
      },
      putLabel: doc
        ? async (label) => {
            await doc.putLabel(label);
          }
        : null,
    });
    this.host.showPopup(popup);
  }
}
