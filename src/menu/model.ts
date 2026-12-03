// The main menu as data: which entry exists, which key action it runs, and
// when it is enabled. Every entry is a real action of the workbench; an
// action that is not implemented yet (the Debug window, Extract refactorings,
// a settings dialog) has no entry, so the menu never offers a dead item.
import type { KeyAction } from "../ipc/bindings";
import type { ThemePreference } from "../theme/theme";
import type { MenuItem } from "../ui/primitives";

/** One entry of a menu, before it is resolved against the keymap and the window state. */
export type MenuEntry =
  | { separator: true }
  | {
      /** A key action the workbench runs; the shortcut comes from the real keymap. */
      action: KeyAction;
      /** Text; an `&` before a letter marks the mnemonic. */
      label: string;
    }
  | {
      /** A tool window the layout toggles itself (Alt+1 is a layout chord, not a key action). */
      toolWindow: ToolWindowId;
      label: string;
    }
  | {
      /** One choice of the theme switch; the current one is shown with a check. */
      theme: ThemePreference;
      label: string;
    }
  | { label: string; submenu: readonly MenuEntry[] };

/** Tool windows the menu can toggle without a key action. */
export type ToolWindowId = "project";

/** A menu of the bar. */
export interface MenuSpec {
  /** Stable id, used in test ids. */
  id: string;
  /** Text with its mnemonic (`&File`). */
  label: string;
  entries: readonly MenuEntry[];
}

const SEP: MenuEntry = { separator: true };

