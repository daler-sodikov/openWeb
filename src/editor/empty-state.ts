// The state of an editor area with nothing open (M6-5): the project name and
// a centered list of what to do next, each with its real shortcut at the
// right. The shortcuts are read from the keymap, so a rebinding shows up here
// and an action that has no binding is not listed.
import type { KeyAction } from "../ipc/bindings";
import "./empty-state.css";

export interface EmptyHint {
  action: KeyAction;
  label: string;
}

/** What the empty editor suggests, in this order. */
export const EMPTY_HINTS: readonly EmptyHint[] = [
  { action: "searchEverywhere", label: "Search Everywhere" },
  { action: "gotoFile", label: "Go to File" },
  { action: "recentFiles", label: "Recent Files" },
  { action: "findInFiles", label: "Find in Files" },
  { action: "gotoAction", label: "Find Action" },
];

export interface ShownHint {
  label: string;
  shortcut: string;
}

/** The hints that have a shortcut, with its text; the rest are left out. */
export function shownHints(shortcutFor: (action: KeyAction) => string): ShownHint[] {
  const shown: ShownHint[] = [];
  for (const hint of EMPTY_HINTS) {
    const shortcut = shortcutFor(hint.action);
    if (shortcut !== "") shown.push({ label: hint.label, shortcut });
  }
  return shown;
}

/** Fills `target`: a title, a line of text and the hint list when a project is open. */
export function renderEmptyState(
  target: HTMLElement,
  options: { projectName?: string; shortcutFor: (action: KeyAction) => string },
): void {
  const title = document.createElement("p");
  title.className = "welcome-title";
  const text = document.createElement("p");
  text.className = "welcome-hint";
  if (options.projectName === undefined) {
    title.textContent = "No project open";
    text.textContent = "Use File > Open Folder… or start the app with a folder path.";
    target.replaceChildren(title, text);
    return;
  }
  title.textContent = options.projectName;
  text.textContent = "Select a file in the project tree to open it.";
  const list = document.createElement("ul");
  list.className = "welcome-hints";
  list.dataset.testid = "welcome-hints";
  for (const hint of shownHints(options.shortcutFor)) {
    const item = document.createElement("li");
    item.className = "welcome-hint-row";
    item.dataset.testid = "welcome-hint";
    const label = document.createElement("span");
    label.className = "welcome-hint-label";
    label.textContent = hint.label;
    const keys = document.createElement("kbd");
    keys.className = "welcome-hint-keys";
    keys.textContent = hint.shortcut;
    item.append(label, keys);
    list.append(item);
  }
  target.replaceChildren(title, text, list);
}
