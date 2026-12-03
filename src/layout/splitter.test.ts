import { afterEach, describe, expect, it, vi } from "vitest";

import { Splitter } from "./splitter";

/**
 * A pointer event as the splitter reads it. A MouseEvent with a pointerId
 * stands in for PointerEvent so the test does not depend on what the DOM
 * implementation has; `pointercancel` carries 0 for both coordinates, as the
 * browser sends it.
 */
function pointer(type: string, init: { x?: number; y?: number; id?: number; button?: number }) {
  const event = new MouseEvent(type, {
    clientX: init.x ?? 0,
    clientY: init.y ?? 0,
    button: init.button ?? 0,
    bubbles: true,
    cancelable: true,
  });
  Object.defineProperty(event, "pointerId", { value: init.id ?? 1 });
  return event;
}

function escapeKey(): KeyboardEvent {
  return new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true });
}

function setup(start = 260, limits = { min: 140, max: 640 }, sign: 1 | -1 = 1) {
  let size = start;
  const writes: { value: number; final: boolean }[] = [];
  let resets = 0;
  const splitter = new Splitter({
    axis: "x",
    sign,
    label: "Resize Project",
    testId: "splitter-test",
    read: () => ({ value: size, ...limits }),
    write: (value, final) => {
      size = value;
      writes.push({ value, final });
    },
    reset: () => {
      resets++;
      size = start;
    },
  });
  // Pointer capture is a browser feature the test DOM may not have.
  const captured = new Set<number>();
  Object.assign(splitter.element, {
    setPointerCapture: (id: number) => captured.add(id),
    hasPointerCapture: (id: number) => captured.has(id),
    releasePointerCapture: (id: number) => captured.delete(id),
  });
  document.body.append(splitter.element);
  const el = splitter.element;
  return {
    splitter,
    el,
    writes,
    size: () => size,
    resets: () => resets,
    down: (x: number, id = 1) => el.dispatchEvent(pointer("pointerdown", { x, id })),
    move: (x: number, id = 1) => el.dispatchEvent(pointer("pointermove", { x, id })),
    up: (x: number, id = 1) => el.dispatchEvent(pointer("pointerup", { x, id })),
    cancel: (id = 1) => el.dispatchEvent(pointer("pointercancel", { id })),
    lost: (id = 1) => el.dispatchEvent(pointer("lostpointercapture", { id })),
    aria: (name: string) => el.getAttribute(name),
  };
}

afterEach(() => {
  document.body.replaceChildren();
  delete document.documentElement.dataset.resizing;
});

describe("Splitter drag", () => {
  it("resizes while the pointer moves and stores the size only when it is released", () => {
    const s = setup();
    s.down(100);
    s.move(160);
    expect(s.size()).toBe(320);
    expect(s.writes.every((w) => !w.final)).toBe(true);
    s.up(160);
    expect(s.writes.at(-1)).toEqual({ value: 320, final: true });
    expect(s.el.classList.contains("dragging")).toBe(false);
    expect(document.documentElement.dataset.resizing).toBeUndefined();
  });

  it("stays inside the limits", () => {
    const s = setup();
    s.down(100);
    s.move(-5000);
    expect(s.size()).toBe(140);
    s.move(9000);
    expect(s.size()).toBe(640);
    s.up(9000);
  });

  it("reverses the direction for a panel after the handle", () => {
    const s = setup(300, { min: 160, max: 720 }, -1);
    s.down(500);
    s.move(450);
    expect(s.size()).toBe(350);
    s.up(450);
  });

  it("does not store a size for a click that did not move", () => {
    const s = setup();
    s.down(100);
    s.up(100);
    expect(s.writes).toEqual([]);
  });

  it("ignores the other mouse buttons and other pointers", () => {
    const s = setup();
    s.el.dispatchEvent(pointer("pointerdown", { x: 100, button: 2 }));
    s.move(200);
    expect(s.writes).toEqual([]);
    s.down(100, 1);
    s.move(200, 2);
    expect(s.writes).toEqual([]);
    s.up(200, 1);
  });

  it("sets the pointer capture and the resizing marker during a drag", () => {
    const s = setup();
    s.down(100);
    expect(s.el.hasPointerCapture(1)).toBe(true);
    expect(s.el.classList.contains("dragging")).toBe(true);
    expect(document.documentElement.dataset.resizing).toBe("x");
    s.up(100);
    expect(s.el.hasPointerCapture(1)).toBe(false);
  });
});

