// Islands shell and resizable workspace (M6-3): drag handles, limits,
// double-click reset, collapse and restore, persistence, keyboard resizing,
// the terminal following the drag, narrow and very wide windows.
import fs from "node:fs";
import path from "node:path";

import type { Locator, Page } from "@playwright/test";

import { backend, expect, isMac, keys, openApp, openFile, test, treeRow } from "./harness";

const fake = process.env.FERRULE_E2E_FAKE_TERMINAL === "1";
const TERMINAL = "Alt+F12";

interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}

async function box(locator: Locator): Promise<Rect> {
  const b = await locator.boundingBox();
  if (!b) throw new Error("element is not visible");
  return b;
}

const width = async (page: Page, testId: string): Promise<number> =>
  (await box(page.getByTestId(testId))).width;
const height = async (page: Page, testId: string): Promise<number> =>
  (await box(page.getByTestId(testId))).height;

/** Drags a handle by (dx, dy) pixels with real pointer events (stay inside the window). */
async function drag(page: Page, handle: Locator, dx: number, dy = 0): Promise<void> {
  const b = await box(handle);
  const x = b.x + b.width / 2;
  const y = b.y + b.height / 2;
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x + dx, y + dy, { steps: 10 });
  await page.mouse.up();
}

/** Drags a column handle to the window x position `target`. */
async function dragToX(page: Page, handle: Locator, target: number): Promise<void> {
  const b = await box(handle);
  await drag(page, handle, target - (b.x + b.width / 2));
}

const splitter = (page: Page, side: "left" | "right" | "bottom" | "groups") =>
  page.getByTestId(`splitter-${side}`);

async function openProblems(page: Page): Promise<void> {
  await page.keyboard.press(keys.problems);
  await expect(page.getByTestId("region-bottom")).toHaveAttribute("data-open", "true");
}

test("every handle is at least 6px wide and shows hover and drag states", async ({
  page,
  project,
}) => {
  await openApp(page, project);
  const handle = splitter(page, "left");
  expect((await box(handle)).width).toBeGreaterThanOrEqual(6);
  await expect(handle).toHaveCSS("cursor", "col-resize");
  await openProblems(page);
  const bottom = splitter(page, "bottom");
  expect((await box(bottom)).height).toBeGreaterThanOrEqual(6);
  await expect(bottom).toHaveCSS("cursor", "row-resize");

  const b = await box(handle);
  await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
  await expect
    .poll(() => handle.evaluate((el) => getComputedStyle(el, "::after").backgroundColor))
    .not.toBe("rgba(0, 0, 0, 0)");
  await page.mouse.down();
  await expect(handle).toHaveClass(/dragging/);
  await page.mouse.up();
  await expect(handle).not.toHaveClass(/dragging/);
});

test("the project handle resizes the tree, stops at its limits and resets on double click", async ({
  page,
  project,
}) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openApp(page, project);
  const handle = splitter(page, "left");
  await expect.poll(() => width(page, "region-left")).toBe(260);

  await drag(page, handle, 100);
  await expect.poll(() => width(page, "region-left")).toBe(360);

  // Minimum.
  await dragToX(page, handle, 60);
  await expect.poll(() => width(page, "region-left")).toBe(140);
  await expect(handle).toHaveAttribute("aria-valuenow", "140");

  // Maximum, and the editor keeps its minimum width.
  await dragToX(page, handle, 1100);
  await expect.poll(() => width(page, "region-left")).toBe(640);
  expect(await width(page, "island-editor")).toBeGreaterThanOrEqual(240);

  await handle.dblclick();
  await expect.poll(() => width(page, "region-left")).toBe(260);
});

