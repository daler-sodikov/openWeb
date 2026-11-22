import { create, place, uid } from "./dom";

export interface PanelHeaderOptions {
  title: string;
  /** Icon buttons on the right (collapse, options). */
  actions?: readonly HTMLElement[];
  testId?: string;
}

/** The title row of a tool window or side panel. */
export function panelHeader(options: PanelHeaderOptions): HTMLElement {
  const node = create("div", "ui-panel-header");
  const title = create("span", "ui-panel-title");
  title.textContent = options.title;
  node.append(title);
  if (options.actions?.length) {
    const actions = create("span", "ui-panel-actions");
    actions.append(...options.actions);
    node.append(actions);
  }
  if (options.testId) node.dataset.testid = options.testId;
  return node;
}

export interface StatusBarItemOptions {
  text: string;
  title?: string;
  icon?: Node;
  /** Makes the item a button (line:col opens Go to Line). */
  onClick?: () => void;
  testId?: string;
}

export interface StatusBarItemHandle {
  readonly element: HTMLElement;
  setText(text: string): void;
}

/** One item of the status bar: text, optional icon, optional click. */
export function statusBarItem(options: StatusBarItemOptions): StatusBarItemHandle {
  const node = options.onClick
    ? create("button", "ui-status-item ui-status-item-button", { type: "button" })
    : create("span", "ui-status-item");
  if (options.icon) {
    const icon = create("span", "ui-status-icon", { "aria-hidden": "true" });
    icon.append(options.icon);
    node.append(icon);
  }
  const label = create("span", "ui-status-text");
  label.textContent = options.text;
  node.append(label);
  if (options.title) node.title = options.title;
  if (options.testId) node.dataset.testid = options.testId;
  if (options.onClick) {
    const onClick = options.onClick;
    node.addEventListener("click", () => {
      onClick();
    });
  }
  return {
    element: node,
    setText(text) {
      label.textContent = text;
    },
  };
}

const TOOLTIP_DELAY_MS = 500;

/**
 * Shows `text` in a tooltip after a short hover, or at once on keyboard
 * focus; hides on leave, blur, Escape or click. Returns a function that
 * removes the tooltip and the listeners.
 */
export function tooltip(target: HTMLElement, text: string, delayMs = TOOLTIP_DELAY_MS): () => void {
  let bubble: HTMLElement | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const hide = (): void => {
    clearTimeout(timer);
    bubble?.remove();
    bubble = null;
    target.removeAttribute("aria-describedby");
  };
  const show = (): void => {
    if (bubble) return;
    const id = uid("ui-tooltip");
    bubble = create("div", "ui-tooltip", { role: "tooltip", id });
    bubble.textContent = text;
    target.setAttribute("aria-describedby", id);
    target.ownerDocument.body.append(bubble);
    const rect = target.getBoundingClientRect();
    place(bubble, rect.left, rect.bottom);
  };
  const later = (): void => {
    clearTimeout(timer);
    timer = setTimeout(show, delayMs);
  };
  const onKey = (event: Event): void => {
    if ((event as KeyboardEvent).key === "Escape") hide();
  };
  target.addEventListener("mouseenter", later);
  target.addEventListener("mouseleave", hide);
  target.addEventListener("focus", show);
  target.addEventListener("blur", hide);
  target.addEventListener("mousedown", hide);
  target.addEventListener("keydown", onKey);
  return () => {
    hide();
    target.removeEventListener("mouseenter", later);
    target.removeEventListener("mouseleave", hide);
    target.removeEventListener("focus", show);
    target.removeEventListener("blur", hide);
    target.removeEventListener("mousedown", hide);
    target.removeEventListener("keydown", onKey);
  };
}
