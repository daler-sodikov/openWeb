import { describe, expect, it, vi } from "vitest";

import type { KeyAction } from "../ipc/bindings";
import type { ThemePreference } from "../theme/theme";
import { mnemonicOf } from "../ui/primitives";
import {
  MENUS,
  isEnabled,
  menuActions,
  resolveEntries,
  tidy,
  type MenuEntry,
  type MenuHost,
  type MenuState,
} from "./model";

/**
 * Every action `Workbench.runAction` acts on: the editor actions, Git and Run
 * actions, and the global ones of its switch. A menu entry for any other
 * action would do nothing (the workbench ignores it), which the design
 * forbids. When runAction learns a new action, add it here and then to the menu.
 */
const IMPLEMENTED: ReadonlySet<KeyAction> = new Set<KeyAction>([
  // EDITOR_ACTIONS (src/editor/editor-pane.ts)
  "save",
  "undo",
  "redo",
  "addCaretAbove",
  "addCaretBelow",
  "selectNextOccurrence",
  "selectAllOccurrences",
  "closeTab",
  "foldCollapse",
  "foldExpand",
  "foldCollapseAll",
  "foldExpandAll",
  "gotoMatchingBrace",
  "quickDocumentation",
  "gotoDeclaration",
  "gotoTypeDeclaration",
  "gotoImplementation",
  "completion",
  "parameterInfo",
  "findUsages",
  "rename",
  "showIntentions",
  "optimizeImports",
  "sortImports",
  "reformatCode",
  // GIT_ACTIONS (src/git/git-ui.ts)
  "toggleCommit",
  "toggleGitLog",
  "gitBranches",
  "showDiff",
  "toggleBlame",
  "rollbackHunk",
  // RUN_ACTIONS (src/run/run-ui.ts)
  "run",
  "runContext",
  "stopRun",
  "rerun",
  "chooseRunConfiguration",
  "toggleRunWindow",
  "revokeProjectTrust",
  // The switch in Workbench.runAction
  "searchEverywhere",
  "gotoFile",
  "gotoSymbol",
  "gotoAction",
  "recentFiles",
  "gotoLine",
  "findInFiles",
  "replaceInFiles",
  "openFolder",
  "splitRight",
  "toggleProblems",
  "toggleTerminal",
  "restartTypeScriptServer",
]);

const OPEN: MenuState = {
  hasProject: true,
  hasEditor: true,
  editorReadOnly: false,
  running: true,
};
const NOTHING: MenuState = {
  hasProject: false,
  hasEditor: false,
  editorReadOnly: false,
  running: false,
};

function fakeHost(
  state: Partial<MenuState> = {},
  shortcuts: Record<string, string> = {},
  theme: ThemePreference = "system",
) {
  const run = vi.fn<(action: KeyAction) => void>();
  const toggleToolWindow = vi.fn<(id: "project") => void>();
  const setTheme = vi.fn<(preference: ThemePreference) => void>();
  const host: MenuHost = {
    shortcutFor: (action) => shortcuts[action] ?? "",
    toolWindowShortcut: () => "Alt+1",
    state: () => ({ ...OPEN, ...state }),
    run,
    toggleToolWindow,
    theme: () => theme,
    setTheme,
  };
  return { host, run, toggleToolWindow, setTheme };
}

/** Every list of entries of a menu: the menu itself and each submenu. */
function levels(entries: readonly MenuEntry[]): (readonly MenuEntry[])[] {
  return [
    entries,
    ...entries.flatMap((entry) => ("submenu" in entry ? levels(entry.submenu) : [])),
  ];
}

function labelOf(entry: MenuEntry): string | null {
  return "label" in entry ? entry.label : null;
}