test("the bottom handle resizes the bottom tool window with limits and reset", async ({
  page,
  project,
}) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openApp(page, project);
  await openProblems(page);
  await expect.poll(() => height(page, "region-bottom")).toBe(240);
  const handle = splitter(page, "bottom");

  await drag(page, handle, 0, -100);
  await expect.poll(() => height(page, "region-bottom")).toBe(340);
  await drag(page, handle, 0, 300);
  await expect.poll(() => height(page, "region-bottom")).toBe(80);
  const b = await box(handle);
  await drag(page, handle, 0, 5 - b.y);
  // The editor keeps at least its minimum height.
  await expect.poll(() => height(page, "island-editor")).toBeGreaterThanOrEqual(118);
  await handle.dblclick();
  await expect.poll(() => height(page, "region-bottom")).toBe(240);
});

test("a right tool window gets its own handle with limits and reset", async ({ page, project }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openApp(page, project);
  await expect(splitter(page, "right")).toBeHidden();
  // The registry is generic: any window can dock on the right (Debug will).
  await page.evaluate(async () => {
    const url = "/src/layout/index.ts";
    const layout = (await import(/* @vite-ignore */ url)) as {
      currentLayout(): { register(spec: unknown): void } | null;
    };
    const element = document.createElement("section");
    element.dataset.testid = "demo-window";
    element.textContent = "Demo window";
    layout.currentLayout()?.register({
      id: "demo",
      title: "Demo",
      side: "right",
      stripe: "left",
      element,
      glyph: "D",
    });
  });
  const handle = splitter(page, "right");
  await expect(handle).toBeVisible();
  await expect.poll(() => width(page, "region-right")).toBe(300);
  await drag(page, handle, -100);
  await expect.poll(() => width(page, "region-right")).toBe(400);
  await dragToX(page, handle, 1270);
  await expect.poll(() => width(page, "region-right")).toBe(160);
  await dragToX(page, handle, 10);
  await expect.poll(() => width(page, "region-right")).toBeLessThanOrEqual(720);
  expect(await width(page, "island-editor")).toBeGreaterThanOrEqual(240);
  await handle.dblclick();
  await expect.poll(() => width(page, "region-right")).toBe(300);
  await page.getByTestId("stripe-demo").click();
  await expect(page.getByTestId("demo-window")).toBeHidden();
  await expect(handle).toBeHidden();
});

test("split editor groups have a handle with limits and reset", async ({ page, project }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openApp(page, project);
  await openFile(page, "src/App.tsx");
  await expect(splitter(page, "groups")).toHaveCount(0);
  await page.getByTestId("split-right").click();
  const handle = splitter(page, "groups");
  await expect(handle).toBeVisible();

  const groups = page.getByTestId("editor-group");
  const first = async () => (await box(groups.nth(0))).width;
  const second = async () => (await box(groups.nth(1))).width;
  const start = await first();
  expect(Math.abs(start - (await second()))).toBeLessThanOrEqual(2);

  await drag(page, handle, 120);
  await expect.poll(first).toBeGreaterThan(start + 100);
  await dragToX(page, handle, 330);
  await expect.poll(first).toBeGreaterThanOrEqual(160);
  await expect.poll(first).toBeLessThan(start - 100);
  await dragToX(page, handle, 1270);
  await expect.poll(second).toBeGreaterThanOrEqual(160);

  await handle.dblclick();
  await expect
    .poll(async () => Math.abs((await first()) - (await second())))
    .toBeLessThanOrEqual(2);
});

test("the stripe icon and Alt+1 collapse and restore the tree, remembering its size", async ({
  page,
  project,
}) => {
  await openApp(page, project);
  const button = page.getByTestId("stripe-project");
  const shortcut = isMac ? "Meta+1" : "Alt+1";
  await drag(page, splitter(page, "left"), 60);
  await expect.poll(() => width(page, "region-left")).toBe(320);
  await expect(button).toHaveAttribute("aria-pressed", "true");

  await button.click();
  await expect(button).toHaveAttribute("aria-pressed", "false");
  await expect(page.getByTestId("project-tree")).toBeHidden();
  await expect(splitter(page, "left")).toBeHidden();
  await expect.poll(() => width(page, "region-left")).toBe(0);

  await button.click();
  await expect(page.getByTestId("project-tree")).toBeVisible();
  await expect.poll(() => width(page, "region-left")).toBe(320);

  await page.keyboard.press(shortcut);
  await expect(button).toHaveAttribute("aria-pressed", "false");
  await page.keyboard.press(shortcut);
  await expect.poll(() => width(page, "region-left")).toBe(320);
});

