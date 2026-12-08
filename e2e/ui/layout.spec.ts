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

/**
 * The handle's box once it has stopped moving. Right after the app opens the
 * layout can still shift by a few pixels (panels open, fonts load), and a
 * press at the old position then misses the handle.
 */
async function settledBox(handle: Locator): Promise<Rect> {
  let last = await box(handle);
  let same = 0;
  await expect
    .poll(
      async () => {
        const now = await box(handle);
        same = now.x === last.x && now.y === last.y && now.width === last.width ? same + 1 : 0;
        last = now;
        return same;
      },
      { intervals: [50], timeout: 5000 },
    )
    .toBeGreaterThanOrEqual(3);
  return last;
}

/**
 * Waits for the editor's first measurement. Until then it assumes 14px lines,
 * and a view scrolled that early moves when the real height arrives, to keep
 * the same line on top (seen on macOS CI: 1500 became 2094). The gutter is
 * sized from the heights the editor knows, so it tells when they are real.
 */
async function editorMeasured(host: Locator): Promise<void> {
  await expect
    .poll(() =>
      host.evaluate((el) => {
        const line = el.querySelector(".cm-line");
        // The first gutter element is an invisible spacer for the width.
        const number = el.querySelectorAll<HTMLElement>(".cm-lineNumbers .cm-gutterElement")[1];
        if (!line || !number) return false;
        const known = Number.parseFloat(number.style.height);
        return Math.abs(known - line.getBoundingClientRect().height) < 0.5;
      }),
    )
    .toBe(true);
}

/** Presses on the handle and checks the splitter took the press. */
async function press(page: Page, handle: Locator): Promise<Rect> {
  const b = await settledBox(handle);
  await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
  await page.mouse.down();
  await expect(handle, "the press must start a drag").toHaveClass(/dragging/);
  return b;
}

