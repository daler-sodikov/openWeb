import { create } from "./dom";

export type ButtonVariant = "primary" | "secondary" | "ghost";

export interface ButtonOptions {
  label: string;
  onClick: (event: MouseEvent) => void;
  variant?: ButtonVariant;
  /** Decorative icon before the label. */
  icon?: Node;
  title?: string;
  disabled?: boolean;
  testId?: string;
}

/** A text button. Primary is the amber call to action; one per dialog. */
export function button(options: ButtonOptions): HTMLButtonElement {
  const node = create("button", `ui-button ui-button-${options.variant ?? "secondary"}`, {
    type: "button",
  });
  if (options.icon) {
    const icon = create("span", "ui-button-icon", { "aria-hidden": "true" });
    icon.append(options.icon);
    node.append(icon);
  }
  const label = create("span", "ui-button-label");
  label.textContent = options.label;
  node.append(label);
  if (options.title) node.title = options.title;
  if (options.testId) node.dataset.testid = options.testId;
  node.disabled = options.disabled ?? false;
  node.addEventListener("click", (event) => {
    options.onClick(event);
  });
  return node;
}

export interface IconButtonOptions {
  /** The accessible name; also the tooltip text. */
  label: string;
  icon: Node;
  onClick: (event: MouseEvent) => void;
  /** For toggles (tool window stripe, split): shows and announces the state. */
  pressed?: boolean;
  disabled?: boolean;
  testId?: string;
}

/** A square button with an icon and no text. */
export function iconButton(options: IconButtonOptions): HTMLButtonElement {
  const node = create("button", "ui-icon-button", {
    type: "button",
    "aria-label": options.label,
  });
  node.title = options.label;
  const icon = create("span", "ui-button-icon", { "aria-hidden": "true" });
  icon.append(options.icon);
  node.append(icon);
  if (options.pressed !== undefined) node.setAttribute("aria-pressed", String(options.pressed));
  if (options.testId) node.dataset.testid = options.testId;
  node.disabled = options.disabled ?? false;
  node.addEventListener("click", (event) => {
    options.onClick(event);
  });
  return node;
}
