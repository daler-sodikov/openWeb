// Response tool window: status, time and size, the environment picker, Headers
// and Body tabs (large bodies virtualized), copy, save, Cancel while a request
// runs, and the last responses of the file. It draws what Rust sent.
import type { HttpBody } from "../ipc/bindings";
import { VirtualList } from "../ui/virtual-list";
import {
  bodyRows,
  defaultSaveName,
  formatMillis,
  formatSize,
  historyLabel,
  type HttpEntry,
  statusClass,
  statusText,
} from "./http-model";

export interface HttpWindowHost {
  /** Cancels the request in flight. */
  cancel(id: number): void;
  /** The environment picker changed (`null`: none). */
  selectEnvironment(name: string | null): void;
  /** A history entry was chosen. */
  selectEntry(id: number): void;
  /** Whether the body is shown pretty-printed changed. */
  setPretty(pretty: boolean): void;
  /** Copy the shown body. */
  copy(): void;
  /** Write the body to a project-relative or absolute path. */
  save(id: number, path: string): void;
  /** The window hid itself. */
  onHide(): void;
}

const ROW_HEIGHT = 18;
type Tab = "body" | "headers";

function button(label: string, testid: string, title: string): HTMLButtonElement {
  const b = document.createElement("button");
  b.type = "button";
  b.className = "run-action";
  b.dataset.testid = testid;
  b.textContent = label;
  b.title = title;
  return b;
}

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

export class HttpWindow {
  readonly element: HTMLElement;
  private readonly environment: HTMLSelectElement;
  private readonly history: HTMLSelectElement;
  private readonly status: HTMLElement;
  private readonly meta: HTMLElement;
  private readonly cancelButton: HTMLButtonElement;
  private readonly copyButton: HTMLButtonElement;
  private readonly saveButton: HTMLButtonElement;
  private readonly prettyButton: HTMLButtonElement;
  private readonly saveForm: HTMLFormElement;
  private readonly saveInput: HTMLInputElement;
  private readonly saveMessage: HTMLElement;
  private readonly tabButtons = new Map<Tab, HTMLButtonElement>();
  private readonly note: HTMLElement;
  private readonly headers: HTMLElement;
  private readonly body: VirtualList<string>;
  private current: HttpEntry | null = null;
  private pretty = true;
  private ticker: number | undefined;

