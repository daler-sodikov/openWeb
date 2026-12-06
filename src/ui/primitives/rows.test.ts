import { describe, expect, it, vi } from "vitest";

import { listRow, tab, treeRow } from "./rows";
import { key } from "./testing";

describe("tab", () => {
  it("selects on click, Enter and Space, and tracks the active and modified state", () => {
    const onSelect = vi.fn();
    const t = tab({ label: "main.ts", onSelect });
    expect(t.element.getAttribute("role")).toBe("tab");
    expect(t.element.getAttribute("aria-selected")).toBe("false");
    expect(t.element.tabIndex).toBe(-1);
    t.element.click();
    key(t.element, "Enter");
    key(t.element, " ");
    expect(onSelect).toHaveBeenCalledTimes(3);
    t.setActive(true);
    expect(t.element.getAttribute("aria-selected")).toBe("true");
    expect(t.element.tabIndex).toBe(0);
    t.setModified(true);
    expect(t.element.classList.contains("ui-tab-modified")).toBe(true);
    t.setModified(false);
    expect(t.element.classList.contains("ui-tab-modified")).toBe(false);
  });

  it("closes with the X, a middle click and Delete, and only if it can be closed", () => {
    const onClose = vi.fn();
    const t = tab({ label: "a.ts", onSelect: () => undefined, onClose });
    const x = t.element.querySelector<HTMLButtonElement>(".ui-tab-close");
    expect(x?.getAttribute("aria-label")).toBe("Close a.ts");
    x?.click();
    t.element.dispatchEvent(
      new MouseEvent("auxclick", { button: 1, bubbles: true, cancelable: true }),
    );
    key(t.element, "Delete");
    expect(onClose).toHaveBeenCalledTimes(3);

    const fixed = tab({ label: "b.ts", onSelect: () => undefined });
    expect(fixed.element.querySelector(".ui-tab-close")).toBeNull();
    expect(key(fixed.element, "Delete").defaultPrevented).toBe(false);
  });

  it("does not select when the X is clicked", () => {
    const onSelect = vi.fn();
    const t = tab({ label: "c.ts", onSelect, onClose: () => undefined });
    t.element.querySelector<HTMLButtonElement>(".ui-tab-close")?.click();
    expect(onSelect).not.toHaveBeenCalled();
  });
});

describe("treeRow", () => {
  const folder = (extra: Partial<Parameters<typeof treeRow>[0]> = {}) => {
    const onActivate = vi.fn();
    const onToggle = vi.fn();
    const row = treeRow({
      label: "src",
      depth: 2,
      expandable: true,
      expanded: false,
      onActivate,
      onToggle,
      ...extra,
    });
    return { row, onActivate, onToggle };
  };

  it("describes itself to assistive technology and draws one indent guide per level", () => {
    const { row } = folder();
    expect(row.element.getAttribute("role")).toBe("treeitem");
    expect(row.element.getAttribute("aria-level")).toBe("3");
    expect(row.element.getAttribute("aria-expanded")).toBe("false");
    expect(row.element.querySelectorAll(".ui-tree-guide")).toHaveLength(2);
  });

  it("opens with Right, closes with Left, and tells the owner only when the state changes", () => {
    const { row, onToggle } = folder();
    key(row.element, "ArrowLeft");
    expect(onToggle).not.toHaveBeenCalled();
    key(row.element, "ArrowRight");
    expect(onToggle).toHaveBeenLastCalledWith(true);
    expect(row.element.getAttribute("aria-expanded")).toBe("true");
    key(row.element, "ArrowRight");
    expect(onToggle).toHaveBeenCalledTimes(1);
    key(row.element, "ArrowLeft");
    expect(onToggle).toHaveBeenLastCalledWith(false);
  });

  it("activates on click and Enter; the chevron toggles without activating", () => {
    const { row, onActivate, onToggle } = folder();
    row.element.click();
    key(row.element, "Enter");
    expect(onActivate).toHaveBeenCalledTimes(2);
    row.element.querySelector<HTMLElement>(".ui-tree-chevron")?.click();
    expect(onToggle).toHaveBeenLastCalledWith(true);
    expect(onActivate).toHaveBeenCalledTimes(2);
  });

  it("files have no expanded state and ignore Left and Right; muted and suffix show", () => {
    const { row } = folder({ expandable: false, muted: true, suffix: "library root" });
    expect(row.element.hasAttribute("aria-expanded")).toBe(false);
    key(row.element, "ArrowRight");
    expect(row.element.hasAttribute("aria-expanded")).toBe(false);
    expect(row.element.classList.contains("ui-muted")).toBe(true);
    expect(row.element.querySelector(".ui-tree-suffix")?.textContent).toBe("library root");
    row.setSelected(true);
    expect(row.element.getAttribute("aria-selected")).toBe("true");
  });
});

describe("listRow", () => {
  it("shows label, detail and a right-aligned shortcut, and activates on click", () => {
    const onActivate = vi.fn();
    const row = listRow({
      label: "Go to File",
      detail: "Navigate",
      shortcut: "Ctrl+Shift+N",
      onActivate,
    });
    expect(row.element.getAttribute("role")).toBe("option");
    expect(row.element.querySelector(".ui-list-label")?.textContent).toBe("Go to File");
    expect(row.element.querySelector(".ui-list-detail")?.textContent).toBe("Navigate");
    expect(row.element.querySelector(".ui-list-shortcut")?.textContent).toBe("Ctrl+Shift+N");
    row.element.click();
    expect(onActivate).toHaveBeenCalledTimes(1);
    expect(row.element.getAttribute("aria-selected")).toBe("false");
    row.setSelected(true);
    expect(row.element.getAttribute("aria-selected")).toBe("true");
  });
});
