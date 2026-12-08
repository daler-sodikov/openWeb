// The "islands" shell: a frame holding rounded panels with gaps between
// them, a stripe of tool window buttons at the left and bottom edges, and
// drag handles between the panels. Tool windows register themselves
// (generic registry: the Debug window plugs in the same way); the layout
// only decides sizes and visibility of the regions, never what is inside.
import { chordMatches, focusedViewOwns } from "../ui/keys";
import {
  DEFAULT_LIMITS,
  EDITOR_MIN,
  type LayoutStorage,
  type PersistedLayout,
  type Side,
  type SizeLimits,
  browserStorage,
  clamp,
  maxSize,
  parseLayout,
  resolveSize,
  serializeLayout,
  storageKey,
} from "./model";
import { Splitter } from "./splitter";

/** One tool window the layout places and lists in a stripe. */
export interface ToolWindowSpec {
  /** Stable id; sizes are remembered under it. */
  id: string;
  title: string;
  /** Which edge region holds the window. */
  side: Side;
  /** Which stripe has its button. */
  stripe: "left" | "bottom";
  /** The window's root; it hides itself with the `hidden` attribute. */
  element: HTMLElement;
  /** Text for the stripe button when the window has no icon. */
  glyph: string;
  /** Icon for the stripe button (`uiIcon(...)`); it replaces the glyph. */
  icon?: Node;
  /** Shortcut text for the tooltip. */
  shortcut?: string;
  /** Chord (CodeMirror notation) the layout handles itself, e.g. "Alt-1". */
  chord?: string;
  limits?: Partial<SizeLimits>;
  /** Shows the window; defaults to removing `hidden`. */
  open?(): void;
  /** Hides the window; defaults to setting `hidden`. */
  close?(): void;
  /** Remember across starts that the user collapsed it (the layout can reopen it by itself). */
  restoreState?: boolean;
}

export interface IslandsOptions {
  toolbar: HTMLElement;
  status: HTMLElement;
  /** The editor area (tabs, editors, welcome text). */
  editor: HTMLElement;
  /** Parent of the editor groups; gets a handle between split groups. */
  groups: HTMLElement;
  windowLabel?: string;
  storage?: LayoutStorage | null;
  mac?: boolean;
}

interface Entry {
  spec: ToolWindowSpec;
  limits: SizeLimits;
  button: HTMLButtonElement;
}

interface Slot {
  entry: Entry | null;
  size: number;
  min: number;
  max: number;
}

function div(className: string, testid?: string): HTMLDivElement {
  const node = document.createElement("div");
  node.className = className;
  if (testid) node.dataset.testid = testid;
  return node;
}

function cssPixels(name: string, fallback: number): number {
  const value = Number.parseFloat(
    getComputedStyle(document.documentElement).getPropertyValue(name),
  );
  return Number.isFinite(value) ? value : fallback;
}

let current: IslandsLayout | null = null;

function remember(layout: IslandsLayout): void {
  current = layout;
}

/** The layout of the running app (tests register extra tool windows through it). */
export function currentLayout(): IslandsLayout | null {
  return current;
}

export class IslandsLayout {
  readonly element = div("workbench islands", "islands");
  private readonly middle = div("islands-middle");
  private readonly regions: Record<Side, HTMLElement>;
  private readonly stripes: Record<"left" | "bottom", HTMLElement>;
  private readonly splitters: Record<Side, Splitter>;
  private readonly entries: Entry[] = [];
  private readonly state: PersistedLayout;
  private readonly storage: LayoutStorage | null;
  private readonly key: string;
  private readonly mac: boolean;
  private readonly handle: number;
  private readonly stripeWidth: number;
  private readonly groupMin: number;
  private dims = { width: 0, height: 0 };
  private readonly applied = new Map<string, string>();
  private groupsEl: HTMLElement | null = null;
  private groupSplitter: Splitter | null = null;

  constructor(options: IslandsOptions) {
    this.key = storageKey(options.windowLabel ?? "main");
    this.storage = options.storage === undefined ? browserStorage() : options.storage;
    this.mac = options.mac ?? false;
    this.state = parseLayout(this.load());
    this.handle = cssPixels("--isl-handle", 6);
    this.stripeWidth = cssPixels("--isl-stripe", 40);
    this.groupMin = cssPixels("--isl-group-min", 160);

    const center = div("islands-center");
    const editorIsland = div("island island-editor", "island-editor");
    editorIsland.append(options.editor);
    this.regions = {
      left: div("island region region-left", "region-left"),
      right: div("island region region-right", "region-right"),
      bottom: div("island region region-bottom", "region-bottom"),
    };
    this.stripes = {
      left: div("stripe stripe-left", "stripe-left"),
      bottom: div("stripe stripe-bottom", "stripe-bottom"),
    };
    this.stripes.left.setAttribute("aria-label", "Tool windows");
    this.stripes.bottom.setAttribute("aria-label", "Bottom tool windows");
    this.stripes.bottom.hidden = true;
    this.splitters = {
      left: this.sideSplitter("left", "x", 1),
      right: this.sideSplitter("right", "x", -1),
      bottom: this.sideSplitter("bottom", "y", -1),
    };
    center.append(editorIsland, this.splitters.bottom.element, this.regions.bottom);
    this.middle.append(
      this.stripes.left,
      this.regions.left,
      this.splitters.left.element,
      center,
      this.splitters.right.element,
      this.regions.right,
    );
    this.element.append(options.toolbar, this.middle, this.stripes.bottom, options.status);

    this.watchGroups(options.groups);
    window.addEventListener(
      "keydown",
      (event) => {
        this.onKey(event);
      },
      true,
    );
    if (typeof ResizeObserver !== "undefined") {
      new ResizeObserver((entries) => {
        const box = entries[0]?.contentRect;
        if (!box) return;
        this.dims = { width: box.width, height: box.height };
        this.apply();
      }).observe(this.middle);
    }
    remember(this);
    this.apply();
  }

