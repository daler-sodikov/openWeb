// The line a paused program is on: a line decoration in the editor. The
// line number comes from Rust (the paused event); this only draws it and
// keeps it on its line while the text is edited.
import { type Extension, StateEffect, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView } from "@codemirror/view";

/** A zero-based line, or null to clear. */
export const setExecutionLine = StateEffect.define<number | null>();

const executionMark = Decoration.line({
  class: "cm-execution-line",
  attributes: { "data-testid": "execution-line" },
});

const executionLineField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(marks, tr) {
    for (const effect of tr.effects) {
      if (!effect.is(setExecutionLine)) continue;
      const line = effect.value;
      if (line === null || line + 1 > tr.state.doc.lines) return Decoration.none;
      return Decoration.set([executionMark.range(tr.state.doc.line(line + 1).from)]);
    }
    return tr.docChanged ? marks.map(tr.changes) : marks;
  },
  provide: (field) => EditorView.decorations.from(field),
});

export function executionLine(): Extension {
  return executionLineField;
}
