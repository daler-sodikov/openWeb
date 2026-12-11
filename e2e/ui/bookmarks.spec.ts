// Bookmarks: the gutter, the key actions (toggle, mnemonic, jump) and the
// Bookmarks window. Rust stores them and moves them with edits; this checks
// that the view shows and drives that.
import { activeTab, editor, expect, isMac, openApp, openFile, test } from "./harness";

const TOGGLE = isMac ? "F3" : "F11";
const MNEMONIC = isMac ? "Alt+F3" : "Control+F11";
const WINDOW = isMac ? "Meta+2" : "Alt+2";

test("toggle, add a mnemonic, follow edits, survive a reload and jump by mnemonic", async ({
  page,
  project,
}) => {
  await openApp(page, project);
  await openFile(page, "src/App.tsx");
  const lines = editor(page).locator(".cm-line");
  const markers = page.getByTestId("bookmark-marker");
  await expect(markers).toHaveCount(0);

  // F11 toggles the bookmark of the caret's line.
  await lines.nth(4).click();
  await page.keyboard.press(TOGGLE);
  await expect(markers).toHaveCount(1);
  await expect(markers.first()).toHaveAttribute("data-line", "4");
  await page.keyboard.press(TOGGLE);
  await expect(markers).toHaveCount(0);
  await page.keyboard.press(TOGGLE);
  await expect(markers).toHaveCount(1);

  // Ctrl+F11, then a digit: another line gets a bookmark with that mnemonic.
  await lines.nth(7).click();
  await page.keyboard.press(MNEMONIC);
  await page.keyboard.press("3");
  await expect(markers).toHaveCount(2);
  await expect(markers.nth(1)).toHaveAttribute("data-mnemonic", "3");
  await expect(markers.nth(1)).toHaveText("3");

  // Two lines inserted above: both markers move down by two.
  await page.keyboard.press("ControlOrMeta+Home");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Enter");
  await expect(markers.nth(0)).toHaveAttribute("data-line", "6");
  await expect(markers.nth(1)).toHaveAttribute("data-line", "9");

  // Saved, then reloaded: the bookmarks are back where they were.
  await page.keyboard.press("ControlOrMeta+s");
  await openApp(page, project);
  await openFile(page, "src/App.tsx");
  await expect(markers).toHaveCount(2);
  await expect(markers.nth(1)).toHaveAttribute("data-mnemonic", "3");
  await expect(markers.nth(1)).toHaveAttribute("data-line", "9");

  // Ctrl+3 jumps to the bookmark with mnemonic 3 from anywhere.
  await editor(page).locator(".cm-line").nth(0).click();
  await page.keyboard.press("Control+3");
  await expect(page.getByTestId("status-position")).toHaveText(/^10:/);
  await expect(activeTab(page)).toHaveAttribute("data-path", "src/App.tsx");

  // Next and previous wrap around the project's bookmarks.
  await page.keyboard.press("F2");
  await expect(page.getByTestId("status-position")).toHaveText(/^7:/);
  await page.keyboard.press("Shift+F2");
  await expect(page.getByTestId("status-position")).toHaveText(/^10:/);
});

test("the Bookmarks window lists, edits a description with the keyboard and deletes", async ({
  page,
  project,
}) => {
  await openApp(page, project);
  await openFile(page, "src/App.tsx");
  await editor(page).locator(".cm-line").nth(2).click();
  await page.keyboard.press(TOGGLE);
  await expect(page.getByTestId("bookmark-marker")).toHaveCount(1);

  await page.keyboard.press(WINDOW);
  const rows = page.getByTestId("bookmark-row");
  await expect(page.getByTestId("bookmarks-window")).toBeVisible();
  await expect(rows).toHaveCount(1);
  await expect(rows.first()).toContainText("src/App.tsx:3");

  // F2 edits the description, Enter saves it.
  await page.keyboard.press("F2");
  await page.getByTestId("bookmark-description").fill("entry point");
  await page.keyboard.press("Enter");
  await expect(rows.first()).toContainText("entry point");
  await expect(page.getByTestId("bookmark-marker")).toHaveAttribute("title", /entry point/);

  // Delete removes it from the window and the gutter.
  await page.getByTestId("bookmarks-list").focus();
  await page.keyboard.press("Delete");
  await expect(rows).toHaveCount(0);
  await expect(page.getByTestId("bookmarks-empty")).toBeVisible();
  await expect(page.getByTestId("bookmark-marker")).toHaveCount(0);
});

test("a click in the gutter toggles a bookmark", async ({ page, project }) => {
  await openApp(page, project);
  await openFile(page, "src/App.tsx");
  // The first gutter cell is CodeMirror's spacer, so line 3 (zero-based) is the fifth.
  await page
    .locator(".editor-host:not([hidden]) .cm-bookmark-gutter .cm-gutterElement")
    .nth(4)
    .click();
  await expect(page.getByTestId("bookmark-marker")).toHaveCount(1);
  await page.getByTestId("bookmark-marker").click();
  await expect(page.getByTestId("bookmark-marker")).toHaveCount(0);
});
