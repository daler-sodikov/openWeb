// Shared setup for UI tests: a fresh copy of a fixture project per test
// (fixtures/react-ts unless a spec sets `fixture`) and a
// `window.__TAURI_INTERNALS__` shim forwarding IPC to the headless backend.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

import { expect, type Locator, type Page, test as base } from "@playwright/test";

import { BACKEND_URL, repoRoot } from "../paths";

export const isMac = process.platform === "darwin";

/** Runs in the page before any app script. */
function installTauriShim(backend: string): void {
  type Handler = (event: { event: string; id: number; payload: unknown }) => void;
  const callbacks = new Map<number, Handler>();
  const listeners = new Map<number, { event: string; handler: number }>();
  let nextId = 1;
  let polling = false;

  // Delivers backend events (long poll on the headless backend).
  const poll = async (): Promise<void> => {
    let after = "latest";
    for (;;) {
      try {
        const response = await fetch(`${backend}/events?after=${after}`);
        const body = (await response.json()) as {
          next: number;
          events: { event: string; payload: unknown }[];
        };
        after = String(body.next);
        for (const e of body.events) {
          // Every status the server reported, in order (see recordServerStatus).
          if (e.event === "server-status-changed") {
            const seen = (window as unknown as { serverStatusSeen?: string[] }).serverStatusSeen;
            seen?.push((e.payload as { message: string }).message);
          }
          for (const [id, l] of listeners) {
            if (l.event === e.event)
              callbacks.get(l.handler)?.({ event: e.event, id, payload: e.payload });
          }
        }
      } catch {
        await new Promise((resolve) => setTimeout(resolve, 500));
      }
    }
  };

  const internals = {
    invoke: async (cmd: string, args?: unknown): Promise<unknown> => {
      if (cmd === "plugin:event|listen") {
        const { event, handler } = args as { event: string; handler: number };
        const id = nextId++;
        listeners.set(id, { event, handler });
        if (!polling) {
          polling = true;
          void poll();
        }
        return id;
      }
      if (cmd === "plugin:event|unlisten") {
        listeners.delete((args as { eventId: number }).eventId);
        return null;
      }
      const response = await fetch(`${backend}/invoke/${cmd}`, {
        method: "POST",
        body: JSON.stringify(args ?? {}),
      });
      const body = (await response.json()) as { ok?: unknown; err?: unknown };
      if ("err" in body) {
        // Tauri rejects with the plain error value (not an Error instance);
        // the generated bindings rely on that to return typed errors.
        throw body.err;
      }
      return body.ok;
    },
    transformCallback: (callback: Handler): number => {
      const id = nextId++;
      callbacks.set(id, callback);
      return id;
    },
    metadata: {
      currentWindow: { label: "main" },
      currentWebview: { windowLabel: "main", label: "main" },
    },
  };
  Object.defineProperty(window, "__TAURI_INTERNALS__", { value: internals });
}

/** Calls a backend command directly from the test process. */
export async function backend(cmd: string, args: unknown): Promise<unknown> {
  const response = await fetch(`${BACKEND_URL}/invoke/${cmd}`, {
    method: "POST",
    body: JSON.stringify(args),
  });
  const body = (await response.json()) as { ok?: unknown; err?: unknown };
  if ("err" in body) throw new Error(JSON.stringify(body.err));
  return body.ok;
}

/** Runs `git` in `cwd` (local commands only) and returns its output. */
export function git(cwd: string, ...args: string[]): string {
  return execFileSync("git", args, { cwd, encoding: "utf8" });
}

/**
 * Makes `project` a repository with one commit, independent of the user's
 * global config where it matters (identity, signing, hooks, line endings).
 */
export function initGitRepo(project: string): void {
  git(project, "init", "-q", "-b", "main");
  git(project, "config", "user.name", "Test User");
  git(project, "config", "user.email", "test@example.com");
  git(project, "config", "commit.gpgsign", "false");
  git(project, "config", "core.hooksPath", ".git/hooks");
  git(project, "config", "core.autocrlf", "false");
  git(project, "add", ".");
  git(project, "commit", "-q", "-m", "Initial commit");
}

const INDEX_TIMEOUT_MS = 20_000;
const INDEX_CALL_TIMEOUT_MS = 5_000;

