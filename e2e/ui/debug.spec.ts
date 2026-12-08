// Debug keys and the execution line (M5b-8), against the scripted debugger
// of the test backend (`--fake-debug`): the program stops at lines 1, 4 and
// 5 of `main.js` (zero-based 0, 3, 4) and then ends. No Node inspector is
// involved; the real debugger is covered by the core tests.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

import type { Page } from "@playwright/test";

import { repoRoot } from "../paths";
import { activeTab, backend, expect, isMac, openApp, openFile, test } from "./harness";

const keys = {
  debug: isMac ? "Control+d" : "Shift+F9",
  resume: isMac ? "Meta+Alt+r" : "F9",
  stepOver: "F8",
  stepInto: "F7",
  stepOut: "Shift+F8",
  stop: isMac ? "Meta+F2" : "Control+F2",
  toggleBreakpoint: isMac ? "Meta+F8" : "Control+F8",
  toggleDebug: isMac ? "Meta+5" : "Alt+5",
  toggleRun: isMac ? "Meta+4" : "Alt+4",
};

const SCRIPT = [
  "const first = 1;",
  "const second = 2;",
  "const third = 3;",
  "const fourth = 4;",
  "console.log(first + second + fourth);",
  "",
].join("\n");

const real = process.env.FERRULE_E2E_REAL_RUNS === "1";
const REAL_PREFIX = "real ";

// The scripted debugger needs fake runs; the tests titled "real Vitest: ..." and "real Node: ..."
// need the real ones (real Node, real debugger, the repository's Vitest);
// the same goes for "real Node: ...".
// Playwright insists on a destructuring pattern as the first argument.
// eslint-disable-next-line no-empty-pattern
test.beforeEach(({}, info) => {
  const wantsReal = info.title.startsWith(REAL_PREFIX);
  test.skip(real && !wantsReal, "the scripted debugger needs fake runs");
  test.skip(!real && wantsReal, "needs FERRULE_E2E_REAL_RUNS=1 (real Node, debugger and Vitest)");
});

/** The text of the line the program is stopped on, or null when none is. */
async function stoppedOn(page: Page): Promise<string | null> {
  // `allInnerTexts` does not wait for the line to exist, which would hang
  // when it disappears between a count and a read.
  const lines = await page.getByTestId("execution-line").allInnerTexts();
  // Without the indentation: a script's body may be indented (REAL_SCRIPT).
  return lines[0]?.trim() ?? null;
}

async function startDebugging(page: Page, project: string): Promise<void> {
  fs.writeFileSync(path.join(project, "main.js"), SCRIPT);
  await openApp(page, project);
  await backend("trust_project", {});
  await openFile(page, "main.js");
  await page.keyboard.press(keys.debug);
  await expect(activeTab(page)).toHaveAttribute("data-path", "main.js");
}

test("Shift+F9 debugs the open file and shows the line the program stopped on", async ({
  page,
  project,
}) => {
  await startDebugging(page, project);
  await expect.poll(() => stoppedOn(page)).toBe("const first = 1;");
  await expect(page.getByTestId("run-tab")).toContainText("main.js");

  await page.keyboard.press(keys.stepOver);
  await expect.poll(() => stoppedOn(page)).toBe("const fourth = 4;");
  await page.keyboard.press(keys.stepInto);
  await expect.poll(() => stoppedOn(page)).toBe("console.log(first + second + fourth);");

  // The last step ends the program: no line is marked any more.
  await page.keyboard.press(keys.stepOut);
  await expect.poll(() => stoppedOn(page)).toBeNull();
});

test("Resume ends the scripted program; keys work with the Run tab focused", async ({
  page,
  project,
}) => {
  await startDebugging(page, project);
  await expect.poll(() => stoppedOn(page)).toBe("const first = 1;");

  // The Debug window opened at the stop; Alt+4 brings the Run window back, and
  // its output takes focus: debug keys still apply there.
  await page.keyboard.press(keys.toggleRun);
  await page.getByTestId("run-panel").click();
  await page.keyboard.press(keys.stepOver);
  await expect.poll(() => stoppedOn(page)).toBe("const fourth = 4;");
  await page.keyboard.press(keys.resume);
  await expect.poll(() => stoppedOn(page)).toBe("console.log(first + second + fourth);");
});

