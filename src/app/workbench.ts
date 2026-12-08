// Main window layout: top bar, project tree, editor groups (split editors),
// status bar.
import { open } from "@tauri-apps/plugin-dialog";

import { DocModel, type DocHost, openDocumentAt } from "../editor/doc-model";
import { EDITOR_ACTIONS, EditorPane, type PaneHost } from "../editor/editor-pane";
import { renderEmptyState } from "../editor/empty-state";
import { DoubleTapDetector } from "../editor/gesture";
import {
  commands,
  events,
  type AppInfo,
  type FileProblems,
  type FsChangeBatch,
  type GitHunk,
  type HttpRequestMark,
  type PackageScriptMark,
  type IndexState,
  type KeyAction,
  type KeyBinding,
  type NavKind,
  type NavTarget,
  RUN_ID_BASE,
  type ReplaceResult,
  type SearchTab,
  type ServerStatus,
  type WorkspaceEditResult,
} from "../ipc/bindings";
import { errorMessage, unwrap } from "../ipc/result";
import { CodeActionsPopup } from "../popup/code-actions";
import { FindInFiles } from "../popup/find-in-files";
import { NavChooser } from "../popup/nav-chooser";
import type { Popup } from "../popup/popup";
import { RenamePopup } from "../popup/rename";
import { SearchEverywhere } from "../popup/search-everywhere";
import { GotoLine, RecentFiles } from "../popup/simple-popups";
import { UsagesPopup } from "../popup/usages";
import { GIT_ACTIONS, GitUi } from "../git/git-ui";
import { DEBUG_ACTIONS, DebugUi } from "../debug/debug-ui";
import { IslandsLayout } from "../layout";
import type { MenuState } from "../menu/model";
import { overlayOpen } from "../menu/overlays";
import "../styles/bookmarks.css";
import { BOOKMARK_ACTIONS, BookmarksUi } from "../bookmarks/bookmarks-ui";
import { HttpUi } from "../http/http-ui";
import { NpmUi } from "../npm/npm-ui";
import { RUN_ACTIONS, RunUi } from "../run/run-ui";
import "../styles/http.css";
import { StatusBar } from "../statusbar/status-bar";
import { TerminalWindow } from "../terminal/window";
import { appliedTheme, setTheme } from "../theme/theme";
import { renderTabBar } from "../tabs/tab-bar";
import { TopBar, type TopBarHost } from "../topbar/top-bar";
import { TreeView } from "../tree/tree-view";
import { uiIcon, type UiIconName } from "../ui/icons";
import { chordMatches, focusedViewOwns, formatChord } from "../ui/keys";
import { TodoWindow } from "../todo/todo-window";
import { ProblemsPanel } from "./problems";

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

/** At most this many editor groups side by side. */
const MAX_GROUPS = 2;

/** A column of the editor area with its own tabs. */
interface EditorGroup {
  element: HTMLElement;
  tabBar: HTMLElement;
  editors: HTMLElement;
  panes: EditorPane[];
  active: EditorPane | null;
}

export class Workbench implements PaneHost, DocHost {
  private readonly groups: EditorGroup[] = [];
  private focusedGroup: EditorGroup;
  /** Open documents by path; panes in any group share them. */
  private readonly docs = new Map<string, DocModel>();
  private readonly opening = new Map<string, Promise<DocModel | null>>();
  /**
   * Closes still on their way to Rust, by path. Opening the path waits for
   * them: an open sent first would get the document the close then releases.
   */
  private readonly closing = new Map<string, Promise<void>>();
  private readonly tree: TreeView;
  private readonly groupsEl = el("div", "editor-groups", "editor-groups");
  private readonly welcome = el("div", "welcome", "welcome");
  /** Name of the open project, for the breadcrumbs. */
  private projectLabel = "";
  private readonly statusNotice = el("span", "status-notice", "status-notice");
  private readonly statusPosition = el("span", "status-position", "status-position");
  private readonly statusLanguage = el("span", "status-language", "status-language");
  private readonly statusState = el("span", "status-state", "status-state");
  private readonly statusIndex = el("span", "status-index", "status-index");
  private readonly statusServer = el("button", "status-server", "status-server");
  private readonly statusProblems = el("button", "status-problems", "status-problems");
  private readonly problems: ProblemsPanel;
  private readonly todo: TodoWindow;
  private readonly terminal: TerminalWindow;
  private readonly git: GitUi;
  private readonly runs: RunUi;
  private readonly bookmarks: BookmarksUi;
  private readonly http: HttpUi;
  private readonly debug: DebugUi;
  private readonly npm: NpmUi;
  private readonly layout: IslandsLayout;
  private readonly topBar: TopBar;
  private readonly statusBar: StatusBar;
  private serverStatus: ServerStatus | null = null;
  readonly mac: boolean;
  private readonly doubleShift = new DoubleTapDetector("Shift");
  private popup: Popup | null = null;
  private hasProject = false;

