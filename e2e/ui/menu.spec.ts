// M6-4: the top bar, the main menu and the status bar with breadcrumbs
// (docs/M6-DESIGN.md, Part 1, items 3, 6 and 8). Shortcut labels are checked
// against the keymap the backend really serves, not against a copy of it.
import fs from "node:fs";
import path from "node:path";

import type { Page } from "@playwright/test";

import {
  activeTab,
  backend,
  caretToStart,
  clickWord,
  editor,
  editorText,
  expect,
  isMac,
  keys,
  openApp,
  openFile,
  projectLoaded,
  recordServerStatus,
  test,
  tsServerMissing,
} from "./harness";

const MENU_IDS = [
  "file",
  "edit",
  "view",
  "navigate",
  "code",
  "refactor",
  "run",
  "tools",
  "git",
  "window",
  "help",
] as const;

type Stroke =
  | { type: "chord"; keys: string }
  | { type: "doubleModifier"; modifier: string; key: string }
  | { type: "doubleTap"; modifier: string };

interface Binding {
  action: string;
  stroke: Stroke;
}

/** The label a menu shows for a stroke: "Ctrl+Shift+A" on Linux and Windows, "⇧⌘A" on macOS. */
function strokeLabel(stroke: Stroke): string {
  switch (stroke.type) {
    case "doubleTap":
      return `Double ${stroke.modifier.charAt(0).toUpperCase()}${stroke.modifier.slice(1)}`;
    case "doubleModifier": {
      const modifier = stroke.modifier === "control" ? "Ctrl" : isMac ? "⌥" : "Alt";
      return `Double ${modifier} + ${stroke.key.replace("Arrow", "")}`;
    }
    case "chord": {
      const parts = stroke.keys.split("-");
      const key = (parts.pop() ?? "").toLowerCase();
      const has = (name: string): boolean => parts.includes(name);
      const names: string[] = [];
      if (has("Ctrl") || (!isMac && has("Mod"))) names.push(isMac ? "⌃" : "Ctrl");
      if (has("Alt")) names.push(isMac ? "⌥" : "Alt");
      if (has("Shift")) names.push(isMac ? "⇧" : "Shift");
      if (has("Meta") || has("Cmd") || (isMac && has("Mod"))) names.push(isMac ? "⌘" : "Meta");
      names.push(key.length === 1 ? key.toUpperCase() : key.charAt(0).toUpperCase() + key.slice(1));
      return names.join(isMac ? "" : "+");
    }
  }
}

/** The shortcut label of every action the real keymap binds (the first binding wins). */
async function realShortcuts(): Promise<Map<string, string>> {
  const bindings = (await backend("keymap", {})) as Binding[];
  const labels = new Map<string, string>();
  for (const binding of bindings) {
    if (!labels.has(binding.action)) labels.set(binding.action, strokeLabel(binding.stroke));
  }
  return labels;
}

/** Opens a menu, and one of its submenus if given, and clicks the item with `testId`. */
async function choose(page: Page, menu: string, testId: string, submenu?: string): Promise<void> {
  await page.getByTestId(`menu-bar-${menu}`).click();
  const dropdown = page.getByTestId(`menu-dropdown-${menu}`);
  await expect(dropdown).toBeVisible();
  if (submenu) await dropdown.getByRole("menuitem", { name: submenu, exact: true }).click();
  await page.getByTestId(testId).click();
  await expect(dropdown).toBeHidden();
}