test("stripe icons open and collapse the bottom tool windows", async ({ page, project }) => {
  await openApp(page, project);
  const problems = page.getByTestId("stripe-problems");
  await expect(problems).toHaveAttribute("aria-pressed", "false");
  await problems.click();
  await expect(problems).toHaveAttribute("aria-pressed", "true");
  await expect(page.getByTestId("region-bottom")).toHaveAttribute("data-open", "true");
  await problems.click();
  await expect(page.getByTestId("region-bottom")).toHaveAttribute("data-open", "false");
  await expect.poll(() => height(page, "region-bottom")).toBe(0);
});

test("sizes and the collapsed state survive a reload", async ({ page, project }) => {
  await openApp(page, project);
  await drag(page, splitter(page, "left"), 80);
  await expect.poll(() => width(page, "region-left")).toBe(340);
  await openProblems(page);
  await drag(page, splitter(page, "bottom"), 0, -60);
  await expect.poll(() => height(page, "region-bottom")).toBe(300);

  await openApp(page, project);
  await expect.poll(() => width(page, "region-left")).toBe(340);
  await openProblems(page);
  await expect.poll(() => height(page, "region-bottom")).toBe(300);

  await page.getByTestId("stripe-project").click();
  await expect.poll(() => width(page, "region-left")).toBe(0);
  await openApp(page, project);
  await expect(page.getByTestId("stripe-project")).toHaveAttribute("aria-pressed", "false");
  await expect.poll(() => width(page, "region-left")).toBe(0);
});

test("handles resize with the keyboard", async ({ page, project }) => {
  await openApp(page, project);
  const handle = splitter(page, "left");
  await handle.focus();
  await page.keyboard.press("ArrowRight");
  await expect.poll(() => width(page, "region-left")).toBe(272);
  await page.keyboard.press("Shift+ArrowRight");
  await expect.poll(() => width(page, "region-left")).toBe(320);
  await page.keyboard.press("ArrowLeft");
  await expect.poll(() => width(page, "region-left")).toBe(308);
  await page.keyboard.press("Home");
  await expect.poll(() => width(page, "region-left")).toBe(140);
  await page.keyboard.press("End");
  await expect.poll(() => width(page, "region-left")).toBeGreaterThan(400);

  await openProblems(page);
  const bottom = splitter(page, "bottom");
  await bottom.focus();
  const before = await height(page, "region-bottom");
  await page.keyboard.press("ArrowUp");
  await expect.poll(() => height(page, "region-bottom")).toBe(before + 12);
  await page.keyboard.press("ArrowDown");
  await expect.poll(() => height(page, "region-bottom")).toBe(before);
  await expect(bottom).toHaveAttribute("role", "separator");
  await expect(bottom).toHaveAttribute("aria-orientation", "horizontal");
});

test("dragging keeps the editor scroll position", async ({ page, project }) => {
  const lines = Array.from(
    { length: 400 },
    (_, i) => `export const value${String(i)} = ${String(i)};`,
  );
  fs.writeFileSync(path.join(project, "long.ts"), `${lines.join("\n")}\n`);
  await openApp(page, project);
  await treeRow(page, "long.ts").click();
  const scroller = page.locator(".editor-host:not([hidden]) .cm-scroller");
  await expect(scroller).toBeVisible();
  await scroller.evaluate((el) => {
    el.scrollTop = 1500;
  });
  await expect.poll(() => scroller.evaluate((el) => el.scrollTop)).toBe(1500);

  await drag(page, splitter(page, "left"), 120);
  await openProblems(page);
  await drag(page, splitter(page, "bottom"), 0, -80);
  await expect.poll(() => scroller.evaluate((el) => el.scrollTop)).toBe(1500);
});