/**
 * Waits until the project index is built, i.e. `search_everywhere` reports
 * `indexing: false`. Every sample is recorded: on Windows CI this wait timed
 * out at 20 s in three different run.spec tests (B-T18) while the index of
 * the fixture takes milliseconds, and a plain poll could not tell "the
 * backend kept answering `indexing: true`" from "the call never returned".
 * The failure message says which, and whether the backend still answers
 * `/health`.
 */
export async function waitForIndex(): Promise<void> {
  const started = Date.now();
  const samples: string[] = [];
  let calls = 0;
  while (Date.now() - started < INDEX_TIMEOUT_MS) {
    calls++;
    const at = Date.now() - started;
    let timer: NodeJS.Timeout | undefined;
    try {
      const answer = await Promise.race([
        backend("search_everywhere", { query: "", tab: "files" }) as Promise<{
          indexing: boolean;
        }>,
        new Promise<never>((_, reject) => {
          timer = setTimeout(() => {
            reject(new Error(`no answer within ${String(INDEX_CALL_TIMEOUT_MS)} ms`));
          }, INDEX_CALL_TIMEOUT_MS);
        }),
      ]);
      if (!answer.indexing) return;
      samples.push(`+${String(at)} ms: indexing=true`);
    } catch (error: unknown) {
      samples.push(`+${String(at)} ms: call failed: ${String(error)}`);
    } finally {
      clearTimeout(timer);
    }
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  const health = await fetch(`${BACKEND_URL}/health`, { signal: AbortSignal.timeout(3_000) })
    .then((r) => `answered ${String(r.status)}`)
    .catch((error: unknown) => `did not answer (${String(error)})`);
  const shown =
    samples.length > 6 ? [...samples.slice(0, 2), "...", ...samples.slice(-4)] : samples;
  throw new Error(
    [
      `The project index was not ready after ${String(INDEX_TIMEOUT_MS / 1000)} s: ` +
        "waiting for search_everywhere to answer indexing=false.",
      `${String(calls)} calls; backend /health ${health}.`,
      `Samples:\n${shown.join("\n") || "(none)"}`,
    ].join("\n"),
  );
}

/** Closes the backend's project; returns what it reported still running. */
async function closeProject(): Promise<string[]> {
  try {
    const report = (await backend("close_project", {})) as { stillRunning: string[] };
    return report.stillRunning;
  } catch (error: unknown) {
    return [`close_project failed: ${String(error)}`];
  }
}

/** Processes whose command line contains `dir` (diagnostics only). */
function processesMentioning(dir: string): string {
  try {
    if (process.platform === "win32") {
      const query = `Get-CimInstance Win32_Process | Where-Object { $_.CommandLine -like '*${dir.replaceAll("'", "''")}*' } | ForEach-Object { "$($_.ProcessId) $($_.Name): $($_.CommandLine)" }`;
      return execFileSync("powershell", ["-NoProfile", "-Command", query], {
        encoding: "utf8",
      }).trim();
    }
    return execFileSync("ps", ["-eo", "pid,args"], { encoding: "utf8" })
      .split("\n")
      .filter((line) => line.includes(dir))
      .join("\n");
  } catch (error: unknown) {
    return `(could not list processes: ${String(error)})`;
  }
}

export const test = base.extend<{ project: string; fixture: string }>({
  /** Which project in `fixtures/` the test gets a copy of. */
  fixture: ["react-ts", { option: true }],
  project: async ({ fixture }, use) => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "ferrule-ui-"));
    const root = path.join(dir, fixture);
    fs.cpSync(path.join(repoRoot, "fixtures", fixture), root, { recursive: true });
    await use(root);
    // Windows cannot delete a folder a process still uses. close_project
    // stops everything the backend started for the project (file watcher,
    // language server and the processes it started, terminals, indexing,
    // Git refresh) and returns once they have ended; the short retry is
    // for handles Windows releases a moment after a process exits.
    const report = await closeProject();
    try {
      fs.rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
    } catch (error: unknown) {
      throw new Error(
        [
          `cannot delete the test project ${dir}: ${String(error)}`,
          `still running after close_project: ${report.join("; ") || "nothing"}`,
          `processes whose command line mentions the folder:\n${processesMentioning(dir)}`,
        ].join("\n"),
        { cause: error },
      );
    }
  },
  page: async ({ page }, use) => {
    await page.addInitScript(installTauriShim, BACKEND_URL);
    await use(page);
  },
});

export { expect };

/**
 * Records what the page did while it started (console, errors, backend
 * requests and how long each took), for the failure message of `openApp`.
 */
