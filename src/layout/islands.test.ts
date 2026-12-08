import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { IslandsLayout } from "./islands";
import type { Side } from "./model";

/**
 * The layout between being put in the window and the first ResizeObserver
 * callback: the browser can already answer how large it is, but the layout has
 * not been told. The observer here never calls back.
 */
class SilentObserver {
  readonly observe = vi.fn();
  readonly unobserve = vi.fn();
  readonly disconnect = vi.fn();
}

function setup(box: { width: number; height: number }) {
  const stored = new Map<string, string>();
  const layout = new IslandsLayout({
    toolbar: document.createElement("div"),
    status: document.createElement("div"),
    editor: document.createElement("div"),
    groups: document.createElement("div"),
    storage: {
      getItem: (key) => stored.get(key) ?? null,
      setItem: (key, value) => stored.set(key, value),
    },
  });
  const register = (id: string, side: Side) => {
    layout.register({
      id,
      title: id,
      side,
      stripe: "left",
      element: document.createElement("section"),
      glyph: "x",
    });
  };
  register("project", "left");
  register("problems", "bottom");
  document.body.append(layout.element);

  // The test DOM does no layout, so the window's answer is given here.
  const middle = layout.element.querySelector<HTMLElement>(".islands-middle");
  if (!middle) throw new Error("no middle area");
  middle.style.padding = "0px 6px 6px 0px";
  Object.defineProperty(middle, "clientWidth", { value: box.width });
  Object.defineProperty(middle, "clientHeight", { value: box.height });

  const press = (side: Side, key: string) => {
    layout.element
      .querySelector(`[data-testid="splitter-${side}"]`)
      ?.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));
  };
  const size = (side: Side) => middle.style.getPropertyValue(`--isl-${side}`);
  const saved = () => {
    const text = stored.get("ferrule.layout.v1.main") ?? "{}";
    return (JSON.parse(text) as { sizes?: Record<string, number> }).sizes;
  };
  return { press, size, saved };
}

describe("resizing before the first measurement", () => {
  beforeEach(() => {
    vi.stubGlobal("ResizeObserver", SilentObserver);
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    document.body.replaceChildren();
  });

  it("starts from the real width and does not save the minimum", () => {
    const { press, size, saved } = setup({ width: 1240, height: 700 });

    press("left", "ArrowRight");

    expect(size("left")).toBe("272px");
    expect(saved()).toEqual({ project: 272 });
  });

  it("starts from the real height", () => {
    const { press, size, saved } = setup({ width: 1240, height: 700 });

    press("bottom", "ArrowUp");

    expect(size("bottom")).toBe("252px");
    expect(saved()).toEqual({ problems: 252 });
  });

  it("leaves the padding out of the measured space", () => {
    const { press, size } = setup({ width: 700, height: 700 });

    press("left", "End");

    // 700 - 6 padding - 40 stripe - 6 handle - 240 for the editor.
    expect(size("left")).toBe("408px");
  });
});
