// Test run markers in the editor gutter: one per describe/it/test block
// (found by tree-sitter in Rust) with the block's last status. Clicking a
// marker asks the host to run that block.
import { type Extension, type Range, RangeSet, StateEffect, StateField } from "@codemirror/state";
import { type BlockInfo, type EditorView, GutterMarker, gutter } from "@codemirror/view";

import type { TestBlock } from "../ipc/bindings";
import { statusGlyph } from "./format";

class TestMarker extends GutterMarker {
  constructor(readonly block: TestBlock) {
    super();
  }

  override eq(other: GutterMarker): boolean {
    return (
      other instanceof TestMarker &&
      other.block.line === this.block.line &&
      (other.block.status ?? null) === (this.block.status ?? null) &&
      other.block.name.join("\u0000") === this.block.name.join("\u0000")
    );
  }

  override toDOM(): Node {
    const el = document.createElement("div");
    const status = this.block.status ?? null;
    el.className = `test-marker test-${status ?? "none"}`;
    el.dataset.testid = "test-marker";
    el.dataset.line = String(this.block.line);
    el.dataset.status = status ?? "none";
    el.textContent = statusGlyph(status);
    const name = this.block.name[this.block.name.length - 1] ?? "";
    el.title = `Run '${name}'${status && status !== "running" ? ` (last: ${status})` : ""}`;
    return el;
  }
}

export const setTestBlocks = StateEffect.define<readonly TestBlock[]>();

const testMarkerField = StateField.define<RangeSet<TestMarker>>({
  create: () => RangeSet.of<TestMarker>([]),
  update(markers, tr) {
    for (const effect of tr.effects) {
      if (!effect.is(setTestBlocks)) continue;
      const doc = tr.state.doc;
      const ranges: Range<TestMarker>[] = [];
      for (const block of effect.value) {
        if (block.line + 1 > doc.lines) continue;
        ranges.push(new TestMarker(block).range(doc.line(block.line + 1).from));
      }
      return RangeSet.of(ranges, true);
    }
    return tr.docChanged ? markers.map(tr.changes) : markers;
  },
});

/** A debug icon on the same blocks (a second gutter column; Rust owns the blocks). */
class DebugMarker extends GutterMarker {
  constructor(readonly block: TestBlock) {
    super();
  }

  override eq(other: GutterMarker): boolean {
    return (
      other instanceof DebugMarker &&
      other.block.line === this.block.line &&
      other.block.name.join("\u0000") === this.block.name.join("\u0000")
    );
  }

  override toDOM(): Node {
    const el = document.createElement("div");
    el.className = "test-debug-marker";
    el.dataset.testid = "test-debug-marker";
    el.dataset.line = String(this.block.line);
    el.textContent = "🐞";
    const name = this.block.name[this.block.name.length - 1] ?? "";
    el.title = `Debug '${name}'`;
    el.setAttribute("aria-label", `Debug ${name}`);
    el.setAttribute("role", "button");
    return el;
  }
}

/** The marker of a gutter line, with the block at the line's current position. */
function blockAt(view: EditorView, from: number): TestBlock | null {
  let found: TestMarker | null = null;
  view.state.field(testMarkerField).between(from, from, (_f, _t, m) => {
    found = m;
  });
  const marker = found as TestMarker | null;
  // The block's line now (edits may have moved it).
  return marker ? { ...marker.block, line: view.state.doc.lineAt(from).number - 1 } : null;
}

/**
 * Two gutter columns: run markers (with the last status) and debug icons,
 * one per describe/it/test block.
 */
export function testGutter(
  onRun: (block: TestBlock) => void,
  onDebug: (block: TestBlock) => void,
): Extension {
  const click = (handler: (block: TestBlock) => void) => (view: EditorView, line: BlockInfo) => {
    const block = blockAt(view, line.from);
    if (!block) return false;
    handler(block);
    return true;
  };
  return [
    testMarkerField,
    gutter({
      class: "cm-test-gutter",
      markers: (view) => view.state.field(testMarkerField),
      domEventHandlers: { mousedown: click(onRun) },
    }),
    gutter({
      class: "cm-test-debug-gutter",
      markers: (view) => {
        const markers: Range<DebugMarker>[] = [];
        view.state.field(testMarkerField).between(0, view.state.doc.length, (from, _to, m) => {
          markers.push(new DebugMarker(m.block).range(from));
        });
        return RangeSet.of(markers, true);
      },
      domEventHandlers: { mousedown: click(onDebug) },
    }),
  ];
}