test.describe("top bar", () => {
  test("shows the product, the menu, the project badge and the search icon, and nothing fake", async ({
    page,
    project,
  }) => {
    await openApp(page, project);
    const bar = page.getByTestId("top-bar");
    await expect(bar.getByTestId("app-name")).toHaveText("Ferrule");
    await expect(bar.getByTestId("project-name")).toHaveText(path.basename(project));
    // The fixture's folder is "react-ts": first letters of its two words.
    await expect(bar.getByTestId("project-badge")).toHaveText("RT");
    await expect(bar.getByTestId("menu-bar").getByRole("menuitem")).toHaveText([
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
    // The Open Folder button moved into File; no settings action exists yet, so no icon for it.
    await expect(page.getByTestId("open-folder")).toHaveCount(0);
    await expect(bar.getByRole("button", { name: /settings/i })).toHaveCount(0);
    await expect(bar.locator(".ui-icon-button")).toHaveCount(1);
  });

  test("the search icon opens Search Everywhere and names the real shortcut", async ({
    page,
    project,
  }) => {
    await openApp(page, project);
    const search = page.getByTestId("topbar-search");
    await expect(search).toHaveAttribute("aria-label", "Search Everywhere (Double Shift)");
    await search.click();
    await expect(page.getByTestId("search-everywhere")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("search-everywhere")).toHaveCount(0);
  });
});

test.describe("main menu", () => {
  test("every menu opens and each item shows the shortcut of the real keymap", async ({
    page,
    project,
  }) => {
    const shortcuts = await realShortcuts();
    await openApp(page, project);
    await openFile(page, "src/App.tsx");
    let checked = 0;
    let withShortcut = 0;
    for (const id of MENU_IDS) {
      await page.getByTestId(`menu-bar-${id}`).click();
      const dropdown = page.getByTestId(`menu-dropdown-${id}`);
      await expect(dropdown).toBeVisible();
      await expect(dropdown).toHaveAttribute("role", "menu");

      const seen = new Map<string, string>();
      const collect = async (): Promise<void> => {
        const items = await dropdown.locator('[role="menuitem"][data-testid]').evaluateAll((els) =>
          els.map((el) => ({
            testId: (el as HTMLElement).dataset.testid ?? "",
            shortcut: el.querySelector(".ui-menu-shortcut")?.textContent ?? "",
          })),
        );
        for (const item of items) seen.set(item.testId, item.shortcut);
      };
      await collect();
      // One submenu is open at a time: open each in turn.
      const parents = dropdown.locator(':scope > [aria-haspopup="menu"]');
      for (let i = 0; i < (await parents.count()); i++) {
        await parents.nth(i).click();
        await collect();
      }

      expect(seen.size, `the ${id} menu has items`).toBeGreaterThan(0);
      for (const [testId, shortcut] of seen) {
        const expected =
          testId === "menu-toolwindow-project"
            ? isMac
              ? "⌘1"
              : "Alt+1"
            : (shortcuts.get(testId.slice("menu-".length)) ?? "");
        expect(shortcut, `${id}: ${testId}`).toBe(expected);
        checked++;
        if (shortcut) withShortcut++;
      }
      // Escape closes an open submenu first (the menu stays), then the menu.
      if ((await parents.count()) > 0) {
        await page.keyboard.press("Escape");
        await expect(dropdown).toBeVisible();
      }
      await page.keyboard.press("Escape");
      await expect(dropdown).toBeHidden();
    }
    // The check must not pass because nothing was looked at.
    expect(checked).toBeGreaterThan(40);
    expect(withShortcut).toBeGreaterThan(20);
  });

  test("shows the Undo, Go to Line and Search Everywhere shortcuts of the keymap", async ({
    page,
    project,
  }) => {
    // Fixed anchors next to the generic check above: a bug that made both the
    // menu and the helper in this file wrong in the same way would show up here.
    test.skip(isMac, "the anchors are the Linux and Windows labels");
    await openApp(page, project);
    await openFile(page, "src/App.tsx");
    await page.getByTestId("menu-bar-edit").click();
    await expect(page.getByTestId("menu-undo").locator(".ui-menu-shortcut")).toHaveText("Ctrl+Z");
    await page.getByTestId("menu-bar-navigate").click();
    await expect(page.getByTestId("menu-gotoLine").locator(".ui-menu-shortcut")).toHaveText(
      "Ctrl+G",
    );
    await expect(page.getByTestId("menu-searchEverywhere").locator(".ui-menu-shortcut")).toHaveText(
      "Double Shift",
    );
  });

  test("offers only what can run: nothing unfinished, and items disabled without a file", async ({
    page,
    project,
  }) => {
    await openApp(page, project);
    // A project is open but no file: editor actions are disabled, project ones are not.
    await page.getByTestId("menu-bar-file").click();
    await expect(page.getByTestId("menu-openFolder")).not.toHaveAttribute("aria-disabled", "true");
    await expect(page.getByTestId("menu-save")).toHaveAttribute("aria-disabled", "true");
    await expect(page.getByTestId("menu-closeTab")).toHaveAttribute("aria-disabled", "true");
    await page.keyboard.press("Escape");
    await page.getByTestId("menu-bar-navigate").click();
    await expect(page.getByTestId("menu-gotoFile")).not.toHaveAttribute("aria-disabled", "true");
    await expect(page.getByTestId("menu-gotoLine")).toHaveAttribute("aria-disabled", "true");
    await page.keyboard.press("Escape");

    // The Debug window and refactorings that are not built yet have no item at all.
    for (const id of MENU_IDS) {
      await page.getByTestId(`menu-bar-${id}`).click();
      const labels = await page
        .getByTestId(`menu-dropdown-${id}`)
        .locator('[role="menuitem"]')
        .allTextContents();
      for (const label of labels) expect(label).not.toMatch(/debug|extract|settings/i);
      await page.keyboard.press("Escape");
    }
  });

  test("works from the keyboard: Alt+letter opens, Right and Left move, Escape gives focus back", async ({
    page,
    project,
  }) => {
    test.skip(isMac, "Option+letter types a character on macOS, so there are no Alt mnemonics");
    await openApp(page, project);
    await openFile(page, "src/App.tsx");
    await editor(page).click();

    await page.keyboard.press("Alt+f");
    await expect(page.getByTestId("menu-dropdown-file")).toBeVisible();
    await page.keyboard.press("ArrowRight");
    await expect(page.getByTestId("menu-dropdown-edit")).toBeVisible();
    await expect(page.getByTestId("menu-dropdown-file")).toHaveCount(0);
    await page.keyboard.press("ArrowLeft");
    await page.keyboard.press("ArrowLeft");
    await expect(page.getByTestId("menu-dropdown-help")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("menu-dropdown-help")).toHaveCount(0);
    await expect(editor(page)).toBeFocused();

    // The mnemonic of an item runs it: Alt+F, then C is File > Close Tab.
    await page.keyboard.press("Alt+f");
    await page.keyboard.press("c");
    await expect(page.getByTestId("tab")).toHaveCount(0);
  });

  test("Alt+letter does not open a menu while a popup has the keyboard", async ({
    page,
    project,
  }) => {
    test.skip(isMac, "there are no Alt mnemonics on macOS");
    await openApp(page, project);
    await openFile(page, "src/App.tsx");
    await editor(page).click();
    await page.keyboard.press(keys.gotoFile);
    // The input of Go to File is `se-input`; `popup-input` is only its CSS class.
    await expect(page.getByTestId("se-input")).toBeFocused();
    await page.keyboard.press("Alt+e");
    await expect(page.getByTestId("menu-dropdown-edit")).toHaveCount(0);
    await expect(page.getByTestId("se-input")).toBeFocused();
    // Closed, the same key opens the menu again.
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("se-input")).toHaveCount(0);
    await page.keyboard.press("Alt+e");
    await expect(page.getByTestId("menu-dropdown-edit")).toBeVisible();
  });

  test("F10 puts the keyboard on the bar; Home and End jump; Escape goes back to the editor", async ({
    page,
    project,
  }) => {
    test.skip(isMac, "macOS has no F10 menu key");
    await openApp(page, project);
    await openFile(page, "src/App.tsx");
    await editor(page).click();
    await page.keyboard.press("F10");
    await expect(page.getByTestId("menu-bar-file")).toBeFocused();
    await page.keyboard.press("End");
    await expect(page.getByTestId("menu-bar-help")).toBeFocused();
    await page.keyboard.press("Home");
    await expect(page.getByTestId("menu-bar-file")).toBeFocused();
    await page.keyboard.press("ArrowDown");
    await expect(page.getByTestId("menu-dropdown-file")).toBeVisible();
    // Inside an open menu End goes to its last item (File ends with Close Tab) ...
    await page.keyboard.press("End");
    await expect(page.getByTestId("menu-closeTab")).toBeFocused();
    // ... and Right, on an item that is not a submenu, moves on to the next menu.
    await page.keyboard.press("ArrowRight");
    await expect(page.getByTestId("menu-dropdown-edit")).toBeVisible();
    await expect(page.getByTestId("menu-dropdown-file")).toHaveCount(0);
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("menu-dropdown-edit")).toHaveCount(0);
    await page.keyboard.press("F10");
    await page.keyboard.press("Escape");
    await expect(editor(page)).toBeFocused();
  });

  test("Run > Stop is disabled when nothing runs", async ({ page, project }) => {
    await openApp(page, project);
    await page.getByTestId("menu-bar-run").click();
    await expect(page.getByTestId("menu-stopRun")).toHaveAttribute("aria-disabled", "true");
    await expect(page.getByTestId("menu-rerun")).not.toHaveAttribute("aria-disabled", "true");
  });

  test("switches menus when the mouse moves over another title while one is open", async ({
    page,
    project,
  }) => {
    await openApp(page, project);
    await page.getByTestId("menu-bar-file").click();
    await expect(page.getByTestId("menu-dropdown-file")).toBeVisible();
    await page.getByTestId("menu-bar-view").hover();
    await expect(page.getByTestId("menu-dropdown-view")).toBeVisible();
    await expect(page.getByTestId("menu-dropdown-file")).toHaveCount(0);
    // A click outside closes it.
    await page.getByTestId("status-bar").click({ position: { x: 4, y: 4 } });
    await expect(page.getByTestId("menu-dropdown-view")).toHaveCount(0);
  });
});

