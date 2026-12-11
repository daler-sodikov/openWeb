// TODO tool window: markers in comments grouped by file (virtualized), with a
// scope and a pattern filter. Rust finds the markers; this lists them and
// opens one at its line on a double click or Enter.
import "../styles/todo.css";
import { commands, type DocId, type TodoFile, type TodoScope } from "../ipc/bindings";
import { bindListKeys } from "../popup/popup";
import { VirtualList } from "../ui/virtual-list";
import { itemCount, patternChoices, type TodoRow, todoRows } from "./todo-model";

/** Files per request while paging through the whole list. */
const PAGE_FILES = 200;
/** Wait for bursts of events (a save touches several files) before reloading. */
const REFRESH_DEBOUNCE_MS = 120;

const SCOPES: readonly { value: TodoScope; label: string }[] = [
  { value: "project", label: "Project" },
  { value: "openFiles", label: "Open files" },
  { value: "currentFile", label: "Current file" },
];

export interface TodoWindowHost {
  openLocation(path: string, line: number, column: number): void;
  /** The document of the focused editor, for the current-file scope. */
  currentDocId(): DocId | null;
}

export class TodoWindow {
  readonly element: HTMLElement;
  private readonly title = document.createElement("span");
  private readonly scopeSelect = document.createElement("select");
  private readonly patternSelect = document.createElement("select");
  private readonly note = document.createElement("div");
  private readonly empty = document.createElement("div");
  private readonly list: VirtualList<TodoRow>;
  private files: readonly TodoFile[] = [];
  /** Null until the first answer says which scope the settings ask for. */
  private scope: TodoScope | null = null;
  private pattern: number | null = null;
  private generation = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;
  /** Set by a mouse press on a row, so the list's own activation does not open it. */
  private pointerPress = false;

  constructor(private readonly host: TodoWindowHost) {
    this.element = document.createElement("section");
    this.element.className = "tool-window todo-window";
    this.element.dataset.testid = "todo";
    this.element.setAttribute("aria-label", "TODO");
    this.element.hidden = true;
    this.element.tabIndex = -1;

    const header = document.createElement("div");
    header.className = "tool-window-header";
    this.title.className = "tool-window-title";
    this.scopeSelect.className = "todo-filter";
    this.scopeSelect.dataset.testid = "todo-scope";
    this.scopeSelect.setAttribute("aria-label", "Scope");
    for (const { value, label } of SCOPES) {
      const option = document.createElement("option");
      option.value = value;
      option.textContent = label;
      this.scopeSelect.append(option);
    }
    this.scopeSelect.addEventListener("change", () => {
      this.scope = this.scopeSelect.value as TodoScope;
      this.refresh();
    });
    this.patternSelect.className = "todo-filter";
    this.patternSelect.dataset.testid = "todo-pattern";
    this.patternSelect.setAttribute("aria-label", "Pattern");
    this.patternSelect.addEventListener("change", () => {
      this.pattern = this.patternSelect.value === "" ? null : Number(this.patternSelect.value);
      this.render();
    });
    const close = document.createElement("button");
    close.type = "button";
    close.className = "tool-window-close";
    close.textContent = "×";
    close.setAttribute("aria-label", "Hide TODO");
    close.addEventListener("click", () => {
      this.toggle(false);
    });
    const filters = document.createElement("div");
    filters.className = "todo-filters";
    filters.append(this.scopeSelect, this.patternSelect, close);
    header.append(this.title, filters);

    this.list = new VirtualList<TodoRow>(
      22,
      (row) => this.renderRow(row),
      (row) => {
        if (this.pointerPress) {
          this.pointerPress = false;
          return;
        }
        this.open(row);
      },
      "todo-list",
    );
    this.note.className = "todo-note";
    this.note.dataset.testid = "todo-note";
    this.note.hidden = true;
    this.empty.className = "tool-window-empty";
    this.empty.dataset.testid = "todo-empty";
    this.element.append(header, this.note, this.list.element, this.empty);
    bindListKeys(this.element, this.list);
    this.render();
  }

  get visible(): boolean {
    return !this.element.hidden;
  }

  toggle(show = !this.visible): void {
    this.element.hidden = !show;
    if (show) {
      this.refresh();
      this.element.focus();
    }
  }

