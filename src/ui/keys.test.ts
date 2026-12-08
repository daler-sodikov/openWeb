import { describe, expect, it } from "vitest";

import { chordMatches, focusedViewOwns, formatChord } from "./keys";

const ev = (
  code: string,
  key: string,
  mods: Partial<Record<"ctrlKey" | "altKey" | "shiftKey" | "metaKey", boolean>> = {},
) => ({
  code,
  key,
  ctrlKey: false,
  altKey: false,
  shiftKey: false,
  metaKey: false,
  ...mods,
});

describe("chordMatches", () => {
  it("maps Mod to Ctrl or Cmd", () => {
    const e = ev("KeyN", "N", { ctrlKey: true, shiftKey: true });
    expect(chordMatches(e, "Mod-Shift-n", false)).toBe(true);
    expect(chordMatches(e, "Mod-Shift-n", true)).toBe(false);
    expect(
      chordMatches(ev("KeyN", "N", { metaKey: true, shiftKey: true }), "Mod-Shift-n", true),
    ).toBe(true);
  });

  it("requires exact modifiers and uses the physical key", () => {
    expect(chordMatches(ev("KeyN", "n", { ctrlKey: true }), "Mod-Shift-n", false)).toBe(false);
    // Option+O on macOS produces "ø" but the code is still KeyO.
    expect(chordMatches(ev("KeyO", "ø", { metaKey: true, altKey: true }), "Mod-Alt-o", true)).toBe(
      true,
    );
    expect(chordMatches(ev("F4", "F4", { ctrlKey: true }), "Ctrl-F4", false)).toBe(true);
  });

  it("formats shortcuts per platform", () => {
    expect(formatChord("Mod-Shift-n", false)).toBe("Ctrl+Shift+N");
    expect(formatChord("Mod-Shift-o", true)).toBe("⇧⌘O");
    expect(formatChord("Ctrl-F4", false)).toBe("Ctrl+F4");
  });
});

describe("focusedViewOwns", () => {
  /** A key as the window's capture listener sees it: typed inside `host`. */
  function typed(host: HTMLElement, code: string, key: string, altKey = false): boolean {
    const target = document.createElement("textarea");
    host.append(target);
    document.body.append(host);
    let owned = false;
    const listen = (event: KeyboardEvent) => {
      owned = focusedViewOwns(event, false);
    };
    window.addEventListener("keydown", listen, true);
    target.dispatchEvent(new KeyboardEvent("keydown", { code, key, altKey, bubbles: true }));
    window.removeEventListener("keydown", listen, true);
    host.remove();
    return owned;
  }

  const view = (ownKeys?: string) => {
    const element = document.createElement("div");
    if (ownKeys !== undefined) element.dataset.ownKeys = ownKeys;
    return element;
  };

  it("gives the focused view the keys it lists", () => {
    expect(typed(view("Alt-1 Alt-2"), "Digit2", "2", true)).toBe(true);
    expect(typed(view("F2"), "F2", "F2")).toBe(true);
  });

  it("leaves every other key to the global bindings", () => {
    expect(typed(view("F2"), "F3", "F3")).toBe(false);
    expect(typed(view("Alt-2"), "Digit2", "2")).toBe(false);
    expect(typed(view(), "F2", "F2")).toBe(false);
  });
});