  constructor(private readonly host: HttpWindowHost) {
    this.element = el("section", "http-window", "http-window");
    this.element.hidden = true;
    this.element.setAttribute("aria-label", "Response");

    const toolbar = el("div", "run-toolbar http-toolbar");
    this.status = el("span", "http-status", "http-status");
    this.status.setAttribute("role", "status");
    this.meta = el("span", "http-meta", "http-meta");
    const envLabel = el("label", "http-env-label");
    envLabel.textContent = "Environment ";
    this.environment = el("select", "http-select", "http-env");
    this.environment.setAttribute("aria-label", "Environment");
    this.environment.addEventListener("change", () => {
      this.host.selectEnvironment(this.environment.value === "" ? null : this.environment.value);
    });
    envLabel.append(this.environment);
    this.history = el("select", "http-select", "http-history");
    this.history.setAttribute("aria-label", "Earlier responses of this file");
    this.history.addEventListener("change", () => {
      this.host.selectEntry(Number(this.history.value));
    });
    this.cancelButton = button("Cancel", "http-cancel", "Cancel the request (Escape)");
    this.cancelButton.addEventListener("click", () => {
      if (this.current?.state === "running") this.host.cancel(this.current.id);
    });
    this.prettyButton = button("Pretty", "http-pretty", "Show the body pretty-printed");
    this.prettyButton.setAttribute("aria-pressed", "true");
    this.prettyButton.addEventListener("click", () => {
      this.pretty = !this.pretty;
      this.prettyButton.setAttribute("aria-pressed", String(this.pretty));
      this.host.setPretty(this.pretty);
    });
    this.copyButton = button("Copy", "http-copy", "Copy the body");
    this.copyButton.addEventListener("click", () => {
      this.host.copy();
    });
    this.saveButton = button("Save…", "http-save", "Save the body to a file");
    this.saveButton.addEventListener("click", () => {
      this.toggleSave();
    });
    const close = button("×", "http-close", "Hide (Escape)");
    close.setAttribute("aria-label", "Hide the Response window");
    close.addEventListener("click", () => {
      this.hide();
    });
    toolbar.append(
      this.status,
      this.meta,
      envLabel,
      this.history,
      this.cancelButton,
      this.prettyButton,
      this.copyButton,
      this.saveButton,
      close,
    );

    this.saveForm = el("form", "http-save-form", "http-save-form");
    this.saveForm.hidden = true;
    this.saveInput = el("input", "http-save-input", "http-save-path");
    this.saveInput.type = "text";
    this.saveInput.setAttribute("aria-label", "File to save the response to");
    const ok = button("Save", "http-save-ok", "Write the file");
    ok.type = "submit";
    this.saveMessage = el("span", "http-save-message", "http-save-message");
    this.saveMessage.setAttribute("role", "status");
    this.saveForm.append(this.saveInput, ok, this.saveMessage);
    this.saveForm.addEventListener("submit", (event) => {
      event.preventDefault();
      if (this.current && this.saveInput.value.trim() !== "") {
        this.host.save(this.current.id, this.saveInput.value.trim());
      }
    });

    const tabs = el("div", "http-tabs");
    tabs.setAttribute("role", "tablist");
    for (const [tab, label] of [
      ["body", "Body"],
      ["headers", "Headers"],
    ] as const) {
      const b = button(label, `http-tab-${tab}`, `Show the ${label.toLowerCase()}`);
      b.setAttribute("role", "tab");
      b.addEventListener("click", () => {
        this.setTab(tab);
      });
      this.tabButtons.set(tab, b);
      tabs.append(b);
    }

    this.note = el("div", "http-note", "http-note");
    this.headers = el("div", "http-headers", "http-headers");
    this.body = new VirtualList<string>(
      ROW_HEIGHT,
      (row) => {
        const div = el("div", "http-row");
        div.style.height = `${String(ROW_HEIGHT)}px`;
        div.textContent = row.length === 0 ? " " : row;
        return div;
      },
      () => undefined,
      "http-body",
    );
    this.body.element.tabIndex = 0;
    this.body.element.setAttribute("aria-label", "Response body");
    const content = el("div", "http-content");
    content.append(this.note, this.headers, this.body.element);
    this.element.append(toolbar, this.saveForm, tabs, content);

    this.element.addEventListener("keydown", (event) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      if (this.current?.state === "running") this.host.cancel(this.current.id);
      else this.hide();
    });
    this.setTab("body");
    this.render();
  }

  get visible(): boolean {
    return !this.element.hidden;
  }

  show(): void {
    this.element.hidden = false;
  }

  hide(): void {
    this.element.hidden = true;
    this.host.onHide();
  }

  focusBody(): void {
    (this.cancelButton.disabled ? this.body.element : this.cancelButton).focus();
  }

  /** The names of the environments next to the file, and the one chosen. */
  setEnvironments(names: readonly string[], selected: string | null, error: string | null): void {
    this.environment.replaceChildren();
    const none = new Option("No environment", "");
    this.environment.append(none);
    for (const name of names) this.environment.append(new Option(name, name));
    this.environment.value = selected !== null && names.includes(selected) ? selected : "";
    this.environment.title = error ?? "";
    this.environment.disabled = names.length === 0;
  }

  setHistory(entries: readonly HttpEntry[], currentId: number | null): void {
    this.history.replaceChildren();
    for (const entry of entries) {
      this.history.append(new Option(historyLabel(entry), String(entry.id)));
    }
    if (currentId !== null) this.history.value = String(currentId);
    this.history.disabled = entries.length < 2;
  }

  /** Shows an entry (running, answered or failed). The body arrives with `setBody`. */
  showEntry(entry: HttpEntry | null): void {
    this.current = entry;
    window.clearInterval(this.ticker);
    this.ticker = undefined;
    if (entry?.state === "running") {
      this.ticker = window.setInterval(() => {
        this.renderStatus();
      }, 100);
    }
    this.saveMessage.textContent = "";
    this.render();
  }

  /** The text of the shown entry's body. */
  setBody(id: number, body: HttpBody | null, failure: string | null = null): void {
    if (this.current?.id !== id) return;
    this.body.setItems(body ? bodyRows(body.text) : []);
    this.note.textContent =
      failure ?? (body?.truncated ? "Only the start of the body is shown." : "");
    this.note.hidden = this.note.textContent === "";
    this.prettyButton.disabled = !body?.pretty;
  }

  /** The text a save or copy reports. */
  setSaveMessage(message: string, failed: boolean): void {
    this.saveMessage.textContent = message;
    this.saveMessage.dataset.state = failed ? "failed" : "ok";
    if (!failed) this.saveForm.hidden = true;
  }

  private toggleSave(): void {
    this.saveForm.hidden = !this.saveForm.hidden;
    if (!this.saveForm.hidden) {
      if (this.saveInput.value === "" && this.current?.response) {
        this.saveInput.value = defaultSaveName(this.current.response);
      }
      this.saveInput.focus();
      this.saveInput.select();
    }
  }

  private setTab(tab: Tab): void {
    for (const [name, b] of this.tabButtons) {
      b.setAttribute("aria-selected", String(name === tab));
      b.setAttribute("aria-pressed", String(name === tab));
    }
    this.headers.hidden = tab !== "headers";
    this.body.element.hidden = tab !== "body";
  }

  private renderStatus(): void {
    const entry = this.current;
    if (!entry) {
      this.status.textContent = "No response yet";
      this.status.dataset.state = "none";
      return;
    }
    this.status.textContent = statusText(entry);
    this.status.dataset.state =
      entry.state === "running"
        ? "running"
        : entry.response
          ? statusClass(entry.response.status)
          : "failed";
    if (entry.state === "running") {
      this.meta.textContent = formatMillis(Date.now() - entry.startedAt);
    } else if (entry.response) {
      this.meta.textContent = `${formatMillis(entry.response.timings.totalMs ?? 0)} · ${formatSize(entry.response.size ?? 0)}`;
    } else {
      this.meta.textContent = "";
    }
  }

  private render(): void {
    const entry = this.current;
    this.renderStatus();
    const running = entry?.state === "running";
    const response = entry?.response ?? null;
    this.cancelButton.disabled = !running;
    this.copyButton.disabled = response === null || response.kind === "binary";
    this.saveButton.disabled = !response;
    this.prettyButton.disabled = response?.kind !== "json";
    this.headers.replaceChildren();
    if (response) {
      for (const header of response.headers) {
        const row = el("div", "http-header");
        const name = el("span", "http-header-name");
        name.textContent = header.name;
        const value = el("span", "http-header-value");
        value.textContent = header.value;
        row.append(name, value);
        this.headers.append(row);
      }
    }
    if (!response) {
      this.body.setItems([]);
      this.note.textContent =
        entry?.error && entry.error.kind !== "cancelled" ? entry.error.message : "";
      this.note.hidden = this.note.textContent === "";
    } else if (response.kind === "binary") {
      this.body.setItems([]);
      this.note.textContent = `Binary body, ${formatSize(response.size ?? 0)}. Use Save to keep it.`;
      this.note.hidden = false;
    }
  }
}
