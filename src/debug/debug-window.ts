// The Debug tool window: call stack, variables, watches and a console. Rust
// owns every value (scopes, children, evaluation, watch results); this only
// shows what it is told and asks for more when a node is expanded.
import type {
  DebugEvaluation,
  DebugFrame_Deserialize as DebugFrame,
  DebugScope,
  DebugVariable_Deserialize as DebugVariable,
  DebugVariablesPage,
  DebugWatch_Deserialize as DebugWatch,
} from "../ipc/bindings";
import { VirtualList } from "../ui/virtual-list";

/** What the window asks of the debugger. */
export interface DebugWindowActions {
  selectFrame(index: number): void;
  /** Resume, steps, pause or stop. */
  command(action: "resume" | "stepOver" | "stepInto" | "stepOut" | "pause" | "stop"): void;
  loadChildren(variablesRef: string, start: number): Promise<DebugVariablesPage>;
  evaluate(expression: string): Promise<DebugEvaluation>;
  addWatch(expression: string): Promise<readonly DebugWatch[]>;
  removeWatch(index: number): Promise<readonly DebugWatch[]>;
  onHide(): void;
  /** The keymap's shortcut text for a toolbar action (platform specific). */
  shortcut(action: "resume" | "stepOver" | "stepInto" | "stepOut" | "pause" | "stop"): string;
}

type Phase = "none" | "running" | "paused";

interface Node {
  variable: DebugVariable;
  depth: number;
  expanded: boolean;
  /** `null` until the first page was read. */
  children: Node[] | null;
  total: number;
  loading: boolean;
  error: string | null;
}

const FRAME_ROW = 22;
const MAX_CONSOLE_LINES = 500;

function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className: string,
  testid?: string,
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  node.className = className;
  if (testid) node.dataset.testid = testid;
  return node;
}

function iconButton(label: string, glyph: string, testid: string, title: string) {
  const button = el("button", "toolbar-button debug-button", testid);
  button.type = "button";
  button.textContent = glyph;
  button.title = title;
  button.setAttribute("aria-label", label);
  return button;
}

export class DebugWindow {
  readonly element = el("section", "tool-window debug-window", "debug-window");
  private phase: Phase = "none";
  private readonly status = el("span", "debug-status", "debug-status");
  private readonly frames: VirtualList<DebugFrame>;
  private frameData: readonly DebugFrame[] = [];
  private readonly variables = el("div", "debug-variables", "debug-variables");
  private roots: Node[] = [];
  private readonly watchList = el("div", "debug-watches", "debug-watches");
  private readonly watchInput = document.createElement("input");
  private readonly consoleLog = el("div", "debug-console-log", "debug-console-log");
  private readonly consoleInput = document.createElement("input");
  private readonly buttons = new Map<string, HTMLButtonElement>();
  /** Bumped at each stop: answers for an older stop are dropped. */
  private epoch = 0;

  constructor(private readonly actions: DebugWindowActions) {
    this.element.setAttribute("aria-label", "Debug");
    this.element.hidden = true;
    this.element.tabIndex = -1;
    this.element.dataset.state = "none";

    const header = el("div", "tool-window-header");
    const title = el("span", "tool-window-title");
    title.textContent = "Debug";
    const toolbar = el("div", "debug-toolbar");
    for (const [action, glyph, label] of [
      ["resume", "▶", "Resume Program"],
      ["stepOver", "⤼", "Step Over"],
      ["stepInto", "↓", "Step Into"],
      ["stepOut", "↑", "Step Out"],
      ["pause", "⏸", "Pause Program"],
      ["stop", "■", "Stop"],
    ] as const) {
      const key = this.actions.shortcut(action);
      const button = iconButton(label, glyph, `debug-${action}`, key ? `${label} (${key})` : label);
      button.addEventListener("click", () => {
        this.actions.command(action);
      });
      this.buttons.set(action, button);
      toolbar.append(button);
    }
    const start = el("div", "terminal-header-start");
    start.append(title, toolbar, this.status);
    const close = el("button", "tool-window-close");
    close.type = "button";
    close.textContent = "×";
    close.setAttribute("aria-label", "Hide Debug");
    close.addEventListener("click", () => {
      this.hide();
    });
    header.append(start, close);

    // Call stack
    this.frames = new VirtualList<DebugFrame>(
      FRAME_ROW,
      (frame) => this.renderFrame(frame),
      (frame) => {
        const index = this.frameData.indexOf(frame);
        if (index >= 0) this.actions.selectFrame(index);
      },
      "debug-frames",
    );
    const framesPane = this.pane("Call Stack", this.frames.element, "debug-pane-frames");

    // Variables
    const variablesPane = this.pane("Variables", this.variables, "debug-pane-variables");

    // Watches and console share the right column.
    this.watchInput.type = "text";
    this.watchInput.className = "popup-input debug-input";
    this.watchInput.placeholder = "Add watch";
    this.watchInput.dataset.testid = "debug-watch-input";
    this.watchInput.spellcheck = false;
    this.watchInput.addEventListener("keydown", (event) => {
      if (event.key !== "Enter") return;
      event.preventDefault();
      const expression = this.watchInput.value.trim();
      if (expression === "") return;
      this.watchInput.value = "";
      void this.actions.addWatch(expression).then((list) => {
        this.setWatches(list);
      });
    });
    const watchesPane = this.pane("Watches", this.watchList, "debug-pane-watches", this.watchInput);

    this.consoleInput.type = "text";
    this.consoleInput.className = "popup-input debug-input";
    this.consoleInput.placeholder = "Evaluate expression";
    this.consoleInput.dataset.testid = "debug-console-input";
    this.consoleInput.spellcheck = false;
    this.consoleInput.addEventListener("keydown", (event) => {
      if (event.key !== "Enter") return;
      event.preventDefault();
      const expression = this.consoleInput.value.trim();
      if (expression === "") return;
      this.consoleInput.value = "";
      void this.evaluate(expression);
    });
    const consolePane = this.pane(
      "Console",
      this.consoleLog,
      "debug-pane-console",
      this.consoleInput,
    );

    const side = el("div", "debug-side");
    side.append(watchesPane, consolePane);
    const body = el("div", "debug-body");
    body.append(framesPane, variablesPane, side);
    this.element.append(header, body);
    this.render();
  }

