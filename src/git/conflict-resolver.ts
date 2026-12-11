// The merge conflict resolver: one conflicted file in three panes per
// conflict (ours, the editable result, theirs). The user settles every
// conflict, then "Mark resolved and stage" has Rust write the file and stage
// it. Reading the file and writing it are Rust's; this keeps what was chosen.
import { commands, type GitConflictFile } from "../ipc/bindings";
import { errorMessage, unwrap } from "../ipc/result";
import { Popup } from "../popup/popup";
import "./conflict-resolver.css";
import {
  CONTEXT_LINES,
  contextNear,
  manualMessage,
  ResolverState,
  type ResolverPart,
  resolverParts,
} from "./conflict-model";

export interface ResolverHost {
  notify(message: string): void;
  openFile(path: string): void;
  /** The file was written: an open buffer takes the change from disk. */
  reloadOpen(path: string): void;
}

function button(label: string, testid: string, onClick: () => void): HTMLButtonElement {
  const el = document.createElement("button");
  el.type = "button";
  el.className = "toolbar-button";
  el.dataset.testid = testid;
  el.textContent = label;
  el.addEventListener("click", onClick);
  return el;
}

function pane(kind: "ours" | "result" | "theirs", label: string): HTMLElement {
  const el = document.createElement("div");
  el.className = `cr-pane cr-${kind}`;
  const title = document.createElement("div");
  title.className = "cr-pane-label";
  title.textContent = label;
  el.append(title);
  return el;
}

interface HunkView {
  section: HTMLElement;
  result: HTMLTextAreaElement;
  buttons: Record<"ours" | "theirs" | "both", HTMLButtonElement>;
}

export class ConflictResolver extends Popup {
  private readonly title = document.createElement("div");
  private readonly status = document.createElement("div");
  private readonly error = document.createElement("div");
  private readonly body = document.createElement("div");
  private readonly previous: HTMLButtonElement;
  private readonly next: HTMLButtonElement;
  private readonly resolve: HTMLButtonElement;
  private state: ResolverState | null = null;
  private views: HunkView[] = [];
  private busy = false;

  constructor(
    private readonly path: string,
    private readonly host: ResolverHost,
  ) {
    super("conflict-resolver", "conflict-resolver", `Resolve conflicts in ${path}`);
    const header = document.createElement("div");
    header.className = "cr-header";
    this.title.className = "cr-title";
    this.title.dataset.testid = "cr-title";
    this.title.textContent = path;
    this.status.className = "cr-status";
    this.status.dataset.testid = "cr-status";
    this.status.setAttribute("role", "status");
    this.previous = button("Previous conflict", "cr-previous", () => {
      this.go(-1);
    });
    this.previous.title = "Previous conflict (Alt+Up)";
    this.next = button("Next conflict", "cr-next", () => {
      this.go(1);
    });
    this.next.title = "Next conflict (Alt+Down)";
    this.resolve = button("Mark resolved and stage", "cr-resolve", () => {
      void this.markResolved();
    });
    const close = button("Close", "cr-close", () => {
      this.close();
    });
    header.append(this.title, this.status, this.previous, this.next, this.resolve, close);
    this.error.className = "cr-error";
    this.error.dataset.testid = "cr-error";
    this.error.setAttribute("role", "alert");
    this.error.hidden = true;
    this.body.className = "cr-body";
    this.body.dataset.testid = "cr-body";
    this.element.append(header, this.error, this.body);
    // Alt+1 and Alt+2 also open tool windows; here they choose a side.
    this.element.dataset.ownKeys = "Alt-1 Alt-2 Alt-3";
    this.element.addEventListener("keydown", (event) => {
      this.onKey(event);
    });
  }

  /** Reads the file's conflicts from Rust (the host has opened the dialog). */
  async load(): Promise<void> {
    this.status.textContent = "Reading the conflicts…";
    this.previous.disabled = true;
    this.next.disabled = true;
    this.resolve.disabled = true;
    try {
      const file = unwrap(await commands.gitConflict(this.path));
      this.build(file);
    } catch (error: unknown) {
      this.status.textContent = "";
      this.showError(errorMessage(error));
    }
  }

  private showError(message: string): void {
    this.error.textContent = message;
    this.error.hidden = message === "";
  }

