import path from "node:path";

import { defineConfig, devices } from "@playwright/test";

import {
  BACKEND_DATA,
  BACKEND_PORT,
  BACKEND_URL,
  FRONTEND_PORT,
  FRONTEND_URL,
  repoRoot,
} from "./e2e/paths";

const ci = !!process.env.CI;
// FERRULE_E2E_NO_NATIVE=1 builds the test backend without real terminals
// (for machines that do not have the terminal crates); terminal tests then
// skip themselves. CI always builds the full backend.
const native = process.env.FERRULE_E2E_NO_NATIVE === "1" ? " --no-default-features" : "";
// FERRULE_E2E_FAKE_TERMINAL=1: terminals use the in-memory backend (echoes
// input) so the terminal UI is tested without real shells.
const fakeTerminals = process.env.FERRULE_E2E_FAKE_TERMINAL === "1" ? " --fake-terminals" : "";
// Runs (Run window, test runner) use the in-memory run backend, which
// writes recorded test reports, unless FERRULE_E2E_REAL_RUNS=1: then they
// start real Node, Vitest and Playwright (see e2e/ui/run.spec.ts).
const fakeRuns = process.env.FERRULE_E2E_REAL_RUNS === "1" ? "" : " --fake-runs";
// Debug sessions attach to a scripted program (e2e/ui/debug.spec.ts), never
// to Node's inspector. The flag implies fake runs, so it is left out when
// real runs are asked for (the debug spec then skips itself).
const fakeDebug = process.env.FERRULE_E2E_REAL_RUNS === "1" ? "" : " --fake-debug";
// A fake `bun` (e2e/fake-bin, same behavior on every OS) goes first on the
// backend's PATH so the package manager commands that Rust starts itself
// (the dependency window's outdated check) never reach a real registry. Not
// with real runs: there the real `bun` must be found.
const fakeBin = path.join(repoRoot, "e2e", "fake-bin");
const pathKey = Object.keys(process.env).find((k) => k.toLowerCase() === "path") ?? "PATH";
const backendPath =
  process.env.FERRULE_E2E_REAL_RUNS === "1"
    ? process.env[pathKey]
    : `${fakeBin}${path.delimiter}${process.env[pathKey] ?? ""}`;
// Optional local override: path to an already installed Chromium/Chrome
// binary, for machines where `bunx playwright install chromium` is not
// possible. CI does not set it.
const chromium = process.env.FERRULE_E2E_CHROMIUM;

// Two projects (docs/ARCHITECTURE.md, section 7):
// - smoke: launches the real desktop binary (real webview, bundled assets);
// - ui: drives Chromium against the Vite dev server, with IPC forwarded to the
//   headless Rust backend (same command handler as the app).
export default defineConfig({
  testDir: "e2e",
  timeout: 120_000,
  expect: { timeout: 10_000 },
  fullyParallel: false,
  workers: 1,
  forbidOnly: ci,
  reporter: ci ? [["list"], ["github"]] : "list",
  projects: [
    { name: "smoke", testMatch: "smoke/*.spec.ts" },
    {
      name: "ui",
      testMatch: "ui/*.spec.ts",
      use: {
        ...devices["Desktop Chrome"],
        baseURL: FRONTEND_URL,
        launchOptions: chromium ? { executablePath: chromium } : {},
      },
    },
  ],
  webServer: [
    {
      command: `bun run gen:ipc && bunx vite --port ${String(FRONTEND_PORT)} --strictPort --host 127.0.0.1`,
      url: FRONTEND_URL,
      // Serve the production CSP (see vite.config.ts).
      env: { FERRULE_E2E_CSP: BACKEND_URL },
      reuseExistingServer: false,
      timeout: 600_000,
    },
    {
      command: `cargo run --quiet -p ferrule-app${native} --features headless --bin ferrule-headless -- --port ${String(BACKEND_PORT)} --data-dir "${BACKEND_DATA}"${fakeTerminals}${fakeRuns}${fakeDebug}`,
      url: `${BACKEND_URL}/health`,
      // Backend warnings and errors in the test output (tracing writes to
      // stdout, which Playwright drops by default).
      stdout: "pipe",
      env: { RUST_LOG: process.env.RUST_LOG ?? "warn", [pathKey]: backendPath ?? "" },
      reuseExistingServer: false,
      timeout: 900_000,
    },
  ],
});