  constructor(
    root: HTMLElement,
    private readonly info: AppInfo,
    private readonly keymap: readonly KeyBinding[],
  ) {
    this.mac = info.platform === "macos";

    const sidebar = el("aside", "sidebar");
    const sidebarTitle = el("div", "panel-title");
    sidebarTitle.textContent = "Project";
    const treeElement = el("div", "tree", "project-tree");
    treeElement.setAttribute("aria-label", "Project files");
    sidebar.append(sidebarTitle, treeElement);
    this.tree = new TreeView(treeElement, {
      listDir: async (path) => unwrap(await commands.listDir(path)),
      openFile: (path) => {
        void this.openFile(path);
      },
      onError: (message) => {
        this.notify(message);
      },
      gitClass: (path, directory) => this.git.classFor(path, directory),
    });

    this.focusedGroup = this.createGroup();
    this.renderWelcome();
    this.problems = new ProblemsPanel((path, line, column) => {
      this.openLocation(path, line, column);
    });
    this.todo = new TodoWindow({
      openLocation: (path, line, column) => {
        this.openLocation(path, line, column);
      },
      currentDocId: () => this.active?.doc.docId ?? null,
    });
    this.problems.onChange = () => {
      this.renderProblemCounts();
    };
    const editorArea = el("div", "editor-area");
    editorArea.append(this.groupsEl, this.welcome);
    this.terminal = new TerminalWindow({
      mac: this.mac,
      notify: (message) => {
        this.notify(message);
      },
      openLink: (target) => {
        if (target.inProject) this.openLocation(target.path, target.line, target.column);
        else this.notify(`${target.path} is outside the project.`);
      },
    });
    this.terminal.onHide = () => {
      this.active?.view.focus();
    };
    this.git = new GitUi({
      notify: (message) => {
        this.notify(message);
      },
      openFile: (path) => {
        void this.openFile(path);
      },
      activePane: () => this.active,
      docs: () => this.docs.values(),
      redrawTree: () => {
        this.tree.redraw();
      },
      saveAll: async () => {
        const dirty = [...this.docs.values()].filter((d) => d.dirty && !d.readOnly);
        const results = await Promise.allSettled(dirty.map((d) => d.save()));
        const failed = results.filter((r) => r.status === "rejected").length;
        if (failed > 0) this.notify(`${String(failed)} file(s) could not be saved.`);
      },
      showPopup: (popup) => {
        this.showPopup(popup);
      },
      showBottom: (element) => {
        this.showBottom(element);
      },
    });
    this.runs = new RunUi({
      mac: this.mac,
      notify: (message) => {
        this.notify(message);
      },
      openLocation: (path, line, column) => {
        this.openLocation(path, line, column);
      },
      activePane: () => this.active,
      docs: () => this.docs.values(),
      saveAll: async () => {
        const dirty = [...this.docs.values()].filter((d) => d.dirty && !d.readOnly);
        const results = await Promise.allSettled(dirty.map((d) => d.save()));
        const failed = results.filter((r) => r.status === "rejected").length;
        if (failed > 0) this.notify(`${String(failed)} file(s) could not be saved.`);
      },
      showPopup: (popup) => {
        this.showPopup(popup);
      },
      showBottom: (element) => {
        this.showBottom(element);
      },
      focusEditor: () => {
        this.active?.view.focus();
      },
      debugStarted: (session) => {
        this.debug.started(session);
      },
    });
    this.bookmarks = new BookmarksUi({
      notify: (message) => {
        this.notify(message);
      },
      activePane: () => this.active,
      docs: () => this.docs.values(),
      showLocation: (path, line, column) => this.showLocation(path, line, column),
      showBottom: (element) => {
        this.showBottom(element);
      },
      focusEditor: () => {
        this.active?.view.focus();
      },
    });
    this.http = new HttpUi({
      notify: (message) => {
        this.notify(message);
      },
      activePane: () => this.active,
      showBottom: (element) => {
        this.showBottom(element);
      },
      focusEditor: () => {
        this.active?.view.focus();
      },
    });
    this.npm = new NpmUi({
      notify: (message) => {
        this.notify(message);
      },
      showBottom: (element) => {
        this.showBottom(element);
      },
      focusEditor: () => {
        this.active?.view.focus();
      },
      showPopup: (popup) => {
        this.showPopup(popup);
      },
      launch: (call, options) => this.runs.launch(call, options),
    });
    this.debug = new DebugUi({
      notify: (message) => {
        this.notify(message);
      },
      docs: () => this.docs.values(),
      showLocation: (path, line, column) => this.showLocation(path, line, column),
      startDebug: () => {
        this.runs.startDebug();
      },
      activePane: () => this.active,
      showPopup: (popup) => {
        this.showPopup(popup);
      },
      showBottom: (element) => {
        this.showBottom(element);
      },
      focusEditor: () => {
        this.active?.view.focus();
      },
      sessionEnded: (session) => {
        this.runs.debugEnded(session);
      },
      shortcutFor: (action) => this.shortcutFor(action),
    });

    const topBarHost: TopBarHost = {
      shortcutFor: (action) => this.shortcutFor(action),
      toolWindowShortcut: () => formatChord(this.mac ? "Mod-1" : "Alt-1", this.mac),
      state: () => this.menuState(),
      run: (action) => {
        this.runAction(action);
      },
      toggleToolWindow: (id) => {
        this.layout.toggle(id);
      },
      theme: () => appliedTheme(),
      setTheme: (preference) => {
        setTheme(preference);
      },
      search: () => {
        this.runAction("searchEverywhere");
      },
    };
    this.topBar = new TopBar({
      appName: info.name,
      host: topBarHost,
      mac: this.mac,
      extras: [this.runs.toolbar],
      // A terminal or a run's output passes Alt+letter to the program, and a
      // popup or a dialog owns the keys while it is open.
      keysBlocked: () => this.terminal.hasFocus() || this.runs.window.hasFocus() || overlayOpen(),
    });

    this.statusServer.type = "button";
    this.statusServer.hidden = true;
    this.statusServer.addEventListener("click", () => {
      this.onServerStatusClick();
    });
    this.statusProblems.type = "button";
    this.statusProblems.title = "Problems";
    this.statusProblems.addEventListener("click", () => {
      this.runAction("toggleProblems");
    });
    this.renderProblemCounts();
    this.statusBar = new StatusBar({
      notice: this.statusNotice,
      index: this.statusIndex,
      problems: this.statusProblems,
      branch: this.git.branch,
      remote: this.git.remote.element,
      language: this.statusLanguage,
      state: this.statusState,
      position: this.statusPosition,
      server: this.statusServer,
    });

    this.layout = new IslandsLayout({
      toolbar: this.topBar.element,
      status: this.statusBar.element,
      editor: editorArea,
      groups: this.groupsEl,
      mac: this.mac,
    });
    this.registerToolWindows(sidebar);
    root.replaceChildren(this.layout.element);
    this.updateChrome();
    this.installGlobalKeys();
    void this.listenToBackend();
  }

