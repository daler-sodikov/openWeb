// The Dependencies tool window on fixtures/monorepo (a Bun workspace with
// the packages @mono/app and @mono/core). Runs use the in-memory backend of
// the test server: a run only prints its command, so the tests check the
// command the window started and then let the fake manager (e2e/fake-bin)
// change package.json as a real manager's run would. The outdated check is
// the one command Rust starts itself: it finds the fake `bun` on the PATH
// the backend was started with.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

import type { Locator, Page } from "@playwright/test";

import { repoRoot } from "../paths";
import { backend, editor, expect, isMac, openApp, openFile, test } from "./harness";

test.use({ fixture: "monorepo" });

const FAKE_BUN = path.join(repoRoot, "e2e", "fake-bin", "fake-bun.ts");

/** What the package manager's run does to package.json, done by the fake manager. */
function managerRuns(project: string, dir: string, ...args: string[]): void {
  execFileSync(process.execPath, ["--no-warnings", FAKE_BUN, ...args], {
    cwd: path.join(project, dir),
  });
}

function win(page: Page): Locator {
  return page.getByTestId("npm-window");
}

/** Opens the window from its stripe button (a click on it toggles). */
async function openWindow(page: Page): Promise<void> {
  if (!(await win(page).isVisible())) await page.getByTestId("stripe-npm").click();
  await expect(win(page)).toBeVisible();
  await expect(win(page).getByTestId("npm-package-row").first()).toBeVisible();
}

function packageRow(page: Page, dir: string): Locator {
  return win(page).locator(`[data-testid="npm-package-row"][data-dir="${dir}"]`);
}

async function selectPackage(page: Page, dir: string): Promise<void> {
  await packageRow(page, dir).click();
  await expect(packageRow(page, dir)).toHaveAttribute("aria-selected", "true");
}

function depRow(page: Page, name: string): Locator {
  return win(page).locator(`[data-testid="npm-dep-row"][data-name="${name}"]`);
}

function scriptRow(page: Page, name: string): Locator {
  return win(page).locator(`[data-testid="npm-script-row"][data-name="${name}"]`);
}

interface StoredConfig {
  /** Missing when it is the project root. */
  cwd?: string;
  kind: { script?: string };
}

/** The stored run configurations of the project (.ferrule/run.json). */
function storedConfigs(project: string): StoredConfig[] {
  const file = path.join(project, ".ferrule", "run.json");
  if (!fs.existsSync(file)) return [];
  const parsed = JSON.parse(fs.readFileSync(file, "utf8")) as { configurations?: StoredConfig[] };
  return parsed.configurations ?? [];
}

function lastRunCommand(page: Page): Locator {
  return page.getByTestId("run-command").last();
}

test("lists the packages, their dependency groups with declared and installed versions", async ({
  page,
  project,
}) => {
  await openApp(page, project);
  await openWindow(page);
  await expect(win(page).getByTestId("npm-manager")).toContainText("bun");

  // The root and both workspace packages.
  await expect(win(page).getByTestId("npm-package-row")).toHaveCount(3);
  await expect(packageRow(page, "")).toContainText("monorepo-root");
  await expect(packageRow(page, "packages/app")).toContainText("@mono/app");
  await expect(packageRow(page, "packages/core")).toContainText("@mono/core");

  await selectPackage(page, "packages/app");
  // One header per section, in package.json order.
  await expect(win(page).getByTestId("npm-group-row")).toHaveText([
    /dependencies\s*2/,
    /devDependencies\s*2/,
    /peerDependencies\s*1/,
    /optionalDependencies\s*1/,
  ]);
  // Nothing is installed in the fixture: the declared range is shown with that fact.
  await expect(depRow(page, "react").getByTestId("npm-declared")).toHaveText("^18.2.0");
  await expect(depRow(page, "react").getByTestId("npm-installed")).toHaveText("not installed");
  // A workspace package is marked and shows its own version.
  await expect(depRow(page, "@mono/core")).toContainText("workspace");
  await expect(depRow(page, "@mono/core").getByTestId("npm-installed")).toHaveText("1.2.0");

  // The scripts of the selected package.
  await expect(win(page).getByTestId("npm-script-row")).toHaveCount(3);
  await selectPackage(page, "packages/core");
  await expect(win(page).getByTestId("npm-script-row")).toHaveText([/build/, /test/]);
});

