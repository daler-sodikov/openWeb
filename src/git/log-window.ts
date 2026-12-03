// Git log tool window: the commit graph of the repository (branches, tags,
// merges drawn from the lanes Rust computed), filtered by branch and author and
// loaded a page at a time as the list scrolls; or the flat history of the
// current file (following renames). Virtualized either way.
import {
  commands,
  type GitCommit,
  type GitGraphCursor,
  type GitGraphRev,
  type GitGraphRow,
} from "../ipc/bindings";
import { errorMessage, unwrap } from "../ipc/result";
import { VirtualList } from "../ui/virtual-list";
import { graphColumns, laneClass, LANE_WIDTH, ROW_HEIGHT, rowSegments } from "./graph";
import { formatDate } from "./gutter";

/** Rows asked for per page, and how far from the end the next page is asked. */
const PAGE = 200;
const PREFETCH_ROWS = 60;
const SVG = "http://www.w3.org/2000/svg";

type Item = { kind: "commit"; commit: GitCommit } | { kind: "graph"; row: GitGraphRow };

/** The select's value for a history: `current`, `all` or `branch:<name>`. */
export function revOf(value: string): GitGraphRev {
  if (value === "all") return { kind: "all" };
  if (value.startsWith("branch:")) return { kind: "branch", name: value.slice("branch:".length) };
  return { kind: "current" };
}

function svg(name: string, attributes: Record<string, string>): SVGElement {
  const el = document.createElementNS(SVG, name);
  for (const [key, value] of Object.entries(attributes)) el.setAttribute(key, value);
  return el;
}

export class LogWindow {
  readonly element = document.createElement("section");
  private readonly list: VirtualList<Item>;
  private readonly scope = document.createElement("span");
  private readonly empty = document.createElement("div");
  private readonly fileButton = document.createElement("button");
  private readonly branch = document.createElement("select");
  private readonly author = document.createElement("input");
  private path: string | null = null;
  // The graph: what has been loaded, where the next page starts, and a
  // counter that makes answers to an older question be ignored.
  private rows: GitGraphRow[] = [];
  private next: GitGraphCursor | null = null;
  private graph = true;
  private loading = false;
  private generation = 0;
  private columns = 1;
  private timer: ReturnType<typeof setTimeout> | undefined;

  constructor(private readonly currentFile: () => string | null) {
    this.element.className = "tool-window git-log";
    this.element.dataset.testid = "git-log";
    this.element.setAttribute("aria-label", "Git Log");
    this.element.hidden = true;
    this.element.tabIndex = -1;
    const header = document.createElement("div");
    header.className = "tool-window-header";
    const start = document.createElement("div");
    start.className = "terminal-header-start";
    const title = document.createElement("span");
    title.className = "tool-window-title";
    title.textContent = "Git Log";
    this.scope.dataset.testid = "git-log-scope";
    const all = document.createElement("button");
    all.type = "button";
    all.className = "terminal-new";
    all.dataset.testid = "git-log-all";
    all.textContent = "All";
    all.addEventListener("click", () => {
      void this.show(null);
    });
    this.fileButton.type = "button";
    this.fileButton.className = "terminal-new";
    this.fileButton.dataset.testid = "git-log-file";
    this.fileButton.textContent = "Current File";
    this.fileButton.addEventListener("click", () => {
      // Read when clicked: a file opened after the window was shown counts.
      const file = this.currentFile();
      if (file === null) this.scope.textContent = "Open a file to see its history.";
      else void this.show(file);
    });
    this.branch.dataset.testid = "graph-branch";
    this.branch.setAttribute("aria-label", "Branch");
    this.branch.addEventListener("change", () => {
      void this.reload();
    });
    this.author.type = "text";
    this.author.dataset.testid = "graph-author";
    this.author.placeholder = "Author";
    this.author.setAttribute("aria-label", "Author");
    this.author.addEventListener("input", () => {
      clearTimeout(this.timer);
      this.timer = setTimeout(() => {
        void this.reload();
      }, 250);
    });
    start.append(title, all, this.fileButton, this.branch, this.author, this.scope);
    const close = document.createElement("button");
    close.type = "button";
    close.className = "tool-window-close";
    close.textContent = "×";
    close.setAttribute("aria-label", "Hide Git Log");
    close.addEventListener("click", () => {
      this.element.hidden = true;
    });
    header.append(start, close);
    this.list = new VirtualList<Item>(
      ROW_HEIGHT,
      (item) => this.renderRow(item),
      () => undefined,
      "log-commits",
    );
    this.list.element.addEventListener("scroll", () => {
      const el = this.list.element;
      const near = el.scrollHeight - el.scrollTop - el.clientHeight < PREFETCH_ROWS * ROW_HEIGHT;
      if (near && this.next !== null) void this.loadMore();
    });
    this.empty.className = "tool-window-empty";
    this.empty.dataset.testid = "git-log-empty";
    this.element.append(header, this.list.element, this.empty);
  }

  get visible(): boolean {
    return !this.element.hidden;
  }

  /** Shows the history of `path` (null: the commit graph of the repository). */
  async show(path: string | null = this.path): Promise<void> {
    this.path = path;
    this.element.hidden = false;
    const graphMode = path === null;
    this.branch.hidden = !graphMode;
    this.author.hidden = !graphMode;
    this.scope.textContent = graphMode ? "" : `History of ${path}`;
    if (graphMode) {
      await this.loadBranches();
      await this.reload();
    } else {
      await this.showFile(path);
    }
    this.element.focus();
  }