  // Global shortcuts, actions and popups

  private installGlobalKeys(): void {
    // Capture phase: works whether the editor, the tree or a popup has focus.
    window.addEventListener(
      "keydown",
      (event) => {
        this.doubleShift.keydown(event.key);
        if (focusedViewOwns(event, this.mac)) return;
        // Keys typed in the terminal belong to the shell, except the one
        // that hides it.
        const inTerminal = this.terminal.hasFocus();
        // A run's output takes typed keys too, except the run actions.
        const inRun = this.runs.window.hasFocus();
        for (const binding of this.keymap) {
          if (EDITOR_ACTIONS.has(binding.action) || binding.stroke.type !== "chord") continue;
          if (inTerminal && binding.action !== "toggleTerminal") continue;
          if (
            inRun &&
            !RUN_ACTIONS.has(binding.action) &&
            !DEBUG_ACTIONS.has(binding.action) &&
            binding.action !== "toggleTerminal"
          ) {
            continue;
          }
          if (chordMatches(event, binding.stroke.keys, this.mac)) {
            event.preventDefault();
            event.stopPropagation();
            this.runAction(binding.action);
            return;
          }
        }
      },
      true,
    );
    window.addEventListener(
      "keyup",
      (event) => {
        if (this.doubleShift.keyup(event.key, event.timeStamp)) this.runAction("searchEverywhere");
      },
      true,
    );
  }

  private async listenToBackend(): Promise<void> {
    try {
      await events.fsChanged.listen((event) => {
        void this.onFsChanged(event.payload);
      });
      await events.indexStatus.listen((event) => {
        this.onIndexStatus(event.payload);
      });
      await events.serverStatusChanged.listen((event) => {
        this.onServerStatus(event.payload);
      });
      await events.problemsChanged.listen((event) => {
        this.onProblemsChanged(event.payload);
      });
      await events.todoChangedEvent.listen(() => {
        this.todo.changed();
      });
      await events.terminalFrameEvent.listen((event) => {
        // Runs have their own id range; their output goes to the Run window.
        if (event.payload.id >= RUN_ID_BASE) this.runs.onFrame(event.payload);
        else this.terminal.onFrame(event.payload);
      });
      await events.runFinishedEvent.listen((event) => {
        this.runs.onFinished(event.payload);
        this.npm.onRunFinished();
      });
      await events.packagesChangedEvent.listen(() => {
        this.npm.onPackagesChanged();
      });
      await events.bookmarksChangedEvent.listen((event) => {
        this.bookmarks.onChanged(event.payload);
      });
      await events.httpFinishedEvent.listen((event) => {
        this.http.onFinished(event.payload);
      });
      await events.debugEvent.listen((event) => {
        this.debug.onEvent(event.payload);
      });
      await events.terminalExitedEvent.listen((event) => {
        this.terminal.onExited(event.payload);
      });
      await this.git.remote.listen();
      await events.gitStatusEvent.listen((event) => {
        this.git.onStatus(event.payload);
      });
    } catch (error: unknown) {
      this.notify(`Backend events unavailable: ${errorMessage(error)}`);
    }
  }