/** Drags a handle by (dx, dy) pixels with real pointer events (stay inside the window). */
async function drag(page: Page, handle: Locator, dx: number, dy = 0): Promise<void> {
  const b = await press(page, handle);
  const x = b.x + b.width / 2;
  const y = b.y + b.height / 2;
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

/** The registry is generic: any window can dock on the right (Debug will). */
async function registerDemoWindow(page: Page): Promise<void> {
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
}

/** Presses the mouse on a handle, moves it by (dx, 0) and leaves the button down. */
async function dragAndHold(page: Page, handle: Locator, dx: number): Promise<void> {
  const b = await press(page, handle);
  const x = b.x + b.width / 2;
  const y = b.y + b.height / 2;
  await page.mouse.move(x + dx, y, { steps: 10 });
}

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
  await registerDemoWindow(page);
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

test("a key press before the layout is measured resizes from the real width", async ({
  page,
  project,
}) => {
  // Hold back the layout's measurement, as a late first frame does.
  await page.addInitScript(() => {
    window.ResizeObserver = class extends window.ResizeObserver {
      override observe(target: Element, options?: ResizeObserverOptions): void {
        if (!target.classList.contains("islands-middle")) super.observe(target, options);
      }
    };
  });
  await openApp(page, project);
  await splitter(page, "left").focus();
  await page.keyboard.press("ArrowRight");
  await expect.poll(() => width(page, "region-left")).toBe(272);
  const stored = await page.evaluate(() => localStorage.getItem("ferrule.layout.v1.main"));
  expect(stored).toContain(":272");
});

test("dragging keeps the editor scroll position", async ({ page, project }) => {
  const lines = Array.from(
    { length: 400 },
    (_, i) => `export const value${String(i)} = ${String(i)};`,
  );
  fs.writeFileSync(path.join(project, "long.ts"), `${lines.join("\n")}\n`);
  await openApp(page, project);
  await treeRow(page, "long.ts").click();
  const host = page.locator(".editor-host:not([hidden])");
  const scroller = host.locator(".cm-scroller");
  await expect(scroller).toBeVisible();
  await editorMeasured(host);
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
  // The sizes settle after the layout's resize observer ran (slower on the
  // macOS runners), like the poll of the bottom handle test above.
  await expect.poll(() => width(page, "island-editor")).toBeGreaterThanOrEqual(240);
  await expect.poll(() => height(page, "island-editor")).toBeGreaterThanOrEqual(118);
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
  // No text element of the top bar, stripe or tree panel starts left of the window.
  const cut = await page.evaluate(() => {
    const out: string[] = [];
    for (const el of document.querySelectorAll<HTMLElement>(".topbar *, .stripe *, .sidebar *")) {
      if (![...el.childNodes].some((n) => n.nodeType === Node.TEXT_NODE)) continue;
      const r = el.getBoundingClientRect();
      if (r.width > 0 && r.left < 0) out.push(el.className);
    }
    return out;
  });
  expect(cut).toEqual([]);
});

test("the right and the group handles resize with the keyboard and report their value", async ({
  page,
  project,
}) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openApp(page, project);
  await registerDemoWindow(page);
  const right = splitter(page, "right");
  await right.focus();
  await expect.poll(() => width(page, "region-right")).toBe(300);
  // The panel is after the handle: Left moves the handle left and grows it.
  await page.keyboard.press("ArrowLeft");
  await expect.poll(() => width(page, "region-right")).toBe(312);
  await expect(right).toHaveAttribute("aria-valuenow", "312");
  await page.keyboard.press("Shift+ArrowLeft");
  await expect.poll(() => width(page, "region-right")).toBe(360);
  await page.keyboard.press("ArrowRight");
  await expect.poll(() => width(page, "region-right")).toBe(348);
  await page.keyboard.press("Home");
  await expect.poll(() => width(page, "region-right")).toBe(160);
  await expect(right).toHaveAttribute("aria-valuenow", "160");
  await page.keyboard.press("End");
  await expect
    .poll(async () => Number(await right.getAttribute("aria-valuenow")))
    .toBeGreaterThan(400);

  // The right panel is at its maximum, which leaves the editor only its
  // minimum width (240), narrower than two groups (160 each): give the width
  // back before splitting, or the first group cannot grow.
  await right.focus();
  await page.keyboard.press("Home");
  await expect.poll(() => width(page, "region-right")).toBe(160);

  await openFile(page, "src/App.tsx");
  await page.getByTestId("split-right").click();
  const handle = splitter(page, "groups");
  await expect(handle).toBeVisible();
  const groups = page.getByTestId("editor-group");
  const first = async () => (await box(groups.nth(0))).width;
  const start = await first();
  await handle.focus();
  await page.keyboard.press("ArrowRight");
  await expect.poll(first).toBeGreaterThanOrEqual(start + 11);
  await expect.poll(first).toBeLessThanOrEqual(start + 13);
  // The reported value follows the key press (it used to keep the old one).
  await expect
    .poll(async () =>
      Math.abs(Number(await handle.getAttribute("aria-valuenow")) - (await first())),
    )
    .toBeLessThanOrEqual(1);
  await page.keyboard.press("Shift+ArrowLeft");
  await expect.poll(first).toBeLessThanOrEqual(start - 35);
  await expect
    .poll(async () =>
      Math.abs(Number(await handle.getAttribute("aria-valuenow")) - (await first())),
    )
    .toBeLessThanOrEqual(1);
  await page.keyboard.press("Home");
  await expect.poll(first).toBeLessThanOrEqual(162);
  await expect(handle).toHaveAttribute("aria-valuenow", "160");
});

