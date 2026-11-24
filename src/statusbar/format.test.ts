import { describe, expect, it } from "vitest";

import { ENCODING_LABEL, indentLabel, lineSeparatorLabel } from "./format";

describe("indentLabel", () => {
  it("counts spaces", () => {
    expect(indentLabel("  ", 2)).toEqual({ text: "2 spaces", title: "Indent with 2 spaces" });
    expect(indentLabel("    ", 4).text).toBe("4 spaces");
    expect(indentLabel(" ", 4)).toEqual({ text: "1 space", title: "Indent with 1 space" });
  });

  it("names tabs with their width", () => {
    expect(indentLabel("\t", 4)).toEqual({
      text: "Tabs (4)",
      title: "Indent with tabs, tab width 4",
    });
    expect(indentLabel("\t", 8).text).toBe("Tabs (8)");
  });

  it("does not guess for a unit that is empty or mixed", () => {
    expect(indentLabel("", 4).text).toBe("Indent");
    expect(indentLabel(" \t", 4).text).toBe("Indent");
    expect(indentLabel("\t\t", 4).text).toBe("Indent");
  });
});

describe("ENCODING_LABEL", () => {
  it("is UTF-8, the only encoding a file can have once it is open", () => {
    expect(ENCODING_LABEL).toBe("UTF-8");
  });
});

describe("lineSeparatorLabel", () => {
  it("names each separator Rust can report", () => {
    expect(lineSeparatorLabel("lf")).toEqual({
      text: "LF",
      title: "Line separator: LF (Unix and macOS)",
    });
    expect(lineSeparatorLabel("crLf")).toEqual({
      text: "CRLF",
      title: "Line separator: CRLF (Windows)",
    });
    expect(lineSeparatorLabel("cr").text).toBe("CR");
  });
});