test("Stop ends a paused session and clears the line", async ({ page, project }) => {
  await startDebugging(page, project);
  await expect.poll(() => stoppedOn(page)).toBe("const first = 1;");
  await page.keyboard.press(keys.stop);
  await expect.poll(() => stoppedOn(page)).toBeNull();
  // The Run tab and its output stay.
  await expect(page.getByTestId("run-tab")).toContainText("main.js");

  // A step key with no session says so instead of doing nothing.
  await page.keyboard.press(keys.stepOver);
  await expect(page.getByTestId("status-notice")).toContainText("No debug session");
});

// ---- the breakpoint column (M5b-8, part 2) ----

interface Listed {
  id: number;
  path: string;
  line: number;
  enabled: boolean;
}

/** Rust's list: the single source of truth the gutter must match. */
async function listed(): Promise<Listed[]> {
  return (await backend("breakpoints", {})) as Listed[];
}

/** The gutter cell of a zero-based line (the first cell is CodeMirror's spacer). */
function cell(page: Page, line: number) {
  return page
    .locator(".editor-host:not([hidden]) .cm-breakpoint-gutter .cm-gutterElement")
    .nth(line + 1);
}

function markers(page: Page) {
  return page.locator(
    ".editor-host:not([hidden]) [data-testid=breakpoint-marker]:not(.breakpoint-spacer)",
  );
}

async function openScript(page: Page, project: string): Promise<void> {
  fs.writeFileSync(path.join(project, "main.js"), SCRIPT);
  await openApp(page, project);
  await backend("trust_project", {});
  await openFile(page, "main.js");
}

test("a gutter click and Ctrl+F8 toggle a breakpoint that Rust keeps", async ({
  page,
  project,
}) => {
  await openScript(page, project);

  await cell(page, 2).click();
  await expect(markers(page)).toHaveCount(1);
  await expect(markers(page).first()).toHaveAttribute("data-state", "unverified");
  await expect(markers(page).first()).toHaveAttribute("title", /No debug session/);
  expect((await listed()).map((b) => b.line)).toEqual([2]);

  // A second click removes it.
  await cell(page, 2).click();
  await expect(markers(page)).toHaveCount(0);
  expect(await listed()).toEqual([]);

  // Ctrl+F8 toggles on the caret's line (line 4 here).
  await page.locator(".editor-host:not([hidden]) .cm-content").click();
  await page.keyboard.press("ControlOrMeta+Home");
  for (let i = 0; i < 3; i++) await page.keyboard.press("ArrowDown");
  await page.keyboard.press(keys.toggleBreakpoint);
  await expect(markers(page)).toHaveCount(1);
  expect((await listed()).map((b) => b.line)).toEqual([3]);
  await page.keyboard.press(keys.toggleBreakpoint);
  await expect(markers(page)).toHaveCount(0);
});

