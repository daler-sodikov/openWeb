import { afterEach, describe, expect, it, vi } from "vitest";

import { menu, mnemonicOf, plainLabel, showMenu, type MenuItem } from "./menu";
import { key, need } from "./testing";

afterEach(() => {
  document.body.replaceChildren();
});

function open(items: MenuItem[], onClose = vi.fn()) {
  const shown = showMenu({ items, label: "File", onClose }, 10, 20);
  const rows = [...shown.element.querySelectorAll<HTMLElement>(":scope > .ui-menu-item")];
  return { ...shown, rows, onClose };
}

describe("menu", () => {
  it("renders items, separators and right-aligned shortcuts", () => {
    const m = menu({
      label: "File",
      onClose: () => undefined,
      items: [{ label: "&Open…", shortcut: "Ctrl+O" }, { separator: true }, { label: "E&xit" }],
    });
    expect(m.getAttribute("role")).toBe("menu");
    expect(m.querySelectorAll(".ui-menu-item")).toHaveLength(2);
    expect(m.querySelectorAll("[role=separator]")).toHaveLength(1);
    expect(m.querySelector(".ui-menu-shortcut")?.textContent).toBe("Ctrl+O");
    expect(m.querySelector(".ui-mnemonic")?.textContent).toBe("O");
    expect(m.textContent).toContain("Open…");
  });

  it("marks the chosen item of a group with a check and keeps the labels in line", () => {
    const onSelect = vi.fn();
    const m = menu({
      label: "Theme",
      onClose: () => undefined,
      items: [
        { label: "&System", checked: false, onSelect },
        { label: "&Dark", checked: true },
        { label: "&Light", checked: false },
      ],
    });
    const rows = [...m.querySelectorAll<HTMLElement>(".ui-menu-item")];
    expect(rows.map((r) => r.getAttribute("role"))).toEqual(Array(3).fill("menuitemradio"));
    expect(rows.map((r) => r.getAttribute("aria-checked"))).toEqual(["false", "true", "false"]);
    expect(rows.map((r) => r.querySelector(".ui-menu-check")?.textContent)).toEqual(["", "✓", ""]);
    // The check is decoration: the name is the label.
    expect(rows[1]?.querySelector(".ui-menu-check")?.getAttribute("aria-hidden")).toBe("true");
    rows[0]?.click();
    expect(onSelect).toHaveBeenCalledOnce();
  });

  it("gives plain items no check column and no radio role", () => {
    const m = menu({ label: "File", onClose: () => undefined, items: [{ label: "Open" }] });
    expect(m.querySelector(".ui-menu-check")).toBeNull();
    expect(m.querySelector(".ui-menu-item")?.getAttribute("role")).toBe("menuitem");
    expect(m.querySelector(".ui-menu-item")?.hasAttribute("aria-checked")).toBe(false);
  });

  it("parses mnemonics", () => {
    expect(mnemonicOf("&File")).toBe("f");
    expect(mnemonicOf("Sa&ve")).toBe("v");
    expect(mnemonicOf("Plain")).toBeNull();
    expect(mnemonicOf("Trailing&")).toBeNull();
    expect(plainLabel("Sa&ve")).toBe("Save");
  });

  it("focuses the first item and moves with the arrows, wrapping, skipping disabled ones", () => {
    const { rows } = open([
      { label: "One" },
      { label: "Two", disabled: true },
      { separator: true },
      { label: "Three" },
    ]);
    const [one, , three] = rows;
    expect(document.activeElement).toBe(one);
    key(need(one), "ArrowDown");
    expect(document.activeElement).toBe(three);
    key(need(three), "ArrowDown");
    expect(document.activeElement).toBe(one);
    key(need(one), "ArrowUp");
    expect(document.activeElement).toBe(three);
    key(need(three), "Home");
    expect(document.activeElement).toBe(one);
    key(need(one), "End");
    expect(document.activeElement).toBe(three);
  });

  it("runs an item on Enter, Space and click, then closes; disabled items never run", () => {
    const run = vi.fn();
    const off = vi.fn();
    const { rows, onClose } = open([
      { label: "Run", onSelect: run },
      { label: "Off", disabled: true, onSelect: off },
    ]);
    const [first, second] = rows as [HTMLElement, HTMLElement];
    key(first, "Enter");
    expect(run).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(document.querySelector(".ui-menu")).toBeNull();

    const again = open([{ label: "Run", onSelect: run }]);
    key(need(again.rows[0]), " ");
    again.close();
    const third = open([
      { label: "Run", onSelect: run },
      { label: "Off", disabled: true, onSelect: off },
    ]);
    need(third.rows[0]).click();
    expect(run).toHaveBeenCalledTimes(3);
    second.click();
    third.rows[1]?.click();
    expect(off).not.toHaveBeenCalled();
  });

  it("runs the item whose mnemonic letter is typed", () => {
    const save = vi.fn();
    const { rows } = open([{ label: "&New" }, { label: "&Save", onSelect: save }]);
    key(need(rows[0]), "s");
    expect(save).toHaveBeenCalledTimes(1);
  });

  it("closes on Escape and gives focus back", () => {
    const opener = document.createElement("button");
    document.body.append(opener);
    opener.focus();
    const { rows, onClose } = open([{ label: "One" }]);
    expect(document.activeElement).toBe(rows[0]);
    key(need(rows[0]), "Escape");
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(document.activeElement).toBe(opener);
  });

  it("closes when the mouse goes down outside", () => {
    const { onClose } = open([{ label: "One" }]);
    document.body.dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(document.querySelector(".ui-menu")).toBeNull();
  });

  describe("submenus", () => {
    const nested = (leaf = vi.fn()) =>
      open([
        { label: "Recent", submenu: [{ label: "a.ts", onSelect: leaf }, { label: "b.ts" }] },
        { label: "Other" },
      ]);

    it("open with Right, close with Left or Escape (back on the parent item)", () => {
      const { rows, element } = nested();
      const parent = need(rows[0]);
      expect(parent.getAttribute("aria-haspopup")).toBe("menu");
      expect(parent.getAttribute("aria-expanded")).toBe("false");
      key(parent, "ArrowRight");
      const sub = element.querySelector<HTMLElement>(".ui-submenu");
      expect(sub).not.toBeNull();
      expect(parent.getAttribute("aria-expanded")).toBe("true");
      expect(document.activeElement?.textContent).toBe("a.ts");
      key(document.activeElement as HTMLElement, "ArrowLeft");
      expect(element.querySelector(".ui-submenu")).toBeNull();
      expect(document.activeElement).toBe(parent);
      key(parent, "ArrowRight");
      key(document.activeElement as HTMLElement, "Escape");
      expect(element.querySelector(".ui-submenu")).toBeNull();
      expect(document.querySelector(".ui-menu")).not.toBeNull();
    });

    it("run a leaf and close the whole menu", () => {
      const leaf = vi.fn();
      const { rows, onClose } = nested(leaf);
      key(need(rows[0]), "Enter");
      key(document.activeElement as HTMLElement, "Enter");
      expect(leaf).toHaveBeenCalledTimes(1);
      expect(onClose).toHaveBeenCalledTimes(1);
      expect(document.querySelector(".ui-menu")).toBeNull();
    });
  });
});
