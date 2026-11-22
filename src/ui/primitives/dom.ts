// Small helpers shared by the primitives. Primitives build plain DOM; their
// look is in primitives.css and uses design tokens only.

export function create<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className: string,
  attrs: Record<string, string> = {},
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  node.className = className;
  for (const [key, value] of Object.entries(attrs)) node.setAttribute(key, value);
  return node;
}

/** Sets the text without parsing it as markup. */
export function text(node: HTMLElement, value: string): void {
  node.textContent = value;
}

let nextId = 1;

/** A document-unique id for aria relations. */
export function uid(prefix: string): string {
  return `${prefix}-${String(nextId++)}`;
}

/** The focusable descendants of `root`, in tab order. */
export function focusable(root: HTMLElement): HTMLElement[] {
  const selector =
    'a[href], button, input, select, textarea, [tabindex]:not([tabindex="-1"]), [contenteditable="true"]';
  return [...root.querySelectorAll<HTMLElement>(selector)].filter(
    (node) =>
      !node.hasAttribute("disabled") && !node.hidden && node.getAttribute("aria-hidden") !== "true",
  );
}

/**
 * Puts a floating element at window coordinates. The position is a runtime
 * value, so it goes through two custom properties that primitives.css reads.
 */
export function place(node: HTMLElement, x: number, y: number): void {
  node.style.setProperty("--ui-x", `${String(Math.round(x))}px`);
  node.style.setProperty("--ui-y", `${String(Math.round(y))}px`);
}
