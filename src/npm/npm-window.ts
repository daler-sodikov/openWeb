// The Dependencies tool window: the project's packages, the dependencies of
// the selected package grouped by section (declared and installed versions,
// outdated badges after an explicit check) and its scripts. It only draws
// what Rust sends and reports what the user asked for to its host.
import type {
  DependencyKind,
  OutdatedReport,
  PackageDependency,
  PackageInfo,
  PackageModel,
  PackageScript,
} from "../ipc/bindings";
import { VirtualList } from "../ui/virtual-list";
import {
  allPackages,
  type DepRow,
  depRows,
  indexOutdated,
  installedView,
  KIND_LABEL,
  KIND_ORDER,
  managerText,
  outdatedView,
  packageIn,
  packageTitle,
  parseNames,
} from "./npm-model";

import "../styles/npm.css";

/** What the window asks its owner to do; the owner talks to Rust. */
export interface NpmWindowHost {
  install(dir: string): void;
  add(dir: string, names: string[], kind: DependencyKind): void;
  remove(dir: string, name: string): void;
  update(dir: string, names: string[]): void;
  checkOutdated(dir: string): void;
  cancelOutdated(): void;
  runScript(pkg: PackageInfo, script: string): void;
  /** The window wants to go away (Escape, the close button). */
  close(): void;
}

const ROW_HEIGHT = 24;

function make<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className: string,
  text?: string,
): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  element.className = className;
  if (text !== undefined) element.textContent = text;
  return element;
}

function button(label: string, testid: string, title: string, className = "run-action") {
  const b = make("button", className, label);
  b.type = "button";
  b.dataset.testid = testid;
  b.title = title;
  return b;
}

/** A small button inside a list row: reached with the keyboard through the list's keys. */
function rowButton(glyph: string, testid: string, label: string, onClick: () => void) {
  const b = button(glyph, testid, label, "npm-row-button");
  b.tabIndex = -1;
  b.setAttribute("aria-label", label);
  // The row would select itself and redraw before the click arrives.
  b.addEventListener("mousedown", (event) => {
    event.stopPropagation();
  });
  b.addEventListener("click", (event) => {
    event.stopPropagation();
    onClick();
  });
  return b;
}

function column(title: string): { section: HTMLElement; heading: HTMLElement } {
  const section = make("section", "npm-column");
  const heading = make("h3", "npm-heading", title);
  section.append(heading);
  return { section, heading };
}

export class NpmWindow {
  readonly element = make("section", "tool-window npm-window");
  private readonly manager = make("span", "npm-manager");
  private readonly status = make("div", "npm-status");
  private readonly empty = make("div", "tool-window-empty");
  private readonly body = make("div", "npm-columns");
  private readonly checkButton: HTMLButtonElement;
  private readonly installButton: HTMLButtonElement;
  private readonly updateAllButton: HTMLButtonElement;
  private readonly addInput = make("input", "npm-add-input");
  private readonly addKind = make("select", "npm-add-kind");
  private readonly addButton: HTMLButtonElement;
  private readonly depsHeading: HTMLElement;
  private readonly packages: VirtualList<PackageInfo>;
  private readonly deps: VirtualList<DepRow>;
  private readonly scripts: VirtualList<PackageScript>;
  private model: PackageModel | null = null;
  private selectedDir = "";
  private checking = false;
  /** Outdated reports by package folder; kept until the next check. */
  private readonly outdated = new Map<string, OutdatedReport>();

