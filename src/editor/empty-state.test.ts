import { describe, expect, it } from "vitest";

import type { KeyAction } from "../ipc/bindings";
import { renderEmptyState, shownHints } from "./empty-state";

const keymap: Partial<Record<KeyAction, string>> = {
  searchEverywhere: "Double Shift",
  gotoFile: "Ctrl+Shift+N",
  findInFiles: "Ctrl+Shift+F",
};
const shortcutFor = (action: KeyAction): string => keymap[action] ?? "";

describe("shownHints", () => {
  it("lists the actions that have a shortcut, in order, with that shortcut", () => {
    expect(shownHints(shortcutFor)).toEqual([
      { label: "Search Everywhere", shortcut: "Double Shift" },
      { label: "Go to File", shortcut: "Ctrl+Shift+N" },
      { label: "Find in Files", shortcut: "Ctrl+Shift+F" },
    ]);
  });
  it("is empty when nothing is bound", () => {
    expect(shownHints(() => "")).toEqual([]);
  });
});

describe("renderEmptyState", () => {
  it("shows the hint list with the shortcuts when a project is open", () => {
    const target = document.createElement("div");
    renderEmptyState(target, { projectName: "app", shortcutFor });
    expect(target.querySelector(".welcome-title")?.textContent).toBe("app");
    const rows = [...target.querySelectorAll("[data-testid=welcome-hint]")];
    expect(rows.map((r) => r.querySelector("kbd")?.textContent)).toEqual([
      "Double Shift",
      "Ctrl+Shift+N",
      "Ctrl+Shift+F",
    ]);
  });
  it("shows no hint list without a project", () => {
    const target = document.createElement("div");
    renderEmptyState(target, { shortcutFor });
    expect(target.querySelector(".welcome-title")?.textContent).toBe("No project open");
    expect(target.querySelector(".welcome-hints")).toBeNull();
  });
});
