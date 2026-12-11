// M6-5: project tree states, editor chrome (tabs, modified dot, overflow,
// inspection counts) and the empty-editor hints, on fixtures/react-ts.
// Written, not run: CI and local runs are frozen until 7 December 2026.
import fs from "node:fs";
import path from "node:path";

import {
  activeTab,
  caretToStart,
  editor,
  expect,
  isMac,
  openApp,
  openFile,
  projectLoaded,
  recordServerStatus,
  test,
  treeRow,
  tsServerMissing,
} from "./harness";

test.describe("project tree", () => {
  test("shows the project root row with its path, muted, above the entries", async ({
    page,
    project,
  }) => {
    await openApp(page, project);
    const root = page.getByTestId("tree-root");
    await expect(root).toHaveCount(1);
    await expect(root).toContainText(path.basename(project));
    // Rust shows the canonical path (/private/var on macOS, long names on
    // Windows), so compare with the platform's real path, not the temp-dir string.
    await expect(root.locator(".ui-tree-suffix")).toHaveText(fs.realpathSync.native(project));
    // The root row is the first row and is not a file or folder row.
    const first = page.locator('[data-testid="tree-root"], [data-testid="tree-row"]').first();
    await expect(first).toHaveAttribute("data-testid", "tree-root");
    // Clicking it does not collapse the tree.
    await root.click();
    await expect(treeRow(page, "src")).toBeVisible();
  });

  test("has chevrons on folders only, an icon on every row and indent guides by depth", async ({
    page,
    project,
  }) => {
    await openApp(page, project);
    await treeRow(page, "src").click();
    await treeRow(page, "src/components").click();
    const src = treeRow(page, "src");
    const nested = treeRow(page, "src/components/Counter.tsx");
    await expect(src.locator(".ui-tree-chevron svg")).toHaveCount(1);
    await expect(treeRow(page, "index.html").locator(".ui-tree-chevron svg")).toHaveCount(0);
    await expect(src.locator(".ui-tree-icon svg")).toHaveCount(1);
    await expect(nested.locator(".ui-tree-icon svg")).toHaveCount(1);
    // The root row is level 1, so `src` is level 2 and has one guide; its
    // grandchild is level 4 and has three.
    await expect(src).toHaveAttribute("aria-level", "2");
    await expect(src.locator(".ui-tree-guide")).toHaveCount(1);
    await expect(nested).toHaveAttribute("aria-level", "4");
    await expect(nested.locator(".ui-tree-guide")).toHaveCount(3);
  });

  test("marks the open folder's chevron, selects a clicked file and hovers", async ({
    page,
    project,
  }) => {
    await openApp(page, project);
    const src = treeRow(page, "src");
    await src.click();
    await expect(src).toHaveAttribute("aria-expanded", "true");
    await treeRow(page, "src/App.tsx").click();
    await expect(treeRow(page, "src/App.tsx")).toHaveAttribute("aria-selected", "true");
    await expect(src).toHaveAttribute("aria-selected", "false");
  });

  test("greys ignored entries and labels node_modules as the library root", async ({
    page,
    project,
  }) => {
    fs.mkdirSync(path.join(project, "node_modules", "pkg"), { recursive: true });
    fs.writeFileSync(path.join(project, "node_modules", "pkg", "index.js"), "");
    fs.mkdirSync(path.join(project, "dist"), { recursive: true });
    fs.writeFileSync(path.join(project, "dist", "out.js"), "");
    await openApp(page, project);
    const library = treeRow(page, "node_modules");
    await expect(library).toHaveAttribute("data-ignored", "true");
    await expect(library).toHaveAttribute("data-library", "true");
    await expect(library.locator(".ui-tree-suffix")).toHaveText("library root");
    await expect(treeRow(page, "src").locator(".ui-tree-suffix")).toHaveCount(0);
    // Greyed: lighter than a normal entry's label.
    const color = (row: ReturnType<typeof treeRow>) =>
      row.locator(".tree-label").evaluate((el) => getComputedStyle(el).color);
    expect(await color(library)).not.toBe(await color(treeRow(page, "src")));
    await expect(treeRow(page, "dist")).toHaveAttribute("data-ignored", "true");
  });

  test("stays virtualized with a large folder under the root row", async ({ page, project }) => {
    const many = path.join(project, "many");
    fs.mkdirSync(many);
    for (let i = 0; i < 5000; i++) {
      fs.writeFileSync(path.join(many, `file-${String(i).padStart(4, "0")}.ts`), "");
    }
    await openApp(page, project);
    await treeRow(page, "many").click();
    await expect(treeRow(page, "many/file-0000.ts")).toBeVisible();
    const rendered = await page
      .locator('[data-testid="tree-row"], [data-testid="tree-root"]')
      .count();
    expect(rendered).toBeLessThan(120);
    await page.getByTestId("project-tree").evaluate((el) => {
      el.scrollTop = el.scrollHeight;
    });
    await expect(treeRow(page, "many/file-4999.ts")).toBeVisible();
    expect(await page.getByTestId("tree-row").count()).toBeLessThan(120);
  });
});

