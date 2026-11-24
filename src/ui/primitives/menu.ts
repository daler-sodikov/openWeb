import { create, place } from "./dom";

export interface MenuItem {
  /** Text; an `&` before a letter marks its mnemonic ("&Open" opens on O). */
  label?: string;
  shortcut?: string;
  disabled?: boolean;
  /** A line between groups. */
  separator?: boolean;
  /** A submenu; the item opens it with Right or a click. */
  submenu?: readonly MenuItem[];
  /**
   * Makes the item one choice of a group (a radio item); `true` marks the
   * chosen one with a check. Items that leave it out are plain items.
   */
  checked?: boolean;
  onSelect?: () => void;
  testId?: string;
}

export interface MenuOptions {
  items: readonly MenuItem[];
  /** Called when the menu should go away (Escape, or after an item ran). */
  onClose: () => void;
  /** Accessible name. */
  label: string;
}

/** The text of a label without its mnemonic marker. */
export function plainLabel(label: string): string {
  return label.replace("&", "");
}

/** The mnemonic letter of a label, lower case, or null. */
export function mnemonicOf(label: string): string | null {
  const at = label.indexOf("&");
  return at >= 0 && at + 1 < label.length ? (label[at + 1] ?? "").toLowerCase() : null;
}

function renderLabel(target: HTMLElement, label: string): void {
  const at = label.indexOf("&");
  if (at < 0 || at + 1 >= label.length) {
    target.textContent = label;
    return;
  }
  const mark = create("span", "ui-mnemonic");
  mark.textContent = label[at + 1] ?? "";
  target.append(label.slice(0, at), mark, label.slice(at + 2));
}

/** Items that can take focus: not separators, not disabled. */
function actionable(menu: HTMLElement): HTMLElement[] {
  return [
    ...menu.querySelectorAll<HTMLElement>(":scope > .ui-menu-item:not([aria-disabled='true'])"),
  ];
}

/**
 * A menu: a column of items with separators, right-aligned shortcuts,
 * mnemonics and submenus. Up/Down/Home/End move, Enter and Space run,
 * Right opens a submenu, Left or Escape closes it (Escape on the top menu
 * calls `onClose`), and a mnemonic letter runs its item. Items that are
 * disabled are shown but never run.
 */