test("the gutter never holds line numbers of its own: an edit moves the marker as Rust says", async ({
  page,
  project,
}) => {
  await openScript(page, project);
  await cell(page, 3).click();
  await expect(markers(page)).toHaveCount(1);

  // The marker carries no line number; where it is drawn is where Rust put it.
  await expect(markers(page).first()).not.toHaveAttribute("data-line", /.*/);

  // Insert two lines at the top: the breakpoint moves from line 4 to line 6.
  await page.locator(".editor-host:not([hidden]) .cm-content").click();
  await page.keyboard.press("ControlOrMeta+Home");
  // Inserted as one input event (like a paste): Enter has its own path in Rust.
  await page.keyboard.insertText("// a\n// b\n");
  await expect.poll(async () => (await listed()).map((b) => b.line)).toEqual([5]);

  // The marker is redrawn when the breakpoint event reaches the view, which
  // can be after Rust lists it: wait until it is drawn on the sixth line.
  await expect(markers(page)).toHaveCount(1);
  await expect
    .poll(
      async () => {
        const marker = await markers(page).first().boundingBox();
        const sixth = await page
          .locator(".editor-host:not([hidden]) .cm-line")
          .nth(5)
          .boundingBox();
        if (!marker || !sixth) return "the marker or the sixth line is not laid out";
        const middle = marker.y + marker.height / 2;
        return middle >= sixth.y && middle <= sixth.y + sixth.height
          ? "on the sixth line"
          : `marker middle ${String(middle)} is outside the sixth line ${String(sixth.y)}..${String(sixth.y + sixth.height)}`;
      },
      { message: "the breakpoint marker is drawn on the line Rust moved it to" },
    )
    .toBe("on the sixth line");
  await expect(markers(page)).toHaveCount(1);
});

test("the popup edits a condition, a log message and the enabled state", async ({
  page,
  project,
}) => {
  await openScript(page, project);
  await cell(page, 1).click({ button: "right" });
  const popup = page.getByTestId("breakpoint-popup");
  await expect(popup).toBeVisible();
  await expect(markers(page)).toHaveCount(1);

  await popup.getByTestId("breakpoint-condition").fill("first > 0");
  await popup.getByTestId("breakpoint-done").click();
  await expect(popup).toBeHidden();
  await expect(markers(page).first()).toHaveAttribute("data-kind", "conditional");
  await expect(markers(page).first()).toHaveAttribute("title", /Condition: first > 0/);
  expect(await listed()).toMatchObject([{ line: 1, condition: "first > 0" }]);

  // A log message replaces pausing: the marker becomes a log point.
  await cell(page, 1).click({ button: "right" });
  await popup.getByTestId("breakpoint-condition").fill("");
  await popup.getByTestId("breakpoint-log").fill("first is {first}");
  await popup.getByTestId("breakpoint-log").press("Enter");
  await expect(markers(page).first()).toHaveAttribute("data-kind", "log");
  expect(await listed()).toMatchObject([{ logMessage: "first is {first}" }]);

  // Disabled: kept, drawn as such.
  await cell(page, 1).click({ button: "right" });
  await popup.getByTestId("breakpoint-enabled").uncheck();
  await popup.getByTestId("breakpoint-done").click();
  await expect(markers(page).first()).toHaveAttribute("data-state", "disabled");
  expect(await listed()).toMatchObject([{ enabled: false }]);

  // Remove from the popup.
  await cell(page, 1).click({ button: "right" });
  await popup.getByTestId("breakpoint-remove").click();
  await expect(markers(page)).toHaveCount(0);
  expect(await listed()).toEqual([]);
});

test("a breakpoint is unverified without a session and verified once one runs", async ({
  page,
  project,
}) => {
  await openScript(page, project);
  await cell(page, 3).click();
  await expect(markers(page).first()).toHaveAttribute("data-state", "unverified");

  await page.keyboard.press(keys.debug);
  await expect.poll(() => stoppedOn(page)).toBe("const first = 1;");
  await expect(markers(page).first()).toHaveAttribute("data-state", "verified");

  // Stopping the session sets it back to unverified.
  await page.keyboard.press(keys.stop);
  await expect.poll(() => stoppedOn(page)).toBeNull();
  await expect(markers(page).first()).toHaveAttribute("data-state", "unverified");
});

