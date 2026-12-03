// Pure helpers of the local history window: the text of a row and which
// revision is "the previous one". The revisions and their order come from Rust.
import type { HistoryRevision, HistoryTrigger } from "../ipc/bindings";

const TRIGGERS: Record<HistoryTrigger, string> = {
  save: "Saved",
  externalReload: "Reloaded from disk",
  refactor: "Refactoring",
  rollback: "Rollback",
  manual: "Snapshot",
};

/** What a row says besides the time: the label, else why it was taken. */
export function revisionTitle(revision: Pick<HistoryRevision, "label" | "trigger">): string {
  return revision.label ?? TRIGGERS[revision.trigger];
}

/** "1.2 KB" style size. */
export function sizeLabel(size: number | null): string {
  const bytes = size ?? 0;
  if (bytes < 1024) return `${String(bytes)} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

/** The revision before `revision` of the same file (the list is newest first). */
export function previousRevision(
  revisions: readonly HistoryRevision[],
  revision: HistoryRevision,
): HistoryRevision | null {
  const at = revisions.findIndex((r) => r.id === revision.id);
  if (at < 0) return null;
  return revisions.slice(at + 1).find((r) => r.path === revision.path) ?? null;
}
