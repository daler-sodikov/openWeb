// The commit graph in the Git Log window (P3R-T06) on real repositories made
// from the fixture in each test's temp copy (local git commands only): lanes
// of a branch and its merge, branch and tag labels, the branch and author
// filters, the per-file history, and paging through a long history.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

import type { Page } from "@playwright/test";

import { expect, git, initGitRepo as initRepo, isMac, openApp, openFile, test } from "./harness";

const logKey = isMac ? "Meta+9" : "Alt+9";

/** A git command as `author` at a fixed time, so the order is the same every run. */
function gitAt(cwd: string, author: string, when: number, ...args: string[]): void {
  const email = `${author.toLowerCase()}@example.com`;
  execFileSync("git", args, {
    cwd,
    env: {
      ...process.env,
      GIT_AUTHOR_NAME: author,
      GIT_AUTHOR_EMAIL: email,
      GIT_COMMITTER_NAME: author,
      GIT_COMMITTER_EMAIL: email,
      GIT_AUTHOR_DATE: `${String(when)} +0000`,
      GIT_COMMITTER_DATE: `${String(when)} +0000`,
    },
  });
}

function commitFile(project: string, author: string, when: number, name: string, msg: string) {
  fs.writeFileSync(path.join(project, name), `${msg}\n`);
  gitAt(project, author, when, "add", name);
  gitAt(project, author, when, "commit", "-q", "-m", msg);
}

/** `feature` (two commits by Bob) merged into `main`, which has one of its own. */
function branchAndMerge(project: string): void {
  initRepo(project);
  const first = git(project, "rev-list", "--max-parents=0", "HEAD").trim();
  git(project, "tag", "v1", first);
  const base = 2_000_000_000;
  git(project, "checkout", "-q", "-b", "feature");
  commitFile(project, "Bob", base + 100, "feature-1.txt", "feature one");
  commitFile(project, "Bob", base + 200, "feature-2.txt", "feature two");
  git(project, "checkout", "-q", "main");
  commitFile(project, "Ada", base + 300, "main-1.txt", "main change");
  gitAt(project, "Ada", base + 400, "merge", "--no-ff", "-q", "-m", "Merge feature", "feature");
}

const commitRows = (page: Page) => page.getByTestId("log-commit");

test("a merge shows its lanes and the branch and tag labels", async ({ page, project }) => {
  branchAndMerge(project);
  await openApp(page, project);
  await expect(page.getByTestId("status-branch")).toHaveText("⎇ main", { timeout: 15_000 });
  await page.keyboard.press(logKey);
  await expect(commitRows(page).first()).toContainText("Merge feature", { timeout: 15_000 });

  const row = (text: string) => commitRows(page).filter({ hasText: text });
  // Newest first: the merge, then main's own commit and the feature's, then
  // the commit they started from.
  await expect(commitRows(page)).toHaveCount(5);
  await expect(row("Merge feature")).toHaveAttribute("data-lane", "0");
  await expect(row("main change")).toHaveAttribute("data-lane", "0");
  await expect(row("feature two")).toHaveAttribute("data-lane", "1");
  await expect(row("feature one")).toHaveAttribute("data-lane", "1");
  await expect(row("Initial commit")).toHaveAttribute("data-lane", "0");
  // Every row has its graph cell, and the merge's dot is drawn as a merge.
  await expect(page.getByTestId("log-graph")).toHaveCount(5);
  await expect(row("Merge feature").locator(".graph-merge")).toHaveCount(1);
  await expect(row("main change").locator(".graph-merge")).toHaveCount(0);
  // Labels: HEAD and main on the merge, the tag on the first commit.
  await expect(row("Merge feature").getByTestId("log-ref")).toHaveText(["HEAD", "main"]);
  await expect(row("Initial commit").getByTestId("log-ref")).toHaveText(["v1"]);
});

test("the branch and author filters, and the history of one file", async ({ page, project }) => {
  branchAndMerge(project);
  await openApp(page, project);
  await expect(page.getByTestId("status-branch")).toHaveText("⎇ main", { timeout: 15_000 });
  await page.keyboard.press(logKey);
  await expect(commitRows(page)).toHaveCount(5, { timeout: 15_000 });

  // One branch: its commits and their ancestors, not main's own.
  await page.getByTestId("graph-branch").selectOption("branch:feature");
  await expect(commitRows(page)).toHaveCount(3);
  await expect(commitRows(page).filter({ hasText: "feature two" })).toHaveCount(1);
  await expect(commitRows(page).filter({ hasText: "main change" })).toHaveCount(0);
  await expect(commitRows(page).filter({ hasText: "Merge feature" })).toHaveCount(0);
  await page.getByTestId("graph-branch").selectOption("current");
  await expect(commitRows(page)).toHaveCount(5);

  // An author: a plain list, with no graph lines.
  await page.getByTestId("graph-author").fill("bob");
  await expect(commitRows(page)).toHaveCount(2);
  await expect(page.getByTestId("log-graph")).toHaveCount(0);
  await page.getByTestId("graph-author").fill("");
  await expect(commitRows(page)).toHaveCount(5);
  await expect(page.getByTestId("log-graph")).toHaveCount(5);

  // The existing per-file history still works: flat, following the file.
  await openFile(page, "src/App.tsx");
  await page.getByTestId("git-log-file").click();
  await expect(page.getByTestId("git-log-scope")).toHaveText("History of src/App.tsx");
  await expect(commitRows(page)).toHaveCount(1);
  await expect(commitRows(page).first()).toContainText("Initial commit");
  await expect(page.getByTestId("log-graph")).toHaveCount(0);
});

test("a long history loads page by page and only the visible rows are drawn", async ({
  page,
  project,
}) => {
  initRepo(project);
  const count = 450;
  const parts: string[] = [];
  for (let i = 1; i <= count; i++) {
    const message = `bulk ${String(i)}`;
    parts.push(
      `commit refs/heads/main\ncommitter Bulk <bulk@example.com> ${String(2_000_000_000 + i)} +0000\ndata ${String(message.length)}\n${message}`,
    );
    if (i === 1) parts.push("from refs/heads/main^0");
    parts.push("M 644 inline bulk.txt\ndata 2\nx\n");
  }
  execFileSync("git", ["fast-import", "--quiet"], {
    cwd: project,
    input: `${parts.join("\n")}\n`,
  });
  expect(git(project, "rev-list", "--count", "HEAD").trim()).toBe(String(count + 1));

  await openApp(page, project);
  await expect(page.getByTestId("status-branch")).toHaveText("⎇ main", { timeout: 15_000 });
  await page.keyboard.press(logKey);
  await expect(commitRows(page).first()).toContainText("bulk 450", { timeout: 15_000 });
  // Only what is on screen is in the DOM.
  expect(await commitRows(page).count()).toBeLessThan(80);

  // Scrolling to the end asks for the pages after the first (200 rows), until
  // the first commit of all is reached.
  const list = page.getByTestId("log-commits");
  await expect
    .poll(
      async () => {
        await list.evaluate((el) => {
          el.scrollTop = el.scrollHeight;
        });
        return await commitRows(page).last().innerText();
      },
      { timeout: 30_000, intervals: [200] },
    )
    .toContain("Initial commit");
  expect(await commitRows(page).count()).toBeLessThan(80);
});
