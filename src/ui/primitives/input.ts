import { create } from "./dom";

export interface InputOptions {
  /** The accessible name (there is no visible label). */
  label: string;
  value?: string;
  placeholder?: string;
  invalid?: boolean;
  onInput?: (value: string) => void;
  /** Enter. */
  onSubmit?: (value: string) => void;
  /** Escape. */
  onCancel?: () => void;
  testId?: string;
}

/** A single-line text field. */
export function input(options: InputOptions): HTMLInputElement {
  const node = create("input", "ui-input", { type: "text", "aria-label": options.label });
  node.value = options.value ?? "";
  if (options.placeholder) node.placeholder = options.placeholder;
  if (options.invalid) node.setAttribute("aria-invalid", "true");
  if (options.testId) node.dataset.testid = options.testId;
  node.spellcheck = false;
  node.addEventListener("input", () => {
    options.onInput?.(node.value);
  });
  node.addEventListener("keydown", (event) => {
    if (event.isComposing) return;
    if (event.key === "Enter" && options.onSubmit) {
      event.preventDefault();
      options.onSubmit(node.value);
    } else if (event.key === "Escape" && options.onCancel) {
      event.preventDefault();
      options.onCancel();
    }
  });
  return node;
}