  constructor(private readonly host: NpmWindowHost) {
    const el = this.element;
    el.dataset.testid = "npm-window";
    el.setAttribute("aria-label", "Dependencies");
    el.hidden = true;
    el.tabIndex = -1;
    el.addEventListener("keydown", (event) => {
      if (event.key === "Escape") {
        event.preventDefault();
        host.close();
      }
    });

    const header = make("div", "tool-window-header");
    const title = make("span", "tool-window-title", "Dependencies");
    this.manager.dataset.testid = "npm-manager";
    const actions = make("div", "npm-actions");
    this.installButton = button("Install", "npm-install", "Install what package.json declares");
    this.checkButton = button(
      "Check for updates",
      "npm-check",
      "Ask the registry which packages have a newer version",
    );
    this.updateAllButton = button("Update all", "npm-update-all", "Update every dependency");
    const close = make("button", "tool-window-close", "×");
    close.type = "button";
    close.setAttribute("aria-label", "Hide Dependencies");
    close.addEventListener("click", () => {
      host.close();
    });
    actions.append(this.installButton, this.checkButton, this.updateAllButton);
    header.append(title, this.manager, actions, close);

    this.installButton.addEventListener("click", () => {
      host.install(this.selectedDir);
    });
    this.checkButton.addEventListener("click", () => {
      if (this.checking) host.cancelOutdated();
      else host.checkOutdated(this.selectedDir);
    });
    this.updateAllButton.addEventListener("click", () => {
      host.update(this.selectedDir, []);
    });

    const form = make("form", "npm-add");
    form.setAttribute("aria-label", "Add a dependency");
    this.addInput.type = "text";
    this.addInput.placeholder = "Package to add: name or name@range";
    this.addInput.dataset.testid = "npm-add-input";
    this.addInput.setAttribute("aria-label", "Packages to add");
    this.addInput.spellcheck = false;
    this.addKind.dataset.testid = "npm-add-kind";
    this.addKind.setAttribute("aria-label", "Section to add to");
    for (const kind of KIND_ORDER) {
      const option = make("option", "", KIND_LABEL[kind]);
      option.value = kind;
      this.addKind.append(option);
    }
    this.addButton = button(
      "Add",
      "npm-add",
      "Add the packages to the selected package",
      "run-action",
    );
    this.addButton.type = "submit";
    form.append(this.addInput, this.addKind, this.addButton);
    form.addEventListener("submit", (event) => {
      event.preventDefault();
      const names = parseNames(this.addInput.value);
      if (names.length === 0) return;
      this.addInput.value = "";
      host.add(this.selectedDir, names, this.addKind.value as DependencyKind);
    });

    this.status.dataset.testid = "npm-status";
    this.status.setAttribute("role", "status");
    this.empty.dataset.testid = "npm-empty";
    this.empty.hidden = true;

    this.packages = new VirtualList<PackageInfo>(
      ROW_HEIGHT,
      (pkg) => this.packageRow(pkg),
      (pkg) => {
        // The list records a clicked row but does not draw it.
        this.packages.move(0);
        this.selectPackage(pkg.dir);
      },
      "npm-packages",
    );
    this.deps = new VirtualList<DepRow>(
      ROW_HEIGHT,
      (row) => this.depRow(row),
      () => {
        this.deps.move(0);
      },
      "npm-deps",
    );
    this.scripts = new VirtualList<PackageScript>(
      ROW_HEIGHT,
      (script) => this.scriptRow(script),
      () => {
        this.scripts.move(0);
      },
      "npm-scripts",
    );
    this.installKeys(this.packages, "Packages", (event) => {
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        // The dependencies follow the selection while arrowing.
        queueMicrotask(() => {
          const selected = this.packages.selectedItem();
          if (selected && selected.dir !== this.selectedDir) this.selectPackage(selected.dir);
        });
      }
    });
    this.installKeys(this.deps, "Dependencies (Delete removes, U updates)", (event) => {
      const row = this.deps.selectedItem();
      if (row?.type !== "dep") return;
      if (event.key === "Delete") {
        event.preventDefault();
        host.remove(this.selectedDir, row.dep.name);
      } else if (event.key.toLowerCase() === "u" && !event.ctrlKey && !event.metaKey) {
        event.preventDefault();
        host.update(this.selectedDir, [row.dep.name]);
      }
    });
    this.installKeys(this.scripts, "Scripts (Enter runs)", (event) => {
      const script = this.scripts.selectedItem();
      if (script && event.key === "Enter") {
        event.preventDefault();
        this.runScript(script);
      }
    });