test.describe("project tree keyboard", () => {
  test("keeps the keyboard after a click; Left, Right and Enter on a folder act once", async ({
    page,
    project,
  }) => {
    await openApp(page, project);
    const tree = page.getByTestId("project-tree");
    const src = treeRow(page, "src");
    await src.click();
    await expect(src).toHaveAttribute("aria-expanded", "true");
    // The click did not move the keyboard to a row that the next render throws away.
    await expect(tree).toBeFocused();
    await expect(tree).toHaveAttribute("aria-activedescendant", /^tree-row-\d+$/);

    await page.keyboard.press("ArrowLeft");
    await expect(src).toHaveAttribute("aria-expanded", "false");
    await page.keyboard.press("ArrowRight");
    await expect(src).toHaveAttribute("aria-expanded", "true");
    // Already open: Right does not close it again (nothing handles the key twice).
    await page.keyboard.press("ArrowRight");
    await expect(src).toHaveAttribute("aria-expanded", "true");
    await page.keyboard.press("Enter");
    await expect(src).toHaveAttribute("aria-expanded", "false");
    await page.keyboard.press("Enter");
    await expect(src).toHaveAttribute("aria-expanded", "true");
    await expect(tree).toBeFocused();
  });

  test("arrows move the selection one row at a time, with one row selected", async ({
    page,
    project,
  }) => {
    await openApp(page, project);
    const tree = page.getByTestId("project-tree");
    await treeRow(page, "src").click();
    await expect(tree).toBeFocused();
    const selected = page.locator('[data-testid="tree-row"][aria-selected="true"]');
    await expect(selected).toHaveCount(1);
    await page.keyboard.press("ArrowDown");
    await expect(selected).toHaveCount(1);
    await expect(treeRow(page, "src")).toHaveAttribute("aria-selected", "false");
    const second = await selected.getAttribute("data-path");
    await page.keyboard.press("ArrowDown");
    await expect(selected).toHaveCount(1);
    expect(await selected.getAttribute("data-path")).not.toBe(second);
    await page.keyboard.press("ArrowUp");
    await expect(selected).toHaveAttribute("data-path", second ?? "");
    await expect(tree).toBeFocused();
  });

  test("Enter on a file opens it", async ({ page, project }) => {
    await openApp(page, project);
    const tree = page.getByTestId("project-tree");
    await treeRow(page, "src").click();
    await expect(tree).toBeFocused();
    // Down to the first file of src (the folders come first), then Enter.
    for (let i = 0; i < 12; i++) {
      await page.keyboard.press("ArrowDown");
      const path = await page
        .locator('[data-testid="tree-row"][aria-selected="true"]')
        .getAttribute("data-path");
      if (path && /\.(tsx?|css)$/.test(path)) break;
    }
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("tab")).toHaveCount(1);
  });
});

