// Dependencies in the workbench: loads the package model from Rust, keeps
// it fresh, and turns the window's requests into Rust commands. Installs,
// adds, removes, updates and scripts run as runs (output in the Run window,
// after the trust question); the outdated check only runs when asked.
import {
  commands,
  type PackageInfo,
  type PackageOperation,
  type RunConfig,
  type StartRun,
  type TerminalSize,
} from "../ipc/bindings";
import { BackendError, errorMessage, type IpcResult, unwrap } from "../ipc/result";
import type { Popup } from "../popup/popup";
import { emptyConfig } from "../run/config-form";
import { TrustDialog } from "../run/run-popups";
import { packageIn, packageTitle } from "./npm-model";
import { NpmWindow } from "./npm-window";

export interface NpmHost {
  notify(message: string): void;
  /** Shows one bottom tool window and hides the others. */
  showBottom(element: HTMLElement | null): void;
  focusEditor(): void;
  showPopup(popup: Popup): void;
  /** Starts a run (asks for trust first, shows the Run window). */
  launch(
    call: (size: TerminalSize) => Promise<IpcResult<StartRun>>,
    options?: { select?: boolean },
  ): Promise<void>;
}

/** How long file changes are collected before the model is read again. */
const REFRESH_DELAY_MS = 120;

export class NpmUi {
  readonly window: NpmWindow;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private checking = false;

  constructor(private readonly host: NpmHost) {
    this.window = new NpmWindow({
      install: (dir) => {
        this.operation({ type: "install" }, dir, "install");
      },
      add: (dir, names, kind) => {
        this.operation({ type: "add", names, kind }, dir, `add ${names.join(" ")}`);
      },
      remove: (dir, name) => {
        this.operation({ type: "remove", names: [name] }, dir, `remove ${name}`);
      },
      update: (dir, names) => {
        this.operation({ type: "update", names }, dir, `update ${names.join(" ") || "all"}`);
      },
      checkOutdated: (dir) => {
        void this.check(dir);
      },
      cancelOutdated: () => {
        void commands.cancelPackageOutdated();
      },
      runScript: (pkg, script) => {
        void this.runScript(pkg, script);
      },
      close: () => {
        this.window.hide();
        this.host.focusEditor();
      },
    });
  }

  /** Shows the window (or hides it when it has the focus). */
  toggle(): void {
    if (this.window.visible && this.window.hasFocus()) {
      this.window.hide();
      this.host.focusEditor();
      return;
    }
    this.host.showBottom(this.window.element);
    this.window.show();
    void this.refresh();
  }

  /** Rust says a package.json or the lock file changed. */
  onPackagesChanged(): void {
    // A hidden window reads the model when it is shown.
    if (!this.window.visible) return;
    clearTimeout(this.timer);
    this.timer = setTimeout(() => {
      void this.refresh();
    }, REFRESH_DELAY_MS);
  }

  /** A run ended: an install changes what is installed. */
  onRunFinished(): void {
    this.onPackagesChanged();
  }

  /** Another project was opened. */
  reset(): void {
    clearTimeout(this.timer);
    this.checking = false;
    this.window.reset();
  }

  private async refresh(): Promise<void> {
    try {
      this.window.setModel(unwrap(await commands.packageModel()));
    } catch (error: unknown) {
      this.window.setModel(null);
      this.window.setStatus(`Cannot read the packages: ${errorMessage(error)}`, true);
    }
  }

  /** Runs a script of the package in `dir` (a run icon in its package.json was clicked). */
  runScriptIn(dir: string, script: string): void {
    void (async () => {
      try {
        const model = unwrap(await commands.packageModel());
        await this.runScript(packageIn(model, dir), script);
      } catch (error: unknown) {
        this.host.notify(`Cannot run ${script}: ${errorMessage(error)}`);
      }
    })();
  }

  /** Starts an install, add, remove or update as a run. */
  private operation(operation: PackageOperation, dir: string, label: string): void {
    this.window.setStatus(`Started: ${label}. The output is in the Run window.`);
    void this.host.launch((size) => commands.packageCommand(operation, dir, size));
  }

  /** The outdated check: reads the registry through the manager, only on request. */
  private async check(dir: string): Promise<void> {
    if (this.checking) return;
    this.checking = true;
    this.window.setChecking(true);
    this.window.setStatus("Asking the registry…");
    try {
      let report;
      try {
        report = unwrap(await commands.packageOutdated(dir));
      } catch (error: unknown) {
        if (!(await this.trustAfter(error, dir))) throw error;
        report = unwrap(await commands.packageOutdated(dir));
      }
      this.window.setOutdated(report);
      const count = report.packages.length;
      this.window.setStatus(
        count === 0
          ? "Everything is up to date."
          : `${String(count)} package(s) have a newer version.`,
      );
    } catch (error: unknown) {
      const cancelled = error instanceof BackendError && error.ipc.kind === "cancelled";
      this.window.setStatus(cancelled ? "Check cancelled." : errorMessage(error), !cancelled);
    } finally {
      this.checking = false;
      this.window.setChecking(false);
    }
  }

  /** Asks to trust the project when the check was refused for lack of trust. */
  private async trustAfter(error: unknown, dir: string): Promise<boolean> {
    if (!(error instanceof BackendError) || error.ipc.kind !== "conflict") return false;
    if (!/trust/i.test(error.ipc.message)) return false;
    const model = unwrap(await commands.packageModel());
    const manager = model.manager ?? "the package manager";
    const trusted = await new Promise<boolean>((resolve) => {
      this.host.showPopup(
        new TrustDialog(`${manager} outdated`, dir === "" ? "the project root" : dir, resolve),
      );
    });
    if (!trusted) return false;
    unwrap(await commands.trustProject());
    return true;
  }

  /** Runs a script of a package, reusing its run configuration or creating one. */
  private async runScript(pkg: PackageInfo, script: string): Promise<void> {
    let config: RunConfig;
    try {
      config = await this.scriptConfig(pkg, script);
    } catch (error: unknown) {
      this.host.notify(`Cannot run ${script}: ${errorMessage(error)}`);
      return;
    }
    this.window.setStatus(`Started: ${config.name}. The output is in the Run window.`);
    await this.host.launch((size) => commands.startRun(config, size), { select: true });
  }

  private async scriptConfig(pkg: PackageInfo, script: string): Promise<RunConfig> {
    const known = unwrap(await commands.runConfigurations());
    const existing = [...known.stored, ...known.detected].find(
      (c) => c.kind.type === "npmScript" && c.kind.script === script && c.cwd === pkg.dir,
    );
    if (existing) return existing;
    const created: RunConfig = {
      ...emptyConfig(),
      name: `${packageTitle(pkg)}: ${script}`,
      kind: { type: "npmScript", script },
      cwd: pkg.dir,
    };
    return unwrap(await commands.saveRunConfiguration(created));
  }
}
