// Breadcrumbs in the status bar: project > folders > file > scopes at the
// caret. The scopes come from Rust (`CaretInfo.breadcrumbs`); the rest is the
// file's own path. Only scopes are buttons: they move the caret. The project
// and folders have no action, so they are text, not dead buttons.

/** A scope around the caret, as Rust reports it. */
export interface Scope {
  label: string;
  kind: string;
  /** UTF-16 offset of the scope's start. */
  offset: number;
}

/** What the breadcrumbs show. */
export interface BreadcrumbModel {
  /** Name of the open project. */
  project: string;
  /** Project-relative path of the active file, or an absolute one for library code. */
  path: string;
  scopes: readonly Scope[];
}

function node<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className: string,
  testid?: string,
): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  element.className = className;
  if (testid) element.dataset.testid = testid;
  return element;
}

function separator(): HTMLElement {
  const sep = node("span", "crumb-sep");
  sep.textContent = "›";
  sep.setAttribute("aria-hidden", "true");
  return sep;
}

/** Whether a path from Rust is absolute (library code outside the project). */
export function isAbsolutePath(path: string): boolean {
  return path.startsWith("/") || /^[A-Za-z]:[\\/]/.test(path) || path.startsWith("\\\\");
}

/** The segments of the file path, without empty parts. */
export function pathSegments(path: string): string[] {
  return path.split(/[\\/]+/).filter((part) => part.length > 0);
}

/**
 * Fills `target` with the breadcrumbs of `model` (nothing for null). The file
 * path shrinks first when the bar is narrow; the scopes stay.
 */
export function renderBreadcrumbs(
  target: HTMLElement,
  model: BreadcrumbModel | null,
  onScope: (scope: Scope) => void,
): void {
  if (!model) {
    target.replaceChildren();
    return;
  }
  const trail = node("span", "crumb-trail", "crumb-trail");
  const parts: { text: string; testid: string }[] = [];
  if (!isAbsolutePath(model.path) && model.project) {
    parts.push({ text: model.project, testid: "crumb-project" });
  }
  for (const segment of pathSegments(model.path)) {
    parts.push({ text: segment, testid: "crumb-path" });
  }
  parts.forEach((part, index) => {
    if (index > 0) trail.append(separator());
    const item = node("span", "crumb-text", part.testid);
    item.textContent = part.text;
    if (index === parts.length - 1) item.setAttribute("aria-current", "page");
    trail.append(item);
  });

  const scopes = node("span", "crumb-scopes", "crumb-scopes");
  model.scopes.forEach((scope, index) => {
    if (index > 0 || parts.length > 0) scopes.append(separator());
    const button = node("button", "crumb", "crumb");
    button.type = "button";
    button.title = scope.kind;
    button.textContent = scope.label;
    button.addEventListener("click", () => {
      onScope(scope);
    });
    scopes.append(button);
  });
  target.replaceChildren(trail, scopes);
}