/** The menus of the bar, left to right. */
export const MENUS: readonly MenuSpec[] = [
  {
    id: "file",
    label: "&File",
    entries: [
      { action: "openFolder", label: "&Open Folder…" },
      SEP,
      { action: "save", label: "&Save" },
      { action: "closeTab", label: "&Close Tab" },
    ],
  },
  {
    id: "edit",
    label: "&Edit",
    entries: [
      { action: "undo", label: "&Undo" },
      { action: "redo", label: "&Redo" },
      SEP,
      { action: "addCaretAbove", label: "Clone Caret &Above" },
      { action: "addCaretBelow", label: "Clone Caret &Below" },
      { action: "selectNextOccurrence", label: "Add Selection for &Next Occurrence" },
      { action: "selectAllOccurrences", label: "Select All &Occurrences" },
      SEP,
      {
        label: "&Find",
        submenu: [
          { action: "findInFiles", label: "Find in &Files…" },
          { action: "replaceInFiles", label: "&Replace in Files…" },
        ],
      },
    ],
  },
  {
    id: "view",
    label: "&View",
    entries: [
      {
        label: "&Tool Windows",
        submenu: [
          { toolWindow: "project", label: "&Project" },
          { action: "toggleProblems", label: "Pro&blems" },
          { action: "toggleTerminal", label: "&Terminal" },
          { action: "toggleCommit", label: "&Commit" },
          { action: "toggleGitLog", label: "Git &Log" },
          { action: "toggleRunWindow", label: "&Run" },
        ],
      },
      {
        label: "&Folding",
        submenu: [
          { action: "foldCollapse", label: "&Collapse" },
          { action: "foldExpand", label: "&Expand" },
          { action: "foldCollapseAll", label: "Collapse &All" },
          { action: "foldExpandAll", label: "E&xpand All" },
        ],
      },
      {
        label: "Th&eme",
        submenu: [
          { theme: "system", label: "&System" },
          { theme: "dark", label: "&Dark" },
          { theme: "light", label: "&Light" },
        ],
      },
      SEP,
      { action: "quickDocumentation", label: "&Quick Documentation" },
    ],
  },
  {
    id: "navigate",
    label: "&Navigate",
    entries: [
      { action: "searchEverywhere", label: "&Search Everywhere" },
      { action: "gotoFile", label: "Go to &File…" },
      { action: "gotoSymbol", label: "Go to S&ymbol…" },
      { action: "gotoLine", label: "Go to &Line…" },
      { action: "recentFiles", label: "&Recent Files" },
      SEP,
      { action: "gotoDeclaration", label: "Go to &Declaration" },
      { action: "gotoTypeDeclaration", label: "Go to &Type Declaration" },
      { action: "gotoImplementation", label: "Go to &Implementation" },
      { action: "findUsages", label: "Find &Usages" },
      SEP,
      { action: "gotoMatchingBrace", label: "Move Caret to &Matching Brace" },
    ],
  },
  {
    id: "code",
    label: "&Code",
    entries: [
      { action: "completion", label: "Code &Completion" },
      { action: "parameterInfo", label: "&Parameter Info" },
      { action: "showIntentions", label: "Show &Intentions" },
      SEP,
      { action: "optimizeImports", label: "&Optimize Imports" },
      { action: "sortImports", label: "&Sort Imports" },
      { action: "reformatCode", label: "&Reformat Code" },
    ],
  },
  {
    id: "refactor",
    label: "Ref&actor",
    entries: [{ action: "rename", label: "&Rename…" }],
  },
  {
    id: "run",
    label: "&Run",
    entries: [
      { action: "run", label: "&Run" },
      { action: "runContext", label: "Run &Current File" },
      { action: "chooseRunConfiguration", label: "Choose Run Con&figuration…" },
      SEP,
      { action: "stopRun", label: "&Stop" },
      { action: "rerun", label: "R&erun" },
      SEP,
      { action: "toggleRunWindow", label: "Run &Tool Window" },
      SEP,
      { action: "revokeProjectTrust", label: "Re&voke Project Trust" },
    ],
  },
  {
    id: "tools",
    label: "&Tools",
    entries: [
      { action: "toggleTerminal", label: "&Terminal" },
      { action: "restartTypeScriptServer", label: "Restart Type&Script Server" },
    ],
  },
  {
    id: "git",
    label: "&Git",
    entries: [
      { action: "toggleCommit", label: "&Commit" },
      { action: "toggleGitLog", label: "Git &Log" },
      { action: "gitBranches", label: "&Branches…" },
      SEP,
      { action: "showDiff", label: "Show &Diff" },
      { action: "toggleBlame", label: "&Annotate with Git Blame" },
      { action: "rollbackHunk", label: "&Rollback Lines" },
    ],
  },
  {
    id: "window",
    label: "&Window",
    entries: [
      {
        label: "&Editor Tabs",
        submenu: [
          { action: "splitRight", label: "Split &Right" },
          { action: "closeTab", label: "&Close Tab" },
        ],
      },
    ],
  },
  {
    id: "help",
    label: "&Help",
    entries: [{ action: "gotoAction", label: "&Find Action…" }],
  },
];

/** What the window shows right now; decides which entries can run. */
export interface MenuState {
  hasProject: boolean;
  /** An editor tab is active. */
  hasEditor: boolean;
  /** The active file is library code: view only. */
  editorReadOnly: boolean;
  /** A run or test is running, so Stop has something to stop. */
  running: boolean;
}

/** Runs without a project and without an editor. */
const ALWAYS: ReadonlySet<KeyAction> = new Set<KeyAction>([
  "openFolder",
  "searchEverywhere",
  "gotoAction",
]);

/** Act on the active editor. */
const NEEDS_EDITOR: ReadonlySet<KeyAction> = new Set<KeyAction>([
  "save",
  "undo",
  "redo",
  "addCaretAbove",
  "addCaretBelow",
  "selectNextOccurrence",
  "selectAllOccurrences",
  "closeTab",
  "splitRight",
  "gotoLine",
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
]);

/** Change the text, so they do not run in a read-only file. */
const CHANGES_TEXT: ReadonlySet<KeyAction> = new Set<KeyAction>([
  "save",
  "undo",
  "redo",
  "addCaretAbove",
  "addCaretBelow",
  "completion",
  "rename",
  "optimizeImports",
  "sortImports",
  "reformatCode",
]);

