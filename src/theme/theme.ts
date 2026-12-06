// The theme switch (docs/M6-DESIGN.md, Part 1, item 10): system, dark or
// light. `tokens.css` does the work: it follows the OS unless `data-theme` on
// <html> forces one, so "system" is simply no attribute. This module keeps the
// choice (in the webview's storage: it is view state, like the layout sizes),
// puts it on <html> and tells whoever draws with their own colors (the
// editor's CodeMirror base styles) when the effective theme changes.

/** What the user chose. */
export type ThemePreference = "system" | "dark" | "light";

/** Every choice, in the order the menu lists them. */
export const THEME_PREFERENCES: readonly ThemePreference[] = ["system", "dark", "light"];

/** Where the choice is kept. */
export const THEME_KEY = "ferrule.theme.v1";

/** Minimal storage the theme needs (localStorage, or a stub in tests). */
export interface ThemeStorage {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

/** A stored text as a choice; anything else is "system". */
export function parseTheme(text: string | null): ThemePreference {
  return text === "dark" || text === "light" ? text : "system";
}

/** localStorage, or null where it is blocked (the choice is then not remembered). */
function browserStorage(): ThemeStorage | null {
  try {
    const probe = window.localStorage;
    probe.getItem(THEME_KEY);
    return probe;
  } catch {
    return null;
  }
}

/** The remembered choice. */
export function loadTheme(storage: ThemeStorage | null = browserStorage()): ThemePreference {
  try {
    return parseTheme(storage?.getItem(THEME_KEY) ?? null);
  } catch {
    return "system";
  }
}

/** Remembers the choice; a blocked storage only means it is forgotten at exit. */
export function saveTheme(
  preference: ThemePreference,
  storage: ThemeStorage | null = browserStorage(),
): void {
  try {
    storage?.setItem(THEME_KEY, preference);
  } catch {
    // Storage full or blocked.
  }
}

/** Puts the choice on `root`: `data-theme` for dark and light, nothing for the system's. */
export function applyTheme(
  preference: ThemePreference,
  root: HTMLElement = document.documentElement,
): void {
  if (preference === "system") delete root.dataset.theme;
  else root.dataset.theme = preference;
}

/** The choice currently on `root`. */
export function appliedTheme(root: HTMLElement = document.documentElement): ThemePreference {
  return parseTheme(root.dataset.theme ?? null);
}

/** Whether the effective theme is dark, given the choice and the OS setting. */
export function isDarkTheme(preference: ThemePreference, systemDark: boolean): boolean {
  return preference === "system" ? systemDark : preference === "dark";
}

const listeners = new Set<() => void>();

function systemDark(): boolean {
  return window.matchMedia("(prefers-color-scheme: dark)").matches;
}

/** Whether the UI is dark now (the choice, or the OS when the choice is "system"). */
export function prefersDark(): boolean {
  return isDarkTheme(appliedTheme(), systemDark());
}

/** Applies and remembers a choice, and tells the listeners. */
export function setTheme(preference: ThemePreference): void {
  applyTheme(preference);
  saveTheme(preference);
  for (const listener of [...listeners]) listener();
}

/** Applies the remembered choice (call before the first paint). */
export function restoreTheme(): ThemePreference {
  const preference = loadTheme();
  applyTheme(preference);
  return preference;
}

/** Calls `listener` when the effective theme may have changed: a new choice, or the OS switched. */
export function onThemeChange(listener: () => void): () => void {
  listeners.add(listener);
  const query = window.matchMedia("(prefers-color-scheme: dark)");
  const onSystem = (): void => {
    listener();
  };
  query.addEventListener("change", onSystem);
  return () => {
    listeners.delete(listener);
    query.removeEventListener("change", onSystem);
  };
}