test.describe("main menu runs real actions", () => {
  test("File > Close Tab closes the active tab", async ({ page, project }) => {
    await openApp(page, project);
    await openFile(page, "src/App.tsx");
    await expect(page.getByTestId("tab")).toHaveCount(1);
    await choose(page, "file", "menu-closeTab");
    await expect(page.getByTestId("tab")).toHaveCount(0);
  });

  test("Edit > Undo takes back typing", async ({ page, project }) => {
    await openApp(page, project);
    await openFile(page, "src/App.tsx");
    await caretToStart(page);
    await page.keyboard.type("QZQ");
    await expect.poll(() => editorText(page)).toContain("QZQ");
    await choose(page, "edit", "menu-undo");
    await expect.poll(() => editorText(page)).not.toContain("QZQ");
  });

  test("View > Tool Windows > Problems shows the Problems window", async ({ page, project }) => {
    await openApp(page, project);
    await expect(page.getByTestId("problems")).toBeHidden();
    await choose(page, "view", "menu-toggleProblems", "Tool Windows");
    await expect(page.getByTestId("problems")).toBeVisible();
    // The menu toggles it like its own shortcut does.
    await choose(page, "view", "menu-toggleProblems", "Tool Windows");
    await expect(page.getByTestId("problems")).toBeHidden();
  });

  test("View > Tool Windows > Project collapses and restores the project tree", async ({
    page,
    project,
  }) => {
    await openApp(page, project);
    await expect(page.getByTestId("project-tree")).toBeVisible();
    await choose(page, "view", "menu-toolwindow-project", "Tool Windows");
    await expect(page.getByTestId("project-tree")).toBeHidden();
    await choose(page, "view", "menu-toolwindow-project", "Tool Windows");
    await expect(page.getByTestId("project-tree")).toBeVisible();
  });

  test("Navigate > Go to Line opens the popup and moves the caret", async ({ page, project }) => {
    await openApp(page, project);
    await openFile(page, "src/App.tsx");
    await choose(page, "navigate", "menu-gotoLine");
    await page.getByTestId("goto-line-input").fill("9:1");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("status-position")).toHaveText("9:1");
  });

  test("Run > Run Tool Window shows the Run window", async ({ page, project }) => {
    await openApp(page, project);
    await expect(page.getByTestId("run-window")).toBeHidden();
    await choose(page, "run", "menu-toggleRunWindow");
    await expect(page.getByTestId("run-window")).toBeVisible();
  });

  test("Git > Commit shows the Commit window", async ({ page, project }) => {
    await openApp(page, project);
    await choose(page, "git", "menu-toggleCommit");
    await expect(page.getByTestId("commit")).toBeVisible();
  });

  test("Window > Editor Tabs > Split Right opens a second editor group", async ({
    page,
    project,
  }) => {
    await openApp(page, project);
    await openFile(page, "src/utils/format.ts");
    await choose(page, "window", "menu-splitRight", "Editor Tabs");
    await expect(page.getByTestId("editor-group")).toHaveCount(2);
  });

  test("Help > Find Action opens Search Everywhere", async ({ page, project }) => {
    await openApp(page, project);
    await choose(page, "help", "menu-gotoAction");
    await expect(page.getByTestId("search-everywhere")).toBeVisible();
    await expect(page.getByTestId("se-input")).toBeFocused();
  });

  test.describe("with typescript-language-server", () => {
    test.beforeEach(() => {
      const missing = tsServerMissing();
      // CI installs the server; there a missing one is a setup error.
      if (missing !== null && process.env.CI) throw new Error(missing);
      test.skip(missing !== null, missing ?? "");
    });

    test("Code > Reformat Code formats the file through the server", async ({ page, project }) => {
      fs.writeFileSync(path.join(project, "src", "messy.ts"), "export const   messy={a:1};\n");
      await openApp(page, project);
      await recordServerStatus(page);
      await openFile(page, "src/messy.ts");
      await projectLoaded(page);
      await editor(page).click();
      await choose(page, "code", "menu-reformatCode");
      await expect(editor(page)).toContainText("export const messy = { a: 1 };");
      await page.keyboard.press(keys.undo);
      await expect(editor(page)).toContainText("export const   messy={a:1};");
    });

    test("Refactor > Rename opens the rename dialog for the symbol at the caret", async ({
      page,
      project,
    }) => {
      fs.writeFileSync(
        path.join(project, "src", "rename-me.ts"),
        "export function oldName(): number {\n  return 1;\n}\n",
      );
      await openApp(page, project);
      await recordServerStatus(page);
      await openFile(page, "src/rename-me.ts");
      await projectLoaded(page);
      await clickWord(page, "export function oldName", "oldName");
      await choose(page, "refactor", "menu-rename");
      const nameField = page.getByRole("textbox", { name: "New name" });
      await expect(nameField).toBeVisible();
      await expect(nameField).toHaveValue("oldName");
      await page.keyboard.press("Escape");
    });

    test("Tools > Restart TypeScript Server restarts it and it becomes ready again", async ({
      page,
      project,
    }) => {
      await openApp(page, project);
      await recordServerStatus(page);
      await openFile(page, "src/utils/format.ts");
      await projectLoaded(page);
      const seen = (): Promise<number> =>
        page.evaluate(
          () => (window as unknown as { serverStatusSeen: string[] }).serverStatusSeen.length,
        );
      const before = await seen();
      await choose(page, "tools", "menu-restartTypeScriptServer");
      // The status changes (restarting, then loading), so the action really ran.
      await expect.poll(seen, { timeout: 30_000 }).toBeGreaterThan(before);
      await expect(page.getByTestId("status-server")).toHaveText("TypeScript: ready", {
        timeout: 60_000,
      });
    });
  });
});

