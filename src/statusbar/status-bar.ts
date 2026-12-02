// The status bar: breadcrumbs on the left (they replace the old bar under the
// editor), then the notice line, then the facts about the window and the
// active file on the right. The items that other parts of the app keep
// updating (position, problems, branch, TypeScript server and so on) are
// handed in as elements; this file arranges them and owns the breadcrumbs,
// encoding and indentation items.
import "../styles/statusbar.css";

import type { LineSeparator } from "../ipc/bindings";
import { statusBarItem } from "../ui/primitives";
import { create } from "../ui/primitives/dom";
import { renderBreadcrumbs, type BreadcrumbModel, type Scope } from "./breadcrumbs";
import { ENCODING_LABEL, indentLabel, lineSeparatorLabel } from "./format";

/** The items someone else updates. */
export interface StatusBarParts {
  /** Messages for the user ("Restored unsaved changes in ..."). */
  notice: HTMLElement;
  /** "Indexing…" */
  index: HTMLElement;
  /** Error and warning counts. */
  problems: HTMLElement;
  /** Git branch. */
  branch: HTMLElement;
  /** Fetch, Pull and Push with their progress and errors (after the branch). */
  remote?: HTMLElement;
  /** Language of the active file. */
  language: HTMLElement;
  /** Saved or Modified. */
  state: HTMLElement;
  /** line:column. */
  position: HTMLElement;
  /** TypeScript server state. */
  server: HTMLElement;
}

/** What the status bar shows about the active file. */
export interface FileFacts {
  indentUnit: string;
  tabWidth: number;
  /** From Rust, with the opened document. */
  lineSeparator: LineSeparator;
}

export class StatusBar {
  readonly element = create("footer", "statusbar", { "data-testid": "status-bar" });
  private readonly crumbs = create("div", "status-crumbs", { "data-testid": "breadcrumbs" });
  private readonly separator = statusBarItem({
    text: "",
    title: "Line separator",
    testId: "status-line-separator",
  });
  private readonly encoding = statusBarItem({
    text: "",
    title: "File encoding",
    testId: "status-encoding",
  });
  private readonly indent = statusBarItem({ text: "", testId: "status-indent" });

  constructor(parts: StatusBarParts) {
    this.crumbs.setAttribute("role", "navigation");
    this.crumbs.setAttribute("aria-label", "Breadcrumbs");
    const right = create("div", "statusbar-right");
    right.append(
      parts.index,
      parts.problems,
      parts.branch,
      ...(parts.remote ? [parts.remote] : []),
      parts.language,
      parts.state,
      parts.position,
      this.separator.element,
      this.encoding.element,
      this.indent.element,
      parts.server,
    );
    this.element.append(this.crumbs, parts.notice, right);
    this.setFile(null);
  }

  /** Shows the path of the active file and the scopes at its caret (null: no file). */
  setBreadcrumbs(model: BreadcrumbModel | null, onScope: (scope: Scope) => void): void {
    renderBreadcrumbs(this.crumbs, model, onScope);
  }

  /** Shows the line separator, encoding and indentation of the active file (null: no file, items hidden). */
  setFile(file: FileFacts | null): void {
    this.separator.element.hidden = file === null;
    this.encoding.element.hidden = file === null;
    this.indent.element.hidden = file === null;
    if (!file) return;
    const separator = lineSeparatorLabel(file.lineSeparator);
    this.separator.setText(separator.text);
    this.separator.element.title = separator.title;
    this.encoding.setText(ENCODING_LABEL);
    const label = indentLabel(file.indentUnit, file.tabWidth);
    this.indent.setText(label.text);
    this.indent.element.title = label.title;
  }
}