  /** Runs an action from a shortcut or Search Everywhere. */
  runAction(action: KeyAction): void {
    const pane = this.active;
    if (EDITOR_ACTIONS.has(action)) {
      pane?.runAction(action);
      return;
    }
    if (GIT_ACTIONS.has(action)) {
      if (this.requireProject()) this.git.run(action);
      return;
    }
    if (RUN_ACTIONS.has(action)) {
      // Stop ends a live debug session first (its process may be gone already).
      if (action === "stopRun" && this.debug.stop()) return;
      if (this.requireProject()) this.runs.run(action);
      return;
    }
    if (BOOKMARK_ACTIONS.has(action)) {
      if (this.requireProject()) this.bookmarks.run(action);
      return;
    }
    if (DEBUG_ACTIONS.has(action)) {
      if (this.requireProject()) this.debug.run(action);
      return;
    }
    switch (action) {
      case "searchEverywhere":
        this.openSearch("all");
        return;
      case "gotoFile":
        this.openSearch("files");
        return;
      case "gotoSymbol":
        this.openSearch("symbols");
        return;
      case "gotoAction":
        this.openSearch("actions");
        return;
      case "recentFiles":
        if (this.requireProject()) {
          this.showPopup(
            new RecentFiles((path) => {
              void this.openFile(path);
            }),
          );
        }
        return;
      case "gotoLine":
        if (pane) {
          const state = pane.view.state;
          const line = state.doc.lineAt(state.selection.main.head);
          const current = `${String(line.number)}:${String(state.selection.main.head - line.from + 1)}`;
          this.showPopup(
            new GotoLine(current, (l, c) => {
              pane.reveal(l, c);
            }),
          );
        }
        return;
      case "findInFiles":
      case "replaceInFiles":
        if (this.requireProject()) {
          this.showPopup(new FindInFiles(this, action === "replaceInFiles", this.selectedText()));
        }
        return;
      case "openFolder":
        void this.pickFolder();
        return;
      case "splitRight":
        this.splitRight();
        return;
      case "toggleProblems":
        if (this.requireProject()) {
          if (!this.problems.visible) this.showBottom(this.problems.element);
          this.problems.toggle();
        }
        if (!this.problems.visible) this.active?.view.focus();
        return;
      case "toggleTerminal":
        if (!this.requireProject()) return;
        // Like other tool windows: shows and focuses it, or hides it when
        // it already has focus.
        if (this.terminal.visible && this.terminal.hasFocus()) {
          this.terminal.hide();
        } else {
          this.showBottom(this.terminal.element);
          void this.terminal.show();
        }
        return;
      case "restartTypeScriptServer":
        if (this.requireProject()) void this.restartServer();
        return;
      default:
        return;
    }
  }

  /** Shortcut text for an action (shown in Search Everywhere). */
  shortcutFor(action: KeyAction): string {
    const binding = this.keymap.find((b) => b.action === action);
    if (!binding) return "";
    switch (binding.stroke.type) {
      case "chord":
        return formatChord(binding.stroke.keys, this.mac);
      case "doubleTap":
        return "Double Shift";
      case "doubleModifier":
        return `Double ${binding.stroke.modifier === "control" ? "Ctrl" : this.mac ? "⌥" : "Alt"} + ${binding.stroke.key.replace("Arrow", "")}`;
    }
  }

  private requireProject(): boolean {
    if (!this.hasProject) this.notify("Open a folder first.");
    return this.hasProject;
  }

  private openSearch(tab: SearchTab): void {
    if (this.popup instanceof SearchEverywhere && !this.popup.isClosed) {
      this.popup.setTab(tab);
      return;
    }
    this.showPopup(new SearchEverywhere(this, tab, this.selectedText()));
  }

  private showPopup(popup: Popup): void {
    this.popup?.close();
    this.popup = popup;
    popup.onClose = () => {
      if (this.popup === popup) this.popup = null;
      if (!document.querySelector(".popup")) this.active?.view.focus();
    };
    popup.open();
  }

  /** Single-line selection of the active editor, to prefill searches. */
  private selectedText(): string {
    const state = this.active?.view.state;
    if (!state) return "";
    const { from, to } = state.selection.main;
    const text = state.sliceDoc(from, to);
    return text.includes("\n") ? "" : text;
  }

  private get active(): EditorPane | null {
    return this.focusedGroup.active;
  }

  /** Opens a file and, if given, moves the caret to a zero-based line and column. */
  openLocation(path: string, line?: number, column?: number): void {
    void this.showLocation(path, line, column);
  }

  /** Like [`openLocation`], resolving once the file is open and the caret placed. */
  async showLocation(path: string, line?: number, column?: number): Promise<void> {
    await this.openFile(path);
    const pane = this.focusedGroup.panes.find((p) => p.path === path);
    if (pane && line !== undefined) pane.reveal(line, column ?? 0);
  }

  async flushAll(): Promise<void> {
    await Promise.all([...this.docs.values()].map((d) => d.flush()));
  }

  async applyReplace(result: Pick<ReplaceResult, "openDocuments">): Promise<string[]> {
    const failures: string[] = [];
    for (const replace of result.openDocuments) {
      const doc = [...this.docs.values()].find((d) => d.docId === replace.docId);
      if (!doc) {
        failures.push(`document ${String(replace.docId)}`);
        continue;
      }
      try {
        await doc.applyReplace(replace.version, replace.edits);
      } catch (error: unknown) {
        failures.push(`${doc.name} (${errorMessage(error)})`);
      }
    }
    this.updateChrome();
    return failures;
  }

  // Backend events

  private async onFsChanged(batch: FsChangeBatch): Promise<void> {
    const removed = batch.changes.filter((c) => c.kind === "removed").map((c) => c.path);
    await this.tree.refreshPaths(
      batch.changes.map((c) => c.path),
      removed,
    );
    for (const change of batch.changes) {
      const doc = this.docs.get(change.path);
      if (!doc) continue;
      if (change.kind === "removed") {
        this.notify(`${doc.name} was deleted on disk; saving recreates it.`);
      } else {
        void doc.onDiskChange();
      }
    }
  }

