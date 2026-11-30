// Editor chrome (M6-5): the inspection widget with error and warning counts
// at the top right, diagnostic markers along the scrollbar, and indent
// guides. The diagnostics are those Rust sent (`diagnosticsField`); counting
// and placing them is all that happens here.
import { indentUnit } from "@codemirror/language";
import { type Extension, RangeSetBuilder } from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  EditorView,
  ViewPlugin,
  type ViewUpdate,
} from "@codemirror/view";

import type { DiagnosticSpan, Severity } from "../ipc/bindings";
import { uiIcon } from "../ui/icons";
import { countSeverities, indentLevels, trackMarkers } from "./chrome-model";
import { diagnosticsField } from "./insight";
import "./chrome.css";

function element(tag: string, className: string, testId?: string): HTMLElement {
  const node = document.createElement(tag);
  node.className = className;
  if (testId) node.dataset.testid = testId;
  return node;
}

/** The diagnostics of the document with the line each starts on. */
function collect(view: EditorView): { line: number; severity: Severity }[] {
  const found: { line: number; severity: Severity }[] = [];
  const doc = view.state.doc;
  view.state.field(diagnosticsField).between(0, doc.length, (from, _to, deco) => {
    const item = (deco.spec as { diagnostic?: DiagnosticSpan }).diagnostic;
    if (item)
      found.push({ line: doc.lineAt(Math.min(from, doc.length)).number, severity: item.severity });
  });
  return found;
}

/** The inspection widget and the scrollbar markers, redrawn when diagnostics or the document change. */
const inspection = ViewPlugin.fromClass(
  class {
    private readonly widget = element("div", "cm-inspection", "inspection");
    private readonly errors = element(
      "span",
      "cm-inspection-count cm-inspection-error",
      "inspection-errors",
    );
    private readonly warnings = element(
      "span",
      "cm-inspection-count cm-inspection-warning",
      "inspection-warnings",
    );
    private readonly ok = element("span", "cm-inspection-ok", "inspection-ok");
    private readonly track = element("div", "cm-diag-track", "diag-track");

    /** What was drawn last, so a keystroke that changes nothing visible costs no DOM work. */
    private last = "";
    private readonly errorCount = document.createTextNode("0");
    private readonly warningCount = document.createTextNode("0");

    constructor(private readonly view: EditorView) {
      this.widget.setAttribute("role", "status");
      this.track.setAttribute("aria-hidden", "true");
      // The icons are made once; only the numbers and the ticks change.
      this.errors.append(uiIcon("circle-x"), this.errorCount);
      this.warnings.append(uiIcon("triangle-alert"), this.warningCount);
      this.ok.append(uiIcon("check"));
      this.widget.append(this.errors, this.warnings, this.ok);
      view.dom.append(this.widget, this.track);
      this.draw();
    }

    update(update: ViewUpdate): void {
      const before = update.startState.field(diagnosticsField);
      const after = update.state.field(diagnosticsField);
      if (before !== after || update.docChanged) this.draw();
    }

    private draw(): void {
      const found = collect(this.view);
      const { errors, warnings } = countSeverities(found.map((d) => d.severity));
      const markers = trackMarkers(found, this.view.state.doc.lines);
      const signature = JSON.stringify([errors, warnings, markers]);
      if (signature === this.last) return;
      this.last = signature;

      this.errorCount.data = String(errors);
      this.warningCount.data = String(warnings);
      this.errors.hidden = errors === 0;
      this.warnings.hidden = warnings === 0;
      this.ok.hidden = errors + warnings > 0;
      this.widget.setAttribute(
        "aria-label",
        `${String(errors)} errors, ${String(warnings)} warnings`,
      );
      this.widget.dataset.errors = String(errors);
      this.widget.dataset.warnings = String(warnings);

      this.track.replaceChildren(
        ...markers.map((marker) => {
          const tick = element("div", `cm-diag-tick cm-diag-tick-${marker.severity}`, "diag-tick");
          tick.style.top = `${marker.percent.toFixed(2)}%`;
          tick.dataset.severity = marker.severity;
          return tick;
        }),
      );
    }

    destroy(): void {
      this.widget.remove();
      this.track.remove();
    }
  },
);

function buildGuides(view: EditorView): DecorationSet {
  const state = view.state;
  const tabSize = state.tabSize;
  const unit = Math.max(
    1,
    Array.from(state.facet(indentUnit)).reduce(
      (columns, char) => columns + (char === "\t" ? tabSize : 1),
      0,
    ),
  );
  const builder = new RangeSetBuilder<Decoration>();
  let last = -1;
  for (const { from, to } of view.visibleRanges) {
    let pos = from;
    while (pos <= to) {
      const line = state.doc.lineAt(pos);
      if (line.from > last) {
        last = line.from;
        const levels = indentLevels(line.text, unit, tabSize);
        if (levels > 0) {
          builder.add(
            line.from,
            line.from,
            Decoration.line({
              class: "cm-indent-guided",
              attributes: { style: `--ig-levels:${String(levels)};--ig-unit:${String(unit)}` },
            }),
          );
        }
      }
      pos = line.to + 1;
    }
  }
  return builder.finish();
}

/** Indent guides: a faint line at every indent unit of a line's leading white space. */
const indentGuides = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;

    constructor(view: EditorView) {
      this.decorations = buildGuides(view);
    }

    update(update: ViewUpdate): void {
      if (update.docChanged || update.viewportChanged || update.heightChanged) {
        this.decorations = buildGuides(update.view);
      }
    }
  },
  { decorations: (plugin) => plugin.decorations },
);

/** The marker of the fold gutter: a chevron, down when the range is open. */
export function foldMarker(open: boolean): HTMLElement {
  const marker = element("span", `cm-fold-marker ${open ? "cm-fold-open" : "cm-fold-closed"}`);
  marker.append(uiIcon(open ? "chevron-down" : "chevron-right"));
  marker.title = open ? "Fold" : "Unfold";
  return marker;
}

/** Everything of the editor chrome that is a CodeMirror extension. */
export function editorChromeExtensions(): Extension[] {
  return [inspection, indentGuides];
}
