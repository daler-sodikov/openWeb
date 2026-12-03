import { afterEach, describe, expect, it, vi } from "vitest";

import type { KeyAction } from "../ipc/bindings";
import { badgeIndex } from "./badge";
import { TopBar, type TopBarHost } from "./top-bar";

const bars: TopBar[] = [];

afterEach(() => {
  for (const bar of bars.splice(0)) bar.dispose();
  document.body.replaceChildren();
});

function setup(extras: HTMLElement[] = []) {
  const search = vi.fn();
  const host: TopBarHost = {
    shortcutFor: (action) => (action === "searchEverywhere" ? "Double Shift" : ""),
    toolWindowShortcut: () => "Alt+1",
    state: () => ({ hasProject: true, hasEditor: true, editorReadOnly: false, running: false }),
    run: vi.fn<(action: KeyAction) => void>(),
    toggleToolWindow: vi.fn(),
    theme: () => "system",
    setTheme: vi.fn(),
    search,
  };
  const bar = new TopBar({ appName: "Ferrule", host, mac: false, extras });
  bars.push(bar);
  document.body.append(bar.element);
  const byId = (id: string): HTMLElement | null =>
    bar.element.querySelector<HTMLElement>(`[data-testid="${id}"]`);
  return { bar, search, byId };
}

describe("TopBar", () => {
  it("is the header of the window with the product name, the menu and the search button", () => {
    const { bar, byId } = setup();
    expect(bar.element.tagName).toBe("HEADER");
    expect(bar.element.dataset.testid).toBe("top-bar");
    // The backend checks this exact element and text at startup (app-name).
    expect(byId("app-name")?.textContent).toBe("Ferrule");
    expect(byId("menu-bar")?.getAttribute("role")).toBe("menubar");
    expect(byId("topbar-search")).not.toBeNull();
  });

  it("hides the project until one is open, then shows its name and a badge with the initials", () => {
    const { bar, byId } = setup();
    expect(byId("project")?.hidden).toBe(true);

    bar.setProject("react-ts", "/work/react-ts");
    expect(byId("project")?.hidden).toBe(false);
    expect(byId("project")?.title).toBe("/work/react-ts");
    expect(byId("project-name")?.textContent).toBe("react-ts");
    expect(byId("project-badge")?.textContent).toBe("RT");
    expect(byId("project-badge")?.className).toBe(
      `topbar-badge topbar-badge-${String(badgeIndex("react-ts"))}`,
    );
  });

  it("takes the badge from the new project's name, and hides again for none", () => {
    const { bar, byId } = setup();
    bar.setProject("react-ts");
    bar.setProject("ferrule");
    expect(byId("project-badge")?.textContent).toBe("FE");
    expect(byId("project-badge")?.className).toBe(
      `topbar-badge topbar-badge-${String(badgeIndex("ferrule"))}`,
    );
    bar.setProject(null);
    expect(byId("project")?.hidden).toBe(true);
    expect(byId("project-name")?.textContent).toBe("");
    expect(byId("project-badge")?.textContent).toBe("");
  });

  it("names the search button with the real shortcut and opens Search Everywhere on click", () => {
    const { search, byId } = setup();
    const button = byId("topbar-search");
    expect(button?.getAttribute("aria-label")).toBe("Search Everywhere (Double Shift)");
    expect(button?.title).toBe("Search Everywhere (Double Shift)");
    button?.click();
    expect(search).toHaveBeenCalledOnce();
  });

  it("puts widgets handed to it (the run toolbar) before the search button", () => {
    const run = document.createElement("div");
    run.dataset.testid = "run-toolbar";
    const { bar } = setup([run]);
    const order = [...bar.element.children].map(
      (node) => (node as HTMLElement).dataset.testid ?? node.className,
    );
    expect(order).toEqual([
      "app-name",
      "menu-bar",
      "project",
      "topbar-spacer",
      "run-toolbar",
      "topbar-search",
    ]);
  });

  it("has no settings button: the search button is its only icon button", () => {
    const { bar } = setup();
    const buttons = [...bar.element.querySelectorAll<HTMLElement>(".ui-icon-button")];
    expect(buttons.map((b) => b.dataset.testid)).toEqual(["topbar-search"]);
  });
});