  /** Markers changed on disk (`todo-changed-event`) or in an open editor. */
  changed(): void {
    if (this.visible) this.refreshSoon();
  }

  /** Text changed in an editor: only the open-file scopes read unsaved text. */
  edited(): void {
    if (this.visible && this.scope !== "project") this.refreshSoon();
  }

  /** Forgets the list, e.g. when the project closes. */
  reset(): void {
    this.generation++;
    clearTimeout(this.timer);
    this.files = [];
    this.scope = null;
    this.pattern = null;
    this.render();
  }

  private refreshSoon(): void {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => {
      this.refresh();
    }, REFRESH_DEBOUNCE_MS);
  }

  private refresh(): void {
    clearTimeout(this.timer);
    const generation = ++this.generation;
    void this.load(generation);
  }

  private async load(generation: number): Promise<void> {
    const files: TodoFile[] = [];
    let offset = 0;
    let scope: TodoScope | null = this.scope;
    let indexing: boolean;
    let invalid: string[];
    for (;;) {
      const result = await commands.todoList({
        scope,
        docId: this.host.currentDocId(),
        offset,
        limit: PAGE_FILES,
      });
      if (generation !== this.generation) return;
      if (result.status === "error") {
        this.showNote(result.error.message);
        return;
      }
      const page = result.data;
      files.push(...page.files);
      scope = page.scope;
      indexing = page.indexing;
      invalid = page.invalidPatterns;
      if (page.nextOffset === null) break;
      offset = page.nextOffset;
    }
    this.files = files;
    this.scope = scope;
    this.scopeSelect.value = scope;
    const notes = [];
    if (indexing) notes.push("Indexing: the project list is not complete yet.");
    if (invalid.length > 0) notes.push(`Invalid patterns: ${invalid.join(", ")}`);
    this.showNote(notes.join(" "));
    this.render();
  }

  private showNote(text: string): void {
    this.note.textContent = text;
    this.note.hidden = text === "";
  }

  private render(): void {
    const choices = patternChoices(this.files);
    if (this.pattern !== null && !choices.some((c) => c.pattern === this.pattern)) {
      this.pattern = null;
    }
    const options = [new Option("All patterns", "")];
    for (const choice of choices) options.push(new Option(choice.label, String(choice.pattern)));
    this.patternSelect.replaceChildren(...options);
    this.patternSelect.value = this.pattern === null ? "" : String(this.pattern);

    const rows = todoRows(this.files, this.pattern);
    const total = itemCount(rows);
    this.title.textContent = total > 0 ? `TODO (${String(total)})` : "TODO";
    this.empty.textContent =
      this.scope === "currentFile" && this.host.currentDocId() === null
        ? "No file is open."
        : "No TODO items found.";
    this.empty.hidden = total > 0;
    this.element.dataset.total = String(total);
    this.list.setItems(rows);
  }

  private open(row: TodoRow): void {
    if (row.kind === "item") this.host.openLocation(row.path, row.item.line, row.item.column);
    else this.host.openLocation(row.path, 0, 0);
  }

  private renderRow(row: TodoRow): HTMLElement {
    const el = document.createElement("div");
    el.addEventListener("mousedown", () => {
      this.pointerPress = true;
    });
    el.addEventListener("dblclick", () => {
      this.open(row);
    });
    if (row.kind === "file") {
      el.className = "todo-file";
      el.dataset.testid = "todo-file";
      el.dataset.path = row.path;
      const name = document.createElement("span");
      name.className = "todo-file-name";
      name.textContent = row.path;
      const count = document.createElement("span");
      count.className = "todo-count";
      count.textContent = `${String(row.count)} ${row.count === 1 ? "item" : "items"}`;
      el.append(name, count);
      return el;
    }
    el.className = "todo-item";
    el.dataset.testid = "todo-item";
    el.dataset.path = row.path;
    el.dataset.line = String(row.item.line + 1);
    el.dataset.tag = row.item.tag;
    const text = document.createElement("span");
    text.className = "todo-text";
    text.textContent = row.item.text;
    const where = document.createElement("span");
    where.className = "todo-location";
    where.textContent = `${String(row.item.line + 1)}:${String(row.item.column + 1)}`;
    el.append(text, where);
    return el;
  }
}