  /** Adds a tool window: places it in its region and gives it a stripe button. */
  register(spec: ToolWindowSpec): void {
    const limits = { ...DEFAULT_LIMITS[spec.side], ...spec.limits };
    const button = document.createElement("button");
    button.type = "button";
    button.className = "stripe-button";
    button.dataset.testid = `stripe-${spec.id}`;
    button.title = spec.shortcut ? `${spec.title} (${spec.shortcut})` : spec.title;
    button.setAttribute("aria-label", spec.title);
    if (spec.shortcut) button.setAttribute("aria-keyshortcuts", spec.shortcut);
    if (spec.icon) button.append(spec.icon);
    else button.textContent = spec.glyph;
    button.addEventListener("click", () => {
      this.toggle(spec.id);
    });
    this.entries.push({ spec, limits, button });
    this.regions[spec.side].append(spec.element);
    this.stripes[spec.stripe].append(button);
    this.stripes[spec.stripe].hidden = false;
    if (spec.restoreState && this.state.collapsed[spec.id]) spec.element.hidden = true;
    new MutationObserver(() => {
      if (spec.restoreState) {
        if (spec.element.hidden) this.state.collapsed[spec.id] = true;
        else Reflect.deleteProperty(this.state.collapsed, spec.id);
        this.save();
      }
      this.apply();
    }).observe(spec.element, { attributes: true, attributeFilter: ["hidden"] });
    this.apply();
  }

  /** Collapses an open tool window or restores a collapsed one (stripe button, shortcut). */
  toggle(id: string): void {
    const entry = this.entries.find((e) => e.spec.id === id);
    if (!entry) return;
    const { spec } = entry;
    if (spec.element.hidden) {
      if (spec.open) spec.open();
      else spec.element.hidden = false;
    } else if (spec.close) {
      spec.close();
    } else {
      spec.element.hidden = true;
    }
  }

  // Sizes

  private activeEntry(side: Side): Entry | null {
    return this.entries.find((e) => e.spec.side === side && !e.spec.element.hidden) ?? null;
  }

  private slot(entry: Entry | null, available: number, reserved: number): Slot {
    if (!entry) return { entry, size: 0, min: 0, max: 0 };
    const requested = this.state.sizes[entry.spec.id] ?? entry.limits.initial;
    return {
      entry,
      size: resolveSize(requested, entry.limits, available, reserved),
      min: entry.limits.min,
      max: maxSize(entry.limits, available, reserved),
    };
  }

  /**
   * Content size of the middle area. The ResizeObserver reports it, but its
   * first report only comes with the first frame. A resize before that must not
   * see an empty window (it would save the minimum as the user's size), so
   * until then the area is measured here.
   */
  private area(): { width: number; height: number } {
    if (this.dims.width > 0) return this.dims;
    const style = getComputedStyle(this.middle);
    const px = (value: string) => Number.parseFloat(value) || 0;
    return {
      width: this.middle.clientWidth - px(style.paddingLeft) - px(style.paddingRight),
      height: this.middle.clientHeight - px(style.paddingTop) - px(style.paddingBottom),
    };
  }

  private metrics(): Record<Side, Slot> {
    const area = this.area();
    const entries = {
      left: this.activeEntry("left"),
      right: this.activeEntry("right"),
      bottom: this.activeEntry("bottom"),
    };
    const gap = (entry: Entry | null) => (entry ? this.handle : 0);
    const width = area.width - this.stripeWidth - gap(entries.left) - gap(entries.right);
    const left = this.slot(
      entries.left,
      width,
      EDITOR_MIN.width + (entries.right?.limits.min ?? 0),
    );
    const right = this.slot(entries.right, width, EDITOR_MIN.width + left.size);
    const bottom = this.slot(entries.bottom, area.height - gap(entries.bottom), EDITOR_MIN.height);
    return { left, right, bottom };
  }

  private setVar(name: string, value: string): void {
    if (this.applied.get(name) === value) return;
    this.applied.set(name, value);
    this.middle.style.setProperty(name, value);
  }