  private build(file: GitConflictFile): void {
    const manual = manualMessage(file);
    if (manual !== null) {
      this.buildManual(manual);
      return;
    }
    const state = new ResolverState(file);
    this.state = state;
    if (state.count === 0) {
      this.buildManual("This file has no conflict markers left. Stage it to finish.");
      return;
    }
    const parts = resolverParts(file);
    this.views = [];
    const nodes: HTMLElement[] = [];
    parts.forEach((part, at) => {
      if (part.kind === "hunk") {
        nodes.push(this.hunkNode(part, state));
        return;
      }
      const node = this.contextNode(
        part.text,
        parts[at - 1]?.kind === "hunk",
        parts[at + 1]?.kind === "hunk",
      );
      if (node) nodes.push(node);
    });
    this.body.replaceChildren(...nodes);
    this.refresh();
    this.focusHunk(0);
  }

  /** A file the core says to resolve by hand: the reason, and a way to open it. */
  private buildManual(message: string): void {
    this.state = null;
    const box = document.createElement("div");
    box.className = "cr-message";
    box.dataset.testid = "cr-manual";
    const text = document.createElement("p");
    text.textContent = message;
    box.append(
      text,
      button("Open file", "cr-open-file", () => {
        this.host.openFile(this.path);
        this.close();
      }),
    );
    this.body.replaceChildren(box);
    this.status.textContent = "Resolve by hand";
    this.previous.disabled = true;
    this.next.disabled = true;
    this.resolve.disabled = true;
  }

  /** The plain text between conflicts, cut to the lines next to them. */
  private contextNode(text: string, afterHunk: boolean, beforeHunk: boolean): HTMLElement | null {
    if (text === "" || (!afterHunk && !beforeHunk)) return null;
    const wrap = document.createElement("div");
    const pre = (value: string) => {
      const el = document.createElement("pre");
      el.className = "cr-context";
      el.textContent = value;
      return el;
    };
    if (afterHunk && beforeHunk) {
      const head = contextNear(text, "after");
      const tail = contextNear(text, "before");
      if (head.hidden > CONTEXT_LINES) {
        const skipped = document.createElement("div");
        skipped.className = "cr-skipped";
        skipped.textContent = `… ${String(head.hidden - CONTEXT_LINES)} more lines …`;
        wrap.append(pre(head.text), skipped, pre(tail.text));
      } else {
        wrap.append(pre(text));
      }
    } else {
      wrap.append(pre(contextNear(text, afterHunk ? "after" : "before").text));
    }
    return wrap;
  }

  private hunkNode(
    part: Extract<ResolverPart, { kind: "hunk" }>,
    state: ResolverState,
  ): HTMLElement {
    const { index, hunk } = part;
    const section = document.createElement("section");
    section.className = "cr-hunk";
    section.dataset.testid = "cr-hunk";
    section.dataset.index = String(index);
    section.tabIndex = -1;
    section.setAttribute("aria-label", `Conflict ${String(index + 1)} of ${String(state.count)}`);
    section.addEventListener("focusin", () => {
      if (state.current === index) return;
      state.current = index;
      this.refresh();
    });

    const bar = document.createElement("div");
    bar.className = "cr-hunk-bar";
    const heading = document.createElement("span");
    heading.className = "cr-hunk-title";
    heading.textContent = `Conflict ${String(index + 1)} of ${String(state.count)}`;
    const buttons = {
      ours: button("Accept ours", "cr-accept-ours", () => {
        this.accept(index, "ours");
      }),
      theirs: button("Accept theirs", "cr-accept-theirs", () => {
        this.accept(index, "theirs");
      }),
      both: button("Accept both", "cr-accept-both", () => {
        this.accept(index, "both");
      }),
    };
    buttons.ours.title = "Take our side (Alt+1)";
    buttons.theirs.title = "Take their side (Alt+2)";
    buttons.both.title = "Take ours, then theirs (Alt+3)";
    bar.append(heading, buttons.ours, buttons.theirs, buttons.both);

    const ours = pane("ours", `Ours (${hunk.oursLabel})`);
    const ourText = document.createElement("pre");
    ourText.className = "cr-text";
    ourText.dataset.testid = "cr-ours";
    ourText.textContent = hunk.ours;
    ours.append(ourText);

    const result = pane("result", "Result");
    const area = document.createElement("textarea");
    area.className = "cr-text";
    area.dataset.testid = "cr-result";
    area.spellcheck = false;
    area.placeholder = "Not resolved: accept a side, or type the result here.";
    area.setAttribute("aria-label", `Result of conflict ${String(index + 1)}`);
    area.addEventListener("input", () => {
      state.edit(index, area.value);
      this.refresh();
    });
    result.append(area);

    const theirs = pane("theirs", `Theirs (${hunk.theirsLabel})`);
    const theirText = document.createElement("pre");
    theirText.className = "cr-text";
    theirText.dataset.testid = "cr-theirs";
    theirText.textContent = hunk.theirs;
    theirs.append(theirText);

    const panes = document.createElement("div");
    panes.className = "cr-panes";
    panes.append(ours, result, theirs);
    section.append(bar, panes);
    this.views[index] = { section, result: area, buttons };
    return section;
  }

