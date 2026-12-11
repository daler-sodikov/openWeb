import { Text } from "@codemirror/state";
import { describe, expect, it } from "vitest";

import type { TodoItem } from "../ipc/bindings";
import { todoDecorations } from "./todo-marks";

const doc = Text.of(["const a = 1; // TODO: one", "plain", "/* FIXME two */"]);

const item = (line: number, column: number, tag: string): TodoItem => ({
  line,
  column,
  tag,
  text: tag,
  pattern: 0,
});

function ranges(items: readonly TodoItem[]): [number, number][] {
  const out: [number, number][] = [];
  const cursor = todoDecorations(doc, items).iter();
  while (cursor.value) {
    out.push([cursor.from, cursor.to]);
    cursor.next();
  }
  return out;
}

describe("todoDecorations", () => {
  it("marks the tag where Rust found it", () => {
    // Line 1 starts at 0; "TODO" is at column 16. Line 3 starts at 32.
    expect(ranges([item(0, 16, "TODO"), item(2, 3, "FIXME")])).toEqual([
      [16, 20],
      [35, 40],
    ]);
  });

  it("skips a marker whose line is gone or too short for the tag", () => {
    expect(ranges([item(9, 0, "TODO"), item(1, 3, "TODO")])).toEqual([]);
  });

  it("sorts markers given out of order", () => {
    expect(ranges([item(2, 3, "FIXME"), item(0, 16, "TODO")])).toEqual([
      [16, 20],
      [35, 40],
    ]);
  });
});
