import { create } from "./dom";

export interface TabOptions {
  label: string;
  icon?: Node;
  active?: boolean;
  /** Unsaved changes: a dot replaces the close button until hovered. */
  modified?: boolean;
  onSelect: () => void;
  /** Without it the tab cannot be closed. */
  onClose?: () => void;
  testId?: string;
}

export interface TabHandle {
  readonly element: HTMLElement;
  setActive(active: boolean): void;
  setModified(modified: boolean): void;
}

/** One tab of a tab bar: select with a click, Enter or Space; close with the X, middle click or Delete. */
export function tab(options: TabOptions): TabHandle {
  const node = create("div", "ui-tab", { role: "tab", tabindex: "-1" });
  if (options.icon) {
    const icon = create("span", "ui-tab-icon", { "aria-hidden": "true" });
    icon.append(options.icon);
    node.append(icon);
  }
  const label = create("span", "ui-tab-label");
  label.textContent = options.label;
  node.append(label);
  const dot = create("span", "ui-tab-dot", { "aria-hidden": "true" });
  node.append(dot);
  if (options.onClose) {
    const close = create("button", "ui-tab-close", {
      type: "button",
      "aria-label": `Close ${options.label}`,
      tabindex: "-1",
    });
    close.textContent = "×";
    close.addEventListener("click", (event) => {
      event.stopPropagation();
      options.onClose?.();
    });
    node.append(close);
  }
  if (options.testId) node.dataset.testid = options.testId;
  const handle: TabHandle = {
    element: node,
    setActive(active) {
      node.setAttribute("aria-selected", String(active));
      node.tabIndex = active ? 0 : -1;
    },
    setModified(modified) {
      node.classList.toggle("ui-tab-modified", modified);
      node.dataset.modified = String(modified);
    },
  };
  handle.setActive(options.active ?? false);
  handle.setModified(options.modified ?? false);
  node.addEventListener("click", () => {
    options.onSelect();
  });
  node.addEventListener("auxclick", (event) => {
    if (event.button === 1 && options.onClose) {
      event.preventDefault();
      options.onClose();
    }
  });
  node.addEventListener("keydown", (event) => {
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      options.onSelect();
    } else if (event.key === "Delete" && options.onClose) {
      event.preventDefault();
      options.onClose();
    }
  });
  return handle;
}

export interface TreeRowOptions {
  label: string;
  /** Zero for the root. */
  depth: number;
  icon?: Node;
  /** A folder; shows a chevron. */
  expandable?: boolean;
  expanded?: boolean;
  selected?: boolean;
  /** Greyed (ignored entries). */
  muted?: boolean;
  /** Small text after the label ("library root", a path). */
  suffix?: string;
  onActivate: () => void;
  /** Called with the new state when a folder opens or closes. */
  onToggle?: (expanded: boolean) => void;
  testId?: string;
}

export interface TreeRowHandle {
  readonly element: HTMLElement;
  setSelected(selected: boolean): void;
  setExpanded(expanded: boolean): void;
}

/**
 * A row of the project tree: indent guides, a chevron for folders, an icon
 * and a label. Right opens, Left closes, Enter activates.
 */
export function treeRow(options: TreeRowOptions): TreeRowHandle {
  const node = create("div", "ui-tree-row", {
    role: "treeitem",
    tabindex: "-1",
    "aria-level": String(options.depth + 1),
  });
  for (let level = 0; level < options.depth; level++) {
    node.append(create("span", "ui-tree-guide", { "aria-hidden": "true" }));
  }
  const chevron = create("span", "ui-tree-chevron", { "aria-hidden": "true" });
  if (options.expandable) chevron.textContent = "›";
  node.append(chevron);
  if (options.icon) {
    const icon = create("span", "ui-tree-icon", { "aria-hidden": "true" });
    icon.append(options.icon);
    node.append(icon);
  }
  const label = create("span", "ui-tree-label");
  label.textContent = options.label;
  node.append(label);
  if (options.suffix) {
    const suffix = create("span", "ui-tree-suffix");
    suffix.textContent = options.suffix;
    node.append(suffix);
  }
  node.classList.toggle("ui-muted", options.muted ?? false);
  if (options.testId) node.dataset.testid = options.testId;

  const handle: TreeRowHandle = {
    element: node,
    setSelected(selected) {
      node.setAttribute("aria-selected", String(selected));
    },
    setExpanded(expanded) {
      if (!options.expandable) return;
      node.setAttribute("aria-expanded", String(expanded));
    },
  };
  handle.setSelected(options.selected ?? false);
  handle.setExpanded(options.expanded ?? false);

  const toggle = (expanded: boolean): void => {
    if (!options.expandable || node.getAttribute("aria-expanded") === String(expanded)) return;
    handle.setExpanded(expanded);
    options.onToggle?.(expanded);
  };
  chevron.addEventListener("click", (event) => {
    event.stopPropagation();
    toggle(node.getAttribute("aria-expanded") !== "true");
  });
  node.addEventListener("click", () => {
    options.onActivate();
  });
  node.addEventListener("keydown", (event) => {
    if (event.key === "ArrowRight") {
      event.preventDefault();
      toggle(true);
    } else if (event.key === "ArrowLeft") {
      event.preventDefault();
      toggle(false);
    } else if (event.key === "Enter") {
      event.preventDefault();
      options.onActivate();
    }
  });
  return handle;
}

export interface ListRowOptions {
  label: string;
  icon?: Node;
  /** Muted text after the label (a path, a kind). */
  detail?: string;
  /** Right-aligned shortcut text. */
  shortcut?: string;
  selected?: boolean;
  onActivate: () => void;
  testId?: string;
}

export interface ListRowHandle {
  readonly element: HTMLElement;
  setSelected(selected: boolean): void;
}

/** A row of a list (Search Everywhere, completion, chooser). */
export function listRow(options: ListRowOptions): ListRowHandle {
  const node = create("div", "ui-list-row", { role: "option" });
  if (options.icon) {
    const icon = create("span", "ui-list-icon", { "aria-hidden": "true" });
    icon.append(options.icon);
    node.append(icon);
  }
  const label = create("span", "ui-list-label");
  label.textContent = options.label;
  node.append(label);
  if (options.detail) {
    const detail = create("span", "ui-list-detail");
    detail.textContent = options.detail;
    node.append(detail);
  }
  if (options.shortcut) {
    const shortcut = create("span", "ui-list-shortcut");
    shortcut.textContent = options.shortcut;
    node.append(shortcut);
  }
  if (options.testId) node.dataset.testid = options.testId;
  const handle: ListRowHandle = {
    element: node,
    setSelected(selected) {
      node.setAttribute("aria-selected", String(selected));
    },
  };
  handle.setSelected(options.selected ?? false);
  node.addEventListener("click", () => {
    options.onActivate();
  });
  return handle;
}
