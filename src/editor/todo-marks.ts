// Highlight for TODO-like markers in comments. Rust finds the markers (line,
// column, tag); this only draws them and keeps them in place while the text
// is edited, until fresh positions arrive.
import { type Extension, StateEffect, StateField, type Text } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView } from "@codemirror/view";

import "../styles/todo.css";
import type { TodoItem } from "../ipc/bindings";

/** Replaces the marker highlights. */
export const setTodoMarks = StateEffect.define<readonly TodoItem[]>();

const todoMark = Decoration.mark({
  class: "cm-todo",
  attributes: { "data-testid": "todo-mark" },
});

/** Decorations for `items` (zero-based line, UTF-16 column), skipping any that no longer fit. */
export function todoDecorations(doc: Text, items: readonly TodoItem[]): DecorationSet {
  const ranges = [];
  for (const item of items) {
    if (item.line + 1 > doc.lines || item.tag.length === 0) continue;
    const line = doc.line(item.line + 1);
    const from = line.from + item.column;
    const to = from + item.tag.length;
    if (to <= line.to) ranges.push(todoMark.range(from, to));
  }
  return Decoration.set(ranges, true);
}

const todoMarksField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(marks, tr) {
    let next = tr.docChanged ? marks.map(tr.changes) : marks;
    for (const effect of tr.effects) {
      if (effect.is(setTodoMarks)) next = todoDecorations(tr.state.doc, effect.value);
    }
    return next;
  },
  provide: (field) => EditorView.decorations.from(field),
});

export function todoMarks(): Extension {
  return todoMarksField;
}
