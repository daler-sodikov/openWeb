import { describe, expect, it } from "vitest";

import type { HttpResponseInfo } from "../ipc/bindings";
import {
  bodyRows,
  defaultSaveName,
  formatMillis,
  formatSize,
  History,
  type HttpEntry,
  historyLabel,
  statusClass,
  statusText,
} from "./http-model";

function entry(id: number, path = "a.http", over: Partial<HttpEntry> = {}): HttpEntry {
  return {
    id,
    path,
    method: "GET",
    title: "Who",
    environment: null,
    state: "done",
    response: null,
    error: null,
    startedAt: id,
    ...over,
  };
}

const response = {
  status: 200,
  reason: "OK",
  kind: "json",
  timings: { headersMs: 1, bodyMs: 1, totalMs: 12.4 },
} as unknown as HttpResponseInfo;

describe("formatting", () => {
  it("formats sizes", () => {
    expect(formatSize(0)).toBe("0 B");
    expect(formatSize(1023)).toBe("1023 B");
    expect(formatSize(1536)).toBe("1.5 KB");
    expect(formatSize(2 * 1024 * 1024)).toBe("2.0 MB");
    expect(formatSize(300 * 1024)).toBe("300 KB");
  });

  it("formats durations", () => {
    expect(formatMillis(12.4)).toBe("12 ms");
    expect(formatMillis(1500)).toBe("1.50 s");
    expect(formatMillis(25_000)).toBe("25.0 s");
  });

  it("classifies statuses", () => {
    expect([200, 301, 404, 503, 100].map(statusClass)).toEqual([
      "ok",
      "redirect",
      "client",
      "server",
      "other",
    ]);
  });

  it("describes entries", () => {
    expect(statusText(entry(1, "a.http", { state: "running" }))).toBe("Running…");
    expect(statusText(entry(1, "a.http", { response }))).toBe("200 OK");
    expect(
      statusText(
        entry(1, "a.http", {
          state: "failed",
          error: { kind: "cancelled", message: "x", redirects: [] },
        }),
      ),
    ).toBe("Cancelled");
    expect(historyLabel(entry(1, "a.http", { response }))).toBe("GET Who — 200 · 12 ms");
  });

  it("picks a file name from the body kind", () => {
    expect(defaultSaveName(response)).toBe("response.json");
    expect(defaultSaveName({ ...response, kind: "text" })).toBe("response.txt");
    expect(defaultSaveName({ ...response, kind: "binary" })).toBe("response.bin");
  });

  it("splits a body into rows", () => {
    expect(bodyRows("")).toEqual([]);
    expect(bodyRows("a\nb")).toEqual(["a", "b"]);
  });
});

describe("History", () => {
  it("keeps the newest entries per file and reports the ones dropped", () => {
    const history = new History(2);
    expect(history.add(entry(1))).toEqual([]);
    history.add(entry(2));
    const dropped = history.add(entry(3));
    expect(dropped.map((e) => e.id)).toEqual([1]);
    expect(history.of("a.http").map((e) => e.id)).toEqual([3, 2]);
  });

  it("keeps files apart and finds by id", () => {
    const history = new History(2);
    history.add(entry(1, "a.http"));
    history.add(entry(2, "b.http"));
    expect(history.of("b.http").map((e) => e.id)).toEqual([2]);
    expect(history.find(1)?.path).toBe("a.http");
    expect(history.find(9)).toBeUndefined();
    expect(history.forget("a.http").map((e) => e.id)).toEqual([1]);
    expect(history.all().map((e) => e.id)).toEqual([2]);
  });
});
