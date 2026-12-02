// Fetch, pull and push from the status bar (P3R-T16) against a local bare
// remote: no network, no credentials. Push (with the dialog listing the
// commits), fetch, pull, a rejected push shown with git's message, and
// cancelling a push held up by a slow pre-push hook.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

import { expect, git, initGitRepo as initRepo, openApp, test } from "./harness";

/** A bare remote with `project` pushed to it, and a second clone for "someone else". */
function addRemote(project: string): { bare: string; other: string } {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "ferrule-remote-"));
  const bare = path.join(root, "remote.git");
  git(root, "init", "-q", "--bare", "-b", "main", "remote.git");
  git(project, "remote", "add", "origin", bare);
  git(project, "push", "-q", "-u", "origin", "main");
  git(root, "clone", "-q", bare, "other");
  const other = path.join(root, "other");
  git(other, "config", "user.name", "Other User");
  git(other, "config", "user.email", "other@example.com");
  git(other, "config", "commit.gpgsign", "false");
  git(other, "config", "core.hooksPath", ".git/hooks");
  return { bare, other };
}

function commitFile(dir: string, file: string, message: string): void {
  fs.writeFileSync(path.join(dir, file), `${message}\n`);
  git(dir, "add", file);
  git(dir, "commit", "-q", "-m", message);
}

test("push with the dialog, fetch, pull, a rejected push and cancel", async ({ page, project }) => {
  initRepo(project);
  const { bare, other } = addRemote(project);

  await openApp(page, project);
  await expect(page.getByTestId("status-branch")).toHaveText("⎇ main", { timeout: 15_000 });
  await expect(page.getByTestId("remote-fetch")).toBeVisible();
  // Nothing runs by itself: no counts, no progress.
  await expect(page.getByTestId("remote-counts")).toBeHidden();
  await expect(page.getByTestId("remote-progress")).toBeHidden();

  // A local commit: the status bar says one ahead, from local data.
  commitFile(project, "mine.txt", "My commit");
  await expect(page.getByTestId("remote-counts")).toHaveText("↑1", { timeout: 15_000 });

  // The push dialog lists what would be sent, and Cancel sends nothing.
  await page.getByTestId("remote-push").click();
  await expect(page.getByTestId("push-summary")).toHaveText("1 commit to push");
  await expect(page.getByTestId("push-commit")).toHaveCount(1);
  await expect(page.getByTestId("push-commit")).toContainText("My commit");
  await page.getByTestId("push-cancel").click();
  await expect(page.getByTestId("push-popup")).toHaveCount(0);
  expect(git(bare, "log", "--format=%s", "main").trim()).toBe("Initial commit");

  // Push for real.
  await page.getByTestId("remote-push").click();
  await page.getByTestId("push-confirm").click();
  await expect(page.getByTestId("status-notice")).toContainText("Push finished", {
    timeout: 20_000,
  });
  expect(git(bare, "log", "--format=%s", "-1", "main").trim()).toBe("My commit");
  await expect(page.getByTestId("remote-counts")).toBeHidden({ timeout: 15_000 });

  // Someone else pushes. Behind is only known after an explicit fetch.
  // The clone predates the app's push; catch up first, like a real teammate.
  git(other, "pull", "--rebase", "-q");
  commitFile(other, "theirs.txt", "Their commit");
  git(other, "push", "-q", "origin", "main");
  await expect(page.getByTestId("remote-counts")).toBeHidden();
  await page.getByTestId("remote-fetch").click();
  await expect(page.getByTestId("remote-counts")).toHaveText("↓1", { timeout: 20_000 });
  expect(fs.existsSync(path.join(project, "theirs.txt"))).toBe(false);

  // Pull brings it in.
  await page.getByTestId("remote-pull").click();
  await expect
    .poll(() => fs.existsSync(path.join(project, "theirs.txt")), {
      timeout: 20_000,
    })
    .toBe(true);
  await expect(page.getByTestId("remote-counts")).toBeHidden({ timeout: 15_000 });

  // A rejected push: the remote has a commit this branch lacks. The error
  // shows git's message and stays until dismissed.
  commitFile(other, "more.txt", "Another commit");
  git(other, "push", "-q", "origin", "main");
  commitFile(project, "local2.txt", "Diverging commit");
  await page.getByTestId("remote-push").click();
  await page.getByTestId("push-confirm").click();
  const error = page.getByTestId("remote-error");
  await expect(error).toBeVisible({ timeout: 20_000 });
  await expect(error).toContainText("Push failed");
  await expect(error).toContainText(/rejected|non-fast-forward|fetch first/i);
  expect(git(bare, "log", "--format=%s", "-1", "main").trim()).toBe("Another commit");
  await error.click();
  await expect(error).toBeHidden();

  // Cancel: a pre-push hook that waits keeps the push running.
  if (process.platform !== "win32") {
    git(project, "pull", "--no-rebase", "--no-edit", "-q");
    const hook = path.join(project, ".git", "hooks", "pre-push");
    fs.writeFileSync(hook, "#!/bin/sh\nsleep 30\n", { mode: 0o755 });
    await page.getByTestId("remote-push").click();
    await page.getByTestId("push-confirm").click();
    await expect(page.getByTestId("remote-progress")).toBeVisible({ timeout: 15_000 });
    await expect(page.getByTestId("remote-push")).toBeDisabled();
    await page.getByTestId("remote-cancel").click();
    await expect(page.getByTestId("status-notice")).toHaveText("Push cancelled.", {
      timeout: 15_000,
    });
    await expect(page.getByTestId("remote-progress")).toBeHidden();
    await expect(page.getByTestId("remote-push")).toBeEnabled();
    expect(git(bare, "log", "--format=%s", "-1", "main").trim()).toBe("Another commit");
  }
});