test.describe("editor tabs", () => {
  test("show a file icon and a modified dot that the X replaces on hover", async ({
    page,
    project,
  }) => {
    await openApp(page, project);
    await openFile(page, "src/utils/format.ts");
    const tab = activeTab(page);
    await expect(tab.locator(".ui-tab-icon svg")).toHaveCount(1);
    await expect(tab).toHaveAttribute("data-modified", "false");
    await expect(tab.getByTestId("tab-dirty")).toHaveText("");

    await caretToStart(page);
    await page.keyboard.type("// draft\n");
    await expect(tab).toHaveAttribute("data-modified", "true");
    await expect(tab.getByTestId("tab-dirty")).toHaveText("●");
    // Not hovered: the button draws the dot, so no X icon is showing.
    await page.mouse.move(0, 0);
    await expect(tab.getByTestId("tab-close").locator("svg")).toBeHidden();
    // Hovered: the X replaces the dot.
    await tab.hover();
    await expect(tab.getByTestId("tab-close").locator("svg")).toBeVisible();

    await page.keyboard.press("ControlOrMeta+s");
    await expect(tab).toHaveAttribute("data-modified", "false");
    await expect(tab.getByTestId("tab-dirty")).toHaveText("");
  });

  test("close button shows on hover for a saved tab", async ({ page, project }) => {
    await openApp(page, project);
    await openFile(page, "src/App.tsx");
    await openFile(page, "src/main.tsx");
    const background = page.getByTestId("tab").filter({ hasText: "App.tsx" });
    await page.mouse.move(0, 0);
    // Transparent, not hidden: it stays clickable (menu.spec closes tabs this way).
    await expect(background.getByTestId("tab-close")).toHaveCSS("opacity", "0");
    await background.hover();
    await expect(background.getByTestId("tab-close")).toHaveCSS("opacity", "1");
    await background.getByTestId("tab-close").click();
    await expect(page.getByTestId("tab")).toHaveCount(1);
  });

  test("overflow: many tabs scroll, the all-tabs menu lists them and picks one", async ({
    page,
    project,
  }) => {
    const names: string[] = [];
    for (let i = 0; i < 24; i++) {
      const name = `long-file-name-number-${String(i).padStart(2, "0")}.ts`;
      names.push(name);
      fs.writeFileSync(path.join(project, name), `export const n${String(i)} = ${String(i)};\n`);
    }
    await openApp(page, project);
    await expect(page.getByTestId("tab-overflow")).toBeHidden();
    for (const name of names) await openFile(page, name);
    await expect(page.getByTestId("tab")).toHaveCount(24);

    const overflow = page.getByTestId("tab-overflow");
    await expect(overflow).toBeVisible();
    // The strip scrolls; the last, active tab is in view.
    const strip = page.getByTestId("tab-strip");
    expect(await strip.evaluate((el) => el.scrollWidth > el.clientWidth)).toBe(true);
    await expect(activeTab(page)).toBeInViewport();

    await overflow.click();
    const items = page.getByTestId("tab-overflow-item");
    await expect(items).toHaveCount(24);
    await items.first().click();
    await expect(activeTab(page)).toHaveAttribute("data-path", names[0] ?? "");
    await expect(activeTab(page)).toBeInViewport();
  });

  test("the modified dot stays visible on an inactive tab that is not hovered", async ({
    page,
    project,
  }) => {
    await openApp(page, project);
    await openFile(page, "src/App.tsx");
    await caretToStart(page);
    await page.keyboard.type("// draft\n");
    await openFile(page, "src/main.tsx");
    const first = page.getByTestId("tab").filter({ hasText: "App.tsx" });
    await page.mouse.move(0, 0);
    await expect(first).toHaveAttribute("data-modified", "true");
    await expect(first).toHaveAttribute("aria-selected", "false");
    const close = first.getByTestId("tab-close");
    await expect(close).toHaveCSS("opacity", "1");
    // The dot is the button's ::before, as wide as the token says.
    expect(await close.evaluate((el) => getComputedStyle(el, "::before").width)).toBe("8px");
    // A saved, inactive tab shows nothing until it is hovered.
    const second = page.getByTestId("tab").filter({ hasText: "main.tsx" });
    await first.click();
    await page.mouse.move(0, 0);
    await expect(second.getByTestId("tab-close")).toHaveCSS("opacity", "0");
  });

  test("the tab strip is a tablist: Left, Right, Home and End move between tabs, Enter opens", async ({
    page,
    project,
  }) => {
    await openApp(page, project);
    await openFile(page, "src/App.tsx");
    await openFile(page, "src/main.tsx");
    await openFile(page, "src/utils/format.ts");
    await expect(page.getByTestId("tab-strip").first()).toHaveAttribute("role", "tablist");
    const tabs = page.getByTestId("tab");
    await activeTab(page).focus();
    await page.keyboard.press("ArrowLeft");
    await expect(tabs.nth(1)).toBeFocused();
    await page.keyboard.press("Home");
    await expect(tabs.nth(0)).toBeFocused();
    await page.keyboard.press("ArrowLeft");
    await expect(tabs.nth(2)).toBeFocused();
    await page.keyboard.press("End");
    await expect(tabs.nth(2)).toBeFocused();
    await page.keyboard.press("ArrowRight");
    await expect(tabs.nth(0)).toBeFocused();
    // Moving does not open a tab; Enter does.
    await expect(activeTab(page)).toHaveAttribute("data-path", "src/utils/format.ts");
    await page.keyboard.press("Enter");
    await expect(activeTab(page)).toHaveAttribute("data-path", "src/App.tsx");
  });

  test("a rebuild of the tab bar keeps the scroll position and the keyboard", async ({
    page,
    project,
  }) => {
    const names: string[] = [];
    for (let i = 0; i < 24; i++) {
      const name = `long-file-name-number-${String(i).padStart(2, "0")}.ts`;
      names.push(name);
      fs.writeFileSync(path.join(project, name), `export const n${String(i)} = ${String(i)};\n`);
    }
    await openApp(page, project);
    for (const name of names) await openFile(page, name);
    const strip = page.getByTestId("tab-strip").first();
    // Opening the last file schedules a scroll to its tab on the next frame,
    // and the bar records its scroll position from `scroll` events, which
    // also fire a frame later. Let the strip settle, then reset it and wait
    // for the bar to record that, so a rebuild cannot restore an old position.
    await strip.evaluate(
      (el) =>
        new Promise<void>((resolve) => {
          const frames = (count: number, done: () => void): void => {
            requestAnimationFrame(() => {
              if (count <= 1) done();
              else frames(count - 1, done);
            });
          };
          let last = -1;
          let stable = 0;
          const settle = (): void => {
            requestAnimationFrame(() => {
              stable = el.scrollLeft === last ? stable + 1 : 0;
              last = el.scrollLeft;
              if (stable < 6) {
                settle();
                return;
              }
              el.scrollLeft = 0;
              frames(3, resolve);
            });
          };
          settle();
        }),
    );
    // The first change of a document rebuilds the bar (the dot appears).
    await caretToStart(page);
    await page.keyboard.type("// x\n");
    await expect(activeTab(page)).toHaveAttribute("data-modified", "true");
    expect(await strip.evaluate((el) => el.scrollLeft)).toBe(0);
  });

  test("the split button has an icon and splits the editor", async ({ page, project }) => {
    await openApp(page, project);
    await openFile(page, "src/App.tsx");
    const split = page.getByTestId("split-right");
    await expect(split.locator("svg")).toHaveCount(1);
    await split.click();
    await expect(page.getByTestId("editor-group")).toHaveCount(2);
    // Two groups: no further split is offered.
    await expect(page.getByTestId("split-right")).toHaveCount(0);
  });
});

