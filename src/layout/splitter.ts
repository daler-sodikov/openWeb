// A drag handle between two panels. It is a focusable ARIA separator: the
// pointer drags it (with pointer capture, so it works outside the window),
// the arrow keys move it, Home/End jump to the limits and a double click
// resets the panel. Escape or a cancelled pointer (the system took it away)
// ends a drag and puts the panel back to the size it had when the drag began.
// The handle owns no sizes: it asks its owner for the current size and limits
// and reports new sizes, and refreshes its own ARIA values after each one.
import { clamp, keyResize } from "./model";

export interface SplitterOptions {
  /** "x": the handle sits between columns and moves left/right. */
  axis: "x" | "y";
  /** +1 when moving toward the end of the axis grows the controlled panel. */
  sign: 1 | -1;
  /** Accessible name, e.g. "Resize Project". */
  label: string;
  testId: string;
  /** Current size of the controlled panel and what it may take. */
  read(): { value: number; min: number; max: number };
  /** Applies a size; `final` is true when the gesture is over (persist then). */
  write(value: number, final: boolean): void;
  /** Back to the default size (double click). */
  reset(): void;
}

interface Drag {
  pointer: number;
  start: number;
  /** Where the pointer was last seen, so an event without coordinates is not read as 0. */
  last: number;
  origin: number;
  min: number;
  max: number;
}

export class Splitter {
  readonly element = document.createElement("div");
  private drag: Drag | null = null;

  constructor(private readonly options: SplitterOptions) {
    const el = this.element;
    el.className = `splitter splitter-${options.axis}`;
    el.dataset.testid = options.testId;
    el.setAttribute("role", "separator");
    // A separator between columns is a vertical line.
    el.setAttribute("aria-orientation", options.axis === "x" ? "vertical" : "horizontal");
    el.setAttribute("aria-label", options.label);
    el.tabIndex = 0;
    el.addEventListener("pointerdown", (event) => {
      this.onDown(event);
    });
    el.addEventListener("pointermove", (event) => {
      this.onMove(event);
    });
    el.addEventListener("pointerup", (event) => {
      this.onUp(event);
    });
    el.addEventListener("pointercancel", (event) => {
      this.cancel(event.pointerId);
    });
    // The capture was taken away without a pointerup (a dialog, a lost window).
    el.addEventListener("lostpointercapture", (event) => {
      this.cancel(event.pointerId);
    });
    el.addEventListener("dblclick", () => {
      options.reset();
      this.sync();
    });
    el.addEventListener("keydown", (event) => {
      this.onKey(event);
    });
  }

  /** Refreshes aria-valuenow/min/max after the layout changed. */
  sync(): void {
    const { value, min, max } = this.options.read();
    const el = this.element;
    el.setAttribute("aria-valuenow", String(Math.round(value)));
    el.setAttribute("aria-valuemin", String(Math.round(min)));
    el.setAttribute("aria-valuemax", String(Math.round(max)));
  }

  private position(event: PointerEvent): number {
    return this.options.axis === "x" ? event.clientX : event.clientY;
  }

  private target(drag: Drag, event: PointerEvent): number {
    const moved = (this.position(event) - drag.start) * this.options.sign;
    return clamp(drag.origin + moved, drag.min, drag.max);
  }

  private onDown(event: PointerEvent): void {
    if (event.button !== 0) return;
    event.preventDefault();
    const { value, min, max } = this.options.read();
    const start = this.position(event);
    this.drag = { pointer: event.pointerId, start, last: start, origin: value, min, max };
    this.element.setPointerCapture(event.pointerId);
    this.element.classList.add("dragging");
    document.documentElement.dataset.resizing = this.options.axis;
    // The handle is not focused by a pointer drag, so Escape is heard on the window.
    window.addEventListener("keydown", this.onEscape, true);
  }

  private onMove(event: PointerEvent): void {
    const drag = this.drag;
    if (drag?.pointer !== event.pointerId) return;
    drag.last = this.position(event);
    this.options.write(this.target(drag, event), false);
    this.sync();
  }

  private onUp(event: PointerEvent): void {
    const drag = this.drag;
    if (drag?.pointer !== event.pointerId) return;
    this.finish(drag);
    // A click without movement must not store the default size as a choice.
    if (this.position(event) !== drag.start) {
      this.options.write(this.target(drag, event), true);
      this.sync();
    }
  }

  /** Ends the drag without keeping it: the panel goes back to its size at the start. */
  private cancel(pointer: number): void {
    const drag = this.drag;
    if (drag?.pointer !== pointer) return;
    this.finish(drag);
    this.options.write(drag.origin, false);
    this.sync();
  }

  private finish(drag: Drag): void {
    this.drag = null;
    window.removeEventListener("keydown", this.onEscape, true);
    if (this.element.hasPointerCapture(drag.pointer)) {
      this.element.releasePointerCapture(drag.pointer);
    }
    this.element.classList.remove("dragging");
    delete document.documentElement.dataset.resizing;
  }

  private readonly onEscape = (event: KeyboardEvent): void => {
    if (event.key !== "Escape" || !this.drag) return;
    event.preventDefault();
    event.stopPropagation();
    this.cancel(this.drag.pointer);
  };

  private onKey(event: KeyboardEvent): void {
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    const horizontal = this.options.axis === "x";
    const change = keyResize(event.key, event.shiftKey, horizontal, this.options.sign);
    if (!change) return;
    event.preventDefault();
    const { value, min, max } = this.options.read();
    const next = "delta" in change ? value + change.delta : change.edge === "min" ? min : max;
    this.options.write(clamp(next, min, max), true);
    this.sync();
  }
}