  private onProblemsChanged(file: FileProblems): void {
    this.problems.update(file);
    this.docs.get(file.path)?.scheduleDiagnostics(0);
  }

  private onServerStatus(status: ServerStatus): void {
    this.serverStatus = status;
    const shown = status.state !== "notStarted";
    this.statusServer.hidden = !shown;
    this.statusServer.textContent = status.message;
    this.statusServer.title = status.detail;
    this.statusServer.dataset.state = status.state;
  }

  private onServerStatusClick(): void {
    const status = this.serverStatus;
    if (!status) return;
    if (status.state === "error" || status.state === "notFound" || status.state === "stopped") {
      void this.restartServer();
    } else {
      this.notify(status.detail.split("\n")[0] ?? "");
    }
  }

  private async restartServer(): Promise<void> {
    try {
      unwrap(await commands.restartLanguageServer());
    } catch (error: unknown) {
      this.notify(`Restarting the TypeScript server failed: ${errorMessage(error)}`);
    }
  }

  private renderProblemCounts(): void {
    const { errors, warnings, other } = this.problems.counts();
    this.statusProblems.replaceChildren();
    const part = (cls: string, icon: string, count: number) => {
      const span = el("span", `status-count ${cls}`);
      span.textContent = `${icon} ${String(count)}`;
      return span;
    };
    this.statusProblems.append(part("errors", "✖", errors), part("warnings", "▲", warnings));
    if (other > 0) this.statusProblems.append(part("other", "ℹ", other));
    this.statusProblems.setAttribute(
      "aria-label",
      `Problems: ${String(errors)} errors, ${String(warnings)} warnings`,
    );
    this.statusProblems.dataset.errors = String(errors);
    this.statusProblems.dataset.warnings = String(warnings);
    this.statusProblems.hidden = !this.hasProject;
  }

  private onIndexStatus(state: IndexState): void {
    this.statusIndex.textContent = state.indexing ? "Indexing…" : "";
    this.statusIndex.title = state.indexing
      ? ""
      : `${String(state.files)} files, ${String(state.symbols)} symbols indexed`;
  }

  async pickFolder(): Promise<void> {
    try {
      const folder = await open({ directory: true, multiple: false, title: "Open Folder" });
      if (typeof folder === "string") await this.openProject(folder);
    } catch (error: unknown) {
      this.notify(`Cannot open the folder dialog: ${errorMessage(error)}`);
    }
  }

  async openProject(path: string): Promise<void> {
    try {
      const project = unwrap(await commands.openProject(path));
      this.closeEverything();
      this.http.projectOpened();
      this.projectLabel = project.name;
      this.topBar.setProject(project.name, project.root);
      document.title = `${this.info.name} — ${project.name}`;
      this.hasProject = true;
      void this.git.load();
      void this.debug.loadBreakpoints();
      void this.bookmarks.load();
      this.tree.setRoot(unwrap(await commands.listDir("")), {
        name: project.name,
        path: project.root,
      });
      this.notify("");
      this.renderWelcome(project.name);
      this.problems.setAll(unwrap(await commands.problems()));
      const servers = unwrap(await commands.languageServers());
      const server = servers[0];
      if (server) this.onServerStatus(server);
    } catch (error: unknown) {
      this.notify(`Cannot open ${path}: ${errorMessage(error)}`);
    }
  }

  /** Opens a file in `group` (default: the focused one). */
  async openFile(path: string, group: EditorGroup = this.focusedGroup): Promise<void> {
    const existing = group.panes.find((p) => p.path === path);
    if (existing) {
      this.activate(group, existing);
      return;
    }
    const doc = await this.documentFor(path);
    if (!doc) return;
    // The group may have opened it meanwhile.
    const again = group.panes.find((p) => p.path === path);
    if (again) {
      this.activate(group, again);
      return;
    }
    const pane = new EditorPane(doc, this.keymap, this);
    group.panes.push(pane);
    group.editors.append(pane.container);
    this.activate(group, pane);
  }

  private documentFor(path: string): Promise<DocModel | null> {
    const open = this.docs.get(path);
    if (open) return Promise.resolve(open);
    const pending = this.opening.get(path);
    if (pending) return pending;
    const task = (async () => {
      try {
        await this.closing.get(path);
        const opened = unwrap(await openDocumentAt(path));
        const doc = new DocModel(opened, this);
        this.docs.set(path, doc);
        this.debug.docOpened(doc);
        doc.setBookmarks(this.bookmarks.marksFor(path));
        this.notify(opened.restored ? `Restored unsaved changes in ${doc.name}` : "");
        return doc;
      } catch (error: unknown) {
        this.notify(`Cannot open ${path}: ${errorMessage(error)}`);
        return null;
      } finally {
        this.opening.delete(path);
      }
    })();
    this.opening.set(path, task);
    return task;
  }

  /** Opens the current file in the other group (creating it if needed). */
  private splitRight(): void {
    const pane = this.active;
    if (!pane) return;
    const target =
      this.groups.find((g) => g !== this.focusedGroup) ??
      (this.groups.length < MAX_GROUPS ? this.createGroup() : this.focusedGroup);
    const { head } = pane.view.state.selection.main;
    void (async () => {
      await this.openFile(pane.path, target);
      target.active?.revealOffset(head);
    })();
  }