test("a script runs after the trust question and reuses its run configuration", async ({
  page,
  project,
}) => {
  await openApp(page, project);
  await openWindow(page);
  await selectPackage(page, "packages/core");

  await scriptRow(page, "build").getByTestId("npm-script-run").click();
  await expect(page.getByTestId("trust-dialog")).toBeVisible();
  await page.getByTestId("trust-confirm").click();
  await expect(page.getByTestId("run-tab")).toHaveCount(1);
  await expect(lastRunCommand(page)).toContainText("build");
  await expect(page.getByTestId("run-tab").first()).toContainText("@mono/core: build");
  // A workspace script has no detected configuration: one was stored.
  const built = () =>
    storedConfigs(project).filter((c) => c.kind.script === "build" && c.cwd === "packages/core");
  expect(built()).toHaveLength(1);

  // The same script again reuses it: a second run, still one configuration.
  await openWindow(page);
  await scriptRow(page, "build").getByTestId("npm-script-run").click();
  await expect(page.getByTestId("run-tab")).toHaveCount(2);
  expect(built()).toHaveLength(1);

  // A script of the root package uses the detected configuration: nothing is stored for it.
  await openWindow(page);
  await selectPackage(page, "");
  await scriptRow(page, "test").getByTestId("npm-script-run").click();
  await expect(page.getByTestId("run-tab")).toHaveCount(3);
  expect(storedConfigs(project).filter((c) => (c.cwd ?? "") === "")).toHaveLength(0);
});

test("the outdated check runs only on request, asks for trust, and badges the packages", async ({
  page,
  project,
}) => {
  test.skip(
    process.env.FERRULE_E2E_REAL_RUNS === "1",
    "the check needs the fake bun on the backend's PATH (not there with real runs)",
  );
  await openApp(page, project);
  await openWindow(page);
  await selectPackage(page, "packages/app");
  // Nothing asked the registry yet.
  await expect(win(page).getByTestId("npm-outdated-badge")).toHaveCount(0);

  await win(page).getByTestId("npm-check").click();
  await expect(page.getByTestId("trust-dialog")).toBeVisible();
  await expect(page.getByTestId("trust-command")).toContainText("bun outdated");
  await page.getByTestId("trust-confirm").click();

  await expect(win(page).getByTestId("npm-outdated-badge")).toHaveCount(2);
  await expect(depRow(page, "typescript").getByTestId("npm-outdated-badge")).toHaveText(
    "latest 5.6.2",
  );
  await expect(depRow(page, "react").getByTestId("npm-outdated-badge")).toHaveText("latest 19.0.0");
  await expect(win(page).getByTestId("npm-status")).toContainText("2 package(s)");
  // A package that is not in the report has no badge.
  await expect(depRow(page, "vitest").getByTestId("npm-outdated-badge")).toHaveCount(0);
});

test("add, update and remove start the manager's command; the list follows package.json", async ({
  page,
  project,
}) => {
  await openApp(page, project);
  await backend("trust_project", {});
  await openWindow(page);
  await selectPackage(page, "packages/app");

  // Add to devDependencies.
  await win(page).getByTestId("npm-add-input").fill("left-pad");
  await win(page).getByTestId("npm-add-kind").selectOption("dev");
  await win(page).getByTestId("npm-add").click();
  await expect(page.getByTestId("run-tab")).toHaveCount(1);
  await expect(lastRunCommand(page)).toContainText("add --dev left-pad");
  managerRuns(project, "packages/app", "add", "--dev", "left-pad");

  await openWindow(page);
  await expect(depRow(page, "left-pad")).toBeVisible();
  await expect(depRow(page, "left-pad").getByTestId("npm-declared")).toHaveText("^1.0.0");

  // Update one package.
  await depRow(page, "react").getByTestId("npm-dep-update").click();
  await expect(page.getByTestId("run-tab")).toHaveCount(2);
  await expect(lastRunCommand(page)).toContainText("update react");

  // Remove it again.
  await openWindow(page);
  await depRow(page, "left-pad").getByTestId("npm-dep-remove").click();
  await expect(page.getByTestId("run-tab")).toHaveCount(3);
  await expect(lastRunCommand(page)).toContainText("remove left-pad");
  managerRuns(project, "packages/app", "remove", "left-pad");
  await openWindow(page);
  await expect(depRow(page, "left-pad")).toHaveCount(0);

  // A change on disk reaches the open window without asking.
  managerRuns(project, "packages/app", "add", "zod");
  await expect(depRow(page, "zod")).toBeVisible();
});

