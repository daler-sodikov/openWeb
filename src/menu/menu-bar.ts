// The menu bar: one button per top-level menu. A click or the arrow keys open
// a dropdown (the shared menu primitive); while one is open, hovering another
// button or pressing Left/Right switches to it; Alt+letter opens a menu by its
// mnemonic on Linux and Windows. Which items exist and what they run is in
// `model.ts`; this file only shows them.
import "../styles/menubar.css";

import { menu, mnemonicOf, plainLabel } from "../ui/primitives";
import { create, place } from "../ui/primitives/dom";
import { MENUS, resolveEntries, type MenuHost, type MenuSpec } from "./model";

export interface MenuBarOptions {
  host: MenuHost;
  /** macOS has Option+letter for typing, so no Alt mnemonics there. */
  mac: boolean;
  /** The menus; the real ones by default. */
  specs?: readonly MenuSpec[];
  /**
   * True while another widget owns the keyboard (a terminal passes Alt+letter
   * to the shell for word movement); the mnemonics then do nothing.
   */
  keysBlocked?: () => boolean;
}

interface Open {
  index: number;
  dropdown: HTMLElement;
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

export class MenuBar {
  readonly element = create("div", "menubar", {
    role: "menubar",
    "aria-label": "Main menu",
    "data-testid": "menu-bar",
  });
  private readonly specs: readonly MenuSpec[];
  private readonly host: MenuHost;
  private readonly mac: boolean;
  private readonly keysBlocked: () => boolean;
  private readonly buttons: HTMLButtonElement[] = [];
  private current: Open | null = null;
  /** What had focus before the bar took it; gets it back when the menu closes. */
  private previous: HTMLElement | null = null;
  /**
   * The last element outside the bar and its dropdown that had focus. A click
   * on a bar button focuses the button before the menu opens, so this is what
   * the user was working in.
   */
  private outside: HTMLElement | null = null;
  /** The title whose menu the pointer opened by moving onto it (-1: none). */
  private openedByHover = -1;

  constructor(options: MenuBarOptions) {
    this.specs = options.specs ?? MENUS;
    this.mac = options.mac;
    this.keysBlocked = options.keysBlocked ?? (() => false);
    // The item runs after the menu has closed and given focus back, so an
    // action that opens a popup keeps the focus that popup takes.
    this.host = {
      ...options.host,
      run: (action) => {
        setTimeout(() => {
          options.host.run(action);
        }, 0);
      },
      toggleToolWindow: (id) => {
        setTimeout(() => {
          options.host.toggleToolWindow(id);
        }, 0);
      },
    };
    this.specs.forEach((spec, index) => {
      const button = create("button", "menubar-item", {
        type: "button",
        role: "menuitem",
        "aria-haspopup": "menu",
        "aria-expanded": "false",
        "aria-label": plainLabel(spec.label),
        tabindex: index === 0 ? "0" : "-1",
        "data-testid": `menu-bar-${spec.id}`,
      });
      renderLabel(button, spec.label);
      button.addEventListener("click", () => {
        // The pointer arrived on this title and opened its menu (below); the
        // click that follows is the same gesture and must not close it again.
        if (this.openedByHover === index) {
          this.openedByHover = -1;
          return;
        }
        if (this.current?.index === index) this.close(true);
        else this.open(index);
      });
      button.addEventListener("mouseenter", () => {
        if (this.current && this.current.index !== index) {
          this.open(index);
          this.openedByHover = index;
        }
      });
      button.addEventListener("mouseleave", () => {
        if (this.openedByHover === index) this.openedByHover = -1;
      });
      button.addEventListener("keydown", (event) => {
        this.onButtonKey(event, index);
      });
      this.buttons.push(button);
      this.element.append(button);
    });
    window.addEventListener("keydown", this.onWindowKey, true);
    document.addEventListener("mousedown", this.onOutside, true);
    document.addEventListener("focusin", this.onFocusIn);
  }

  /** Whether a dropdown is showing. */
  get isOpen(): boolean {
    return this.current !== null;
  }

  /** Opens the menu with `id` (a spec id such as "file"); false if there is none. */
  openById(id: string): boolean {
    const index = this.specs.findIndex((spec) => spec.id === id);
    if (index < 0) return false;
    this.open(index);
    return true;
  }

  /** Closes the dropdown, if any, and gives focus back to where it was unless told not to. */
  close(restoreFocus = true): void {
    if (!this.removeDropdown()) return;
    const previous = this.previous;
    this.previous = null;
    if (restoreFocus && previous?.isConnected) previous.focus();
  }

  /** Takes the dropdown away; false if there was none. Keeps `previous`, for a switch to another menu. */
  private removeDropdown(): boolean {
    const open = this.current;
    if (!open) return false;
    this.current = null;
    this.openedByHover = -1;
    open.dropdown.remove();
    const button = this.buttons[open.index];
    button?.setAttribute("aria-expanded", "false");
    button?.classList.remove("open");
    return true;
  }

  private isOwn(node: Node): boolean {
    return (
      this.element.contains(node) ||
      (node instanceof Element && !!node.closest(".menubar-dropdown"))
    );
  }

