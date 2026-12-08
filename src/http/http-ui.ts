// The HTTP client from the editor: sends the request of a gutter icon or
// Ctrl+Enter, shows the answer in the Response window, remembers the chosen
// environment and the last responses of each file. Rust parses, resolves and
// sends; this routes commands and events.
import type { DocModel } from "../editor/doc-model";
import type { EditorPane } from "../editor/editor-pane";
import {
  commands,
  type HttpBody,
  type HttpRequestMark,
  type HttpRunFinished,
} from "../ipc/bindings";
import { errorMessage } from "../ipc/result";
import { History, type HttpEntry } from "./http-model";
import { HttpWindow } from "./http-window";

export interface HttpHost {
  notify(message: string): void;
  activePane(): EditorPane | null;
  /** Shows the window and hides the other bottom windows. */
  showBottom(element: HTMLElement | null): void;
  focusEditor(): void;
}

export class HttpUi {
  readonly window: HttpWindow;
  private environment: string | null = null;
  private readonly history = new History();
  private shown: HttpEntry | null = null;
  private pretty = true;
  private bodyText = "";
  /** The active file at the last `activeChanged`. */
  private activePath: string | null = null;
  /** Finished events that arrived before `http_run` returned the id. */
  private readonly early = new Map<number, HttpRunFinished>();
  private readonly started = new Map<number, HttpEntry>();

  constructor(private readonly host: HttpHost) {
    this.window = new HttpWindow({
      cancel: (id) => {
        void commands.httpCancel(id);
      },
      selectEnvironment: (name) => {
        this.environment = name;
        void commands.setHttpEnvironment(name);
      },
      selectEntry: (id) => {
        const entry = this.history.find(id);
        if (entry) this.show(entry);
      },
      setPretty: (pretty) => {
        this.pretty = pretty;
        if (this.shown) void this.loadBody(this.shown);
      },
      copy: () => {
        this.copyBody();
      },
      save: (id, path) => {
        void this.save(id, path);
      },
      onHide: () => {
        this.host.focusEditor();
      },
    });
  }

  /** Opens the window on the latest response of the active file. */
  open(): void {
    this.host.showBottom(this.window.element);
    this.window.show();
    const doc = this.host.activePane()?.doc;
    if (doc?.language === "HTTP") {
      void this.refreshEnvironments(doc);
      const latest = this.history.of(doc.path)[0];
      if (latest && this.shown?.path !== doc.path) this.show(latest);
    }
    if (!this.shown) this.show(null);
  }

  /** After a switch to another `.http` file, the picker lists its environments. */
  activeChanged(): void {
    const doc = this.host.activePane()?.doc;
    const path = doc?.path ?? null;
    if (path === this.activePath) return;
    this.activePath = path;
    if (!this.window.element.hidden && doc?.language === "HTTP") {
      void this.refreshEnvironments(doc);
    }
  }

  /** Sends the request at a one-based line of the pane's document. */
  async run(pane: EditorPane, line: number, mark: HttpRequestMark): Promise<void> {
    const doc = pane.doc;
    try {
      await doc.flush();
      await this.refreshEnvironments(doc);
      this.open();
      const result = await commands.httpRun({
        docId: doc.docId,
        line,
        environment: this.environment,
        timeoutMs: null,
        maxRedirects: null,
      });
      if (result.status === "error") {
        this.host.notify(result.error.message);
        this.window.setBody(-1, null);
        this.show(this.failed(doc, mark, result.error.message));
        return;
      }
      const entry: HttpEntry = {
        id: result.data.id,
        path: doc.path,
        method: mark.method,
        title: mark.title ?? null,
        environment: this.environment,
        state: "running",
        response: null,
        error: null,
        startedAt: Date.now(),
      };
      this.started.set(entry.id, entry);
      this.discard(this.history.add(entry));
      this.show(entry);
      const early = this.early.get(entry.id);
      if (early) {
        this.early.delete(entry.id);
        this.onFinished(early);
      }
    } catch (error) {
      this.host.notify(errorMessage(error));
    }
  }

  /** `http-finished-event`. */
  onFinished(event: HttpRunFinished): void {
    const entry = this.started.get(event.id);
    if (!entry) {
      this.early.set(event.id, event);
      return;
    }
    this.started.delete(event.id);
    entry.response = event.response ?? null;
    entry.error = event.error ?? null;
    entry.state = event.response ? "done" : "failed";
    if (this.shown?.id === entry.id) this.show(entry);
    else this.refreshHistory();
  }

  /** A request that was refused before it left: shown, but not in the history. */
  private failed(doc: DocModel, mark: HttpRequestMark, message: string): HttpEntry {
    return {
      id: -1,
      path: doc.path,
      method: mark.method,
      title: mark.title ?? null,
      environment: this.environment,
      state: "failed",
      response: null,
      error: { kind: "invalidRequest", message, redirects: [] },
      startedAt: Date.now(),
    };
  }

  private show(entry: HttpEntry | null): void {
    this.shown = entry;
    this.bodyText = "";
    this.window.showEntry(entry);
    this.refreshHistory();
    if (entry?.response && entry.response.kind !== "binary") void this.loadBody(entry);
  }

  private refreshHistory(): void {
    const path = this.shown?.path ?? this.host.activePane()?.doc.path ?? "";
    this.window.setHistory(this.history.of(path), this.shown?.id ?? null);
  }

  /** Rust forgets the chosen environment when a project opens; so does the picker. */
  projectOpened(): void {
    this.activePath = null;
    this.environment = null;
    this.window.setEnvironments([], null, null);
  }

  private async loadBody(entry: HttpEntry): Promise<void> {
    const result = await commands.httpBody(entry.id, this.pretty);
    if (this.shown?.id !== entry.id) return;
    if (result.status === "error") {
      this.window.setBody(entry.id, null, result.error.message);
      return;
    }
    const body: HttpBody = result.data;
    this.bodyText = body.text;
    this.window.setBody(entry.id, body);
  }

  private async refreshEnvironments(doc: DocModel): Promise<void> {
    const result = await commands.httpEnvironments(doc.docId);
    // A later switch to another `.http` file has its own answer.
    const active = this.host.activePane()?.doc;
    if (active?.language === "HTTP" && active.docId !== doc.docId) return;
    if (result.status === "error") {
      this.window.setEnvironments([], null, result.error.message);
      return;
    }
    const { names, error } = result.data;
    if (this.environment !== null && !names.includes(this.environment)) {
      this.environment = null;
      void commands.setHttpEnvironment(null);
    }
    this.window.setEnvironments(names, this.environment, error ?? null);
  }

  private copyBody(): void {
    if (this.bodyText === "") return;
    navigator.clipboard.writeText(this.bodyText).then(
      () => {
        this.window.setSaveMessage("Copied.", false);
        this.host.notify("Response body copied.");
      },
      (error: unknown) => {
        this.host.notify(errorMessage(error));
      },
    );
  }

  private async save(id: number, path: string): Promise<void> {
    const result = await commands.httpSaveBody(id, path);
    if (result.status === "error") {
      this.window.setSaveMessage(result.error.message, true);
      return;
    }
    this.window.setSaveMessage(`Saved to ${path}.`, false);
    this.host.notify(`Response saved to ${path}.`);
  }

  private discard(dropped: readonly HttpEntry[]): void {
    for (const entry of dropped) {
      this.started.delete(entry.id);
      void commands.httpDiscard(entry.id);
    }
  }
}