test("the window works with the keyboard", async ({ page, project }) => {
  await openApp(page, project);
  await backend("trust_project", {});
  await openWindow(page);

  // Arrow keys in the package list switch the package.
  await win(page).getByTestId("npm-packages").focus();
  await page.keyboard.press("ArrowDown");
  await expect(packageRow(page, "packages/app")).toHaveAttribute("aria-selected", "true");
  await expect(win(page)).toContainText("Dependencies of @mono/app");

  // Delete removes the selected dependency (the first row is a section header).
  await win(page).getByTestId("npm-deps").focus();
  await page.keyboard.press("ArrowDown");
  await expect(depRow(page, "@mono/core")).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("Delete");
  await expect(page.getByTestId("run-tab")).toHaveCount(1);
  await expect(lastRunCommand(page)).toContainText("remove @mono/core");

  // Enter runs the selected script: the second one, after one arrow key.
  await openWindow(page);
  await win(page).getByTestId("npm-scripts").focus();
  await page.keyboard.press("ArrowDown");
  await expect(scriptRow(page, "dev")).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("run-tab")).toHaveCount(2);
  await expect(lastRunCommand(page)).toContainText("run dev");

  // Escape hides the window.
  await openWindow(page);
  await win(page).getByTestId("npm-deps").focus();
  await page.keyboard.press("Escape");
  await expect(win(page)).toBeHidden();
});

test("package.json shows a run icon per script, follows unsaved edits, and a click runs the script", async ({
  page,
  project,
}) => {
  await openApp(page, project);
  await backend("trust_project", {});
  await openFile(page, "packages/core/package.json");
  // Editors of other tabs stay in the page, hidden: look at the visible one only.
  const icons = page.locator(".editor-host:not([hidden])").getByTestId("package-script-marker");
  await expect(icons).toHaveCount(2);
  await expect(icons.nth(0)).toHaveAttribute("data-name", "build");
  await expect(icons.nth(0)).toHaveAttribute("data-line", "4");
  await expect(icons.nth(1)).toHaveAttribute("data-name", "test");
  await expect(icons.nth(1)).toHaveAttribute("data-line", "5");

  // A new first line moves the scripts down, before anything is saved.
  await editor(page).click();
  await page.keyboard.press(isMac ? "Meta+ArrowUp" : "Control+Home");
  await page.keyboard.press("Enter");
  await expect(icons.nth(0)).toHaveAttribute("data-line", "5");
  await expect(icons.nth(1)).toHaveAttribute("data-line", "6");

  // A click runs that script of that package (a run configuration is stored for it).
  await icons.nth(1).click();
  await expect(page.getByTestId("run-tab")).toHaveCount(1);
  await expect(page.getByTestId("run-tab").first()).toContainText("@mono/core: test");
  await expect(lastRunCommand(page)).toContainText("test");
  expect(
    storedConfigs(project).filter((c) => c.kind.script === "test" && c.cwd === "packages/core"),
  ).toHaveLength(1);

  // The root package.json has its own icons, on its own lines.
  await openFile(page, "package.json");
  await expect(icons).toHaveCount(2);
  await expect(icons.nth(0)).toHaveAttribute("data-name", "build");
  await expect(icons.nth(0)).toHaveAttribute("data-line", "6");
  await expect(icons.nth(1)).toHaveAttribute("data-line", "7");
});