describe("Splitter cancel", () => {
  it("pointercancel puts the size back and stores nothing; it does not jump to a limit", () => {
    const s = setup();
    s.down(400);
    s.move(450);
    expect(s.size()).toBe(310);
    // The browser sends 0, 0 for a cancelled pointer. Read as a position it would be -400.
    s.cancel();
    expect(s.size()).toBe(260);
    expect(s.writes.some((w) => w.final)).toBe(false);
    expect(s.writes.at(-1)).toEqual({ value: 260, final: false });
    expect(s.el.classList.contains("dragging")).toBe(false);
    expect(document.documentElement.dataset.resizing).toBeUndefined();
    expect(s.el.hasPointerCapture(1)).toBe(false);
  });

  it("a pointerup after the cancel does nothing", () => {
    const s = setup();
    s.down(400);
    s.move(450);
    s.cancel();
    const count = s.writes.length;
    s.up(450);
    expect(s.writes).toHaveLength(count);
    expect(s.size()).toBe(260);
  });

  it("losing the capture without a pointerup cancels too", () => {
    const s = setup();
    s.down(400);
    s.move(450);
    s.lost();
    expect(s.size()).toBe(260);
    expect(s.writes.some((w) => w.final)).toBe(false);
  });

  it("a normal release is not cancelled by the lostpointercapture that follows it", () => {
    const s = setup();
    s.down(400);
    s.move(450);
    s.up(450);
    const count = s.writes.length;
    s.lost();
    expect(s.writes).toHaveLength(count);
    expect(s.size()).toBe(310);
  });

  it("Escape during a drag cancels it, and a later release stores nothing", () => {
    const s = setup();
    s.down(400);
    s.move(500);
    expect(s.size()).toBe(360);
    const escape = escapeKey();
    window.dispatchEvent(escape);
    expect(escape.defaultPrevented).toBe(true);
    expect(s.size()).toBe(260);
    s.up(500);
    expect(s.writes.some((w) => w.final)).toBe(false);
  });

  it("Escape without a drag is left alone, and the listener is gone after a drag", () => {
    const s = setup();
    const before = escapeKey();
    window.dispatchEvent(before);
    expect(before.defaultPrevented).toBe(false);

    s.down(100);
    s.up(150);
    const after = escapeKey();
    window.dispatchEvent(after);
    expect(after.defaultPrevented).toBe(false);
  });
});

describe("Splitter ARIA values", () => {
  it("are fresh after a key press, a drag, a cancel and a double click", () => {
    const s = setup();
    s.splitter.sync();
    expect(s.aria("aria-valuenow")).toBe("260");
    expect(s.aria("aria-valuemin")).toBe("140");
    expect(s.aria("aria-valuemax")).toBe("640");

    s.el.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true }));
    expect(s.size()).toBe(272);
    expect(s.aria("aria-valuenow")).toBe("272");

    s.down(100);
    s.move(150);
    expect(s.aria("aria-valuenow")).toBe("322");
    s.up(150);
    expect(s.aria("aria-valuenow")).toBe("322");

    s.down(100);
    s.move(110);
    s.cancel();
    expect(s.aria("aria-valuenow")).toBe("322");

    s.el.dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
    expect(s.resets()).toBe(1);
    expect(s.aria("aria-valuenow")).toBe("260");
  });

  it("describes a vertical line between columns", () => {
    const s = setup();
    expect(s.el.getAttribute("role")).toBe("separator");
    expect(s.aria("aria-orientation")).toBe("vertical");
    expect(s.aria("aria-label")).toBe("Resize Project");
    expect(s.el.tabIndex).toBe(0);
  });
});

describe("Splitter keyboard", () => {
  const key = (el: HTMLElement, name: string, init: KeyboardEventInit = {}): KeyboardEvent => {
    const event = new KeyboardEvent("keydown", {
      key: name,
      bubbles: true,
      cancelable: true,
      ...init,
    });
    el.dispatchEvent(event);
    return event;
  };

  it("moves by 12, 48 with Shift, and jumps to the limits with Home and End", () => {
    const s = setup();
    key(s.el, "ArrowRight");
    expect(s.size()).toBe(272);
    key(s.el, "ArrowRight", { shiftKey: true });
    expect(s.size()).toBe(320);
    key(s.el, "ArrowLeft");
    expect(s.size()).toBe(308);
    key(s.el, "Home");
    expect(s.size()).toBe(140);
    key(s.el, "End");
    expect(s.size()).toBe(640);
    expect(s.writes.every((w) => w.final)).toBe(true);
  });

  it("uses the opposite arrows for a panel after the handle", () => {
    const s = setup(300, { min: 160, max: 720 }, -1);
    key(s.el, "ArrowLeft");
    expect(s.size()).toBe(312);
    key(s.el, "ArrowRight");
    expect(s.size()).toBe(300);
  });

  it("leaves other keys and shortcuts with a modifier alone", () => {
    const s = setup();
    expect(key(s.el, "a").defaultPrevented).toBe(false);
    expect(key(s.el, "ArrowRight", { ctrlKey: true }).defaultPrevented).toBe(false);
    expect(key(s.el, "ArrowRight", { altKey: true }).defaultPrevented).toBe(false);
    expect(s.writes).toEqual([]);
  });
});

describe("Splitter reset", () => {
  it("calls the owner's reset on a double click and describes a horizontal line between rows", () => {
    const reset = vi.fn();
    const splitter = new Splitter({
      axis: "y",
      sign: -1,
      label: "Resize Problems",
      testId: "splitter-bottom",
      read: () => ({ value: 240, min: 80, max: 720 }),
      write: () => undefined,
      reset,
    });
    splitter.element.dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
    expect(reset).toHaveBeenCalledOnce();
    expect(splitter.element.getAttribute("aria-orientation")).toBe("horizontal");
  });
});
