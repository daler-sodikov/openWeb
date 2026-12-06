// Run icons for the requests of an `.http` file, and Ctrl+Enter to send the
// request at the caret. Rust lists the requests (the same parser that sends
// them); this draws one marker per request and reports clicks.
import { type Extension, type Range, RangeSet, StateEffect, StateField } from "@codemirror/state";
import { type BlockInfo, type EditorView, GutterMarker, gutter, keymap } from "@codemirror/view";

import type { HttpRequestMark } from "../ipc/bindings";

class RequestMarker extends GutterMarker {
  constructor(readonly mark: HttpRequestMark) {
    super();
  }

  override eq(other: GutterMarker): boolean {
    return (
      other instanceof RequestMarker &&
      other.mark.line === this.mark.line &&
      other.mark.method === this.mark.method &&
      other.mark.hasError === this.mark.hasError &&
      (other.mark.title ?? "") === (this.mark.title ?? "")
    );
  }

  override toDOM(): Node {
    const el = document.createElement("div");
    const { mark } = this;
    el.dataset.testid = "http-run-marker";
    el.dataset.line = String(mark.line);
    el.setAttribute("role", "button");
    if (mark.hasError) {
      el.className = "http-marker http-marker-error";
      el.textContent = "!";
      el.title = "This request has a syntax error and cannot be sent";
      el.setAttribute("aria-disabled", "true");
      el.setAttribute("aria-label", "Request cannot be sent");
      return el;
    }
    const name = mark.title ?? mark.method;
    el.className = "http-marker";
    el.textContent = "▶";
    el.title = `Send ${mark.method} '${name}' (Ctrl+Enter)`;
    el.setAttribute("aria-label", `Send ${mark.method} ${name}`);
    return el;
  }
}

/** The requests of this file, as Rust listed them. */
export const setHttpRequests = StateEffect.define<readonly HttpRequestMark[]>();

const markerField = StateField.define<RangeSet<RequestMarker>>({
  create: () => RangeSet.of<RequestMarker>([]),
  update(markers, tr) {
    for (const effect of tr.effects) {
      if (!effect.is(setHttpRequests)) continue;
      const doc = tr.state.doc;
      const ranges: Range<RequestMarker>[] = [];
      for (const mark of effect.value) {
        if (mark.line < 1 || mark.line > doc.lines) continue;
        ranges.push(new RequestMarker(mark).range(doc.line(mark.line).from));
      }
      return RangeSet.of(ranges, true);
    }
    return tr.docChanged ? markers.map(tr.changes) : markers;
  },
});

/** The listed request whose block holds `line` (one-based): the last marker at or before it. */
export function markAtLine(view: EditorView, line: number): HttpRequestMark | null {
  const doc = view.state.doc;
  let found: HttpRequestMark | null = null;
  const to = doc.line(Math.min(Math.max(line, 1), doc.lines)).to;
  view.state.field(markerField).between(0, to, (from, _to, marker) => {
    // The marker's line now (edits may have moved it).
    found = { ...marker.mark, line: doc.lineAt(from).number };
  });
  return found;
}

export interface HttpGutterActions {
  /** Send the request at a one-based line. */
  run(line: number, mark: HttpRequestMark): void;
}

/** Marker column plus Ctrl+Enter (Cmd+Enter on macOS) for the request at the caret. */
export function httpGutter(actions: HttpGutterActions): Extension {
  const runAt = (view: EditorView, line: number): boolean => {
    const mark = markAtLine(view, line);
    if (!mark || mark.hasError) return false;
    actions.run(mark.line, mark);
    return true;
  };
  return [
    markerField,
    gutter({
      class: "cm-http-gutter",
      markers: (view) => view.state.field(markerField),
      domEventHandlers: {
        mousedown: (view, block: BlockInfo, event) => {
          if ((event as MouseEvent).button !== 0) return false;
          event.preventDefault();
          return runAt(view, view.state.doc.lineAt(block.from).number);
        },
      },
    }),
    keymap.of([
      {
        key: "Mod-Enter",
        run: (view) => {
          const caret = view.state.doc.lineAt(view.state.selection.main.head).number;
          // Nothing listed yet (or no request here): let the key do its default.
          return runAt(view, caret);
        },
      },
    ]),
  ];
}