  private createGroup(): EditorGroup {
    const element = el("div", "editor-group", "editor-group");
    const tabBar = el("div", "tabs", "tabs");
    tabBar.setAttribute("role", "tablist");
    const editors = el("div", "editors");
    element.append(tabBar, editors);
    const group: EditorGroup = { element, tabBar, editors, panes: [], active: null };
    element.addEventListener("mousedown", () => {
      if (this.focusedGroup !== group) {
        this.focusedGroup = group;
        this.updateChrome();
      }
    });
    this.groups.push(group);
    this.groupsEl.append(element);
    return group;
  }

  private groupOf(pane: EditorPane): EditorGroup | undefined {
    return this.groups.find((g) => g.panes.includes(pane));
  }

  /** Closes every pane and document (another project was opened). */
  private closeEverything(): void {
    for (const group of this.groups) {
      for (const pane of group.panes) pane.destroy();
      group.element.remove();
    }
    this.groups.length = 0;
    for (const doc of this.docs.values()) doc.destroy();
    this.docs.clear();
    this.focusedGroup = this.createGroup();
    this.problems.setAll([]);
    this.todo.reset();
    this.terminal.reset();
    this.runs.reset();
    this.npm.reset();
    this.debug.reset();
    this.git.reset();
    this.serverStatus = null;
    this.statusServer.hidden = true;
    this.updateChrome();
  }

  // PaneHost and DocHost

  onFocus(pane: EditorPane): void {
    const group = this.groupOf(pane);
    if (!group) return;
    if (this.focusedGroup !== group || group.active !== pane) {
      this.focusedGroup = group;
      group.active = pane;
      this.updateChrome();
    }
  }

  onCursor(pane: EditorPane): void {
    if (pane === this.active) this.updatePosition();
  }

  onCrumbs(pane: EditorPane): void {
    if (pane === this.active) this.updateBreadcrumbs();
  }

  onStatus(): void {
    this.updateChrome();
    this.todo.edited();
  }

  onError(doc: DocModel, message: string): void {
    this.notify(`${doc.name}: ${message}`);
  }

  navigate(pane: EditorPane, kind: NavKind, pos: number | null): void {
    const label =
      kind === "definition"
        ? "declaration"
        : kind === "typeDefinition"
          ? "type declaration"
          : "implementation";
    void (async () => {
      let targets: NavTarget[];
      try {
        targets = await pane.doc.navigate(pane, kind, pos);
      } catch (error: unknown) {
        this.notify(errorMessage(error));
        return;
      }
      const [first] = targets;
      if (!first) {
        this.notify(`No ${label} found.`);
        return;
      }
      if (targets.length === 1) {
        this.openTarget(first);
        return;
      }
      this.showPopup(
        new NavChooser(`Choose ${label}`, targets, (target) => {
          this.openTarget(target);
        }),
      );
    })();
  }

  refactor(pane: EditorPane, action: KeyAction): void {
    const changes = action !== "findUsages" && action !== "showIntentions";
    if (changes && pane.doc.readOnly) {
      this.notify("This file is read-only.");
      return;
    }
    this.runRefactor(pane, action).catch((error: unknown) => {
      this.notify(errorMessage(error));
    });
  }

  private async runRefactor(pane: EditorPane, action: KeyAction): Promise<void> {
    const doc = pane.doc;
    switch (action) {
      case "findUsages": {
        const results = await doc.requestAt(pane, null, (version, offset) =>
          commands.findUsages(doc.docId, version, offset),
        );
        if (!results || results.groups.length === 0) {
          this.notify("No usages found.");
          return;
        }
        this.notify("");
        this.showPopup(
          new UsagesPopup(results, (path, line, column) => {
            this.openLocation(path, line, column);
          }),
        );
        return;
      }
      case "rename": {
        const target = await doc.requestAt(pane, null, (version, offset) =>
          commands.prepareRename(doc.docId, version, offset),
        );
        if (!target) {
          this.notify("Cannot rename this element.");
          return;
        }
        this.notify("");
        this.showPopup(
          new RenamePopup(
            target.placeholder,
            async (name) => {
              const preview = await doc.requestAt(pane, target.from, (version, offset) =>
                commands.renamePreview(doc.docId, version, offset, name),
              );
              if (!preview) throw new Error("The preview was cancelled.");
              return preview;
            },
            async (id) => {
              await this.applyEditResult(unwrap(await commands.applyRefactoring(id)));
            },
          ),
        );
        return;
      }
      case "showIntentions": {
        const { from, to } = pane.view.state.selection.main;
        const actions = await doc.requestAt(pane, null, (version) =>
          commands.codeActions(doc.docId, version, from, to),
        );
        if (!actions || actions.length === 0) {
          this.notify("No intentions available.");
          return;
        }
        this.notify("");
        this.showPopup(
          new CodeActionsPopup(actions, (id) => {
            void (async () => {
              try {
                await this.applyEditResult(unwrap(await commands.applyCodeAction(id)));
              } catch (error: unknown) {
                this.notify(errorMessage(error));
              }
            })();
          }),
        );
        return;
      }
      case "optimizeImports":
      case "sortImports":
      case "reformatCode": {
        const call =
          action === "optimizeImports"
            ? commands.organizeImports
            : action === "sortImports"
              ? commands.sortImports
              : commands.formatDocument;
        const result = await doc.requestAt(pane, null, (version) => call(doc.docId, version));
        if (result) await this.applyEditResult(result);
        return;
      }
      default:
        return;
    }
  }