  private async showFile(path: string): Promise<void> {
    this.generation++;
    this.next = null;
    try {
      const commits = unwrap(await commands.gitLog(path));
      this.setItems(commits.map((commit) => ({ kind: "commit", commit })));
      this.empty.textContent = "No commits.";
      this.empty.hidden = commits.length > 0;
    } catch (error: unknown) {
      this.setItems([]);
      this.empty.textContent = errorMessage(error);
      this.empty.hidden = false;
    }
  }

  /** Fills the branch filter, keeping the choice if the branch still exists. */
  private async loadBranches(): Promise<void> {
    const chosen = this.branch.value;
    const options: [string, string][] = [
      ["current", "Current branch"],
      ["all", "All branches"],
    ];
    try {
      const branches = unwrap(await commands.gitBranches());
      for (const b of branches.filter((x) => !x.remote)) options.push([`branch:${b.name}`, b.name]);
      for (const b of branches.filter((x) => x.remote)) options.push([`branch:${b.name}`, b.name]);
    } catch {
      // No repository: the list says so.
    }
    this.branch.replaceChildren(
      ...options.map(([value, label]) => {
        const option = document.createElement("option");
        option.value = value;
        option.textContent = label;
        return option;
      }),
    );
    if (options.some(([value]) => value === chosen)) this.branch.value = chosen;
  }

  /** Starts the graph again from its first page (the filters changed). */
  private async reload(): Promise<void> {
    this.generation++;
    this.rows = [];
    this.next = null;
    this.loading = false;
    this.empty.hidden = true;
    await this.loadMore();
  }

  private async loadMore(): Promise<void> {
    if (this.loading || this.path !== null) return;
    this.loading = true;
    const generation = this.generation;
    try {
      const page = unwrap(
        await commands.gitGraphPage({
          rev: revOf(this.branch.value),
          author: this.author.value.trim() === "" ? null : this.author.value.trim(),
          cursor: this.next,
          limit: PAGE,
        }),
      );
      if (generation !== this.generation) return;
      if (page.stale) {
        // The history changed under the list: begin again.
        this.loading = false;
        await this.reload();
        return;
      }
      this.graph = page.graph;
      this.rows.push(...page.rows);
      this.next = page.next;
      this.columns = graphColumns(this.rows);
      this.setItems(this.rows.map((row) => ({ kind: "graph", row })));
      this.empty.textContent = "No commits.";
      this.empty.hidden = this.rows.length > 0;
    } catch (error: unknown) {
      if (generation !== this.generation) return;
      this.rows = [];
      this.next = null;
      this.setItems([]);
      this.empty.textContent = errorMessage(error);
      this.empty.hidden = false;
    } finally {
      if (generation === this.generation) this.loading = false;
    }
  }

  /** Replaces the rows without losing the scroll position. */
  private setItems(items: Item[]): void {
    const keep = this.list.element.scrollTop;
    this.list.setItems(items);
    this.list.element.scrollTop = keep;
  }

  private renderRow(item: Item): HTMLElement {
    const row = document.createElement("div");
    row.className = "log-row";
    row.dataset.testid = "log-commit";
    const subject = document.createElement("span");
    subject.className = "log-subject";
    const author = document.createElement("span");
    author.className = "log-author";
    const date = document.createElement("span");
    date.className = "log-date";
    const id = document.createElement("span");
    id.className = "log-id";
    if (item.kind === "commit") {
      const { commit } = item;
      subject.textContent = commit.subject;
      author.textContent = commit.author;
      date.textContent = formatDate(commit.time, true);
      id.textContent = commit.shortId;
      row.title = `${commit.id}\n${commit.author} <${commit.email}>`;
      row.append(subject, author, date, id);
      return row;
    }
    const { row: commit } = item;
    row.dataset.id = commit.id;
    row.dataset.lane = String(commit.lane);
    if (this.graph) {
      row.classList.add("has-graph");
      row.append(this.renderGraph(commit));
    }
    for (const ref of commit.refs) {
      const label = document.createElement("span");
      label.className = `log-ref log-ref-${ref.kind}`;
      label.dataset.testid = "log-ref";
      label.textContent = ref.name;
      subject.append(label);
    }
    subject.append(commit.subject);
    author.textContent = commit.author;
    date.textContent = formatDate(commit.time, true);
    id.textContent = commit.shortId;
    row.title = `${commit.id}\n${commit.author} <${commit.email}>`;
    row.append(subject, author, date, id);
    return row;
  }

  private renderGraph(commit: GitGraphRow): SVGElement {
    const width = String(this.columns * LANE_WIDTH);
    const el = svg("svg", {
      class: "log-graph",
      width,
      height: String(ROW_HEIGHT),
      viewBox: `0 0 ${width} ${String(ROW_HEIGHT)}`,
    });
    el.dataset.testid = "log-graph";
    const { lines, dot } = rowSegments(commit);
    for (const line of lines) {
      el.append(
        svg("line", {
          class: `graph-line ${laneClass(line.lane)}`,
          x1: String(line.x1),
          y1: String(line.y1),
          x2: String(line.x2),
          y2: String(line.y2),
        }),
      );
    }
    el.append(
      svg("circle", {
        class: `graph-dot ${laneClass(dot.lane)}${dot.merge ? " graph-merge" : ""}`,
        cx: String(dot.x),
        cy: String(dot.y),
        r: dot.merge ? "3" : "4",
      }),
    );
    return el;
  }
}