/**
 * Whether the action can run in `state`; a disabled item is shown but never
 * runs. This repeats the guards of `Workbench.runAction` (and of the editor's
 * own actions) for the menu's sake: when an action gains or loses a
 * precondition there, change the sets above too (ROADMAP: derive both from one
 * table).
 */
export function isEnabled(action: KeyAction, state: MenuState): boolean {
  if (ALWAYS.has(action)) return true;
  if (!state.hasProject) return false;
  // Rerun with nothing to rerun starts the selected configuration, so it stays enabled.
  if (action === "stopRun") return state.running;
  if (!NEEDS_EDITOR.has(action)) return true;
  if (!state.hasEditor) return false;
  return !(CHANGES_TEXT.has(action) && state.editorReadOnly);
}

/** What a menu needs from the workbench. */
export interface MenuHost {
  /** Shortcut text from the real keymap, or "" when the action has none. */
  shortcutFor(action: KeyAction): string;
  /** Shortcut text of a tool window the layout toggles itself. */
  toolWindowShortcut(id: ToolWindowId): string;
  state(): MenuState;
  run(action: KeyAction): void;
  toggleToolWindow(id: ToolWindowId): void;
  /** The theme in use now (what the check of the Theme submenu follows). */
  theme(): ThemePreference;
  setTheme(preference: ThemePreference): void;
}

/** Removes separators at the ends and doubled ones (after entries were dropped). */
export function tidy(items: readonly MenuItem[]): MenuItem[] {
  const out: MenuItem[] = [];
  for (const item of items) {
    if (item.separator && (out.length === 0 || out[out.length - 1]?.separator)) continue;
    out.push(item);
  }
  while (out[out.length - 1]?.separator) out.pop();
  return out;
}

/** The items of `entries` for the primitive menu, with shortcuts and enabled states. */
export function resolveEntries(entries: readonly MenuEntry[], host: MenuHost): MenuItem[] {
  const state = host.state();
  const resolve = (list: readonly MenuEntry[]): MenuItem[] =>
    tidy(
      list.flatMap((entry): MenuItem[] => {
        if ("separator" in entry) return [{ separator: true }];
        if ("submenu" in entry) {
          const submenu = resolve(entry.submenu);
          if (submenu.length === 0) return [];
          // A parent whose children are all disabled is disabled too.
          const disabled = submenu.every((child) => child.separator === true || child.disabled);
          return [{ label: entry.label, submenu, disabled }];
        }
        if ("theme" in entry) {
          const choice = entry.theme;
          return [
            {
              label: entry.label,
              checked: host.theme() === choice,
              testId: `menu-theme-${choice}`,
              onSelect: () => {
                host.setTheme(choice);
              },
            },
          ];
        }
        if ("toolWindow" in entry) {
          const id = entry.toolWindow;
          return [
            {
              label: entry.label,
              shortcut: host.toolWindowShortcut(id),
              disabled: !state.hasProject,
              testId: `menu-toolwindow-${id}`,
              onSelect: () => {
                host.toggleToolWindow(id);
              },
            },
          ];
        }
        const action = entry.action;
        return [
          {
            label: entry.label,
            shortcut: host.shortcutFor(action),
            disabled: !isEnabled(action, state),
            testId: `menu-${action}`,
            onSelect: () => {
              host.run(action);
            },
          },
        ];
      }),
    );
  return resolve(entries);
}

/** Every key action a menu entry runs. */
export function menuActions(
  entries: readonly MenuEntry[] = MENUS.flatMap((menu) => menu.entries),
): KeyAction[] {
  return entries.flatMap((entry): KeyAction[] => {
    if ("separator" in entry || "toolWindow" in entry || "theme" in entry) return [];
    if ("submenu" in entry) return menuActions(entry.submenu);
    return [entry.action];
  });
}