test.describe("gutter and editor chrome", () => {
  test("fold chevrons, the current line and indent guides", async ({ page, project }) => {
    await openApp(page, project);
    await openFile(page, "src/App.tsx");
    await expect(page.locator(".cm-foldGutter .cm-fold-marker svg").first()).toBeAttached();
    // The caret's line gets the highlight; so does its line number.
    await editor(page).click();
    await expect(page.locator(".cm-activeLine")).toHaveCount(1);
    // CodeMirror marks the line in every gutter (line numbers, tests, Git,
    // folds), so one band runs across them; the line number is the one that
    // must be marked exactly once.
    await expect(page.locator(".cm-lineNumbers .cm-activeLineGutter")).toHaveCount(1);
    // An indented line carries guides.
    const guided = page.locator(".cm-line.cm-indent-guided").first();
    await expect(guided).toBeVisible();
    expect(await guided.evaluate((el) => getComputedStyle(el).backgroundImage)).toContain(
      "gradient",
    );
  });

  test("the inspection widget says there are no problems in a clean file", async ({
    page,
    project,
  }) => {
    await openApp(page, project);
    await openFile(page, "src/App.tsx");
    const widget = page.locator(".editor-host:not([hidden]) [data-testid=inspection]");
    await expect(widget).toBeVisible();
    await expect(widget).toHaveAttribute("data-errors", "0");
    await expect(widget).toHaveAttribute("data-warnings", "0");
    await expect(widget.getByTestId("inspection-ok")).toBeVisible();
    await expect(widget.getByTestId("inspection-errors")).toBeHidden();
  });

  test.describe("with typescript-language-server", () => {
    test.beforeEach(() => {
      const missing = tsServerMissing();
      if (missing !== null && process.env.CI) throw new Error(missing);
      test.skip(missing !== null, missing ?? "");
    });

    test("counts errors from the server and marks them on the scrollbar", async ({
      page,
      project,
    }) => {
      await openApp(page, project);
      await recordServerStatus(page);
      await openFile(page, "src/utils/format.ts");
      await projectLoaded(page);
      await editor(page).click();
      await page.keyboard.press("ControlOrMeta+End");
      await page.keyboard.type('export const broken: number = "text";');

      const widget = page.locator(".editor-host:not([hidden]) [data-testid=inspection]");
      await expect(widget).toHaveAttribute("data-errors", "1", { timeout: 30_000 });
      await expect(widget.getByTestId("inspection-errors")).toContainText("1");
      await expect(widget.getByTestId("inspection-ok")).toBeHidden();
      const ticks = page.locator(
        ".editor-host:not([hidden]) [data-testid=diag-tick][data-severity=error]",
      );
      await expect(ticks).toHaveCount(1);

      // Fixing it clears the count and the marker.
      await page.keyboard.press("Shift+Home");
      await page.keyboard.type("export const broken = 1;");
      await expect(widget).toHaveAttribute("data-errors", "0", { timeout: 30_000 });
      await expect(ticks).toHaveCount(0);
    });
  });
});