function recordStartup(page: Page): () => Promise<string> {
  const started = Date.now();
  const lines: string[] = [];
  const at = () => `+${String(Date.now() - started)}ms`;
  const pending = new Map<object, string>();
  page.on("console", (m) => {
    if (m.type() === "error" || m.type() === "warning")
      lines.push(`${at()} console.${m.type()}: ${m.text()}`);
  });
  page.on("pageerror", (e) => lines.push(`${at()} page error: ${e.message}`));
  page.on("request", (r) => {
    if (r.url().startsWith(BACKEND_URL))
      pending.set(r, `${at()} ${r.url().slice(BACKEND_URL.length)}`);
  });
  page.on("requestfinished", (r) => pending.delete(r));
  page.on("requestfailed", (r) => {
    pending.delete(r);
    lines.push(`${at()} request failed: ${r.url()} (${r.failure()?.errorText ?? "?"})`);
  });
  return async () => {
    const probeStart = Date.now();
    const probe = await Promise.race([
      backend("app_info", {}).then(
        () => `answered in ${String(Date.now() - probeStart)}ms`,
        (error: unknown) => `failed: ${String(error)}`,
      ),
      new Promise<string>((resolve) =>
        setTimeout(() => {
          resolve("no answer within 5 s");
        }, 5000),
      ),
    ]);
    const app = await page
      .locator("#app")
      .innerText({ timeout: 1000 })
      .catch((error: unknown) => `(cannot read #app: ${String(error)})`);
    return [
      `page text: ${JSON.stringify(app.slice(0, 500))}`,
      `backend requests still open (sent at): ${[...pending.values()].join(", ") || "none"}`,
      `app_info from the test process: ${probe}`,
      ...lines,
    ].join("\n");
  };
}

const STARTUP_TIMEOUT_MS = 30_000;

/** Loads the app with `project` opened. */
export async function openApp(page: Page, project: string): Promise<void> {
  const startup = recordStartup(page);
  await page.goto(`/?project=${encodeURIComponent(project)}`);
  try {
    // Startup is several backend round trips (app info, keymap, frontend
    // ready, open project) on one shared backend that may still be stopping
    // the previous test's project, so it gets its own, longer wait than the
    // 10 s used for ordinary UI changes. The assertion itself is unchanged.
    await expect(page.getByTestId("project-name")).toHaveText(path.basename(project), {
      timeout: STARTUP_TIMEOUT_MS,
    });
  } catch (error: unknown) {
    const message = error instanceof Error ? error.message : String(error);
    throw new Error(`${message}\n\nWhile the app started:\n${await startup()}`, { cause: error });
  }
  await waitForIndex();
}

export function treeRow(page: Page, relPath: string): Locator {
  return page.locator(`[data-testid="tree-row"][data-path="${relPath}"]`);
}

/** Opens a file through the tree, expanding its parent folders. */
export async function openFile(page: Page, relPath: string): Promise<void> {
  const parts = relPath.split("/");
  for (let i = 1; i < parts.length; i++) {
    const dir = treeRow(page, parts.slice(0, i).join("/"));
    if ((await dir.getAttribute("aria-expanded")) !== "true") await dir.click();
  }
  await treeRow(page, relPath).click();
  await expect(activeTab(page)).toHaveAttribute("data-path", relPath);
}

export function activeTab(page: Page): Locator {
  return page.locator('[data-testid="tab"][aria-selected="true"]');
}

/** The content element of the visible editor. */
export function editor(page: Page): Locator {
  return page.locator(".editor-host:not([hidden]) .cm-content");
}

/** Text of the visible editor (all lines are rendered for small files). */
export async function editorText(page: Page): Promise<string> {
  const lines = await page.locator(".editor-host:not([hidden]) .cm-line").allTextContents();
  return lines.join("\n");
}

/** Focuses the editor and moves the caret to the start of the document. */
export async function caretToStart(page: Page): Promise<void> {
  await editor(page).click();
  await page.keyboard.press("ControlOrMeta+Home");
}

