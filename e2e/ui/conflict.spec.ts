// The merge conflict resolver (P3R-T15) on a real merge conflict made with
// local git commands in the test's copy of the fixture: two conflicts in one
// file, resolved differently (one with the buttons, one with the keyboard),
// then marked resolved and staged. Rust writes and stages; the file on disk,
// the index and the open editor are what is checked.
import fs from "node:fs";
import path from "node:path";

import { expect, git, initGitRepo as initRepo, isMac, openApp, openFile, test } from "./harness";

const commitKey = isMac ? "Meta+0" : "Alt+0";
const FILE = "src/merge.ts";

function lines(overrides: Record<number, string> = {}): string {
  const all = Array.from({ length: 24 }, (_, i) => overrides[i + 1] ?? `line ${String(i + 1)}`);
  return `${all.join("\n")}\n`;
}

/** Runs `git merge feature`, which stops on conflicts: git exits with 1. */
function mergeFeature(project: string): void {
  try {
    git(project, "merge", "feature");
  } catch {
    // expected: the conflicts are the point
  }
}

/** A merge of `feature` into `main` that stops on two conflicts in `src/merge.ts`. */
function makeConflict(project: string): void {
  initRepo(project);
  const file = path.join(project, FILE);
  fs.writeFileSync(file, lines());
  git(project, "add", ".");
  git(project, "commit", "-q", "-m", "Add merge.ts");
  git(project, "checkout", "-q", "-b", "feature");
  fs.writeFileSync(file, lines({ 4: "feature 4", 20: "feature 20" }));
  git(project, "commit", "-q", "-am", "Feature changes");
  git(project, "checkout", "-q", "main");
  fs.writeFileSync(file, lines({ 4: "main 4", 20: "main 20" }));
  git(project, "commit", "-q", "-am", "Main changes");
  mergeFeature(project);
  expect(git(project, "diff", "--name-only", "--diff-filter=U").trim()).toBe(FILE);
}

test("resolve two conflicts differently, mark resolved and stage", async ({ page, project }) => {
  makeConflict(project);
  const file = path.join(project, FILE);
  const editorContent = async () => (await page.locator(".cm-content").first().textContent()) ?? "";

  await openApp(page, project);
  await expect(page.getByTestId("status-branch")).toHaveText("⎇ main", { timeout: 15_000 });

  // Marked in the tree (more than a color) ...
  await openFile(page, FILE);
  const row = page.locator(`[data-testid="tree-row"][data-path="${FILE}"]`);
  await expect(row).toHaveAttribute("data-git", "conflicted", { timeout: 15_000 });
  await expect(row.getByTestId("tree-conflict")).toBeVisible();
  await expect.poll(editorContent).toContain("<<<<<<<");

  // ... and in the Commit window, in a group of its own.
  await page.keyboard.press(commitKey);
  await expect(page.getByTestId("commit")).toBeVisible();
  await expect(page.locator(".commit-group").first()).toHaveText("Merge Conflicts (1)", {
    timeout: 15_000,
  });
  const entry = page.getByTestId("commit-file").first();
  await expect(entry).toHaveAttribute("data-path", FILE);
  await expect(entry).toHaveClass(/git-conflicted/);

  // The resolver: two conflicts, nothing settled, so nothing to stage yet.
  await entry.getByTestId("commit-resolve").click();
  const resolver = page.getByTestId("conflict-resolver");
  await expect(resolver).toBeVisible();
  const hunks = resolver.getByTestId("cr-hunk");
  await expect(hunks).toHaveCount(2);
  await expect(hunks.nth(0).getByTestId("cr-ours")).toContainText("main 4");
  await expect(hunks.nth(0).getByTestId("cr-theirs")).toContainText("feature 4");
  await expect(hunks.nth(1).getByTestId("cr-ours")).toContainText("main 20");
  await expect(hunks.nth(1).getByTestId("cr-theirs")).toContainText("feature 20");
  await expect(resolver.getByTestId("cr-status")).toContainText("2 unresolved");
  await expect(resolver.getByTestId("cr-resolve")).toBeDisabled();

  // The first conflict with its button: ours.
  await hunks.nth(0).getByTestId("cr-accept-ours").click();
  await expect(hunks.nth(0).getByTestId("cr-result")).toHaveValue(/main 4/);
  await expect(resolver.getByTestId("cr-resolve")).toBeDisabled();

  // The second with the keyboard only: Alt+Down moves to it, Alt+2 takes theirs.
  await page.keyboard.press("Alt+ArrowDown");
  await expect(resolver.getByTestId("cr-status")).toContainText("Conflict 2 of 2");
  await page.keyboard.press("Alt+2");
  await expect(hunks.nth(1).getByTestId("cr-result")).toHaveValue(/feature 20/);
  await expect(resolver.getByTestId("cr-status")).toContainText("all resolved");

  // Nothing was written yet: resolving is the explicit last step.
  expect(fs.readFileSync(file, "utf8")).toContain("<<<<<<<");
  await resolver.getByTestId("cr-resolve").click();
  await expect(resolver).toHaveCount(0);

  // Written by Rust and staged, no conflict left.
  await expect
    .poll(() => git(project, "diff", "--name-only", "--diff-filter=U").trim(), { timeout: 15_000 })
    .toBe("");
  expect(fs.readFileSync(file, "utf8")).toBe(lines({ 4: "main 4", 20: "feature 20" }));
  expect(git(project, "status", "--porcelain").trim()).toBe(`M  ${FILE}`);

  // The open editor followed the file, and the window lost the conflict.
  await expect.poll(editorContent, { timeout: 15_000 }).not.toContain("<<<<<<<");
  await expect(page.locator(".commit-group").filter({ hasText: "Merge Conflicts" })).toHaveCount(
    0,
    { timeout: 15_000 },
  );

  // Finishing the merge works: the status is clean afterwards.
  git(project, "commit", "-q", "--no-edit");
  expect(git(project, "status", "--porcelain").trim()).toBe("");
});

test("a conflict the core says to resolve by hand shows why and offers the file", async ({
  page,
  project,
}) => {
  initRepo(project);
  const file = path.join(project, "src/both.ts");
  git(project, "checkout", "-q", "-b", "feature");
  fs.writeFileSync(file, "export const side = 'feature';\n");
  git(project, "add", ".");
  git(project, "commit", "-q", "-m", "Feature adds both.ts");
  git(project, "checkout", "-q", "main");
  fs.writeFileSync(file, "export const side = 'main';\n");
  git(project, "add", ".");
  git(project, "commit", "-q", "-m", "Main adds both.ts");
  mergeFeature(project);

  await openApp(page, project);
  await expect(page.getByTestId("status-branch")).toHaveText("⎇ main", { timeout: 15_000 });
  await page.keyboard.press(commitKey);
  const entry = page.getByTestId("commit-file").first();
  await expect(entry).toHaveAttribute("data-path", "src/both.ts", { timeout: 15_000 });
  await entry.dblclick();
  const resolver = page.getByTestId("conflict-resolver");
  await expect(resolver.getByTestId("cr-manual")).toContainText("different content");
  await expect(resolver.getByTestId("cr-resolve")).toBeDisabled();
  await resolver.getByTestId("cr-open-file").click();
  await expect(resolver).toHaveCount(0);
});