  private pane(
    title: string,
    content: HTMLElement,
    testid: string,
    footer?: HTMLElement,
  ): HTMLElement {
    const pane = el("div", "debug-pane", testid);
    const heading = el("div", "debug-pane-title");
    heading.textContent = title;
    pane.append(heading, content);
    if (footer) pane.append(footer);
    return pane;
  }

  get visible(): boolean {
    return !this.element.hidden;
  }

  hasFocus(): boolean {
    return this.element.contains(document.activeElement);
  }

  show(): void {
    this.element.hidden = false;
    this.element.focus();
  }

  hide(): void {
    this.element.hidden = true;
    this.actions.onHide();
  }

  // States

  /** No session: everything is cleared. */
  setNone(): void {
    this.phase = "none";
    this.epoch++;
    this.frameData = [];
    this.roots = [];
    this.render();
  }

  setRunning(): void {
    this.phase = "running";
    this.epoch++;
    this.frameData = [];
    this.roots = [];
    this.render();
  }

  setPaused(frames: readonly DebugFrame[], watches: readonly DebugWatch[]): void {
    this.phase = "paused";
    this.epoch++;
    this.frameData = frames;
    this.roots = [];
    this.setWatches(watches);
    this.render();
  }

  /** The id of the stop the scopes and variables belong to. */
  get currentEpoch(): number {
    return this.epoch;
  }

  /** Scopes of the selected frame; the first (innermost) opens at once. */
  setScopes(scopes: readonly DebugScope[]): void {
    this.roots = scopes.map((scope) => ({
      variable: {
        name: scope.name,
        value: "",
        typeName: scope.kind,
        variablesRef: scope.variablesRef,
        evaluateName: null,
      },
      depth: 0,
      expanded: false,
      children: null,
      total: 0,
      loading: false,
      error: null,
    }));
    this.renderVariables();
    const first = this.roots[0];
    if (first) void this.expand(first);
  }

  setWatches(list: readonly DebugWatch[]): void {
    this.watchList.replaceChildren();
    list.forEach((watch, index) => {
      const row = el("div", "debug-watch", "debug-watch");
      const name = el("span", "debug-name");
      name.textContent = watch.expression;
      const value = el("span", "debug-value");
      const result = watch.result;
      if (!result) {
        value.textContent = "…";
        value.classList.add("debug-muted");
      } else if (result.kind === "value") {
        value.textContent = result.variable.value;
        value.title = result.variable.typeName;
      } else {
        value.textContent = result.message;
        value.classList.add("debug-error");
        value.dataset.testid = "debug-watch-error";
      }
      const remove = el("button", "tool-window-close debug-remove", "debug-watch-remove");
      remove.type = "button";
      remove.textContent = "×";
      remove.setAttribute("aria-label", `Remove watch ${watch.expression}`);
      remove.addEventListener("click", () => {
        void this.actions.removeWatch(index).then((next) => {
          this.setWatches(next);
        });
      });
      row.append(name, value, remove);
      this.watchList.append(row);
    });
  }

  // Rendering

  private render(): void {
    this.element.dataset.state = this.phase;
    this.status.textContent =
      this.phase === "paused" ? "Paused" : this.phase === "running" ? "Running…" : "No session";
    const paused = this.phase === "paused";
    for (const [action, button] of this.buttons) {
      button.disabled =
        action === "pause"
          ? this.phase !== "running"
          : action === "stop"
            ? this.phase === "none"
            : !paused;
    }
    this.frames.setItems(this.frameData);
    this.renderVariables();
  }

