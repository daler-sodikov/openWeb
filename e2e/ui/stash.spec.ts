// Stashes in the Commit window (P3R-T05) on a real repository made from the
// fixture in the test's temp copy (local git commands only): stash with a
// message and untracked files, see its files and a diff, apply, and drop with
// a confirmation.
import fs from "node:fs";
import path from "node:path";

import { expect, git, initGitRepo as initRepo, isMac, openApp, test } from "./harness";

const commitKey = isMac ? "Meta+0" : "Alt+0";

test("stash, expand, diff, apply and drop with a confirmation", async ({ page, project }) => {
  initRepo(project);
  const app = path.join(project, "src/App.tsx");
  const loose = path.join(project, "src/loose.ts");
  const original = fs.readFileSync(app, "utf8");

  await openApp(page, project);
  await expect(page.getByTestId("status-branch")).toHaveText("⎇ main", { timeout: 15_000 });
  await page.keyboard.press(commitKey);
  await expect(page.getByTestId("commit")).toBeVisible();
  await expect(page.getByTestId("stash-empty")).toBeVisible();

  // Nothing to stash is said, not silently ignored.
  await page.getByTestId("stash-button").click();
  await expect(page.getByTestId("stash-error")).toContainText("no local changes");
  await expect(page.getByTestId("stash-row")).toHaveCount(0);

  // Changes made outside Ferrule, a tracked file and a new one.
  fs.appendFileSync(app, "// stash me\n");
  fs.writeFileSync(loose, "export const loose = 1;\n");
  await expect(page.getByTestId("commit-file")).toHaveCount(2, { timeout: 15_000 });

  // Stash both, with a message.
  await page.getByTestId("stash-message").fill("my stash");
  await page.getByTestId("stash-untracked").check();
  await page.getByTestId("stash-button").click();
  const row = page.getByTestId("stash-row");
  await expect(row).toHaveCount(1, { timeout: 15_000 });
  await expect(row.getByTestId("stash-title")).toHaveText("my stash");
  await expect(page.getByTestId("stash-error")).toBeHidden();
  await expect(page.getByTestId("stashes-title")).toHaveText("Stashes (1)");
  // The working tree is clean again, on disk and in the window.
  await expect.poll(() => fs.readFileSync(app, "utf8"), { timeout: 15_000 }).toBe(original);
  expect(fs.existsSync(loose)).toBe(false);
  await expect(page.getByTestId("commit-file")).toHaveCount(0, { timeout: 15_000 });

  // Expand it: its files, then a diff against where it was made.
  await row.getByTestId("stash-toggle").click();
  const files = page.getByTestId("stash-file");
  await expect(files).toHaveCount(2);
  await expect(files.nth(0)).toHaveAttribute("data-path", "src/App.tsx");
  await expect(files.nth(1)).toHaveAttribute("data-path", "src/loose.ts");
  await files.nth(0).dblclick();
  await expect(page.getByTestId("diff-new-label")).toContainText("Stash");
  await expect(page.getByTestId("diff-view")).toContainText("// stash me");
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("diff-view")).toHaveCount(0);

  // Apply: the changes come back and the stash stays.
  await row.getByTestId("stash-apply").click();
  await expect
    .poll(() => fs.readFileSync(app, "utf8"), { timeout: 15_000 })
    .toContain("// stash me");
  // git writes the tracked file before the untracked one (slow on Windows):
  // the notice comes when the command has finished.
  await expect(page.getByTestId("status-notice")).toHaveText("Stash applied.");
  expect(fs.existsSync(loose)).toBe(true);
  await expect(page.getByTestId("stash-row")).toHaveCount(1);

  // Drop asks first: Cancel keeps it, Drop then confirms.
  await row.getByTestId("stash-drop").click();
  await expect(page.getByTestId("stash-drop-ask")).toBeVisible();
  await page.getByTestId("stash-drop-cancel").click();
  await expect(page.getByTestId("stash-drop-ask")).toHaveCount(0);
  await expect(page.getByTestId("stash-row")).toHaveCount(1);
  expect(git(project, "stash", "list").trim()).not.toBe("");

  await row.getByTestId("stash-drop").click();
  await page.getByTestId("stash-drop-confirm").click();
  await expect(page.getByTestId("stash-row")).toHaveCount(0, { timeout: 15_000 });
  await expect(page.getByTestId("stash-empty")).toBeVisible();
  expect(git(project, "stash", "list").trim()).toBe("");
  // The applied changes are the user's and stay.
  expect(fs.readFileSync(app, "utf8")).toContain("// stash me");
});

test("pop brings the changes back and removes the stash", async ({ page, project }) => {
  initRepo(project);
  const app = path.join(project, "src/App.tsx");
  fs.appendFileSync(app, "// popped\n");
  git(project, "stash", "push", "-m", "made outside");
  expect(fs.readFileSync(app, "utf8")).not.toContain("// popped");

  await openApp(page, project);
  await expect(page.getByTestId("status-branch")).toHaveText("⎇ main", { timeout: 15_000 });
  await page.keyboard.press(commitKey);
  const row = page.getByTestId("stash-row");
  await expect(row).toHaveCount(1, { timeout: 15_000 });
  await expect(row.getByTestId("stash-title")).toHaveText("made outside");

  await row.getByTestId("stash-pop").click();
  await expect.poll(() => fs.readFileSync(app, "utf8"), { timeout: 15_000 }).toContain("// popped");
  await expect(page.getByTestId("stash-row")).toHaveCount(0, { timeout: 15_000 });
  expect(git(project, "stash", "list").trim()).toBe("");
});
