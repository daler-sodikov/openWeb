import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import {
  THEME_KEY,
  THEME_PREFERENCES,
  appliedTheme,
  applyTheme,
  isDarkTheme,
  loadTheme,
  onThemeChange,
  parseTheme,
  prefersDark,
  restoreTheme,
  saveTheme,
  setTheme,
  type ThemeStorage,
} from "./theme";

/** A `matchMedia` whose answer and change events the test controls. */
function fakeSystem(dark: boolean) {
  const handlers = new Set<() => void>();
  let isDark = dark;
  vi.spyOn(window, "matchMedia").mockImplementation(
    () =>
      ({
        get matches() {
          return isDark;
        },
        addEventListener: (_type: string, handler: () => void) => handlers.add(handler),
        removeEventListener: (_type: string, handler: () => void) => handlers.delete(handler),
      }) as unknown as MediaQueryList,
  );
  return {
    switchTo(next: boolean) {
      isDark = next;
      for (const handler of [...handlers]) handler();
    },
    handlers,
  };
}

function memory(initial: string | null = null): ThemeStorage & { value: string | null } {
  const store = { value: initial } as ThemeStorage & { value: string | null };
  store.getItem = () => store.value;
  store.setItem = (_key, value) => {
    store.value = value;
  };
  return store;
}

beforeEach(() => {
  delete document.documentElement.dataset.theme;
  window.localStorage.clear();
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe("parseTheme", () => {
  it("keeps dark and light and turns everything else into system", () => {
    expect(parseTheme("dark")).toBe("dark");
    expect(parseTheme("light")).toBe("light");
    for (const other of [null, "", "system", "Dark", "blue", "{}"]) {
      expect(parseTheme(other), String(other)).toBe("system");
    }
  });

  it("lists the three choices in the order of the menu", () => {
    expect(THEME_PREFERENCES).toEqual(["system", "dark", "light"]);
  });
});

describe("storage", () => {
  it("round-trips the choice", () => {
    const store = memory();
    for (const choice of THEME_PREFERENCES) {
      saveTheme(choice, store);
      expect(loadTheme(store)).toBe(choice);
    }
    expect(store.value).toBe("light");
  });

  it("is system with nothing stored, a broken value, no storage or a storage that throws", () => {
    expect(loadTheme(memory())).toBe("system");
    expect(loadTheme(memory("purple"))).toBe("system");
    expect(loadTheme(null)).toBe("system");
    const broken: ThemeStorage = {
      getItem: () => {
        throw new Error("blocked");
      },
      setItem: () => {
        throw new Error("blocked");
      },
    };
    expect(loadTheme(broken)).toBe("system");
    expect(() => {
      saveTheme("dark", broken);
    }).not.toThrow();
    expect(() => {
      saveTheme("dark", null);
    }).not.toThrow();
  });

  it("uses one key, the one the end-to-end test reads", () => {
    expect(THEME_KEY).toBe("ferrule.theme.v1");
  });
});

describe("applyTheme and appliedTheme", () => {
  it("puts dark and light on the element and removes the attribute for the system's", () => {
    const root = document.createElement("html");
    applyTheme("dark", root);
    expect(root.dataset.theme).toBe("dark");
    expect(appliedTheme(root)).toBe("dark");
    applyTheme("light", root);
    expect(root.dataset.theme).toBe("light");
    applyTheme("system", root);
    expect(root.hasAttribute("data-theme")).toBe(false);
    expect(appliedTheme(root)).toBe("system");
  });

  it("reads an unknown attribute as system", () => {
    const root = document.createElement("html");
    root.dataset.theme = "sepia";
    expect(appliedTheme(root)).toBe("system");
  });

  it("works on the page's own root by default", () => {
    applyTheme("light");
    expect(document.documentElement.dataset.theme).toBe("light");
    expect(appliedTheme()).toBe("light");
  });
});

describe("isDarkTheme and prefersDark", () => {
  it("follows the OS only for system", () => {
    expect(isDarkTheme("system", true)).toBe(true);
    expect(isDarkTheme("system", false)).toBe(false);
    expect(isDarkTheme("dark", false)).toBe(true);
    expect(isDarkTheme("light", true)).toBe(false);
  });

  it("reads the page's choice and the OS", () => {
    fakeSystem(true);
    expect(prefersDark()).toBe(true);
    applyTheme("light");
    expect(prefersDark()).toBe(false);
    applyTheme("dark");
    expect(prefersDark()).toBe(true);
  });
});

describe("setTheme, restoreTheme and onThemeChange", () => {
  it("applies the choice, remembers it and tells the listeners", () => {
    fakeSystem(false);
    const seen = vi.fn();
    const stop = onThemeChange(seen);
    setTheme("dark");
    expect(document.documentElement.dataset.theme).toBe("dark");
    expect(window.localStorage.getItem(THEME_KEY)).toBe("dark");
    expect(seen).toHaveBeenCalledTimes(1);
    stop();
    setTheme("light");
    expect(seen).toHaveBeenCalledTimes(1);
  });

  it("restores the remembered choice at the start", () => {
    window.localStorage.setItem(THEME_KEY, "light");
    expect(restoreTheme()).toBe("light");
    expect(document.documentElement.dataset.theme).toBe("light");
    window.localStorage.setItem(THEME_KEY, "nonsense");
    expect(restoreTheme()).toBe("system");
    expect(document.documentElement.hasAttribute("data-theme")).toBe(false);
  });

  it("also tells the listeners when the OS switches, and stops when unsubscribed", () => {
    const system = fakeSystem(false);
    const seen = vi.fn();
    const stop = onThemeChange(seen);
    system.switchTo(true);
    expect(seen).toHaveBeenCalledTimes(1);
    stop();
    expect(system.handlers.size).toBe(0);
    system.switchTo(false);
    expect(seen).toHaveBeenCalledTimes(1);
  });
});
