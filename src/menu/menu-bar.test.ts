import { afterEach, describe, expect, it, vi } from "vitest";

import type { KeyAction } from "../ipc/bindings";
import { key, need } from "../ui/primitives/testing";
import { MenuBar } from "./menu-bar";
import type { MenuHost, MenuState } from "./model";

const bars: MenuBar[] = [];

interface Setup {
  state?: Partial<MenuState>;
  mac?: boolean;
  blocked?: boolean;
}

function setup(options: Setup = {}) {
  const run = vi.fn<(action: KeyAction) => void>();
  const toggle = vi.fn<(id: "project") => void>();
  const host: MenuHost = {
    shortcutFor: (action) => (action === "save" ? "Ctrl+S" : ""),
    toolWindowShortcut: () => "Alt+1",
    state: () => ({
      hasProject: true,
      hasEditor: true,
      editorReadOnly: false,
      running: false,
      ...options.state,
    }),
    run,
    toggleToolWindow: toggle,
    theme: () => "system",
    setTheme: () => undefined,
  };
  const bar = new MenuBar({
    host,
    mac: options.mac ?? false,
    keysBlocked: () => options.blocked ?? false,
  });
  bars.push(bar);
  document.body.append(bar.element);
  const button = (id: string): HTMLElement =>
    need(bar.element.querySelector<HTMLElement>(`[data-testid="menu-bar-${id}"]`));
  return { bar, run, toggle, button };
}

/** Removes the bars made so far (a test that needs a second setup with other options). */
function reset(): void {
  for (const bar of bars.splice(0)) bar.dispose();
  document.body.replaceChildren();
}

const dropdown = (id: string): Element | null =>
  document.querySelector(`[data-testid="menu-dropdown-${id}"]`);
/** The first submenu parent inside an open dropdown (the bar's own buttons also have aria-haspopup). */
const submenuParent = (): HTMLElement | null =>
  document.querySelector<HTMLElement>('[data-testid^="menu-dropdown-"] [aria-haspopup="menu"]');
const item = (action: string): HTMLElement | null =>
  document.querySelector<HTMLElement>(`[data-testid="menu-${action}"]`);

afterEach(() => {
  reset();
  vi.useRealTimers();
});