test("the split of the editor groups survives a reload and is forgotten after a reset", async ({
  page,
  project,
}) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  const splitFile = async () => {
    await openFile(page, "src/App.tsx");
    await page.getByTestId("split-right").click();
    await expect(splitter(page, "groups")).toBeVisible();
  };
  const first = async () => (await box(page.getByTestId("editor-group").nth(0))).width;

  await openApp(page, project);
  await splitFile();
  const half = await first();
  await drag(page, splitter(page, "groups"), 150);
  await expect.poll(first).toBeGreaterThan(half + 140);
  const chosen = await first();

  // A new start has no open files; splitting again brings the stored split back.
  await openApp(page, project);
  await splitFile();
  await expect.poll(first).toBeGreaterThan(chosen - 3);
  await expect.poll(first).toBeLessThan(chosen + 3);

  await splitter(page, "groups").dblclick();
  await expect.poll(async () => Math.abs((await first()) - half)).toBeLessThanOrEqual(2);
  await openApp(page, project);
  await splitFile();
  await expect.poll(async () => Math.abs((await first()) - half)).toBeLessThanOrEqual(2);
});

test("a cancelled drag puts the panel back and stores nothing", async ({ page, project }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openApp(page, project);
  const handle = splitter(page, "left");
  await expect.poll(() => width(page, "region-left")).toBe(260);

  // The pointer id the mouse really has, read from the first move.
  const idPromise = handle.evaluate(
    (el) =>
      new Promise<number>((resolve) => {
        el.addEventListener(
          "pointermove",
          (event) => {
            resolve((event as PointerEvent).pointerId);
          },
          { once: true },
        );
      }),
  );
  await dragAndHold(page, handle, 100);
  const id = await idPromise;
  await expect.poll(() => width(page, "region-left")).toBe(360);

  // The system takes the pointer away: the browser sends pointercancel with 0, 0.
  await handle.evaluate((el, pointerId) => {
    el.dispatchEvent(
      new PointerEvent("pointercancel", { pointerId, clientX: 0, clientY: 0, bubbles: true }),
    );
  }, id);
  await expect.poll(() => width(page, "region-left")).toBe(260);
  await expect(handle).not.toHaveClass(/dragging/);
  await expect(page.locator("html")).not.toHaveAttribute("data-resizing", /.+/);
  await page.mouse.up();
  await expect.poll(() => width(page, "region-left")).toBe(260);

  // And nothing was saved: a new start has the default size.
  await openApp(page, project);
  await expect.poll(() => width(page, "region-left")).toBe(260);
});

test("Escape cancels a drag", async ({ page, project }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openApp(page, project);
  const handle = splitter(page, "left");
  await dragAndHold(page, handle, 120);
  await expect.poll(() => width(page, "region-left")).toBe(380);
  await page.keyboard.press("Escape");
  await expect.poll(() => width(page, "region-left")).toBe(260);
  await expect(handle).not.toHaveClass(/dragging/);
  await page.mouse.up();
  await expect.poll(() => width(page, "region-left")).toBe(260);
  await openApp(page, project);
  await expect.poll(() => width(page, "region-left")).toBe(260);
});

test("the stripe buttons show icons, not letters", async ({ page, project }) => {
  await openApp(page, project);
  for (const id of ["project", "problems", "terminal", "commit", "git-log", "run"]) {
    const button = page.getByTestId(`stripe-${id}`);
    await expect(button.locator("svg"), id).toHaveCount(1);
    await expect(button, id).toHaveText("");
    // Without text the name comes from the label.
    await expect(button, id).toHaveAttribute("aria-label", /\S/);
  }
});

test("Alt+1 is not a layout command while a text field has the keyboard", async ({
  page,
  project,
}) => {
  await openApp(page, project);
  const button = page.getByTestId("stripe-project");
  const shortcut = isMac ? "Meta+1" : "Alt+1";
  await expect(button).toHaveAttribute("aria-pressed", "true");
  await page.keyboard.press(keys.gotoAction);
  await expect(page.getByTestId("se-input")).toBeFocused();
  await page.keyboard.press(shortcut);
  await expect(button).toHaveAttribute("aria-pressed", "true");
  await page.keyboard.press("Escape");
  // Back in the editor area it works.
  await page.getByTestId("project-tree").click();
  await page.keyboard.press(shortcut);
  await expect(button).toHaveAttribute("aria-pressed", "false");
});
