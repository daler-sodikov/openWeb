// Display helpers and the per-file history of the HTTP response window. No
// HTTP logic: Rust parses, sends and formats; this only turns numbers and
// states into text and keeps the last responses of each file.
import type { HttpResponseInfo, HttpRunError } from "../ipc/bindings";

/** Responses kept per `.http` file. */
export const HISTORY_LIMIT = 10;

export type RunState = "running" | "done" | "failed";

/** One request sent from the gutter, running or finished. */
export interface HttpEntry {
  /** The id `http_run` returned. */
  id: number;
  /** Project-relative path of the `.http` file. */
  path: string;
  method: string;
  title: string | null;
  environment: string | null;
  state: RunState;
  response: HttpResponseInfo | null;
  error: HttpRunError | null;
  /** Wall-clock start (ms), for ordering and the running timer. */
  startedAt: number;
}

export function formatSize(bytes: number): string {
  if (bytes < 1024) return `${String(Math.round(bytes))} B`;
  const units = ["KB", "MB", "GB"];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value.toFixed(value < 10 ? 1 : 0)} ${units[unit] ?? "GB"}`;
}

export function formatMillis(ms: number): string {
  if (ms < 1000) return `${String(Math.round(ms))} ms`;
  return `${(ms / 1000).toFixed(ms < 10_000 ? 2 : 1)} s`;
}

/** `ok` for 2xx, `redirect` 3xx, `client` 4xx, `server` 5xx, `other` anything else. */
export function statusClass(status: number): "ok" | "redirect" | "client" | "server" | "other" {
  if (status >= 200 && status < 300) return "ok";
  if (status >= 300 && status < 400) return "redirect";
  if (status >= 400 && status < 500) return "client";
  if (status >= 500 && status < 600) return "server";
  return "other";
}

/** `200 OK`, or a sentence for a failed or running request. */
export function statusText(entry: HttpEntry): string {
  if (entry.state === "running") return "Running…";
  if (entry.response) {
    const { status, reason } = entry.response;
    return reason ? `${String(status)} ${reason}` : String(status);
  }
  if (entry.error?.kind === "cancelled") return "Cancelled";
  return entry.error?.message ?? "Failed";
}

/** The label of an entry in the history list. */
export function historyLabel(entry: HttpEntry): string {
  const name = entry.title ?? entry.method;
  const what = entry.response ? String(entry.response.status) : statusText(entry);
  const time = entry.response ? ` · ${formatMillis(entry.response.timings.totalMs ?? 0)}` : "";
  return `${entry.method} ${name} — ${what}${time}`;
}

/** A default file name for "Save response". */
export function defaultSaveName(response: HttpResponseInfo): string {
  if (response.kind === "json") return "response.json";
  if (response.kind === "binary") return "response.bin";
  return "response.txt";
}

/**
 * The last responses per file, newest first. `add` returns the entries that
 * fell out of the history, so the caller can delete their spilled bodies.
 */
export class History {
  private readonly byPath = new Map<string, HttpEntry[]>();

  constructor(private readonly limit = HISTORY_LIMIT) {}

  add(entry: HttpEntry): HttpEntry[] {
    const list = this.byPath.get(entry.path) ?? [];
    list.unshift(entry);
    const dropped = list.splice(this.limit);
    this.byPath.set(entry.path, list);
    return dropped;
  }

  of(path: string): readonly HttpEntry[] {
    return this.byPath.get(path) ?? [];
  }

  find(id: number): HttpEntry | undefined {
    for (const list of this.byPath.values()) {
      const found = list.find((entry) => entry.id === id);
      if (found) return found;
    }
    return undefined;
  }

  /** A file was renamed or deleted: its history goes with it. */
  forget(path: string): HttpEntry[] {
    const list = this.byPath.get(path) ?? [];
    this.byPath.delete(path);
    return list;
  }

  all(): HttpEntry[] {
    return [...this.byPath.values()].flat();
  }
}

/** Splits body text into display rows (the window shows long bodies virtualized). */
export function bodyRows(text: string): string[] {
  return text.length === 0 ? [] : text.split("\n");
}