// Debugging one test from the gutter (M5b-10), on a copy of
// fixtures/test-runners. By default the debugger is scripted and runs are
// in memory, so these tests check the gutter, the session start and the
// refusals. The "real Vitest" test starts the repository's Vitest under the
// real debugger (FERRULE_E2E_REAL_RUNS=1) and checks that breakpoints in the
// test file and in the code under test hit.
test.describe("debugging a test from the gutter", () => {
  test.use({ fixture: "test-runners" });

  function hasNode(): boolean {
    try {
      execFileSync("node", ["--version"]);
      return true;
    } catch {
      return false;
    }
  }

  /**
   * Makes the test tools findable: the repository's packages (linked) for
   * real runs, else package.json files with the `bin` entries and the
   * versions the command lines read.
   */
  function prepareTools(project: string, vitestVersion = "5.1.1"): void {
    test.skip(!hasNode(), "node is not on PATH");
    const modules = path.join(project, "node_modules");
    if (real) {
      const target = path.join(repoRoot, "node_modules");
      test.skip(
        !fs.existsSync(path.join(target, "vitest", "package.json")),
        "vitest is not installed in the repository (bun install)",
      );
      // The project copy may carry the fixture's own node_modules.
      fs.rmSync(modules, { recursive: true, force: true });
      fs.symlinkSync(target, modules, "junction");
      return;
    }
    for (const [name, bin, script, version] of [
      ["vitest", "vitest", "vitest.mjs", vitestVersion],
      ["@playwright/test", "playwright", "cli.js", "1.65.1"],
    ] as const) {
      const dir = path.join(modules, name);
      fs.rmSync(dir, { recursive: true, force: true });
      fs.mkdirSync(dir, { recursive: true });
      fs.writeFileSync(
        path.join(dir, "package.json"),
        JSON.stringify({ name, version, bin: { [bin]: script } }),
      );
      fs.writeFileSync(path.join(dir, script), "");
    }
  }

  /** The debug icon of the test block at a zero-based line of the open file. */
  function debugIcon(page: Page, line: number) {
    return page.locator(
      `.editor-host:not([hidden]) [data-testid="test-debug-marker"][data-line="${String(line)}"]`,
    );
  }

  async function openTestFile(page: Page, project: string, file: string): Promise<void> {
    await openApp(page, project);
    await backend("trust_project", {});
    await openFile(page, file);
  }

  test("the debug icon starts a debug session for that test", async ({ page, project }) => {
    prepareTools(project);
    await openTestFile(page, project, "src/math.test.ts");
    // `it("adds", ...)` is on line 6 (zero-based 5); `describe("math")` has an icon too.
    await expect(page.getByTestId("test-debug-marker")).not.toHaveCount(0);
    await debugIcon(page, 5).click();
    await expect(page.getByTestId("run-tab")).toContainText("adds");
    await expect(page.getByTestId("status-notice")).not.toContainText("Cannot run");
  });

  test("a Playwright test is refused with the reason and nothing starts", async ({
    page,
    project,
  }) => {
    prepareTools(project);
    await openTestFile(page, project, "e2e/math.spec.ts");
    await debugIcon(page, 3).click();
    await expect(page.getByTestId("status-notice")).toContainText(
      "Playwright tests cannot be debugged yet",
    );
    await expect(page.getByTestId("run-tab")).toHaveCount(0);
  });

  test("a Vitest older than 5 is refused with a message and nothing starts", async ({
    page,
    project,
  }) => {
    test.skip(real, "the installed Vitest is the repository's");
    prepareTools(project, "4.1.12");
    await openTestFile(page, project, "src/math.test.ts");
    await debugIcon(page, 5).click();
    await expect(page.getByTestId("status-notice")).toContainText("Vitest 5 or newer");
    await expect(page.getByTestId("status-notice")).toContainText("4.1.12");
    await expect(page.getByTestId("run-tab")).toHaveCount(0);
  });

  /** Resumes until the program stops on a line containing `text` (the first stop is the worker's start). */
  async function resumeUntil(page: Page, text: string): Promise<void> {
    await expect
      .poll(
        async () => {
          const line = await stoppedOn(page);
          if (line === null || line.includes(text)) return line;
          await page.keyboard.press(keys.resume);
          return null;
        },
        { timeout: 60_000 },
      )
      .toContain(text);
  }

  test("real Vitest: breakpoints in the test and in the code under test hit", async ({
    page,
    project,
  }) => {
    prepareTools(project);
    await openTestFile(page, project, "src/math.ts");
    // `return a + b;` of add(), zero-based line 1.
    await cell(page, 1).click();
    await openFile(page, "src/math.test.ts");
    // `expect(add(1, 2)).toBe(3);` in the body of "adds", zero-based line 6.
    await cell(page, 6).click();
    expect((await listed()).map((b) => `${b.path}:${String(b.line)}`).sort()).toEqual([
      "src/math.test.ts:6",
      "src/math.ts:1",
    ]);

    await debugIcon(page, 5).click();
    await expect(page.getByTestId("run-tab")).toContainText("adds");
    await resumeUntil(page, "expect(add(1, 2))");
    // Both breakpoints are verified once their scripts are loaded.
    await expect(markers(page).first()).toHaveAttribute("data-state", "verified");
    // Next stop: the code under test. Vite rewrites src/math.ts, so Node
    // reports a generated line (index 3); the stop is mapped back through
    // the source map to the real `return a + b;` (B-T24).
    await page.keyboard.press(keys.resume);
    await expect(activeTab(page)).toHaveAttribute("data-path", "src/math.ts");
    await expect(page.getByTestId("execution-line")).toHaveCount(1);
    await expect(page.getByTestId("execution-line")).toContainText("return a + b;");
    // The last stop: the test passes and the program ends.
    await page.keyboard.press(keys.resume);
    await expect(page.getByTestId("run-status")).toContainText("Exit code 0", {
      timeout: 60_000,
    });
  });
});