export function menu(options: MenuOptions, root = true): HTMLElement {
  const node = create("div", "ui-popup ui-menu", {
    role: "menu",
    "aria-label": options.label,
  });
  const items: { item: MenuItem; element: HTMLElement }[] = [];
  // A menu with choices keeps a column for the check, so labels line up.
  const hasChoices = options.items.some((item) => item.checked !== undefined);
  for (const item of options.items) {
    if (item.separator) {
      node.append(create("div", "ui-menu-separator", { role: "separator" }));
      continue;
    }
    const choice = item.checked !== undefined;
    const element = create("div", "ui-menu-item", {
      role: choice ? "menuitemradio" : "menuitem",
      tabindex: "-1",
    });
    if (choice) element.setAttribute("aria-checked", String(item.checked));
    if (hasChoices) {
      const check = create("span", "ui-menu-check", { "aria-hidden": "true" });
      check.textContent = item.checked ? "✓" : "";
      element.append(check);
    }
    const label = create("span", "ui-menu-label");
    renderLabel(label, item.label ?? "");
    element.append(label);
    if (item.shortcut) {
      const shortcut = create("span", "ui-menu-shortcut");
      shortcut.textContent = item.shortcut;
      element.append(shortcut);
    }
    if (item.submenu) {
      element.setAttribute("aria-haspopup", "menu");
      element.setAttribute("aria-expanded", "false");
      element.append(create("span", "ui-menu-arrow", { "aria-hidden": "true" }));
    }
    if (item.disabled) element.setAttribute("aria-disabled", "true");
    if (item.testId) element.dataset.testid = item.testId;
    node.append(element);
    items.push({ item, element });
  }

  if (root) {
    node.addEventListener("ui-menu-done", () => {
      options.onClose();
    });
  }
  let open: { element: HTMLElement; submenu: HTMLElement } | null = null;
  const closeSubmenu = (): void => {
    if (!open) return;
    open.submenu.remove();
    open.element.setAttribute("aria-expanded", "false");
    open.element.focus();
    open = null;
  };
  const run = (item: MenuItem, element: HTMLElement): void => {
    if (item.disabled) return;
    if (item.submenu) {
      if (open?.element === element) return;
      closeSubmenu();
      const submenu = menu(
        {
          items: item.submenu,
          label: plainLabel(item.label ?? ""),
          onClose: () => {
            closeSubmenu();
          },
        },
        false,
      );
      // A nested menu's `onClose` means "close me" (Left, Escape); an item
      // that ran sends `ui-menu-done`, which the root turns into its `onClose`.
      node.append(submenu);
      const rect = element.getBoundingClientRect();
      place(submenu, rect.right, rect.top);
      submenu.classList.add("ui-submenu");
      element.setAttribute("aria-expanded", "true");
      open = { element, submenu };
      actionable(submenu)[0]?.focus();
      return;
    }
    item.onSelect?.();
    if (root) options.onClose();
    else node.dispatchEvent(new CustomEvent("ui-menu-done", { bubbles: true }));
  };

  for (const { item, element } of items) {
    element.addEventListener("click", () => {
      run(item, element);
    });
    element.addEventListener("mouseenter", () => {
      if (!item.disabled) element.focus();
    });
  }
  node.addEventListener("keydown", (event) => {
    const focusables = actionable(node);
    const at = focusables.indexOf(document.activeElement as HTMLElement);
    const current = items.find((i) => i.element === document.activeElement);
    const move = (to: number): void => {
      event.preventDefault();
      event.stopPropagation();
      focusables[(to + focusables.length) % focusables.length]?.focus();
    };
    switch (event.key) {
      case "ArrowDown":
        move(at + 1);
        return;
      case "ArrowUp":
        move(at < 0 ? -1 : at - 1);
        return;
      case "Home":
        move(0);
        return;
      case "End":
        move(-1);
        return;
      case "Enter":
      case " ":
        if (current) {
          event.preventDefault();
          event.stopPropagation();
          run(current.item, current.element);
        }
        return;
      case "ArrowRight":
        if (current?.item.submenu) {
          event.preventDefault();
          event.stopPropagation();
          run(current.item, current.element);
        }
        return;
      case "ArrowLeft":
        if (!root) {
          event.preventDefault();
          event.stopPropagation();
          options.onClose();
        }
        return;
      case "Escape":
        event.preventDefault();
        event.stopPropagation();
        if (open) closeSubmenu();
        else options.onClose();
        return;
      default: {
        if (event.key.length !== 1 || event.ctrlKey || event.metaKey || event.altKey) return;
        const hit = items.find(
          (i) => !i.item.disabled && mnemonicOf(i.item.label ?? "") === event.key.toLowerCase(),
        );
        if (hit) {
          event.preventDefault();
          event.stopPropagation();
          run(hit.item, hit.element);
        }
      }
    }
  });
  return node;
}

/** Shows a floating menu at window coordinates and focuses its first item. */
export function showMenu(
  options: MenuOptions,
  x: number,
  y: number,
): { element: HTMLElement; close: () => void } {
  const element = menu(
    {
      ...options,
      onClose: () => {
        close();
      },
    },
    true,
  );
  const previous = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  const onOutside = (event: MouseEvent): void => {
    if (!element.contains(event.target as Node)) close();
  };
  function close(): void {
    document.removeEventListener("mousedown", onOutside, true);
    element.remove();
    previous?.focus();
    options.onClose();
  }
  place(element, x, y);
  document.body.append(element);
  document.addEventListener("mousedown", onOutside, true);
  actionable(element)[0]?.focus();
  return { element, close };
}