  /** The element that should get focus back: where the user was before the bar. */
  private focusToReturnTo(): HTMLElement | null {
    const active = document.activeElement;
    if (active instanceof HTMLElement && !this.isOwn(active)) return active;
    return this.outside;
  }

  private readonly onFocusIn = (event: FocusEvent): void => {
    const target = event.target;
    if (target instanceof HTMLElement && !this.isOwn(target)) this.outside = target;
  };

  /** Removes the listeners and any open dropdown. */
  dispose(): void {
    this.close(false);
    window.removeEventListener("keydown", this.onWindowKey, true);
    document.removeEventListener("mousedown", this.onOutside, true);
    document.removeEventListener("focusin", this.onFocusIn);
  }

  private open(index: number): void {
    const spec = this.specs[index];
    const button = this.buttons[index];
    if (!spec || !button) return;
    // Switching from another menu keeps what to give focus back to.
    if (!this.removeDropdown()) this.previous = this.focusToReturnTo();
    const popup = menu(
      {
        items: resolveEntries(spec.entries, this.host),
        label: plainLabel(spec.label),
        onClose: () => {
          this.close(true);
        },
      },
      true,
    );
    // Not `menu-<id>`: an item for the action `run` is `menu-run`.
    popup.dataset.testid = `menu-dropdown-${spec.id}`;
    const dropdown = create("div", "menubar-dropdown");
    dropdown.append(popup);
    dropdown.addEventListener("keydown", (event) => {
      this.onDropdownKey(event, index);
    });
    document.body.append(dropdown);
    const rect = button.getBoundingClientRect();
    place(popup, rect.left, rect.bottom);
    this.current = { index, dropdown };
    button.setAttribute("aria-expanded", "true");
    button.classList.add("open");
    const first = popup.querySelector<HTMLElement>(
      ":scope > .ui-menu-item:not([aria-disabled='true'])",
    );
    (first ?? button).focus();
  }

  /** Left and Right reach here only from the top level of a dropdown (the menu handles the rest). */
  private onDropdownKey(event: KeyboardEvent, index: number): void {
    if (event.key !== "ArrowRight" && event.key !== "ArrowLeft") return;
    event.preventDefault();
    this.open(this.neighbour(index, event.key === "ArrowRight" ? 1 : -1));
  }

  private onButtonKey(event: KeyboardEvent, index: number): void {
    switch (event.key) {
      case "ArrowRight":
      case "ArrowLeft": {
        event.preventDefault();
        const next = this.neighbour(index, event.key === "ArrowRight" ? 1 : -1);
        if (this.current) this.open(next);
        else this.focusButton(next);
        return;
      }
      case "ArrowDown":
      case "Enter":
      case " ":
        event.preventDefault();
        this.open(index);
        return;
      case "Home":
      case "End": {
        event.preventDefault();
        const edge = event.key === "Home" ? 0 : this.buttons.length - 1;
        if (this.current) this.open(edge);
        else this.focusButton(edge);
        return;
      }
      case "Escape":
        if (this.current) {
          event.preventDefault();
          this.close(true);
        } else if (this.outside?.isConnected) {
          // Leaving the bar (reached by F10 or Tab) goes back to the work.
          event.preventDefault();
          this.outside.focus();
        }
        return;
      default:
    }
  }

  private neighbour(index: number, step: 1 | -1): number {
    return (index + step + this.buttons.length) % this.buttons.length;
  }

  private focusButton(index: number): void {
    this.buttons.forEach((button, i) => {
      button.tabIndex = i === index ? 0 : -1;
    });
    this.buttons[index]?.focus();
  }

  /** The bar button that is in the tab order (the one the bar was last at). */
  private rovingIndex(): number {
    return Math.max(
      0,
      this.buttons.findIndex((button) => button.tabIndex === 0),
    );
  }

  /**
   * F10 puts the keyboard on the bar (on Linux and Windows, where menus have
   * it by habit; macOS has no such key), and Alt+letter opens the menu with
   * that mnemonic (not on macOS either). Both stay out of the way while a
   * terminal, a popup or a dialog has the keyboard.
   */
  private readonly onWindowKey = (event: KeyboardEvent): void => {
    if (this.mac || event.defaultPrevented || this.keysBlocked()) return;
    if (
      event.key === "F10" &&
      !event.altKey &&
      !event.ctrlKey &&
      !event.metaKey &&
      !event.shiftKey
    ) {
      event.preventDefault();
      event.stopPropagation();
      if (!this.current) this.focusButton(this.rovingIndex());
      return;
    }
    if (!event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    if (event.key.length !== 1) return;
    const letter = event.key.toLowerCase();
    const index = this.specs.findIndex((spec) => mnemonicOf(spec.label) === letter);
    if (index < 0) return;
    event.preventDefault();
    event.stopPropagation();
    this.open(index);
  };

  private readonly onOutside = (event: MouseEvent): void => {
    const open = this.current;
    if (!open) return;
    const target = event.target;
    if (
      target instanceof Node &&
      (open.dropdown.contains(target) || this.element.contains(target))
    ) {
      return;
    }
    this.close(false);
  };
}