test.describe("status bar", () => {
  test("the breadcrumb bar under the editor is gone; the status bar shows the same path", async ({
    page,
    project,
  }) => {
    await openApp(page, project);
    const bar = page.getByTestId("status-bar");
    // No file yet: nothing to show.
    await expect(bar.getByTestId("crumb-path")).toHaveCount(0);

    await openFile(page, "src/App.tsx");
    await page.keyboard.press(keys.gotoLine);
    await page.getByTestId("goto-line-input").fill("14:8");
    await page.keyboard.press("Enter");

    // The old bar is gone everywhere; the only breadcrumbs are in the status bar.
    await expect(page.locator(".breadcrumbs")).toHaveCount(0);
    await expect(page.locator(".editor-host").getByTestId("breadcrumbs")).toHaveCount(0);
    await expect(page.getByTestId("breadcrumbs")).toHaveCount(1);
    await expect(bar.getByTestId("breadcrumbs")).toHaveCount(1);

    await expect(bar.getByTestId("crumb-project")).toHaveText(path.basename(project));
    await expect(bar.getByTestId("crumb-path")).toHaveText(["src", "App.tsx"]);
    await expect(bar.getByTestId("crumb")).toHaveText(["App", "main", "Counter"]);
    // The same path as the tab.
    const tabPath = await activeTab(page).getAttribute("data-path");
    const shown = (await bar.getByTestId("crumb-path").allTextContents()).join("/");
    expect(shown).toBe(tabPath);

    // Scopes move the caret; the folders and the file are not buttons.
    await bar.getByTestId("crumb").first().click();
    await expect(page.getByTestId("status-position")).toHaveText("9:8");
    await expect(bar.getByTestId("crumb-path").first()).not.toHaveJSProperty("tagName", "BUTTON");
  });

  test("follows the active tab and empties when the last tab closes", async ({ page, project }) => {
    await openApp(page, project);
    await openFile(page, "src/App.tsx");
    const bar = page.getByTestId("status-bar");
    await expect(bar.getByTestId("crumb-path")).toHaveText(["src", "App.tsx"]);
    await openFile(page, "src/utils/format.ts");
    await expect(bar.getByTestId("crumb-path")).toHaveText(["src", "utils", "format.ts"]);
    await page.getByTestId("tab-close").first().click();
    await page.getByTestId("tab-close").first().click();
    await expect(bar.getByTestId("crumb-path")).toHaveCount(0);
    await expect(bar.getByTestId("status-encoding")).toBeHidden();
  });

  test("shows line:col, encoding, indent and the TypeScript server, in that order, on the right", async ({
    page,
    project,
  }) => {
    fs.writeFileSync(
      path.join(project, ".editorconfig"),
      "root = true\n[*.ts]\nindent_style = space\nindent_size = 4\n[*.tsx]\nindent_style = tab\ntab_width = 8\n",
    );
    await openApp(page, project);
    const bar = page.getByTestId("status-bar");
    await expect(bar.getByTestId("status-encoding")).toBeHidden();
    await expect(bar.getByTestId("status-indent")).toBeHidden();

    await openFile(page, "src/utils/format.ts");
    await caretToStart(page);
    await expect(bar.getByTestId("status-position")).toHaveText("1:1");
    await expect(bar.getByTestId("status-encoding")).toHaveText("UTF-8");
    await expect(bar.getByTestId("status-indent")).toHaveText("4 spaces");
    await expect(bar.getByTestId("status-indent")).toHaveAttribute("title", "Indent with 4 spaces");

    await openFile(page, "src/App.tsx");
    await expect(bar.getByTestId("status-indent")).toHaveText("Tabs (8)");
    await expect(bar.getByTestId("status-indent")).toHaveAttribute(
      "title",
      "Indent with tabs, tab width 8",
    );

    // Left to right: line:col, encoding, indent, then the TypeScript server.
    await expect(bar.getByTestId("status-server")).toBeVisible({ timeout: 30_000 });
    await expect(bar.getByTestId("status-server")).toHaveText(/^TypeScript: /);
    const left = async (id: string): Promise<number> =>
      (await bar.getByTestId(id).boundingBox())?.x ?? Number.NaN;
    const [position, encoding, indent, server] = [
      await left("status-position"),
      await left("status-encoding"),
      await left("status-indent"),
      await left("status-server"),
    ];
    expect(position).toBeLessThan(encoding);
    expect(encoding).toBeLessThan(indent);
    expect(indent).toBeLessThan(server);
    // The breadcrumbs are on the left, before all of them.
    const crumbs = (await bar.getByTestId("breadcrumbs").boundingBox())?.x ?? Number.NaN;
    expect(crumbs).toBeLessThan(position);
  });

  test("keeps the notice line and the problem counts the status bar had", async ({
    page,
    project,
  }) => {
    await openApp(page, project);
    const bar = page.getByTestId("status-bar");
    await expect(bar.getByTestId("status-notice")).toBeAttached();
    await expect(bar.getByTestId("status-problems")).toBeVisible();
    await expect(bar.getByTestId("status-problems")).toHaveAttribute("data-errors", "0");
  });
});
