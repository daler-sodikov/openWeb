import fs from "node:fs";

import { describe, expect, it } from "vitest";

import {
  DEFAULT_LIMITS,
  clamp,
  emptyLayout,
  keyResize,
  maxSize,
  parseLayout,
  resolveSize,
  serializeLayout,
  storageKey,
} from "./model";

const limits = { min: 100, max: 500, initial: 200 };

describe("resolveSize", () => {
  it("keeps a size inside the limits", () => {
    expect(resolveSize(300, limits, 2000, 0)).toBe(300);
    expect(resolveSize(10, limits, 2000, 0)).toBe(100);
    expect(resolveSize(9000, limits, 2000, 0)).toBe(500);
  });

  it("leaves room for what is reserved (the editor minimum)", () => {
    expect(resolveSize(500, limits, 800, 500)).toBe(300);
  });

  it("never goes below the minimum, even in a tiny window", () => {
    expect(resolveSize(500, limits, 300, 500)).toBe(100);
  });

  it("rounds to whole pixels", () => {
    expect(resolveSize(250.6, limits, 2000, 0)).toBe(251);
  });
});

describe("keyResize", () => {
  it("moves a vertical handle (between columns) with Left/Right", () => {
    expect(keyResize("ArrowRight", false, true, 1)).toEqual({ delta: 12 });
    expect(keyResize("ArrowLeft", false, true, 1)).toEqual({ delta: -12 });
    expect(keyResize("ArrowUp", false, true, 1)).toBeNull();
  });

  it("flips the direction for a panel after the handle", () => {
    // The right panel shrinks when its handle moves right.
    expect(keyResize("ArrowRight", false, true, -1)).toEqual({ delta: -12 });
    // The bottom panel grows when its handle moves up.
    expect(keyResize("ArrowUp", false, false, -1)).toEqual({ delta: 12 });
  });

  it("takes bigger steps with Shift and jumps with Home and End", () => {
    expect(keyResize("ArrowDown", true, false, 1)).toEqual({ delta: 48 });
    expect(keyResize("Home", false, true, 1)).toEqual({ edge: "min" });
    expect(keyResize("End", false, true, 1)).toEqual({ edge: "max" });
  });

  it("ignores other keys", () => {
    expect(keyResize("a", false, true, 1)).toBeNull();
    expect(keyResize("Tab", false, false, 1)).toBeNull();
  });
});

describe("persisted layout", () => {
  it("round-trips", () => {
    const layout = emptyLayout();
    layout.sizes.terminal = 312;
    layout.collapsed.project = true;
    layout.groupRatio = 0.4;
    expect(parseLayout(serializeLayout(layout))).toEqual(layout);
  });

  it("falls back to defaults on missing or broken text", () => {
    expect(parseLayout(null)).toEqual(emptyLayout());
    expect(parseLayout("")).toEqual(emptyLayout());
    expect(parseLayout("{not json")).toEqual(emptyLayout());
    expect(parseLayout('{"version":2,"sizes":{"a":1}}')).toEqual(emptyLayout());
    expect(parseLayout("[]")).toEqual(emptyLayout());
  });

  it("drops invalid entries and keeps valid ones", () => {
    const parsed = parseLayout(
      JSON.stringify({
        version: 1,
        sizes: { a: 120, b: -5, c: "wide", d: null },
        collapsed: { a: true, b: false, c: "yes" },
        groupRatio: 1.5,
      }),
    );
    expect(parsed.sizes).toEqual({ a: 120 });
    expect(parsed.collapsed).toEqual({ a: true });
    expect(parsed.groupRatio).toBeNull();
  });
});

describe("maxSize", () => {
  it("is the limit when there is room, and what is left when there is not", () => {
    expect(maxSize(limits, 2000, 0)).toBe(500);
    expect(maxSize(limits, 800, 500)).toBe(300);
  });

  it("never goes below the minimum, even in a window too small for the editor", () => {
    expect(maxSize(limits, 300, 500)).toBe(100);
    expect(maxSize(limits, 0, 0)).toBe(100);
  });

  it("agrees with resolveSize for a huge request", () => {
    expect(resolveSize(1e9, limits, 800, 500)).toBe(maxSize(limits, 800, 500));
  });
});

describe("group ratio persistence", () => {
  it("keeps a ratio strictly between 0 and 1 through a round trip", () => {
    for (const ratio of [0.05, 0.5, 0.95]) {
      const layout = emptyLayout();
      layout.groupRatio = ratio;
      expect(parseLayout(serializeLayout(layout)).groupRatio).toBe(ratio);
    }
  });

  it("drops a ratio that is 0, 1, negative, text or missing", () => {
    for (const bad of [0, 1, -0.2, "0.5", "NaN", null, {}]) {
      const text = JSON.stringify({ version: 1, sizes: {}, collapsed: {}, groupRatio: bad });
      expect(parseLayout(text).groupRatio, JSON.stringify(bad)).toBeNull();
    }
    expect(parseLayout('{"version":1}').groupRatio).toBeNull();
  });

  it("forgets a stored ratio when the layout is saved without one (double click reset)", () => {
    const layout = emptyLayout();
    layout.groupRatio = 0.3;
    layout.groupRatio = null;
    expect(parseLayout(serializeLayout(layout)).groupRatio).toBeNull();
  });
});

describe("one source for the sizes that appear twice", () => {
  const read = (relative: string): string =>
    fs.readFileSync(new URL(relative, import.meta.url), "utf8");

  it("the window minimum in tauri.conf.json is the one layout.css uses", () => {
    const css = read("../styles/layout.css");
    const width = /--isl-window-min-width:\s*(\d+)px/.exec(css)?.[1];
    const height = /--isl-window-min-height:\s*(\d+)px/.exec(css)?.[1];
    const conf = JSON.parse(read("../../src-tauri/tauri.conf.json")) as {
      app: { windows: { label: string; minWidth: number; minHeight: number }[] };
    };
    const main = conf.app.windows.find((w) => w.label === "main");
    expect(Number(width)).toBe(main?.minWidth);
    expect(Number(height)).toBe(main?.minHeight);
  });

  it("layout.css writes each of these sizes once, as a custom property, and uses the property", () => {
    const css = read("../styles/layout.css");
    expect(css.match(/640px/g)).toHaveLength(1);
    expect(css.match(/400px/g)).toHaveLength(1);
    expect(css.match(/160px/g)).toHaveLength(1);
  });
});

describe("misc", () => {
  it("clamps", () => {
    expect(clamp(5, 1, 3)).toBe(3);
    expect(clamp(-5, 1, 3)).toBe(1);
  });

  it("has sane defaults for every side", () => {
    for (const side of ["left", "right", "bottom"] as const) {
      const l = DEFAULT_LIMITS[side];
      expect(l.min).toBeLessThanOrEqual(l.initial);
      expect(l.initial).toBeLessThanOrEqual(l.max);
    }
  });

  it("keys the storage per window", () => {
    expect(storageKey("main")).not.toBe(storageKey("second"));
  });
});
