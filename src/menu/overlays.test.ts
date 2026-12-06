import { afterEach, describe, expect, it } from "vitest";

import { overlayOpen } from "./overlays";

afterEach(() => {
  document.body.replaceChildren();
});

function add(className: string): HTMLElement {
  const node = document.createElement("div");
  node.className = className;
  document.body.append(node);
  return node;
}

describe("overlayOpen", () => {
  it("is false on a page with only the editor, the menu bar and its dropdown", () => {
    add("editor-host");
    add("menubar");
    add("menubar-dropdown");
    expect(overlayOpen()).toBe(false);
  });

  it("is true while a popup is open and false again once it is gone", () => {
    const popup = add("popup-overlay");
    expect(overlayOpen()).toBe(true);
    popup.remove();
    expect(overlayOpen()).toBe(false);
  });

  it("is true while a dialog is open", () => {
    add("ui-dialog-backdrop");
    expect(overlayOpen()).toBe(true);
  });
});