// ---- the Debug tool window (M5b-9) ----

const LIBRARY =
  Array.from({ length: 14 }, (_, i) => `// library line ${String(i + 1)}`).join("\n") + "\n";

function debugWindow(page: Page) {
  return page.getByTestId("debug-window");
}

async function pausedInWindow(page: Page, project: string): Promise<void> {
  fs.mkdirSync(path.join(project, "node_modules/lib"), { recursive: true });
  fs.writeFileSync(path.join(project, "node_modules/lib/index.js"), LIBRARY);
  await startDebugging(page, project);
  await expect(debugWindow(page)).toBeVisible();
  await expect(debugWindow(page).getByTestId("debug-status")).toHaveText("Paused");
}

test("Alt+5 toggles the Debug window; it opens at the first stop", async ({ page, project }) => {
  await pausedInWindow(page, project);
  // Visible but not focused: the first Alt+5 focuses it, the next hides it.
  await page.keyboard.press(keys.toggleDebug);
  await expect(debugWindow(page)).toBeVisible();
  await page.keyboard.press(keys.toggleDebug);
  await expect(debugWindow(page)).toBeHidden();
  await page.keyboard.press(keys.toggleDebug);
  await expect(debugWindow(page)).toBeVisible();
  // The toolbar shows the state, and Stop ends it.
  await expect(debugWindow(page).getByTestId("debug-resume")).toBeEnabled();
  await debugWindow(page).getByTestId("debug-stop").click();
  await expect(debugWindow(page).getByTestId("debug-status")).toHaveText("No session");
  await expect(debugWindow(page).getByTestId("debug-resume")).toBeDisabled();
});

test("the call stack dims library frames, and a click selects a frame and jumps", async ({
  page,
  project,
}) => {
  await pausedInWindow(page, project);
  const frames = debugWindow(page).getByTestId("debug-frame");
  await expect(frames).toHaveCount(3);
  await expect(frames.nth(0)).toContainText("main");
  await expect(frames.nth(0)).toContainText("main.js:1");
  await expect(frames.nth(1)).toContainText("node_modules/lib/index.js:11");
  await expect(frames.nth(0)).toHaveAttribute("data-library", "false");
  await expect(frames.nth(1)).toHaveAttribute("data-library", "true");
  await expect(frames.nth(2)).toHaveAttribute("data-library", "true");
  // Dimmed: visibly less opaque than the program's own frame.
  const opacity = (n: number) =>
    frames.nth(n).evaluate((e) => Number.parseFloat(getComputedStyle(e).opacity));
  expect(await opacity(0)).toBe(1);
  expect(await opacity(1)).toBeLessThan(1);

  // Clicking the library frame opens its file at that line and marks it.
  await frames.nth(1).click();
  await expect(activeTab(page)).toHaveAttribute("data-path", "node_modules/lib/index.js");
  await expect.poll(() => stoppedOn(page)).toBe("// library line 11");
  // A frame without a file (node:internal) selects without opening anything.
  await frames.nth(2).click();
  await expect(activeTab(page)).toHaveAttribute("data-path", "node_modules/lib/index.js");
  // Back to the first frame: its file and line.
  await frames.nth(0).click();
  await expect(activeTab(page)).toHaveAttribute("data-path", "main.js");
  await expect.poll(() => stoppedOn(page)).toBe("const first = 1;");
});