  /** Applies a workspace edit: open tabs here, closed files were written by Rust. */
  private async applyEditResult(result: WorkspaceEditResult): Promise<void> {
    const failures = await this.applyReplace(result);
    const problems = [...failures, ...result.skipped.map((s) => `${s.path} (${s.reason})`)];
    this.notify(problems.length > 0 ? `Not changed: ${problems.join("; ")}` : "");
    this.active?.view.focus();
  }

  private openTarget(target: NavTarget): void {
    // Targets outside the project come with an absolute path and open
    // read-only (library code).
    this.notify("");
    this.openLocation(target.path, target.line, target.column);
  }

  closePane(pane: EditorPane): void {
    const group = this.groupOf(pane);
    if (!group) return;
    const index = group.panes.indexOf(pane);
    group.panes.splice(index, 1);
    const doc = pane.doc;
    pane.destroy();
    if (group.active === pane) {
      group.active = null;
      const next = group.panes[Math.min(index, group.panes.length - 1)];
      if (next) this.activate(group, next);
    }
    if (group.panes.length === 0 && this.groups.length > 1) {
      group.element.remove();
      this.groups.splice(this.groups.indexOf(group), 1);
      if (this.focusedGroup === group && this.groups[0]) this.focusedGroup = this.groups[0];
      this.focusedGroup.active?.view.focus();
    }
    this.updateChrome();
    if (doc.panes.size === 0) {
      this.docs.delete(doc.path);
      const close = (async () => {
        await this.closing.get(doc.path);
        // Let queued edits reach Rust first (unsaved text stays recoverable).
        await doc.idle();
        doc.destroy();
        try {
          const result = await commands.closeDocument(doc.docId);
          // Not open any more (e.g. the project was switched): nothing to close.
          if (result.status === "error" && result.error.kind !== "notFound")
            this.notify(result.error.message);
        } catch (error: unknown) {
          this.notify(errorMessage(error));
        }
      })();
      this.closing.set(doc.path, close);
      void close.finally(() => {
        if (this.closing.get(doc.path) === close) this.closing.delete(doc.path);
      });
    }
  }

  private activate(group: EditorGroup, pane: EditorPane): void {
    group.active = pane;
    this.focusedGroup = group;
    for (const p of group.panes) p.container.hidden = p !== pane;
    this.updateChrome();
    pane.view.requestMeasure();
    pane.view.focus();
  }

  private updateChrome(): void {
    for (const group of this.groups) {
      group.element.classList.toggle(
        "focused",
        group === this.focusedGroup && this.groups.length > 1,
      );
      renderTabBar(group.tabBar, {
        tabs: group.panes.map((pane) => ({
          path: pane.path,
          name: pane.name,
          dirty: pane.doc.dirty,
          readOnly: pane.doc.readOnly,
          active: pane === group.active,
        })),
        canSplit: this.groups.length < MAX_GROUPS,
        onSelect: (index) => {
          const pane = group.panes[index];
          if (pane) this.activate(group, pane);
        },
        onClose: (index) => {
          const pane = group.panes[index];
          if (pane) this.closePane(pane);
        },
        onSplit: () => {
          if (group.active) this.activate(group, group.active);
          this.splitRight();
        },
      });
    }

    const pane = this.active;
    const anyPane = this.groups.some((g) => g.panes.length > 0);
    this.welcome.hidden = anyPane;
    this.groupsEl.hidden = !anyPane;
    this.updateBreadcrumbs();
    this.statusLanguage.textContent = pane ? (pane.doc.language ?? "Plain text") : "";
    this.statusState.textContent = pane ? (pane.doc.dirty ? "Modified" : "Saved") : "";
    this.updatePosition();
  }

  /** The breadcrumbs, encoding and indentation of the active file in the status bar. */
  private updateBreadcrumbs(): void {
    const pane = this.active;
    this.statusBar.setBreadcrumbs(
      pane ? { project: this.projectLabel, path: pane.path, scopes: pane.crumbs } : null,
      (scope) => {
        pane?.revealOffset(scope.offset);
      },
    );
    this.statusBar.setFile(
      pane
        ? {
            indentUnit: pane.doc.indentUnit,
            tabWidth: pane.doc.tabWidth,
            lineSeparator: pane.doc.lineSeparator,
          }
        : null,
    );
  }

  /** What the main menu needs to enable or disable its items. */
  private menuState(): MenuState {
    const pane = this.active;
    return {
      hasProject: this.hasProject,
      hasEditor: pane !== null,
      editorReadOnly: pane?.doc.readOnly ?? false,
      running: this.runs.window.runningId() !== null,
    };
  }

  private updatePosition(): void {
    const pane = this.active;
    if (!pane) {
      this.statusPosition.textContent = "";
      return;
    }
    const state = pane.view.state;
    const head = state.selection.main.head;
    const line = state.doc.lineAt(head);
    const carets = state.selection.ranges.length;
    this.statusPosition.textContent =
      `${String(line.number)}:${String(head - line.from + 1)}` +
      (carets > 1 ? ` (${String(carets)} carets)` : "");
  }

