// Display helpers for bookmarks. Rust owns the bookmarks (storage, moving them
// with edits, next/previous, mnemonics); this only filters and labels them.
import type { BookmarkInfo, KeyAction } from "../ipc/bindings";

/** The bookmark actions that need a project. */
export const BOOKMARK_ACTIONS: ReadonlySet<KeyAction> = new Set<KeyAction>([
  "toggleBookmark",
  "toggleBookmarkMnemonic",
  "nextBookmark",
  "previousBookmark",
  "toggleBookmarksWindow",
  "gotoBookmark0",
  "gotoBookmark1",
  "gotoBookmark2",
  "gotoBookmark3",
  "gotoBookmark4",
  "gotoBookmark5",
  "gotoBookmark6",
  "gotoBookmark7",
  "gotoBookmark8",
  "gotoBookmark9",
]);

/** The digit of a `gotoBookmarkN` action, or null for any other action. */
export function gotoDigit(action: KeyAction): number | null {
  const match = /^gotoBookmark([0-9])$/.exec(action);
  return match?.[1] === undefined ? null : Number(match[1]);
}

/** The bookmarks of one file, in line order. */
export function bookmarksOf(all: readonly BookmarkInfo[], path: string): BookmarkInfo[] {
  return all.filter((b) => b.path === path).sort((a, b) => a.line - b.line);
}

/** The bookmarks as the window lists them: by file, then line. */
export function sortedBookmarks(all: readonly BookmarkInfo[]): BookmarkInfo[] {
  return [...all].sort((a, b) => (a.path === b.path ? a.line - b.line : a.path < b.path ? -1 : 1));
}

/** `src/App.tsx:12` (the line as the editor numbers it, from one). */
export function locationLabel(bookmark: BookmarkInfo): string {
  return `${bookmark.path}:${String(bookmark.line + 1)}`;
}

/** What the gutter shows: the mnemonic digit, or a flag. */
export function markerGlyph(bookmark: BookmarkInfo): string {
  return bookmark.mnemonic === null || bookmark.mnemonic === undefined
    ? "⚑"
    : String(bookmark.mnemonic);
}

/** The digit of a key press (`"7"`), or null for any other key. */
export function digitOfKey(key: string): number | null {
  return /^[0-9]$/.test(key) ? Number(key) : null;
}
