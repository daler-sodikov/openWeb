// Fetch, pull and push in the status bar. Every operation starts from a click
// (nothing runs on its own); Rust runs it and reports progress and the end as
// events. The counts come from the status Rust already has: no automatic
// fetch.
import {
  commands,
  events,
  type GitRemoteError,
  type GitRemoteFinished,
  type GitRemoteOperation,
  type GitRemoteProgress,
  type GitStatus,
} from "../ipc/bindings";
import { errorMessage, unwrap } from "../ipc/result";
import type { Popup } from "../popup/popup";
import { PushPopup } from "./push-popup";

const NAMES: Record<GitRemoteOperation, string> = {
  fetch: "Fetch",
  pull: "Pull",
  push: "Push",
};

/** "↑2 ↓1" for what a push would send and a pull would bring; "" when in sync. */
export function countsLabel(status: Pick<GitStatus, "ahead" | "behind">): string {
  const parts: string[] = [];
  if (status.ahead > 0) parts.push(`↑${String(status.ahead)}`);
  if (status.behind > 0) parts.push(`↓${String(status.behind)}`);
  return parts.join(" ");
}

/** What the progress area says: the operation, the phase and the percentage. */
export function progressLabel(
  progress: Pick<GitRemoteProgress, "operation" | "phase" | "percent">,
): string {
  const percent = progress.percent === null ? "" : ` ${String(progress.percent)}%`;
  return `${NAMES[progress.operation]}${progress.phase ? `: ${progress.phase}` : "…"}${percent}`;
}

/** The error line: the operation and git's own message. */
export function errorLabel(operation: GitRemoteOperation, error: GitRemoteError): string {
  return `${NAMES[operation]} failed: ${error.message}`;
}

export interface RemoteHost {
  notify(message: string): void;
  showPopup(popup: Popup): void;
}

export class RemoteUi {
  readonly element = document.createElement("span");
  private readonly counts = document.createElement("span");
  private readonly progress = document.createElement("span");
  private readonly error = document.createElement("button");
  private readonly cancel = document.createElement("button");
  private readonly buttons: Record<GitRemoteOperation, HTMLButtonElement>;
  /** The running operation; `id` is unknown until the start call answers. */
  private running: { operation: GitRemoteOperation; id: number | null } | null = null;

  constructor(private readonly host: RemoteHost) {
    this.element.className = "status-remote";
    this.element.dataset.testid = "status-remote";
    this.element.hidden = true;
    this.counts.className = "remote-counts";
    this.counts.dataset.testid = "remote-counts";
    this.progress.className = "remote-progress";
    this.progress.dataset.testid = "remote-progress";
    this.progress.hidden = true;
    this.error.type = "button";
    this.error.className = "remote-error";
    this.error.dataset.testid = "remote-error";
    this.error.title = "Click to dismiss";
    this.error.hidden = true;
    this.error.addEventListener("click", () => {
      this.clearError();
    });
    this.cancel.type = "button";
    this.cancel.className = "status-branch remote-button";
    this.cancel.dataset.testid = "remote-cancel";
    this.cancel.textContent = "Cancel";
    this.cancel.hidden = true;
    this.cancel.addEventListener("click", () => {
      void this.cancelRunning();
    });
    this.buttons = {
      fetch: this.button("fetch", "Fetch", "Fetch from the remote (changes no local branch)"),
      pull: this.button("pull", "Pull", "Fetch and merge the upstream into the current branch"),
      push: this.button("push", "Push", "Push the current branch…"),
    };
    this.element.append(
      this.counts,
      this.buttons.fetch,
      this.buttons.pull,
      this.buttons.push,
      this.progress,
      this.cancel,
      this.error,
    );
    this.buttons.fetch.addEventListener("click", () => {
      void this.start("fetch", () => commands.gitFetch({ remote: null, prune: false }));
    });
    this.buttons.pull.addEventListener("click", () => {
      void this.start("pull", () => commands.gitPull({ mode: "merge" }));
    });
    this.buttons.push.addEventListener("click", () => {
      this.openPush();
    });
  }

