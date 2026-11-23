// The breakpoint column of the editor. Rust owns the breakpoints (what is
// set, where, its condition and state, and the shifting of lines when the
// text is edited); this only draws what `breakpoints()` and the
// `breakpointsChanged` event say, and reports clicks. It stores no line
// numbers of its own: markers sit at document positions that CodeMirror maps
// through edits until Rust's next list replaces them.
import { type Extension, type Range, RangeSet, StateEffect, StateField } from "@codemirror/state";
import { GutterMarker, gutter } from "@codemirror/view";

import type { BreakpointInfo_Deserialize as BreakpointInfo } from "../ipc/bindings";

/** How a breakpoint is drawn: its state, and what it does besides pausing. */
export function breakpointLook(info: BreakpointInfo): {
  state: "verified" | "unverified" | "disabled";
  kind: "plain" | "conditional" | "log";
  title: string;
} {
  const kind = info.logMessage ? "log" : info.condition ? "conditional" : "plain";
  const state = !info.enabled ? "disabled" : info.status.kind;
  const parts: string[] = [];
  if (info.logMessage) parts.push(`Log: ${info.logMessage}`);
  else if (info.condition) parts.push(`Condition: ${info.condition}`);
  if (!info.enabled) parts.push("Disabled");
  else if (info.status.kind === "unverified") parts.push(info.status.reason);
  else if (info.status.line !== info.line) {
    parts.push(`Resolved to line ${String(info.status.line + 1)}`);
  }
  return { state, kind, title: parts.join(" · ") || "Breakpoint" };
}

class BreakpointMarker extends GutterMarker {
  constructor(readonly info: BreakpointInfo) {
    super();
  }

  override eq(other: GutterMarker): boolean {
    return (
      other instanceof BreakpointMarker &&
      other.info.id === this.info.id &&
      other.info.enabled === this.info.enabled &&
      other.info.condition === this.info.condition &&
      other.info.logMessage === this.info.logMessage &&
      other.info.line === this.info.line &&
      JSON.stringify(other.info.status) === JSON.stringify(this.info.status)
    );
  }

  override toDOM(): Node {
    const look = breakpointLook(this.info);
    const el = document.createElement("div");
    el.className = `breakpoint-marker breakpoint-${look.state} breakpoint-${look.kind}`;
    el.dataset.testid = "breakpoint-marker";
    el.dataset.id = String(this.info.id);
    el.dataset.state = look.state;
    el.dataset.kind = look.kind;
    el.title = look.title;
    return el;
  }
}

/** Keeps the gutter from changing width when the first marker appears. */
class Spacer extends GutterMarker {
  override toDOM(): Node {
    const el = document.createElement("div");
    el.className = "breakpoint-marker breakpoint-spacer";
    return el;
  }
}

/** The breakpoints of this file, as Rust sent them. */
export const setBreakpointMarks = StateEffect.define<readonly BreakpointInfo[]>();

const breakpointField = StateField.define<RangeSet<BreakpointMarker>>({
  create: () => RangeSet.of<BreakpointMarker>([]),
  update(markers, tr) {
    for (const effect of tr.effects) {
      if (!effect.is(setBreakpointMarks)) continue;
      const doc = tr.state.doc;
      const ranges: Range<BreakpointMarker>[] = [];
      for (const info of effect.value) {
        if (info.line + 1 > doc.lines) continue;
        ranges.push(new BreakpointMarker(info).range(doc.line(info.line + 1).from));
      }
      return RangeSet.of(ranges, true);
    }
    return tr.docChanged ? markers.map(tr.changes) : markers;
  },
});

export interface BreakpointGutterActions {
  /** A click: toggle at this zero-based line (as the text is now). */
  toggle(line: number): void;
  /** A right click: edit (or create and edit) the breakpoint of this line. */
  edit(line: number, event: MouseEvent): void;
}

export function breakpointGutter(actions: BreakpointGutterActions): Extension {
  return [
    breakpointField,
    gutter({
      class: "cm-breakpoint-gutter",
      markers: (view) => view.state.field(breakpointField),
      initialSpacer: () => new Spacer(),
      // Every line gets a cell, so an empty line can be hovered and clicked.
      renderEmptyElements: true,
      domEventHandlers: {
        mousedown: (view, block, event) => {
          if ((event as MouseEvent).button !== 0) return false;
          event.preventDefault();
          actions.toggle(view.state.doc.lineAt(block.from).number - 1);
          return true;
        },
        contextmenu: (view, block, event) => {
          event.preventDefault();
          actions.edit(view.state.doc.lineAt(block.from).number - 1, event as MouseEvent);
          return true;
        },
      },
    }),
  ];
}