describe("the menus", () => {
  it("are the eleven the design lists, in order", () => {
    expect(MENUS.map((m) => m.label.replace("&", ""))).toEqual([
      "File",
      "Edit",
      "View",
      "Navigate",
      "Code",
      "Refactor",
      "Run",
      "Tools",
      "Git",
      "Window",
      "Help",
    ]);
  });

  it("have unique ids and a unique mnemonic each, so Alt+letter is unambiguous", () => {
    expect(new Set(MENUS.map((m) => m.id)).size).toBe(MENUS.length);
    const letters = MENUS.map((m) => mnemonicOf(m.label));
    expect(letters.every((l) => l !== null)).toBe(true);
    expect(new Set(letters).size).toBe(MENUS.length);
  });

  it("give every item a mnemonic that is unique within its own menu or submenu", () => {
    for (const menu of MENUS) {
      for (const level of levels(menu.entries)) {
        const letters = level
          .map(labelOf)
          .filter((label): label is string => label !== null)
          .map((label) => mnemonicOf(label));
        expect(
          letters.every((l) => l !== null),
          `${menu.id}: an item has no mnemonic`,
        ).toBe(true);
        expect(new Set(letters).size, `${menu.id}: a mnemonic is used twice`).toBe(letters.length);
      }
    }
  });

  it("only offer actions the workbench really runs", () => {
    const unknown = menuActions().filter((action) => !IMPLEMENTED.has(action));
    expect(unknown).toEqual([]);
  });

  it("do not offer the unfinished Debug window or Extract refactorings", () => {
    const offered = new Set(menuActions());
    for (const action of ["debug", "resume", "stepOver", "stepInto", "stepOut", "pause"] as const) {
      expect(offered.has(action), action).toBe(false);
    }
    const labels = MENUS.flatMap((m) => levels(m.entries).flat())
      .map(labelOf)
      .filter((label): label is string => label !== null);
    expect(labels.some((label) => /extract|settings/i.test(label))).toBe(false);
  });

  it("never start or end with a separator, or hold two in a row", () => {
    for (const menu of MENUS) {
      for (const level of levels(menu.entries)) {
        const flags = level.map((entry) => "separator" in entry);
        expect(flags[0], `${menu.id} starts with a separator`).toBe(false);
        expect(flags[flags.length - 1], `${menu.id} ends with a separator`).toBe(false);
        expect(
          flags.some((flag, i) => flag && flags[i + 1]),
          `${menu.id} has two separators in a row`,
        ).toBe(false);
      }
    }
  });
});

describe("isEnabled", () => {
  it("lets Open Folder, Search Everywhere and Find Action run with nothing open", () => {
    for (const action of ["openFolder", "searchEverywhere", "gotoAction"] as const) {
      expect(isEnabled(action, NOTHING), action).toBe(true);
    }
  });

  it("disables everything else without a project", () => {
    for (const action of [
      "findInFiles",
      "toggleTerminal",
      "run",
      "toggleCommit",
      "save",
    ] as const) {
      expect(isEnabled(action, NOTHING), action).toBe(false);
    }
  });

  it("disables editor actions without an open file but keeps project actions", () => {
    const state: MenuState = { ...OPEN, hasEditor: false };
    for (const action of [
      "save",
      "undo",
      "gotoLine",
      "rename",
      "splitRight",
      "closeTab",
    ] as const) {
      expect(isEnabled(action, state), action).toBe(false);
    }
    for (const action of ["findInFiles", "toggleTerminal", "run", "gotoFile"] as const) {
      expect(isEnabled(action, state), action).toBe(true);
    }
  });

  it("disables actions that change text in a read-only file, not the ones that only read", () => {
    const state: MenuState = { ...OPEN, editorReadOnly: true };
    for (const action of ["save", "undo", "rename", "reformatCode", "optimizeImports"] as const) {
      expect(isEnabled(action, state), action).toBe(false);
    }
    for (const action of ["gotoDeclaration", "findUsages", "gotoLine", "foldCollapse"] as const) {
      expect(isEnabled(action, state), action).toBe(true);
    }
  });

  it("enables Stop only while something runs, and keeps Rerun and Run enabled", () => {
    const idle: MenuState = { ...OPEN, running: false };
    expect(isEnabled("stopRun", idle)).toBe(false);
    expect(isEnabled("stopRun", OPEN)).toBe(true);
    // Rerun with nothing to rerun starts the selected configuration.
    expect(isEnabled("rerun", idle)).toBe(true);
    expect(isEnabled("run", idle)).toBe(true);
    // No project: nothing runs, so Stop is off whatever `running` says.
    expect(isEnabled("stopRun", { ...NOTHING, running: true })).toBe(false);
  });

  it("enables every menu action when a project, a writable file and a run are open", () => {
    for (const action of menuActions()) expect(isEnabled(action, OPEN), action).toBe(true);
  });
});