    const packagesColumn = column("Packages");
    packagesColumn.section.append(this.packages.element);
    const depsColumn = column("Dependencies");
    this.depsHeading = depsColumn.heading;
    depsColumn.section.append(this.deps.element);
    const scriptsColumn = column("Scripts");
    scriptsColumn.section.append(this.scripts.element);
    this.body.append(packagesColumn.section, depsColumn.section, scriptsColumn.section);
    el.append(header, form, this.status, this.empty, this.body);
    this.render();
  }

  get visible(): boolean {
    return !this.element.hidden;
  }

  hasFocus(): boolean {
    return this.element.contains(document.activeElement);
  }

  show(): void {
    this.element.hidden = false;
    this.packages.element.focus();
  }

  hide(): void {
    this.element.hidden = true;
  }

  /** The folder of the package whose dependencies and scripts are shown. */
  get dir(): string {
    return this.selectedDir;
  }

  /** Shows a new package model (null: the project has none). */
  setModel(model: PackageModel | null): void {
    this.model = model;
    if (model && !allPackages(model).some((p) => p.dir === this.selectedDir)) {
      this.selectedDir = "";
    }
    this.render();
  }

  /** Shows the report of an outdated check, or forgets all of them (null). */
  setOutdated(report: OutdatedReport | null): void {
    if (report) this.outdated.set(report.dir, report);
    else this.outdated.clear();
    this.renderDeps();
  }

  setChecking(checking: boolean): void {
    this.checking = checking;
    this.checkButton.textContent = checking ? "Cancel check" : "Check for updates";
    this.checkButton.title = checking
      ? "Stop asking the registry"
      : "Ask the registry which packages have a newer version";
  }

  /** A line under the toolbar: what happened, or why something did not. */
  setStatus(text: string, error = false): void {
    this.status.textContent = text;
    this.status.classList.toggle("npm-status-error", error);
  }

  reset(): void {
    this.model = null;
    this.selectedDir = "";
    this.outdated.clear();
    this.setChecking(false);
    this.setStatus("");
    this.render();
  }

  private selectPackage(dir: string): void {
    if (dir === this.selectedDir) return;
    this.selectedDir = dir;
    // Another package: its lists start at the top.
    this.renderDeps(false);
    this.renderScripts();
  }

  private installKeys<T>(
    list: VirtualList<T>,
    label: string,
    extra: (event: KeyboardEvent) => void,
  ): void {
    const element = list.element;
    element.tabIndex = 0;
    element.setAttribute("aria-label", label);
    element.addEventListener("keydown", (event) => {
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        list.move(event.key === "ArrowDown" ? 1 : -1);
      }
      extra(event);
    });
  }

  private render(): void {
    const model = this.model;
    this.empty.hidden = model !== null;
    this.body.hidden = model === null;
    if (model === null) {
      this.empty.textContent = "This project has no package.json.";
      this.manager.textContent = "";
    } else {
      this.manager.textContent = managerText(model);
    }
    this.installButton.disabled = model === null || model.manager === null;
    this.updateAllButton.disabled = this.installButton.disabled;
    this.checkButton.disabled = this.installButton.disabled;
    this.addButton.disabled = this.installButton.disabled;
    this.renderPackages();
    this.renderDeps();
    this.renderScripts();
  }

  private renderPackages(): void {
    const items = this.model ? allPackages(this.model) : [];
    this.replaceItems(this.packages, items, (p) => p.dir === this.selectedDir);
  }

  private renderDeps(keepSelection = true): void {
    const pkg = this.model ? packageIn(this.model, this.selectedDir) : undefined;
    this.depsHeading.textContent = pkg ? `Dependencies of ${packageTitle(pkg)}` : "Dependencies";
    const keep = keepSelection ? this.deps.selectedItem() : undefined;
    const rows = depRows(pkg);
    this.replaceItems(this.deps, rows, (row) => keep !== undefined && sameRow(row, keep));
  }

  private renderScripts(): void {
    const pkg = this.model ? packageIn(this.model, this.selectedDir) : undefined;
    this.replaceItems(this.scripts, pkg?.scripts ?? [], () => false);
  }

  /** `setItems` resets the selection; put it back on the row `isSelected` finds. */
  private replaceItems<T>(
    list: VirtualList<T>,
    items: readonly T[],
    isSelected: (item: T) => boolean,
  ): void {
    list.setItems(items);
    const index = items.findIndex(isSelected);
    if (index > 0) list.move(index);
  }

  private packageRow(pkg: PackageInfo): HTMLElement {
    const row = make("div", "npm-row npm-package-row");
    row.dataset.testid = "npm-package-row";
    row.dataset.dir = pkg.dir;
    row.append(make("span", "npm-name", packageTitle(pkg)));
    if (pkg.version) row.append(make("span", "npm-muted", pkg.version));
    if (pkg.error) {
      const bad = make("span", "npm-badge npm-badge-error", "unreadable");
      bad.title = pkg.error;
      row.append(bad);
    }
    return row;
  }

  private depRow(row: DepRow): HTMLElement {
    if (row.type === "group") {
      const group = make("div", "npm-row npm-group-row");
      group.dataset.testid = "npm-group-row";
      group.dataset.kind = row.kind;
      group.append(
        make("span", "npm-name", row.label),
        make("span", "npm-muted", String(row.count)),
      );
      return group;
    }
    const dep = row.dep;
    const element = make("div", "npm-row npm-dep-row");
    element.dataset.testid = "npm-dep-row";
    element.dataset.name = dep.name;
    const installed = installedView(dep);
    const installedEl = make(
      "span",
      `npm-installed npm-installed-${installed.state}`,
      installed.text,
    );
    installedEl.dataset.testid = "npm-installed";
    installedEl.title =
      installed.state === "missing" ? "Not in node_modules: run Install" : "Installed";
    const declared = make("span", "npm-muted npm-declared", dep.range);
    declared.dataset.testid = "npm-declared";
    declared.title = "Declared in package.json";
    element.append(make("span", "npm-name", dep.name), declared, installedEl);
    if (dep.workspace) element.append(make("span", "npm-badge", "workspace"));
    const outdated = outdatedView(this.outdatedFor(dep));
    if (outdated) {
      const badge = make("span", "npm-badge npm-badge-outdated", outdated.text);
      badge.dataset.testid = "npm-outdated-badge";
      badge.title = outdated.title;
      element.append(badge);
    }
    element.append(
      rowButton("↑", "npm-dep-update", `Update ${dep.name}`, () => {
        this.host.update(this.selectedDir, [dep.name]);
      }),
      rowButton("✕", "npm-dep-remove", `Remove ${dep.name}`, () => {
        this.host.remove(this.selectedDir, dep.name);
      }),
    );
    return element;
  }

  private outdatedFor(dep: PackageDependency) {
    return indexOutdated(this.outdated.get(this.selectedDir)).get(dep.name);
  }

  private scriptRow(script: PackageScript): HTMLElement {
    const row = make("div", "npm-row npm-script-row");
    row.dataset.testid = "npm-script-row";
    row.dataset.name = script.name;
    const command = make("span", "npm-muted npm-command", script.command);
    command.title = script.command;
    row.append(
      rowButton("▶", "npm-script-run", `Run ${script.name}`, () => {
        this.runScript(script);
      }),
      make("span", "npm-name", script.name),
      command,
    );
    return row;
  }

  private runScript(script: PackageScript): void {
    if (!this.model) return;
    this.host.runScript(packageIn(this.model, this.selectedDir), script.name);
  }
}

function sameRow(a: DepRow, b: DepRow): boolean {
  if (a.type === "group") return b.type === "group" && a.kind === b.kind;
  return b.type === "dep" && a.dep.name === b.dep.name && a.dep.kind === b.dep.kind;
}