  private renderWelcome(projectName?: string): void {
    renderEmptyState(this.welcome, {
      ...(projectName === undefined ? {} : { projectName }),
      shortcutFor: (action) => this.shortcutFor(action),
    });
  }

  /** Lists every tool window with the layout (stripe buttons, sizes, collapse). */
  private registerToolWindows(sidebar: HTMLElement): void {
    this.layout.register({
      id: "project",
      title: "Project",
      side: "left",
      stripe: "left",
      element: sidebar,
      glyph: "P",
      icon: uiIcon("folder-tree"),
      shortcut: this.mac ? "⌘1" : "Alt+1",
      chord: this.mac ? "Mod-1" : "Alt-1",
      restoreState: true,
    });
    const bottom = (
      id: string,
      title: string,
      glyph: string,
      icon: UiIconName,
      element: HTMLElement,
      action: KeyAction,
      stripe: "left" | "bottom" = "left",
    ): void => {
      this.layout.register({
        id,
        title,
        side: "bottom",
        stripe,
        element,
        glyph,
        icon: uiIcon(icon),
        shortcut: this.shortcutFor(action),
        open: () => {
          this.runAction(action);
        },
        close: () => {
          element.hidden = true;
          this.active?.view.focus();
        },
      });
    };
    bottom("problems", "Problems", "!", "triangle-alert", this.problems.element, "toggleProblems");
    bottom("terminal", "Terminal", ">_", "terminal", this.terminal.element, "toggleTerminal");
    bottom("commit", "Commit", "C", "check", this.git.commit.element, "toggleCommit");
    bottom("git-log", "Git Log", "G", "git-branch", this.git.log.element, "toggleGitLog");
    this.layout.register({
      id: "todo",
      title: "TODO",
      side: "bottom",
      stripe: "bottom",
      element: this.todo.element,
      glyph: "T",
      icon: uiIcon("circle-alert"),
      open: () => {
        this.toggleTodo();
      },
      close: () => {
        this.todo.element.hidden = true;
        this.active?.view.focus();
      },
    });
    bottom("run", "Run", "▶", "play", this.runs.window.element, "toggleRunWindow", "bottom");
    this.layout.register({
      id: "bookmarks",
      title: "Bookmarks",
      side: "bottom",
      stripe: "bottom",
      element: this.bookmarks.window.element,
      glyph: "⚑",
      shortcut: this.shortcutFor("toggleBookmarksWindow"),
      open: () => {
        this.runAction("toggleBookmarksWindow");
      },
      close: () => {
        this.bookmarks.window.element.hidden = true;
        this.active?.view.focus();
      },
    });
    this.layout.register({
      id: "http",
      title: "Response",
      side: "bottom",
      stripe: "bottom",
      element: this.http.window.element,
      glyph: "↔",
      open: () => {
        this.http.open();
      },
      close: () => {
        this.http.window.element.hidden = true;
        this.active?.view.focus();
      },
    });
    bottom("debug", "Debug", "D", "bug", this.debug.window.element, "toggleDebugWindow", "bottom");
    this.layout.register({
      id: "npm",
      title: "Dependencies",
      side: "bottom",
      stripe: "bottom",
      element: this.npm.window.element,
      glyph: "N",
      open: () => {
        this.npm.toggle();
      },
      close: () => {
        this.npm.window.hide();
        this.active?.view.focus();
      },
    });
  }

  /** Shows the TODO window, or hides it when it is open. */
  private toggleTodo(): void {
    if (!this.requireProject()) return;
    if (!this.todo.visible) this.showBottom(this.todo.element);
    this.todo.toggle();
    if (!this.todo.visible) this.active?.view.focus();
  }

  /** Bottom tool windows share the space: showing one hides the others. */
  private showBottom(element: HTMLElement | null): void {
    for (const other of [
      this.problems.element,
      this.todo.element,
      this.terminal.element,
      this.runs.window.element,
      this.bookmarks.window.element,
      this.http.window.element,
      this.debug.window.element,
      this.npm.window.element,
      this.git.commit.element,
      this.git.log.element,
    ]) {
      if (other !== element) other.hidden = true;
    }
  }

  toggleBreakpoint(pane: EditorPane, line: number): void {
    this.debug.toggleAt(pane.path, line);
  }

  editBreakpoint(pane: EditorPane, line: number): void {
    this.debug.edit(pane.path, line);
  }

  runTest(pane: EditorPane, line: number): void {
    this.runs.runAt(pane, line);
  }

  toggleBookmark(pane: EditorPane, line: number): void {
    this.bookmarks.toggleAt(pane, line);
  }

  runHttp(pane: EditorPane, line: number, mark: HttpRequestMark): void {
    void this.http.run(pane, line, mark);
  }

  debugTest(pane: EditorPane, line: number): void {
    this.runs.debugAt(pane, line);
  }

  runPackageScript(_pane: EditorPane, mark: PackageScriptMark): void {
    this.npm.runScriptIn(mark.dir, mark.name);
  }

  showHunk(pane: EditorPane, hunk: GitHunk, event: MouseEvent): void {
    this.git.showHunk(pane, hunk, event);
  }

  notify(message: string): void {
    this.statusNotice.textContent = message;
  }
}
