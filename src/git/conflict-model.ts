// The state of one conflicted file in the resolver: a result text for each
// hunk (nothing until the user picks a side or edits it), and the
// resolutions to send to Rust. The merge itself is Rust's; this only keeps
// what the user chose.
import type { GitConflictFile, GitConflictHunk, GitConflictResolution } from "../ipc/bindings";

/** One piece of the file as the resolver shows it. */
export type ResolverPart =
  { kind: "text"; text: string } | { kind: "hunk"; index: number; hunk: GitConflictHunk };

/** The file's parts, with each hunk numbered from zero in file order. */
export function resolverParts(file: GitConflictFile): ResolverPart[] {
  const parts: ResolverPart[] = [];
  let index = 0;
  for (const part of file.parts) {
    if (part.hunk) parts.push({ kind: "hunk", index: index++, hunk: part.hunk });
    else parts.push({ kind: "text", text: part.text ?? "" });
  }
  return parts;
}

/** How a hunk was settled, for the buttons' pressed state. */
export type Accepted = "ours" | "theirs" | "both" | "edited";

export class ResolverState {
  private readonly hunks: GitConflictHunk[];
  /** The result text of each hunk; `null` while it is still a conflict. */
  private readonly results: (string | null)[];
  private readonly accepted: (Accepted | null)[];
  /** The hunk the next/previous commands start from. */
  current = 0;

  constructor(file: GitConflictFile) {
    this.hunks = file.parts.flatMap((p) => (p.hunk ? [p.hunk] : []));
    this.results = this.hunks.map(() => null);
    this.accepted = this.hunks.map(() => null);
  }

  get count(): number {
    return this.hunks.length;
  }

  result(index: number): string | null {
    return this.results[index] ?? null;
  }

  acceptedAs(index: number): Accepted | null {
    return this.accepted[index] ?? null;
  }

  /** Takes our side, their side, or both (ours first). */
  accept(index: number, side: "ours" | "theirs" | "both"): void {
    const hunk = this.hunks[index];
    if (!hunk) return;
    this.results[index] =
      side === "ours" ? hunk.ours : side === "theirs" ? hunk.theirs : hunk.ours + hunk.theirs;
    this.accepted[index] = side;
  }

  /** The user typed in the result of a hunk. */
  edit(index: number, text: string): void {
    if (index < 0 || index >= this.count) return;
    this.results[index] = text;
    this.accepted[index] = "edited";
  }

  get unresolved(): number {
    return this.results.filter((r) => r === null).length;
  }

  get complete(): boolean {
    return this.unresolved === 0;
  }

  /** Moves to the next or previous hunk, wrapping around. */
  step(direction: 1 | -1): number {
    const n = this.count;
    if (n === 0) return 0;
    this.current = (((this.current + direction) % n) + n) % n;
    return this.current;
  }

  /** What to send to Rust, or `null` while a hunk is still unresolved. */
  resolutions(): GitConflictResolution[] | null {
    if (!this.complete) return null;
    return this.results.map((text) => ({ choice: "edited", text }));
  }
}

/** The message for a file the core says to resolve by hand. */
export function manualMessage(file: GitConflictFile): string | null {
  if (!file.manual) return null;
  switch (file.manual) {
    case "addAdd":
      return "Both sides added this file with different content. Resolve it by hand: edit the file, then stage it.";
    case "deleteModify":
      return "One side deleted this file and the other changed it. Resolve it by hand: keep or delete the file, then stage it.";
    case "bothDeleted":
      return "Both sides deleted this file. Stage the deletion to finish.";
    case "binary":
      return "This is a binary file. Resolve it by hand: pick a version outside the editor, then stage it.";
    case "malformedMarkers":
      return "The conflict markers in this file are not in a form Ferrule can read. Fix them by hand, then stage the file.";
  }
}

/** How many lines of plain text are shown on each side of a conflict. */
export const CONTEXT_LINES = 3;

/**
 * The part of the plain text between conflicts that is worth showing: the
 * lines nearest the conflict on that side. `hidden` is how many lines were
 * left out. Display only: the text sent to Rust is never taken from here.
 */
export function contextNear(
  text: string,
  side: "before" | "after",
  keep = CONTEXT_LINES,
): { text: string; hidden: number } {
  const lines = text.match(/[^\n]*\n|[^\n]+$/g) ?? [];
  if (lines.length <= keep) return { text, hidden: 0 };
  const shown = side === "before" ? lines.slice(lines.length - keep) : lines.slice(0, keep);
  return { text: shown.join(""), hidden: lines.length - keep };
}