  private renderFrame(frame: DebugFrame): HTMLElement {
    const row = el("div", "debug-frame", "debug-frame");
    row.classList.toggle("debug-library", frame.isLibrary);
    row.dataset.library = String(frame.isLibrary);
    const name = el("span", "debug-name");
    name.textContent = frame.name === "" ? "(anonymous)" : frame.name;
    const where = el("span", "debug-where");
    where.textContent = `${frame.location.pathOrScript}:${String(frame.location.line + 1)}`;
    row.append(name, where);
    return row;
  }

  private renderVariables(): void {
    this.variables.replaceChildren();
    if (this.phase !== "paused") {
      const note = el("div", "tool-window-empty");
      note.textContent = this.phase === "running" ? "Running…" : "No debug session.";
      this.variables.append(note);
      return;
    }
    const visit = (node: Node): void => {
      this.variables.append(this.renderNode(node));
      if (!node.expanded || !node.children) return;
      for (const child of node.children) visit(child);
      if (node.error) {
        const error = el("div", "debug-row debug-error");
        error.textContent = node.error;
        this.variables.append(error);
      }
      if (node.children.length < node.total) {
        const more = el("button", "debug-more", "debug-more");
        more.type = "button";
        more.style.paddingLeft = `${String(8 + (node.depth + 1) * 14)}px`;
        more.textContent = `Show more (${String(node.total - node.children.length)})`;
        more.addEventListener("click", () => {
          void this.loadMore(node);
        });
        this.variables.append(more);
      }
    };
    for (const root of this.roots) visit(root);
  }

  private renderNode(node: Node): HTMLElement {
    const row = el("div", "debug-row", "debug-variable");
    row.style.paddingLeft = `${String(8 + node.depth * 14)}px`;
    row.dataset.name = node.variable.name;
    const expandable = (node.variable.variablesRef ?? null) !== null;
    const chevron = el("span", "debug-chevron");
    chevron.textContent = expandable ? (node.expanded ? "▾" : "▸") : "";
    const name = el("span", "debug-name");
    name.textContent = node.variable.name;
    row.append(chevron, name);
    if (node.variable.value !== "") {
      const value = el("span", "debug-value");
      value.textContent = node.variable.value;
      value.title = node.variable.typeName;
      row.append(value);
    }
    if (expandable) {
      row.classList.add("debug-expandable");
      row.addEventListener("click", () => {
        if (node.expanded) {
          node.expanded = false;
          this.renderVariables();
        } else {
          void this.expand(node);
        }
      });
    }
    return row;
  }

  private async expand(node: Node): Promise<void> {
    const ref = node.variable.variablesRef ?? null;
    if (ref === null) return;
    node.expanded = true;
    if (node.children === null) await this.loadMore(node);
    else this.renderVariables();
  }

  private async loadMore(node: Node): Promise<void> {
    const ref = node.variable.variablesRef ?? null;
    if (ref === null || node.loading) return;
    const epoch = this.epoch;
    node.loading = true;
    try {
      const page = await this.actions.loadChildren(ref, node.children?.length ?? 0);
      if (epoch !== this.epoch) return;
      node.total = page.total;
      node.children = [
        ...(node.children ?? []),
        ...page.variables.map((variable) => ({
          variable,
          depth: node.depth + 1,
          expanded: false,
          children: null,
          total: 0,
          loading: false,
          error: null,
        })),
      ];
    } catch (error: unknown) {
      if (epoch !== this.epoch) return;
      node.children ??= [];
      node.error = error instanceof Error ? error.message : String(error);
    } finally {
      node.loading = false;
    }
    this.renderVariables();
  }

  // Console

  private async evaluate(expression: string): Promise<void> {
    this.log(`> ${expression}`, "debug-console-input-line");
    if (this.phase !== "paused") {
      this.log("The program is not paused.", "debug-error");
      return;
    }
    try {
      const result = await this.actions.evaluate(expression);
      if (result.kind === "value") this.log(result.variable.value, "debug-console-result");
      else this.log(result.message, "debug-error");
    } catch (error: unknown) {
      this.log(error instanceof Error ? error.message : String(error), "debug-error");
    }
  }

  private log(text: string, className: string): void {
    const line = el("div", `debug-console-line ${className}`, "debug-console-line");
    line.textContent = text;
    this.consoleLog.append(line);
    while (this.consoleLog.childElementCount > MAX_CONSOLE_LINES) {
      this.consoleLog.firstElementChild?.remove();
    }
    this.consoleLog.scrollTop = this.consoleLog.scrollHeight;
  }

  /** Marks a frame as the selected one (a click, or the first at a stop). */
  highlightFrame(): void {
    this.frames.move(0);
  }
}
