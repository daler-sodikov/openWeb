// Run icons on the scripts of an open package.json. Rust finds the scripts
// (name, line, package folder) in the buffer; this only draws one icon per
// script, keeps it on its line while the text is edited, and reports a
// click. The same shape as the test run markers.
import { type Extension, type Range, RangeSet, StateEffect, StateField } from "@codemirror/state";
import { type BlockInfo, type EditorView, GutterMarker, gutter } from "@codemirror/view";

import type { PackageScriptMark } from "../ipc/bindings";

class ScriptMarker extends GutterMarker {
  constructor(readonly mark: PackageScriptMark) {
    super();
  }

  override eq(other: GutterMarker): boolean {
    return (
      other instanceof ScriptMarker &&
      other.mark.line === this.mark.line &&
      other.mark.name === this.mark.name &&
      other.mark.dir === this.mark.dir
    );
  }

  override toDOM(): Node {
    const el = document.createElement("div");
    el.className = "package-script-marker";
    el.dataset.testid = "package-script-marker";
    el.dataset.line = String(this.mark.line);
    el.dataset.name = this.mark.name;
    el.textContent = "▶";
    el.title = `Run '${this.mark.name}'`;
    el.setAttribute("aria-label", `Run ${this.mark.name}`);
    el.setAttribute("role", "button");
    return el;
  }
}

/** Replaces the script icons. */
export const setPackageScripts = StateEffect.define<readonly PackageScriptMark[]>();

const scriptMarkerField = StateField.define<RangeSet<ScriptMarker>>({
  create: () => RangeSet.of<ScriptMarker>([]),
  update(markers, tr) {
    for (const effect of tr.effects) {
      if (!effect.is(setPackageScripts)) continue;
      const doc = tr.state.doc;
      const ranges: Range<ScriptMarker>[] = [];
      for (const mark of effect.value) {
        if (mark.line + 1 > doc.lines) continue;
        ranges.push(new ScriptMarker(mark).range(doc.line(mark.line + 1).from));
      }
      return RangeSet.of(ranges, true);
    }
    return tr.docChanged ? markers.map(tr.changes) : markers;
  },
});

/** A gutter column with a run icon per script; `onRun` gets the script clicked. */
export function packageScriptGutter(onRun: (mark: PackageScriptMark) => void): Extension {
  return [
    scriptMarkerField,
    gutter({
      class: "cm-package-script-gutter",
      markers: (view) => view.state.field(scriptMarkerField),
      domEventHandlers: {
        mousedown: (view: EditorView, line: BlockInfo) => {
          let found: ScriptMarker | null = null;
          view.state.field(scriptMarkerField).between(line.from, line.from, (_f, _t, m) => {
            found = m;
          });
          const marker = found as ScriptMarker | null;
          if (!marker) return false;
          onRun(marker.mark);
          return true;
        },
      },
    }),
  ];
}