  /**
   * Writes the sizes to the DOM. Cheap: runs on every pointer move. Whether a
   * region is open is decided by CSS (:has), not here, so a window that shows
   * itself can measure itself in the same tick. A closed region keeps the size
   * its next window will have.
   */
  private apply(): void {
    const m = this.metrics();
    for (const side of ["left", "right", "bottom"] as const) {
      const slot = m[side];
      const next = this.entries.find((e) => e.spec.side === side);
      const size = slot.entry
        ? slot.size
        : next
          ? (this.state.sizes[next.spec.id] ?? next.limits.initial)
          : null;
      if (size !== null) this.setVar(`--isl-${side}`, `${String(size)}px`);
      this.regions[side].dataset.open = String(slot.entry !== null);
      if (slot.entry) {
        const splitter = this.splitters[side];
        splitter.element.setAttribute("aria-label", `Resize ${slot.entry.spec.title}`);
        splitter.sync();
      }
    }
    for (const { spec, button } of this.entries) {
      button.setAttribute("aria-pressed", String(!spec.element.hidden));
    }
  }

  private sideSplitter(side: Side, axis: "x" | "y", sign: 1 | -1): Splitter {
    const splitter = new Splitter({
      axis,
      sign,
      label: `Resize ${side} tool window`,
      testId: `splitter-${side}`,
      read: () => {
        const slot = this.metrics()[side];
        return { value: slot.size, min: slot.min, max: slot.max };
      },
      write: (value, final) => {
        const entry = this.metrics()[side].entry;
        if (!entry) return;
        this.state.sizes[entry.spec.id] = Math.round(value);
        this.apply();
        if (final) this.save();
      },
      reset: () => {
        const entry = this.metrics()[side].entry;
        if (!entry) return;
        Reflect.deleteProperty(this.state.sizes, entry.spec.id);
        this.apply();
        this.save();
      },
    });
    splitter.element.classList.add(`splitter-side-${side}`);
    return splitter;
  }

  // Split editor groups

  private watchGroups(container: HTMLElement): void {
    this.groupsEl = container;
    new MutationObserver(() => {
      this.syncGroups();
    }).observe(container, { childList: true });
    this.syncGroups();
  }

  private makeGroupSplitter(container: HTMLElement): Splitter {
    return new Splitter({
      axis: "x",
      sign: 1,
      label: "Resize editor groups",
      testId: "splitter-groups",
      read: () => {
        const total = container.getBoundingClientRect().width;
        const first = container.querySelector(":scope > .editor-group");
        const value = first ? first.getBoundingClientRect().width : total / 2;
        const max = Math.max(this.groupMin, total - this.handle - this.groupMin);
        return { value, min: this.groupMin, max };
      },
      write: (value, final) => {
        const total = container.getBoundingClientRect().width;
        if (total <= 0) return;
        this.state.groupRatio = clamp(value / total, 0.05, 0.95);
        this.applyGroupRatio(container);
        if (final) this.save();
      },
      reset: () => {
        this.state.groupRatio = null;
        this.applyGroupRatio(container);
        this.save();
      },
    });
  }

  /** A handle between the first two editor groups, only while there are two. */
  private syncGroups(): void {
    const container = this.groupsEl;
    if (!container) return;
    const [first, second] = [...container.children].filter((c) =>
      c.classList.contains("editor-group"),
    );
    if (!first || !second) {
      this.groupSplitter?.element.remove();
      container.removeAttribute("data-split");
      return;
    }
    this.groupSplitter ??= this.makeGroupSplitter(container);
    container.dataset.split = "true";
    this.applyGroupRatio(container);
    if (first.nextElementSibling !== this.groupSplitter.element) {
      first.after(this.groupSplitter.element);
    }
    this.groupSplitter.sync();
  }

  private applyGroupRatio(container: HTMLElement): void {
    if (this.state.groupRatio === null) container.style.removeProperty("--isl-group-a");
    else container.style.setProperty("--isl-group-a", `${String(this.state.groupRatio * 100)}%`);
  }

  // Shortcuts and persistence

  private onKey(event: KeyboardEvent): void {
    // Alt+<digit> typed in a shell belongs to the shell, and in a text field
    // (a popup's search box, the run chooser) it is not a layout command.
    const active = document.activeElement;
    if (active?.closest(".terminal")) return;
    if (active instanceof HTMLInputElement || active instanceof HTMLSelectElement) return;
    if (focusedViewOwns(event, this.mac)) return;
    for (const { spec } of this.entries) {
      if (spec.chord && chordMatches(event, spec.chord, this.mac)) {
        event.preventDefault();
        event.stopPropagation();
        this.toggle(spec.id);
        return;
      }
    }
  }

  private load(): string | null {
    try {
      return this.storage?.getItem(this.key) ?? null;
    } catch {
      return null;
    }
  }

  private save(): void {
    try {
      this.storage?.setItem(this.key, serializeLayout(this.state));
    } catch {
      // Storage full or blocked: the layout is just not remembered.
    }
  }
}