test("variables expand lazily, a hundred at a time", async ({ page, project }) => {
  await pausedInWindow(page, project);
  const vars = debugWindow(page).getByTestId("debug-variables");
  const row = (name: string) => vars.locator(`[data-testid=debug-variable][data-name="${name}"]`);

  // The innermost scope is open; the rest stay closed.
  await expect(row("Local")).toBeVisible();
  await expect(row("count")).toContainText("42");
  await expect(row("label")).toContainText('"hello"');
  await expect(row("Global")).toBeVisible();
  await expect(row("process")).toHaveCount(0);
  await row("Global").click();
  await expect(row("process")).toBeVisible();

  // Nothing below `obj` is read before it is opened.
  await expect(row("a")).toHaveCount(0);
  await row("obj").click();
  await expect(row("a")).toContainText("1");
  await expect(row("list")).toBeVisible();
  await row("list").click();
  await expect(row("2")).toContainText("20");
  await row("obj").click();
  await expect(row("a")).toHaveCount(0);

  // 250 elements arrive in pages of 100 with a button for the rest.
  await expect(row("99")).toHaveCount(0);
  await row("big").click();
  await expect(row("99")).toBeVisible();
  await expect(row("100")).toHaveCount(0);
  await expect(vars.getByTestId("debug-more")).toHaveText("Show more (150)");
  await vars.getByTestId("debug-more").click();
  await expect(row("199")).toBeVisible();
  await expect(vars.getByTestId("debug-more")).toHaveText("Show more (50)");
  await vars.getByTestId("debug-more").click();
  await expect(row("249")).toBeVisible();
  await expect(vars.getByTestId("debug-more")).toHaveCount(0);

  // A new stop starts over: closed again, and the window follows the frame.
  await page.keyboard.press("F8");
  await expect.poll(() => stoppedOn(page)).toBe("const fourth = 4;");
  await expect(row("count")).toContainText("42");
  await expect(row("99")).toHaveCount(0);
});

test("watches are added, shown with errors, kept across stops and removed", async ({
  page,
  project,
}) => {
  await pausedInWindow(page, project);
  const win = debugWindow(page);
  const input = win.getByTestId("debug-watch-input");
  await input.fill("42");
  await input.press("Enter");
  await expect(win.getByTestId("debug-watch")).toHaveCount(1);
  await expect(win.getByTestId("debug-watch").first()).toContainText("42");
  await input.fill("throw boom");
  await input.press("Enter");
  await expect(win.getByTestId("debug-watch")).toHaveCount(2);
  await expect(win.getByTestId("debug-watch-error")).toHaveText("boom");

  // The next stop brings the values again, evaluated by Rust.
  await page.keyboard.press("F8");
  await expect.poll(() => stoppedOn(page)).toBe("const fourth = 4;");
  await expect(win.getByTestId("debug-watch")).toHaveCount(2);
  await expect(win.getByTestId("debug-watch-error")).toHaveText("boom");

  await win.getByTestId("debug-watch-remove").first().click();
  await expect(win.getByTestId("debug-watch")).toHaveCount(1);
  await expect(win.getByTestId("debug-watch").first()).toContainText("throw boom");
});

