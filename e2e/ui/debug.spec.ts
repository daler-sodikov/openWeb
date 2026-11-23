// Debug keys and the execution line (M5b-8), against the scripted debugger
// of the test backend (`--fake-debug`): the program stops at lines 1, 4 and
// 5 of `main.js` (zero-based 0, 3, 4) and then ends. No Node inspector is
// involved; the real debugger is covered by the core tests.
import fs from "node:fs";
import path from "node:path";

import type { Page } from "@playwright/test";

import { activeTab, backend, expect, isMac, openApp, openFile, test } from "./harness";

const keys = {
  debug: isMac ? "Control+d" : "Shift+F9",
  resume: isMac ? "Meta+Alt+r" : "F9",
  stepOver: "F8",
  stepInto: "F7",
  stepOut: "Shift+F8",
  stop: isMac ? "Meta+F2" : "Control+F2",
  toggleBreakpoint: isMac ? "Meta+F8" : "Control+F8",
};

const SCRIPT = [
  "const first = 1;",
  "const second = 2;",
  "const third = 3;",
  "const fourth = 4;",
  "console.log(first + second + fourth);",
  "",
].join("\n");

test.skip(process.env.FERRULE_E2E_REAL_RUNS === "1", "the scripted debugger needs fake runs");

/** The text of the line the program is stopped on, or null when none is. */
async function stoppedOn(page: Page): Promise<string | null> {
  // `allInnerTexts` does not wait for the line to exist, which would hang
  // when it disappears between a count and a read.
  const lines = await page.getByTestId("execution-line").allInnerTexts();
  return lines[0] ?? null;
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

  // Focus the Run window's output: debug keys still apply there.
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
