// The bookmark column of the editor: a flag, or the mnemonic digit, on each
// bookmarked line. Rust lists the bookmarks and moves them with edits; between
// two lists CodeMirror keeps the markers on their lines.
import { type Extension, type Range, RangeSet, StateEffect, StateField } from "@codemirror/state";
import { type EditorView, GutterMarker, gutter } from "@codemirror/view";

import type { BookmarkInfo } from "../ipc/bindings";
import { markerGlyph } from "./bookmarks-model";

class BookmarkMarker extends GutterMarker {
  constructor(readonly bookmark: BookmarkInfo) {
    super();
  }

  override eq(other: GutterMarker): boolean {
    return (
      other instanceof BookmarkMarker &&
      other.bookmark.line === this.bookmark.line &&
      other.bookmark.mnemonic === this.bookmark.mnemonic &&
      other.bookmark.stale === this.bookmark.stale &&
      other.bookmark.description === this.bookmark.description
    );
  }

  override toDOM(): Node {
    const { bookmark } = this;
    const el = document.createElement("div");
    el.className = `bookmark-marker${bookmark.stale ? " bookmark-stale" : ""}`;
    el.dataset.testid = "bookmark-marker";
    el.dataset.line = String(bookmark.line);
    el.dataset.mnemonic = bookmark.mnemonic === null ? "" : String(bookmark.mnemonic);
    el.textContent = markerGlyph(bookmark);
    el.title = bookmark.description === "" ? "Bookmark" : `Bookmark: ${bookmark.description}`;
    el.setAttribute("role", "button");
    el.setAttribute("aria-label", el.title);
    return el;
  }
}

/** Keeps the column from changing width when the first marker appears. */
class Spacer extends GutterMarker {
  override toDOM(): Node {
    const el = document.createElement("div");
    el.className = "bookmark-marker bookmark-spacer";
    el.textContent = "⚑";
    return el;
  }
}

/** The bookmarks of this file, as Rust listed them. */
export const setBookmarkMarks = StateEffect.define<readonly BookmarkInfo[]>();

const markerField = StateField.define<RangeSet<BookmarkMarker>>({
  create: () => RangeSet.of<BookmarkMarker>([]),
  update(markers, tr) {
    for (const effect of tr.effects) {
      if (!effect.is(setBookmarkMarks)) continue;
      const doc = tr.state.doc;
      const ranges: Range<BookmarkMarker>[] = [];
      for (const bookmark of effect.value) {
        if (bookmark.line + 1 > doc.lines) continue;
        ranges.push(new BookmarkMarker(bookmark).range(doc.line(bookmark.line + 1).from));
      }
      return RangeSet.of(ranges, true);
    }
    return tr.docChanged ? markers.map(tr.changes) : markers;
  },
});

export interface BookmarkGutterActions {
  /** A click on a line (zero-based): toggle its bookmark. */
  toggle(line: number): void;
}

export function bookmarkGutter(actions: BookmarkGutterActions): Extension {
  return [
    markerField,
    gutter({
      class: "cm-bookmark-gutter",
      markers: (view: EditorView) => view.state.field(markerField),
      initialSpacer: () => new Spacer(),
      // Every line gets a cell, so a line without a bookmark can be clicked.
      renderEmptyElements: true,
      domEventHandlers: {
        mousedown: (view, block, event) => {
          if ((event as MouseEvent).button !== 0) return false;
          event.preventDefault();
          actions.toggle(view.state.doc.lineAt(block.from).number - 1);
          return true;
        },
      },
    }),
  ];
}