test("the console evaluates and shows results and errors", async ({ page, project }) => {
  await pausedInWindow(page, project);
  const win = debugWindow(page);
  const input = win.getByTestId("debug-console-input");
  await input.fill("7");
  await input.press("Enter");
  const lines = win.getByTestId("debug-console-line");
  await expect(lines).toHaveText(["> 7", "7"]);
  await input.fill("throw nope");
  await input.press("Enter");
  await expect(lines).toHaveCount(4);
  await expect(lines.nth(3)).toHaveText("nope");
  await expect(lines.nth(3)).toHaveClass(/debug-error/);

  // Not paused (the scripted program ran to its end): it says so.
  await page.keyboard.press(keys.resume);
  await expect.poll(() => stoppedOn(page)).toBe("const fourth = 4;");
  await page.keyboard.press(keys.resume);
  await expect.poll(() => stoppedOn(page)).toBe("console.log(first + second + fourth);");
  await page.keyboard.press(keys.resume);
  await expect(win.getByTestId("debug-status")).toHaveText("No session");
  await input.fill("1");
  await input.press("Enter");
  await expect(lines.last()).toHaveText("The program is not paused.");
});

test("toolbar tooltips show the platform shortcuts", async ({ page, project }) => {
  await pausedInWindow(page, project);
  const win = debugWindow(page);
  await expect(win.getByTestId("debug-resume")).toHaveAttribute(
    "title",
    isMac ? "Resume Program (⌥⌘R)" : "Resume Program (F9)",
  );
  await expect(win.getByTestId("debug-stepOver")).toHaveAttribute("title", "Step Over (F8)");
  await expect(win.getByTestId("debug-stop")).toHaveAttribute(
    "title",
    isMac ? "Stop (⌘F2)" : "Stop (Ctrl+F2)",
  );
});

// ---- the real debugger on real Node (M5b-11, FERRULE_E2E_REAL_RUNS=1) ----

const REAL_SCRIPT = [
  "const count = 42;",
  'const label = "hello";',
  "function work(n) {",
  "  const doubled = n * 2;",
  "  return doubled;",
  "}",
  "const result = work(count);",
  "console.log(label, result);",
  "",
].join("\n");

/** Resumes until the program stops on a line containing `text` (the first stop is the start of the script). */
async function resumeUntilLine(page: Page, text: string): Promise<void> {
  await expect
    .poll(
      async () => {
        const line = await stoppedOn(page);
        if (line === null || line.includes(text)) return line;
        await page.keyboard.press(keys.resume);
        return null;
      },
      { timeout: 60_000 },
    )
    .toContain(text);
}

/** What the debuggee's command line carries: node started with the inspector on loopback. */
const INSPECTOR_FLAG = "--inspect-brk=127.0.0.1:";

/** All processes as `pid command line` lines. */
function allProcesses(): string[] {
  try {
    if (process.platform === "win32") {
      const query =
        'Get-CimInstance Win32_Process | ForEach-Object { "$($_.ProcessId) $($_.CommandLine)" }';
      return execFileSync("powershell", ["-NoProfile", "-Command", query], { encoding: "utf8" })
        .split("\n")
        .map((line) => line.trim())
        .filter((line) => line !== "");
    }
    return execFileSync("ps", ["-eo", "pid,args"], { encoding: "utf8" })
      .split("\n")
      .filter((line) => line.trim() !== "" && !line.includes("ps -eo"));
  } catch (error: unknown) {
    throw new Error(`could not list processes: ${String(error)}`, { cause: error });
  }
}

/** The working directory of a process, where the OS lets us read it (Linux only). */
function cwdOf(line: string): string | null {
  const pid = /^\s*(\d+)\s/.exec(line)?.[1];
  if (pid === undefined || process.platform !== "linux") return null;
  try {
    return fs.readlinkSync(`/proc/${pid}/cwd`);
  } catch {
    return null; // the process ended meanwhile
  }
}