  /** Subscribes to the events of Rust; call once. */
  async listen(): Promise<void> {
    await events.gitRemoteProgressEvent.listen((event) => {
      this.onProgress(event.payload);
    });
    await events.gitRemoteFinishedEvent.listen((event) => {
      this.onFinished(event.payload);
    });
  }

  /** The repository status changed: counts, and whether there is a repository. */
  onStatus(status: GitStatus): void {
    const available =
      status.unavailable === null && (status.branch !== null || status.head !== null);
    this.element.hidden = !available;
    const label = countsLabel(status);
    this.counts.textContent = label;
    this.counts.title = status.upstream
      ? `${String(status.ahead)} ahead, ${String(status.behind)} behind ${status.upstream} (as last fetched)`
      : "No upstream";
    this.counts.hidden = label === "";
  }

  /** The project closed or another opens: forget the run and the error. */
  reset(): void {
    this.running = null;
    this.clearError();
    this.render();
    this.element.hidden = true;
  }

  private button(kind: GitRemoteOperation, label: string, title: string): HTMLButtonElement {
    const el = document.createElement("button");
    el.type = "button";
    el.className = "status-branch remote-button";
    el.dataset.testid = `remote-${kind}`;
    el.textContent = label;
    el.title = title;
    return el;
  }

  private openPush(): void {
    if (this.running) return;
    this.host.showPopup(
      new PushPopup((setUpstream) => {
        void this.start("push", () => commands.gitPush({ remote: null, setUpstream }));
      }),
    );
  }

  private async start(
    operation: GitRemoteOperation,
    call: () => ReturnType<typeof commands.gitFetch>,
  ): Promise<void> {
    if (this.running) return;
    this.clearError();
    this.running = { operation, id: null };
    this.progress.textContent = `${NAMES[operation]}…`;
    this.render();
    try {
      const started = unwrap(await call());
      // The end may already have arrived; then nothing runs any more.
      const run = this.current();
      if (run?.id === null) run.id = started.id;
    } catch (error: unknown) {
      this.running = null;
      this.render();
      this.showError(`${NAMES[operation]} failed: ${errorMessage(error)}`);
    }
  }

  /** The running operation (typed apart from the assignment above). */
  private current(): { operation: GitRemoteOperation; id: number | null } | null {
    return this.running;
  }

  private owns(id: number, operation: GitRemoteOperation): boolean {
    const run = this.current();
    if (run?.operation !== operation) return false;
    // Events can overtake the answer of the start call: adopt the first id.
    run.id ??= id;
    return run.id === id;
  }

  private onProgress(progress: GitRemoteProgress): void {
    if (!this.owns(progress.id, progress.operation)) return;
    this.progress.textContent = progressLabel(progress);
    this.progress.title = progress.message;
  }

  private onFinished(done: GitRemoteFinished): void {
    if (!this.owns(done.id, done.operation)) return;
    this.running = null;
    this.render();
    // Fresh ahead/behind counts from local data.
    void commands.gitRefresh();
    const name = NAMES[done.operation];
    if (done.error?.kind === "cancelled") {
      this.host.notify(`${name} cancelled.`);
    } else if (done.error) {
      this.showError(errorLabel(done.operation, done.error));
    } else {
      this.host.notify(`${name} finished${done.summary ? `: ${done.summary.trim()}` : "."}`);
    }
  }

  private async cancelRunning(): Promise<void> {
    const id = this.running?.id;
    if (id === null || id === undefined) return;
    try {
      unwrap(await commands.gitRemoteCancel(id));
    } catch (error: unknown) {
      this.host.notify(`Cancel failed: ${errorMessage(error)}`);
    }
  }

  private render(): void {
    const busy = this.running !== null;
    for (const button of Object.values(this.buttons)) button.disabled = busy;
    this.progress.hidden = !busy;
    this.cancel.hidden = !busy;
    this.element.dataset.running = busy ? this.running?.operation : "";
    if (!busy) this.progress.textContent = "";
  }

  private showError(message: string): void {
    this.error.textContent = message;
    this.error.title = `${message} (click to dismiss)`;
    this.error.hidden = false;
  }

  private clearError(): void {
    this.error.textContent = "";
    this.error.hidden = true;
  }
}