  private accept(index: number, side: "ours" | "theirs" | "both"): void {
    const state = this.state;
    if (!state || !this.views[index]) return;
    state.accept(index, side);
    state.current = index;
    this.refresh();
  }

  /** Draws what the state says: the results, the buttons, the status line. */
  private refresh(): void {
    const state = this.state;
    if (!state) return;
    this.views.forEach((view, index) => {
      const result = state.result(index);
      // The text area belongs to the user while they type in it.
      if (result !== null && view.result.value !== result) view.result.value = result;
      const accepted = state.acceptedAs(index);
      view.section.classList.toggle("current", index === state.current);
      view.section.dataset.resolved = String(result !== null);
      for (const side of ["ours", "theirs", "both"] as const) {
        view.buttons[side].setAttribute("aria-pressed", String(accepted === side));
      }
    });
    const left = state.unresolved;
    this.status.textContent =
      `Conflict ${String(state.current + 1)} of ${String(state.count)}, ` +
      (left === 0 ? "all resolved" : `${String(left)} unresolved`);
    this.previous.disabled = state.count < 2;
    this.next.disabled = state.count < 2;
    this.resolve.disabled = !state.complete || this.busy;
    this.resolve.title = state.complete
      ? "Write the result and stage the file (Ctrl+Enter)"
      : "Settle every conflict first";
  }

  private go(direction: 1 | -1): void {
    const state = this.state;
    if (!state) return;
    this.focusHunk(state.step(direction));
  }

  private focusHunk(index: number): void {
    const state = this.state;
    const view = this.views[index];
    if (!state || !view) return;
    state.current = index;
    this.refresh();
    view.section.scrollIntoView({ block: "nearest" });
    view.section.focus();
  }

  private onKey(event: KeyboardEvent): void {
    const state = this.state;
    if (!state) return;
    // Not F7: the workbench binds it (Step Into) in the capture phase, so a
    // dialog never sees it. Alt+1/2/3 are claimed with `data-own-keys`;
    // Alt+Up/Down and Ctrl+Enter have no global binding.
    if (event.altKey && (event.key === "ArrowDown" || event.key === "ArrowUp")) {
      event.preventDefault();
      this.go(event.key === "ArrowDown" ? 1 : -1);
    } else if (event.altKey && ["Digit1", "Digit2", "Digit3"].includes(event.code)) {
      event.preventDefault();
      const side = (["ours", "theirs", "both"] as const)[Number(event.code.slice(-1)) - 1];
      if (side) this.accept(state.current, side);
    } else if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
      event.preventDefault();
      void this.markResolved();
    }
  }

  /** Has Rust write the file with the chosen results, then stage it. */
  private async markResolved(): Promise<void> {
    const resolutions = this.state?.resolutions();
    if (!resolutions || this.busy) return;
    this.busy = true;
    this.refresh();
    try {
      unwrap(await commands.gitResolveConflict(this.path, resolutions));
      unwrap(await commands.gitStage([this.path]));
      this.host.reloadOpen(this.path);
      this.host.notify(`Resolved and staged ${this.path}.`);
      this.close();
    } catch (error: unknown) {
      this.showError(errorMessage(error));
    } finally {
      this.busy = false;
      this.refresh();
    }
  }
}