/**
 * The processes (`pid command line`) of the project: those whose command line
 * mentions `dir`, and the debuggee. The debuggee runs `node --inspect-brk=...
 * main.js` with a relative script, so its command line never mentions `dir`;
 * it is found by the inspector flag and, where the OS shows it (Linux), by a
 * working directory inside `dir`. On macOS and Windows the flag alone decides,
 * which is safe here because the spec runs one project at a time.
 */
function processesIn(dir: string): string[] {
  const real = fs.realpathSync(dir);
  return allProcesses().filter((line) => {
    if (line.includes(dir) || line.includes(real)) return true;
    if (!line.includes(INSPECTOR_FLAG)) return false;
    const cwd = cwdOf(line);
    return cwd === null || cwd === real || cwd.startsWith(real + path.sep);
  });
}

/** The debuggee among the project's processes. */
function debuggeesIn(dir: string): string[] {
  return processesIn(dir).filter((line) => line.includes(INSPECTOR_FLAG));
}

/** Waits until no process of the project is left, the debuggee included. */
async function expectNoProcessesIn(dir: string): Promise<void> {
  await expect.poll(() => processesIn(dir), { timeout: 15_000 }).toEqual([]);
}

async function pausedAtBreakpoint(page: Page, project: string): Promise<void> {
  test.skip(!hasRealNode(), "node is not on PATH");
  fs.writeFileSync(path.join(project, "main.js"), REAL_SCRIPT);
  await openApp(page, project);
  await backend("trust_project", {});
  await openFile(page, "main.js");
  // `const doubled = n * 2;`, zero-based line 3.
  await cell(page, 3).click();
  await page.keyboard.press(keys.debug);
  await resumeUntilLine(page, "const doubled = n * 2;");
  await expect(debugWindow(page).getByTestId("debug-status")).toHaveText("Paused");
}

function hasRealNode(): boolean {
  try {
    execFileSync("node", ["--version"]);
    return true;
  } catch {
    return false;
  }
}

test("real Node: a breakpoint hits, variables show values, Stop leaves no process", async ({
  page,
  project,
}) => {
  await pausedAtBreakpoint(page, project);
  const vars = debugWindow(page).getByTestId("debug-variables");
  const row = (name: string) => vars.locator(`[data-testid=debug-variable][data-name="${name}"]`);
  // The breakpoint is verified and the frame's argument is read from the real program.
  await expect(markers(page).first()).toHaveAttribute("data-state", "verified");
  await expect(row("n")).toContainText("42");
  // The debuggee exists while paused: the inspector is on 127.0.0.1 only.
  // The same matcher that must find nothing after Stop finds it here, so an
  // empty answer later cannot come from a matcher that never sees the debuggee.
  expect(debuggeesIn(project).length).toBeGreaterThan(0);

  await page.keyboard.press(keys.stepOver);
  await expect.poll(() => stoppedOn(page)).toBe("return doubled;");
  await expect(row("doubled")).toContainText("84");

  await page.keyboard.press(keys.stop);
  await expect.poll(() => stoppedOn(page)).toBeNull();
  await expect(debugWindow(page).getByTestId("debug-status")).toHaveText("No session");
  await expectNoProcessesIn(project);
});

test("real Node: Resume runs the program to its end and prints its output", async ({
  page,
  project,
}) => {
  await pausedAtBreakpoint(page, project);
  await page.keyboard.press(keys.resume);
  await expect(page.getByTestId("run-status")).toContainText("Exit code 0", { timeout: 60_000 });
  await expect(page.getByTestId("run-panel")).toContainText("hello 84");
  await expect.poll(() => stoppedOn(page)).toBeNull();
  await expectNoProcessesIn(project);
});

test("real Node: close_project ends a paused session and leaves no process", async ({
  page,
  project,
}) => {
  await pausedAtBreakpoint(page, project);
  const report = (await backend("close_project", {})) as { stillRunning: string[] };
  expect(report.stillRunning).toEqual([]);
  await expectNoProcessesIn(project);
});
