// Show History (P3R-T17): three saves make three revisions; the diff against
// the current text and the previous revision, Put Label, and Revert as one
// undo step, all reachable from the keyboard.
import type { Page } from "@playwright/test";

import {
  backend,
  caretToStart,
  editor,
  editorText,
  expect,
  keys,
  openApp,
  openFile,
  test,
} from "./harness";

async function runAction(page: Page, name: string): Promise<void> {
  await page.keyboard.press(keys.gotoAction);
  await page.getByTestId("se-input").fill(name);
  await expect(page.locator('[data-type="action"]').first()).toContainText(name);
  await page.keyboard.press("Enter");
}

test("history of a file: three revisions, diffs, a label, revert and undo", async ({
  page,
  project,
}) => {
  await openApp(page, project);
  await openFile(page, "src/utils/format.ts");
  const original = await editorText(page);

  // Edit and save three times.
  const stored = async (): Promise<number> =>
    (
      (await backend("local_history_list", {
        path: "src/utils/format.ts",
        folder: false,
      })) as unknown[]
    ).length;
  let saves = 0;
  for (const word of ["one ", "two ", "three "]) {
    await caretToStart(page);
    await page.keyboard.type(word);
    await page.keyboard.press("ControlOrMeta+s");
    saves++;
    // The next edit starts only once this save is stored: a save still
    // waiting in Rust would otherwise send the next typing with it, and two
    // saves would store one text.
    await expect.poll(stored, { timeout: 15_000 }).toBe(saves);
  }
  const current = await editorText(page);
  expect(current.startsWith("three two one ")).toBe(true);

  // A save only queues its snapshot for the history worker, and the window
  // lists once when it opens. Wait until the store has all three revisions.
  await expect
    .poll(
      async () =>
        (
          (await backend("local_history_list", {
            path: "src/utils/format.ts",
            folder: false,
          })) as unknown[]
        ).length,
      { timeout: 15_000 },
    )
    .toBe(3);

  await runAction(page, "Show History");
  const rows = page.getByTestId("history-row");
  await expect(page.getByTestId("history")).toBeVisible();
  await expect(rows).toHaveCount(3, { timeout: 15_000 });
  await expect(page.getByTestId("history-message")).toHaveText("3 revisions");

  // Keyboard: the list has focus; Down moves, Enter opens the diff with the
  // current text. The newest revision equals the current text.
  await expect(page.getByTestId("history-list")).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  const diff = page.getByTestId("diff-view");
  await expect(diff).toBeVisible();
  // The oldest revision lacks "three two " that the current text has.
  await expect(diff).toContainText("three two");
  await page.keyboard.press("Escape");
  await expect(diff).toHaveCount(0);

  // The history is still there (or open it again) and the diff with the
  // previous revision of the second one shows what that save added.
  if ((await page.getByTestId("history").count()) === 0) {
    await runAction(page, "Show History");
    await expect(rows).toHaveCount(3);
  }
  await page.getByTestId("history-list").focus();
  await page.keyboard.press("ArrowDown");
  await page.getByTestId("history-diff-previous").click();
  await expect(diff).toBeVisible();
  await expect(diff).toContainText("two");
  await page.keyboard.press("Escape");
  if ((await page.getByTestId("history").count()) === 0) {
    await runAction(page, "Show History");
    await expect(rows).toHaveCount(3);
  }

  // The oldest revision has nothing before it: said, not an empty diff.
  await page.getByTestId("history-list").focus();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await page.getByTestId("history-diff-previous").click();
  await expect(page.getByTestId("history-message")).toContainText("oldest revision");

  // Put Label: a new revision with the label.
  await page.getByTestId("history-label").fill("before revert");
  await page.keyboard.press("Enter");
  await expect(rows).toHaveCount(4, { timeout: 15_000 });
  await expect(rows.first()).toContainText("before revert");

  // Revert the oldest revision with the keyboard: Tab-focus the button.
  await page.getByTestId("history-list").focus();
  for (let i = 0; i < 3; i++) await page.keyboard.press("ArrowDown");
  await page.getByTestId("history-revert").focus();
  await expect(page.getByTestId("history-revert")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("history")).toHaveCount(0);
  await expect.poll(() => editorText(page), { timeout: 15_000 }).toBe(`one ${original}`);

  // One undo step brings the text before the revert back.
  await editor(page).click();
  await page.keyboard.press(keys.undo);
  await expect.poll(() => editorText(page), { timeout: 15_000 }).toBe(current);
});
