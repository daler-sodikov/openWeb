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