describe("MenuBar", () => {
  it("has one button per menu, named without the mnemonic marker", () => {
    const { bar, button } = setup();
    expect(bar.element.getAttribute("role")).toBe("menubar");
    expect(bar.element.querySelectorAll("button")).toHaveLength(11);
    expect(button("file").getAttribute("aria-label")).toBe("File");
    expect(button("file").querySelector(".ui-mnemonic")?.textContent).toBe("F");
    expect(button("refactor").getAttribute("aria-label")).toBe("Refactor");
    expect(button("refactor").querySelector(".ui-mnemonic")?.textContent).toBe("a");
    expect(button("file").getAttribute("aria-haspopup")).toBe("menu");
  });

  it("opens the dropdown with its items and shortcuts, and a second click closes it", () => {
    const { bar, button } = setup();
    button("file").click();
    const menu = need(dropdown("file"));
    expect(menu.getAttribute("role")).toBe("menu");
    expect(menu.getAttribute("aria-label")).toBe("File");
    expect(button("file").getAttribute("aria-expanded")).toBe("true");
    expect(item("save")?.querySelector(".ui-menu-shortcut")?.textContent).toBe("Ctrl+S");
    expect(bar.isOpen).toBe(true);

    button("file").click();
    expect(dropdown("file")).toBeNull();
    expect(button("file").getAttribute("aria-expanded")).toBe("false");
    expect(bar.isOpen).toBe(false);
  });

  it("focuses the first enabled item, or the button when every item is disabled", () => {
    const { button } = setup({ state: { hasProject: false, hasEditor: false } });
    button("file").click();
    expect(document.activeElement).toBe(item("openFolder"));
    button("file").click();
    // Edit has nothing to run without a project, its Find submenu included.
    button("edit").click();
    expect(document.activeElement).toBe(button("edit"));
    expect(item("undo")?.getAttribute("aria-disabled")).toBe("true");
  });

  it("switches to another menu on hover only while one is open", () => {
    const { button } = setup();
    button("edit").dispatchEvent(new MouseEvent("mouseenter"));
    expect(document.querySelector('[role="menu"]')).toBeNull();

    button("file").click();
    button("edit").dispatchEvent(new MouseEvent("mouseenter"));
    expect(dropdown("file")).toBeNull();
    expect(dropdown("edit")).not.toBeNull();
    expect(button("file").getAttribute("aria-expanded")).toBe("false");
    expect(button("edit").getAttribute("aria-expanded")).toBe("true");
  });

  it("keeps the menu the pointer opened by moving onto a title when the click follows", () => {
    const { button } = setup();
    button("file").click();
    // Moving onto Edit opens it; the click of the same gesture must not close it again.
    button("edit").dispatchEvent(new MouseEvent("mouseenter"));
    button("edit").click();
    expect(dropdown("edit")).not.toBeNull();
    // The next click on the open title closes it, as before.
    button("edit").click();
    expect(dropdown("edit")).toBeNull();
  });

  it("closes on a click after the pointer left the title it had opened", () => {
    const { button } = setup();
    button("file").click();
    button("edit").dispatchEvent(new MouseEvent("mouseenter"));
    button("edit").dispatchEvent(new MouseEvent("mouseleave"));
    button("edit").click();
    expect(dropdown("edit")).toBeNull();
  });

  it("opens a menu with a click after Escape closed the one the pointer had opened", () => {
    const { button } = setup();
    button("file").click();
    button("edit").dispatchEvent(new MouseEvent("mouseenter"));
    key(document.activeElement ?? document.body, "Escape");
    expect(dropdown("edit")).toBeNull();
    button("edit").click();
    expect(dropdown("edit")).not.toBeNull();
  });

  it("runs an item only after the menu has closed", async () => {
    vi.useFakeTimers();
    const { button, run } = setup();
    button("file").click();
    need(item("openFolder")).click();
    expect(dropdown("file")).toBeNull();
    expect(run).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(0);
    expect(run).toHaveBeenCalledExactlyOnceWith("openFolder");
  });

  it("runs the Project tool window item through the layout, not as a key action", async () => {
    vi.useFakeTimers();
    const { button, run, toggle } = setup();
    button("view").click();
    // The submenu opens from its parent item (Tool Windows is the first one).
    need(submenuParent()).click();
    need(item("toolwindow-project")).click();
    await vi.advanceTimersByTimeAsync(0);
    expect(toggle).toHaveBeenCalledExactlyOnceWith("project");
    expect(run).not.toHaveBeenCalled();
  });

  it("does not run a disabled item and keeps the menu open", async () => {
    vi.useFakeTimers();
    const { button, run } = setup({ state: { hasEditor: false } });
    button("file").click();
    need(item("save")).click();
    await vi.advanceTimersByTimeAsync(0);
    expect(run).not.toHaveBeenCalled();
    expect(dropdown("file")).not.toBeNull();
  });

  it("closes on Escape and gives focus back to what had it", () => {
    const { button } = setup();
    const field = document.createElement("input");
    document.body.append(field);
    field.focus();
    button("file").click();
    expect(document.activeElement).toBe(item("openFolder"));
    key(need(document.activeElement), "Escape");
    expect(dropdown("file")).toBeNull();
    expect(document.activeElement).toBe(field);
  });

  it("gives focus back to what had it even after switching to another menu", () => {
    const { button } = setup();
    const field = document.createElement("input");
    document.body.append(field);
    field.focus();
    button("file").click();
    key(need(document.activeElement), "ArrowRight");
    expect(dropdown("edit")).not.toBeNull();
    key(need(document.activeElement), "Escape");
    expect(dropdown("edit")).toBeNull();
    expect(document.activeElement).toBe(field);
  });

  it("gives focus back to the editor, not to the bar button the click had focused", () => {
    const { button } = setup();
    const field = document.createElement("input");
    document.body.append(field);
    field.focus();
    // A click on a button focuses it before the menu opens.
    button("file").focus();
    expect(document.activeElement).toBe(button("file"));
    button("file").click();
    key(need(document.activeElement), "Escape");
    expect(document.activeElement).toBe(field);
  });

  it("closes on a click outside, but not on a click on its own button", () => {
    const { bar, button } = setup();
    button("file").click();
    button("file").dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
    expect(bar.isOpen).toBe(true);
    document.body.dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
    expect(bar.isOpen).toBe(false);
  });

  it("moves to the next and previous menu with Right and Left, wrapping around", () => {
    const { button } = setup();
    button("file").click();
    key(need(document.activeElement), "ArrowRight");
    expect(dropdown("edit")).not.toBeNull();
    expect(dropdown("file")).toBeNull();
    key(need(document.activeElement), "ArrowLeft");
    key(need(document.activeElement), "ArrowLeft");
    expect(dropdown("help")).not.toBeNull();
  });

  it("opens a submenu with Right instead of switching menus", () => {
    const { button } = setup();
    button("edit").click();
    need(submenuParent()).focus();
    key(need(document.activeElement), "ArrowRight");
    expect(item("findInFiles")).not.toBeNull();
    expect(dropdown("edit")).not.toBeNull();
  });

  it("walks the bar with Right and opens a menu with Down", () => {
    const { button } = setup();
    key(button("file"), "ArrowRight");
    expect(document.activeElement).toBe(button("edit"));
    expect(button("edit").tabIndex).toBe(0);
    expect(button("file").tabIndex).toBe(-1);
    key(button("edit"), "ArrowDown");
    expect(dropdown("edit")).not.toBeNull();
  });

  it("jumps to the first and the last menu with Home and End", () => {
    const { button } = setup();
    key(button("file"), "End");
    expect(document.activeElement).toBe(button("help"));
    expect(button("help").tabIndex).toBe(0);
    expect(button("file").tabIndex).toBe(-1);
    key(button("help"), "Home");
    expect(document.activeElement).toBe(button("file"));
    // While a menu is open they open the first and the last one.
    key(button("file"), "ArrowDown");
    key(button("file"), "End");
    expect(dropdown("help")).not.toBeNull();
    expect(dropdown("file")).toBeNull();
    key(button("help"), "Home");
    expect(dropdown("file")).not.toBeNull();
  });

  it("puts the keyboard on the bar with F10, at the button it was last on", () => {
    const { button } = setup();
    const field = document.createElement("input");
    document.body.append(field);
    field.focus();
    const event = key(document.body, "F10");
    expect(event.defaultPrevented).toBe(true);
    expect(document.activeElement).toBe(button("file"));
    expect(document.querySelector('[role="menu"]')).toBeNull();
    key(button("file"), "ArrowRight");
    key(button("edit"), "Escape");
    expect(document.activeElement).toBe(field);
    key(document.body, "F10");
    expect(document.activeElement).toBe(button("edit"));
  });

  it("ignores F10 on macOS, with a modifier, or while something else has the keyboard", () => {
    for (const options of [{ mac: true }, { blocked: true }]) {
      const { button } = setup(options);
      expect(key(document.body, "F10").defaultPrevented).toBe(false);
      expect(document.activeElement).not.toBe(button("file"));
      reset();
    }
    const { button } = setup();
    expect(key(document.body, "F10", { shiftKey: true }).defaultPrevented).toBe(false);
    expect(key(document.body, "F10", { altKey: true }).defaultPrevented).toBe(false);
    expect(document.activeElement).not.toBe(button("file"));
  });

  it("does nothing on Escape in a closed bar that was not reached from elsewhere", () => {
    const { button } = setup();
    button("file").focus();
    expect(key(button("file"), "Escape").defaultPrevented).toBe(false);
  });

  it("opens a menu by Alt+letter on Linux and Windows and swallows the key", () => {
    const { button } = setup();
    const event = key(document.body, "e", { altKey: true });
    expect(event.defaultPrevented).toBe(true);
    expect(dropdown("edit")).not.toBeNull();
    key(document.body, "g", { altKey: true });
    expect(dropdown("git")).not.toBeNull();
    expect(button("git").getAttribute("aria-expanded")).toBe("true");
  });

  it("ignores Alt+letter on macOS", () => {
    setup({ mac: true });
    expect(key(document.body, "e", { altKey: true }).defaultPrevented).toBe(false);
    expect(document.querySelector('[role="menu"]')).toBeNull();
  });

  it("ignores letters with other modifiers, without Alt, or without a menu", () => {
    setup();
    key(document.body, "e", { altKey: true, ctrlKey: true });
    key(document.body, "e", { altKey: true, shiftKey: true });
    key(document.body, "e");
    // Alt+J is a keymap chord (select next occurrence); no menu has J.
    expect(key(document.body, "j", { altKey: true }).defaultPrevented).toBe(false);
    expect(document.querySelector('[role="menu"]')).toBeNull();
  });

  it("leaves Alt+letter to a terminal that has the keyboard", () => {
    setup({ blocked: true });
    expect(key(document.body, "e", { altKey: true }).defaultPrevented).toBe(false);
    expect(document.querySelector('[role="menu"]')).toBeNull();
  });

  it("opens a menu by id", () => {
    const { bar } = setup();
    expect(bar.openById("run")).toBe(true);
    expect(dropdown("run")).not.toBeNull();
    expect(bar.openById("nope")).toBe(false);
  });

  it("removes the dropdown and its listeners when disposed", () => {
    const { bar, button } = setup();
    button("file").click();
    bar.dispose();
    expect(document.querySelector('[role="menu"]')).toBeNull();
    key(document.body, "e", { altKey: true });
    expect(document.querySelector('[role="menu"]')).toBeNull();
  });
});
