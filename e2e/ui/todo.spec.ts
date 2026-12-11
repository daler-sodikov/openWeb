// TODO window (P3R-T18) on the react-ts fixture: the window lists the markers
// of the project grouped by file, a saved edit of a comment updates the list,
// the pattern filter narrows it, a double click opens the line, and the
// editor highlights the markers. The fixture has no markers of its own, so
// each test writes a few into its copy of the project before the app starts.
import fs from "node:fs";
import path from "node:path";

import type { Page } from "@playwright/test";

import { activeTab, caretToStart, editor, expect, openApp, openFile, test } from "./harness";

function addMarkers(project: string): void {
  fs.appendFileSync(
    path.join(project, "src/utils/format.ts"),
    "\n// TODO: round prices\n// FIXME: negative values\n",
  );
  fs.appendFileSync(path.join(project, "src/App.tsx"), "\n// TODO: split the layout\n");
}

async function openTodo(page: Page): Promise<void> {
  await page.getByTestId("stripe-todo").click();
  await expect(page.getByTestId("todo")).toBeVisible();
}

const items = (page: Page) => page.getByTestId("todo-item");

test("lists the project's markers grouped by file", async ({ page, project }) => {
  addMarkers(project);
  await openApp(page, project);
  await openTodo(page);

  await expect(page.getByTestId("todo-file")).toHaveCount(2);
  await expect(page.getByTestId("todo-file").first()).toHaveAttribute("data-path", "src/App.tsx");
  await expect(page.getByTestId("todo-file").nth(1)).toHaveAttribute(
    "data-path",
    "src/utils/format.ts",
  );
  await expect(items(page)).toHaveCount(3);
  await expect(items(page).first()).toContainText("TODO: split the layout");
  await expect(page.getByTestId("todo")).toHaveAttribute("data-total", "3");
});

test("a saved edit of a comment updates the list", async ({ page, project }) => {
  addMarkers(project);
  await openApp(page, project);
  await openTodo(page);
  await expect(items(page)).toHaveCount(3);

  await openFile(page, "src/utils/format.ts");
  await caretToStart(page);
  await page.keyboard.type("// TODO: added in the editor\n");
  await page.keyboard.press("ControlOrMeta+s");
  await expect(items(page)).toHaveCount(4);
  await expect(page.getByTestId("todo").getByText("TODO: added in the editor")).toBeVisible();

  // Removing the marker takes it off the list again.
  await caretToStart(page);
  await page.keyboard.press("Shift+End");
  await page.keyboard.press("Delete");
  await page.keyboard.press("ControlOrMeta+s");
  await expect(items(page)).toHaveCount(3);
});

test("the pattern filter keeps one pattern", async ({ page, project }) => {
  addMarkers(project);
  await openApp(page, project);
  await openTodo(page);
  await expect(items(page)).toHaveCount(3);

  await page.getByTestId("todo-pattern").selectOption({ label: "FIXME" });
  await expect(items(page)).toHaveCount(1);
  await expect(items(page).first()).toContainText("FIXME: negative values");
  // The file without a FIXME is gone from the list.
  await expect(page.getByTestId("todo-file")).toHaveCount(1);

  await page.getByTestId("todo-pattern").selectOption({ label: "All patterns" });
  await expect(items(page)).toHaveCount(3);
});

test("the open-files scope lists unsaved comments", async ({ page, project }) => {
  addMarkers(project);
  await openApp(page, project);
  await openFile(page, "src/App.tsx");
  await openTodo(page);
  await page.getByTestId("todo-scope").selectOption("openFiles");
  await expect(items(page)).toHaveCount(1);

  await caretToStart(page);
  await page.keyboard.type("// TODO: not saved yet\n");
  await expect(items(page)).toHaveCount(2);
  await expect(page.getByTestId("todo").getByText("TODO: not saved yet")).toBeVisible();
});

test("a double click opens the file at the marker", async ({ page, project }) => {
  addMarkers(project);
  await openApp(page, project);
  await openTodo(page);

  await items(page).first().dblclick();
  await expect(activeTab(page)).toHaveAttribute("data-path", "src/App.tsx");
  await expect(page.locator(".editor-host:not([hidden]) .cm-activeLine")).toContainText(
    "TODO: split the layout",
  );
});

test("markers in comments are highlighted in the editor", async ({ page, project }) => {
  addMarkers(project);
  await openApp(page, project);
  await openFile(page, "src/utils/format.ts");

  const marks = editor(page).getByTestId("todo-mark");
  await expect(marks).toHaveCount(2);
  await expect(marks.first()).toHaveText("TODO");
  await expect(marks.nth(1)).toHaveText("FIXME");
});