test("the terminal follows the drag and keeps its output", async ({ page, project }) => {
  test.skip(fake, "the in-memory terminal does not report the new size back");
  await page.setViewportSize({ width: 1280, height: 800 });
  await openApp(page, project);
  const reason = ((await backend("terminals", {})) as { unavailable: string | null }).unavailable;
  if (reason && !process.env.CI) test.skip(true, reason);
  expect(reason).toBeNull();
  await page.keyboard.press(TERMINAL);
  const view = page.locator('[data-testid="terminal-view"]:not([hidden])');
  await expect(view).toBeVisible();
  await expect
    .poll(() => view.locator('[data-testid="terminal-row"]').allTextContents())
    .not.toEqual([]);
  await page.keyboard.type("echo keep-this-output");
  await page.keyboard.press("Enter");
  await expect(view).toContainText("keep-this-output");

  const cols = async () => Number(await view.getAttribute("data-cols"));
  const before = await cols();
  await drag(page, splitter(page, "left"), 200);
  await expect.poll(cols).toBeLessThan(before);
  await expect(view).toContainText("keep-this-output");

  const rows = async () => Number(await view.getAttribute("data-rows"));
  const rowsBefore = await rows();
  await drag(page, splitter(page, "bottom"), 0, -120);
  await expect.poll(rows).toBeGreaterThan(rowsBefore);
  await expect(view).toContainText("keep-this-output");
});

test("a narrow window keeps every panel usable", async ({ page, project }) => {
  await page.setViewportSize({ width: 700, height: 420 });
  await openApp(page, project);
  await openProblems(page);
  expect(await width(page, "island-editor")).toBeGreaterThanOrEqual(240);
  expect(await height(page, "island-editor")).toBeGreaterThanOrEqual(118);
  const overflow = await page.evaluate(() => ({
    x: document.documentElement.scrollWidth - document.documentElement.clientWidth,
    y: document.documentElement.scrollHeight - document.documentElement.clientHeight,
  }));
  expect(overflow).toEqual({ x: 0, y: 0 });
  // The tree handle cannot push the editor below its minimum either.
  await drag(page, splitter(page, "left"), 300);
  expect(await width(page, "island-editor")).toBeGreaterThanOrEqual(240);
});

test("a very wide window gives the extra space to the editor", async ({ page, project }) => {
  await page.setViewportSize({ width: 3000, height: 900 });
  await openApp(page, project);
  await expect.poll(() => width(page, "region-left")).toBe(260);
  expect(await width(page, "island-editor")).toBeGreaterThan(2500);
  await drag(page, splitter(page, "left"), 1000);
  await expect.poll(() => width(page, "region-left")).toBe(640);
  expect(await width(page, "island-editor")).toBeGreaterThan(2000);
});

test("nothing is clipped at the left window edge", async ({ page, project }) => {
  await openApp(page, project);
  // The page must not be scrollable sideways, not even by script or focus.
  const scrolled = await page.evaluate(() => {
    for (const el of [document.documentElement, document.body]) el.scrollLeft = 8;
    return [document.documentElement.scrollLeft, document.body.scrollLeft];
  });
  expect(scrolled).toEqual([0, 0]);
  for (const id of ["app-name", "stripe-project", "region-left"]) {
    expect((await box(page.getByTestId(id))).x).toBeGreaterThanOrEqual(0);
  }
  // No text element of the toolbar, stripe or tree panel starts left of the window.
  const cut = await page.evaluate(() => {
    const out: string[] = [];
    for (const el of document.querySelectorAll<HTMLElement>(".toolbar *, .stripe *, .sidebar *")) {
      if (![...el.childNodes].some((n) => n.nodeType === Node.TEXT_NODE)) continue;
      const r = el.getBoundingClientRect();
      if (r.width > 0 && r.left < 0) out.push(el.className);
    }
    return out;
  });
  expect(cut).toEqual([]);
});