test.describe("empty editor", () => {
  test("lists the real shortcuts, right-aligned", async ({ page, project }) => {
    await openApp(page, project);
    await expect(page.getByTestId("tab")).toHaveCount(0);
    const rows = page.getByTestId("welcome-hint");
    await expect(rows.filter({ hasText: "Search Everywhere" }).locator("kbd")).toHaveText(
      "Double Shift",
    );
    await expect(rows.filter({ hasText: "Go to File" }).locator("kbd")).toHaveText(
      isMac ? "⇧⌘O" : "Ctrl+Shift+N",
    );
    await expect(rows.filter({ hasText: "Find in Files" }).locator("kbd")).toHaveText(
      isMac ? "⇧⌘F" : "Ctrl+Shift+F",
    );
    // The shortcut sits at the right edge of its row, after the label.
    const row = rows.first();
    const [label, keys] = await Promise.all([
      row.locator(".welcome-hint-label").boundingBox(),
      row.locator("kbd").boundingBox(),
    ]);
    expect(keys?.x ?? 0).toBeGreaterThan((label?.x ?? 0) + (label?.width ?? 0));
  });

  test("goes away when a file opens and comes back when the last tab closes", async ({
    page,
    project,
  }) => {
    await openApp(page, project);
    await expect(page.getByTestId("welcome-hints")).toBeVisible();
    await openFile(page, "src/App.tsx");
    await expect(page.getByTestId("welcome")).toBeHidden();
    await activeTab(page).hover();
    await activeTab(page).getByTestId("tab-close").click();
    await expect(page.getByTestId("welcome-hints")).toBeVisible();
  });
});