/** IntelliJ-style keys for the current OS (see crates/settings). */
export const keys = {
  selectNext: isMac ? "Control+g" : "Alt+j",
  selectAll: isMac ? "Meta+Control+g" : "Control+Alt+Shift+j",
  caretModifier: isMac ? "Alt" : "Control",
  gotoFile: isMac ? "Meta+Shift+O" : "Control+Shift+N",
  gotoSymbol: isMac ? "Meta+Alt+O" : "Control+Alt+Shift+N",
  gotoAction: "ControlOrMeta+Shift+A",
  gotoLine: isMac ? "Meta+l" : "Control+g",
  recentFiles: "ControlOrMeta+e",
  findInFiles: "ControlOrMeta+Shift+F",
  replaceInFiles: "ControlOrMeta+Shift+R",
  matchingBrace: isMac ? "Meta+Control+m" : "Control+Shift+M",
  quickDoc: isMac ? "F1" : "Control+q",
  gotoDeclaration: "ControlOrMeta+b",
  gotoImplementation: isMac ? "Meta+Alt+b" : "Control+Alt+b",
  problems: isMac ? "Meta+6" : "Alt+6",
  parameterInfo: "ControlOrMeta+p",
  intentions: "Alt+Enter",
  reformat: isMac ? "Meta+Alt+l" : "Control+Alt+l",
  undo: "ControlOrMeta+z",
};

/**
 * Why the real TypeScript server tests cannot run here, or null when
 * `typescript-language-server` and `node` are on PATH (the headless backend
 * inherits this process's environment).
 */
export function tsServerMissing(): string | null {
  const dirs = (process.env.PATH ?? "").split(path.delimiter).filter(Boolean);
  const exts = process.platform === "win32" ? [".cmd", ".exe", ""] : [""];
  const found = (name: string) =>
    dirs.some((dir) => exts.some((ext) => fs.existsSync(path.join(dir, name + ext))));
  const missing = ["typescript-language-server", "node"].filter((name) => !found(name));
  return missing.length === 0
    ? null
    : `${missing.join(" and ")} not on PATH; install with \`bun add -g typescript-language-server typescript\``;
}

/**
 * Records every status the server reports (the text the status bar shows for
 * it), so a short "indexing" phase is not missed between polls. Call before
 * opening a file. The shim records each event itself: a MutationObserver on
 * the status bar saw only the last text when two events arrived in one batch
 * (macOS CI), so "indexing" was lost and projectLoaded timed out.
 */
export async function recordServerStatus(page: Page): Promise<void> {
  await page.evaluate(() => {
    Object.assign(window, { serverStatusSeen: [] as string[] });
  });
}

/**
 * Waits until the server has loaded the project: it reported indexing and
 * is ready again. (While loading, typescript-language-server answers some
 * requests from syntax only, e.g. definitions stop at imports.)
 */
export async function projectLoaded(page: Page): Promise<void> {
  await expect
    .poll(
      () =>
        page.evaluate(() => {
          const seen =
            (window as unknown as { serverStatusSeen?: string[] }).serverStatusSeen ?? [];
          const indexed = seen.indexOf("TypeScript: indexing");
          return indexed >= 0 && seen.slice(indexed).includes("TypeScript: ready");
        }),
      { timeout: 60_000 },
    )
    .toBe(true);
  await expect(page.getByTestId("status-server")).toHaveText("TypeScript: ready");
}

/**
 * Clicks the middle of `word` in the first editor line containing `line`
 * (exact text position, independent of how the line is highlighted).
 */
export async function clickWord(
  page: Page,
  line: string,
  word: string,
  modifier?: string,
): Promise<void> {
  const point = await page.evaluate(
    ({ lineText, target }) => {
      const lines = document.querySelectorAll(".editor-host:not([hidden]) .cm-line");
      const row = [...lines].find((el) => el.textContent.includes(lineText));
      if (!row) return null;
      const start = row.textContent.indexOf(target, row.textContent.indexOf(lineText));
      // Walk the text nodes to the character offset of `target`.
      const walker = document.createTreeWalker(row, NodeFilter.SHOW_TEXT);
      let offset = 0;
      for (let node = walker.nextNode(); node; node = walker.nextNode()) {
        const length = node.textContent?.length ?? 0;
        if (start < offset + length) {
          const range = document.createRange();
          const at = start - offset + Math.floor(target.length / 2);
          range.setStart(node, Math.min(at, length - 1));
          range.setEnd(node, Math.min(at + 1, length));
          const rect = range.getBoundingClientRect();
          return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
        }
        offset += length;
      }
      return null;
    },
    { lineText: line, target: word },
  );
  if (!point) throw new Error(`"${word}" not found in a line containing "${line}"`);
  if (modifier) await page.keyboard.down(modifier);
  await page.mouse.click(point.x, point.y);
  if (modifier) await page.keyboard.up(modifier);
  // Move away so the mouse hover tooltip does not open over the word.
  await page.mouse.move(0, 0);
}
