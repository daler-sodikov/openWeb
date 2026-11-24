// The tab bar of one editor group (M6-5): file icon, close on hover, a dot
// for modified documents, a strip that scrolls when the tabs do not fit with
// an "all tabs" menu, and a split button. The workbench owns the state and
// calls `renderTabBar` whenever it changes; nothing here keeps a document.
import { fileIcon, uiIcon } from "../ui/icons";
import { iconButton, showMenu, tab } from "../ui/primitives";
import { isOverflowing, overflowEntries, type TabItem } from "./tab-model";
import "./tab-bar.css";

export interface TabBarOptions {
  tabs: readonly TabItem[];
  /** Whether the split button is shown (a second group can still be made). */
  canSplit: boolean;
  onSelect(index: number): void;
  onClose(index: number): void;
  onSplit(): void;
}

function div(className: string, testId?: string): HTMLElement {
  const node = document.createElement("div");
  node.className = className;
  if (testId) node.dataset.testid = testId;
  return node;
}

/** The observer of each bar's strip, so a rebuild stops watching the old one. */
const observers = new WeakMap<HTMLElement, ResizeObserver>();

/** Rebuilds `bar` from `options`; the active tab is scrolled into view. */
export function renderTabBar(bar: HTMLElement, options: TabBarOptions): void {
  const strip = div("tab-strip", "tab-strip");
  strip.setAttribute("role", "presentation");
  let activeElement: HTMLElement | null = null;

  options.tabs.forEach((item, index) => {
    const handle = tab({
      label: item.name,
      icon: fileIcon(item.name),
      active: item.active,
      modified: item.dirty,
      testId: "tab",
      onSelect: () => {
        options.onSelect(index);
      },
      onClose: () => {
        options.onClose(index);
      },
    });
    const element = handle.element;
    element.dataset.path = item.path;
    element.title = item.readOnly ? `${item.path} (read-only)` : item.path;
    element.classList.toggle("active", item.active);
    element.classList.toggle("dirty", item.dirty);
    element.classList.toggle("read-only", item.readOnly);
    // The label, the modified marker and the close button keep the test ids
    // the end-to-end tests read them by.
    const label = element.querySelector<HTMLElement>(".ui-tab-label");
    if (label) {
      label.dataset.testid = "tab-label";
      if (item.readOnly) {
        const lock = document.createElement("span");
        lock.className = "tab-read-only";
        lock.dataset.testid = "tab-read-only";
        lock.textContent = "RO";
        lock.setAttribute("aria-label", "read-only");
        label.append(lock);
      }
    }
    const dot = element.querySelector<HTMLElement>(".ui-tab-dot");
    if (dot) {
      dot.dataset.testid = "tab-dirty";
      dot.textContent = item.dirty ? "●" : "";
      dot.setAttribute("aria-label", item.dirty ? "modified" : "");
    }
    const close = element.querySelector<HTMLElement>(".ui-tab-close");
    if (close) {
      close.dataset.testid = "tab-close";
      close.replaceChildren(uiIcon("x"));
      close.setAttribute(
        "aria-label",
        item.dirty ? `Close ${item.name} (modified)` : `Close ${item.name}`,
      );
    }
    if (item.active) activeElement = element;
    strip.append(element);
  });

  const actions = div("tab-actions");
  const overflow = iconButton({
    label: "Show all tabs",
    icon: uiIcon("chevron-down"),
    testId: "tab-overflow",
    onClick: (event) => {
      const target = event.currentTarget as HTMLElement;
      const box = target.getBoundingClientRect();
      showMenu(
        {
          label: "Open tabs",
          onClose: () => undefined,
          items: overflowEntries(options.tabs).map((entry) => ({
            label: entry.label,
            ...(entry.shortcut ? { shortcut: entry.shortcut } : {}),
            testId: "tab-overflow-item",
            onSelect: () => {
              options.onSelect(entry.index);
            },
          })),
        },
        box.left,
        box.bottom,
      );
    },
  });
  overflow.hidden = true;
  actions.append(overflow);
  if (options.canSplit && options.tabs.length > 0) {
    const split = iconButton({
      label: "Split Right",
      icon: uiIcon("columns-2"),
      testId: "split-right",
      onClick: () => {
        options.onSplit();
      },
    });
    actions.append(split);
  }
  bar.replaceChildren(strip, actions);

  const measure = (): void => {
    overflow.hidden = !isOverflowing(strip.scrollWidth, strip.clientWidth);
    (activeElement as HTMLElement | null)?.scrollIntoView({ block: "nearest", inline: "nearest" });
  };
  // Layout is only known once the bar is in the page.
  requestAnimationFrame(measure);
  observers.get(bar)?.disconnect();
  const observer = new ResizeObserver(measure);
  observer.observe(strip);
  observers.set(bar, observer);
}