describe("resolveEntries", () => {
  const file = MENUS.find((m) => m.id === "file")?.entries ?? [];

  it("takes shortcut text from the host, and leaves it empty for an unbound action", () => {
    const { host } = fakeHost({}, { save: "Ctrl+S" });
    const items = resolveEntries(file, host);
    expect(items.find((i) => i.testId === "menu-save")?.shortcut).toBe("Ctrl+S");
    expect(items.find((i) => i.testId === "menu-openFolder")?.shortcut).toBe("");
  });

  it("disables items by window state and runs the action of an item that is selected", () => {
    const { host, run } = fakeHost({ hasEditor: false });
    const items = resolveEntries(file, host);
    const save = items.find((i) => i.testId === "menu-save");
    const open = items.find((i) => i.testId === "menu-openFolder");
    expect(save?.disabled).toBe(true);
    expect(open?.disabled).toBe(false);
    open?.onSelect?.();
    expect(run).toHaveBeenCalledExactlyOnceWith("openFolder");
  });

  it("builds submenus and the Project tool window item from the layout shortcut", () => {
    const { host, toggleToolWindow } = fakeHost();
    const view = MENUS.find((m) => m.id === "view")?.entries ?? [];
    const items = resolveEntries(view, host);
    const windows = items.find((i) => i.label === "&Tool Windows");
    const project = windows?.submenu?.find((i) => i.testId === "menu-toolwindow-project");
    expect(project?.shortcut).toBe("Alt+1");
    project?.onSelect?.();
    expect(toggleToolWindow).toHaveBeenCalledExactlyOnceWith("project");
  });

  it("disables the Project tool window item without a project", () => {
    const { host } = fakeHost({ hasProject: false });
    const view = MENUS.find((m) => m.id === "view")?.entries ?? [];
    const windows = resolveEntries(view, host).find((i) => i.label === "&Tool Windows");
    expect(windows?.submenu?.find((i) => i.testId === "menu-toolwindow-project")?.disabled).toBe(
      true,
    );
  });

  it("disables a submenu's parent item exactly when every child is disabled", () => {
    const edit = MENUS.find((m) => m.id === "edit")?.entries ?? [];
    const find = (state: Partial<MenuState>) =>
      resolveEntries(edit, fakeHost(state).host).find((i) => i.label === "&Find");
    expect(find({ hasProject: false })?.disabled).toBe(true);
    expect(find({})?.disabled).toBe(false);
  });

  it("lists the three themes in View, with a check on the one in use, and applies the one chosen", () => {
    const view = MENUS.find((m) => m.id === "view")?.entries ?? [];
    for (const current of ["system", "dark", "light"] as const) {
      const { host, setTheme } = fakeHost({}, {}, current);
      const submenu = resolveEntries(view, host).find((i) => i.label === "Th&eme")?.submenu ?? [];
      expect(submenu.map((i) => i.testId)).toEqual([
        "menu-theme-system",
        "menu-theme-dark",
        "menu-theme-light",
      ]);
      expect(submenu.map((i) => i.checked)).toEqual([
        current === "system",
        current === "dark",
        current === "light",
      ]);
      submenu.find((i) => i.testId === "menu-theme-light")?.onSelect?.();
      expect(setTheme).toHaveBeenCalledExactlyOnceWith("light");
    }
  });

  it("has the theme choices enabled with no folder and no file (a view setting, not a project action)", () => {
    const { host } = fakeHost({ hasProject: false, hasEditor: false });
    const view = MENUS.find((m) => m.id === "view")?.entries ?? [];
    const theme = resolveEntries(view, host).find((i) => i.label === "Th&eme");
    expect(theme?.disabled).toBe(false);
    expect(theme?.submenu?.every((i) => !i.disabled)).toBe(true);
  });

  it("drops a submenu that has no entries, and the separator it leaves behind", () => {
    const { host } = fakeHost();
    const items = resolveEntries(
      [{ action: "save", label: "&Save" }, { separator: true }, { label: "&Empty", submenu: [] }],
      host,
    );
    expect(items.map((i) => i.testId ?? "separator")).toEqual(["menu-save"]);
  });
});

describe("tidy", () => {
  it("removes leading, trailing and doubled separators", () => {
    const sep = { separator: true };
    const a = { label: "A" };
    const b = { label: "B" };
    expect(tidy([sep, a, sep, sep, b, sep])).toEqual([a, sep, b]);
    expect(tidy([sep, sep])).toEqual([]);
  });
});
