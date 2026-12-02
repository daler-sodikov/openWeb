// Layout model: size limits, clamping, keyboard steps and the persisted
// state. Pure functions, no DOM, so the rules are unit tested.

/** Where a tool window docks. */
export type Side = "left" | "right" | "bottom";

/** Size limits of one panel along its resizing axis, in CSS pixels. */
export interface SizeLimits {
  min: number;
  max: number;
  /** Size used on first start and after a double click on the handle. */
  initial: number;
}

/** The editor area never gets smaller than this (width, height). */
export const EDITOR_MIN = { width: 240, height: 120 } as const;

/** Side panels, by dock side. */
export const DEFAULT_LIMITS: Record<Side, SizeLimits> = {
  left: { min: 140, max: 640, initial: 260 },
  right: { min: 160, max: 720, initial: 300 },
  bottom: { min: 80, max: 720, initial: 240 },
};

export function clamp(value: number, min: number, max: number): number {
  return Math.min(Math.max(value, min), max);
}

/**
 * Size a panel may take, given the space the window offers along the axis
 * (`available`, without gaps) and the space already claimed by the other
 * panels and the editor minimum (`reserved`). The minimum wins when the
 * window is too small for both: the editor then shrinks instead, down to
 * what `.islands` allows, and the window's own minimum size keeps it usable.
 */
export function resolveSize(
  requested: number,
  limits: SizeLimits,
  available: number,
  reserved: number,
): number {
  return Math.round(clamp(requested, limits.min, maxSize(limits, available, reserved)));
}

/** Largest size `resolveSize` allows (see there). */
export function maxSize(limits: SizeLimits, available: number, reserved: number): number {
  return Math.max(limits.min, Math.min(limits.max, available - reserved));
}

/** Size change caused by a key on a focused handle, or null for other keys. */
export type KeyResize = { delta: number } | { edge: "min" | "max" } | null;

/**
 * Keyboard resizing of a handle. `horizontal` handles (between columns) use
 * Left/Right, vertical ones (between rows) Up/Down. The arrows move the
 * handle in the arrow's direction; `sign` says whether that grows the panel
 * (+1 for the panel before the handle, -1 for the panel after it).
 */
export function keyResize(
  key: string,
  shift: boolean,
  horizontal: boolean,
  sign: 1 | -1,
): KeyResize {
  const step = shift ? 48 : 12;
  if (key === "Home") return { edge: "min" };
  if (key === "End") return { edge: "max" };
  const toward = horizontal
    ? key === "ArrowRight"
      ? 1
      : key === "ArrowLeft"
        ? -1
        : 0
    : key === "ArrowDown"
      ? 1
      : key === "ArrowUp"
        ? -1
        : 0;
  return toward === 0 ? null : { delta: toward * sign * step };
}

/** Everything that is remembered between starts. */
export interface PersistedLayout {
  version: 1;
  /** Last size of each tool window, by id. */
  sizes: Record<string, number>;
  /** Tool windows the user collapsed on purpose, by id. */
  collapsed: Record<string, boolean>;
  /** Share of the editor area taken by the first split group (0..1). */
  groupRatio: number | null;
}

export function emptyLayout(): PersistedLayout {
  return { version: 1, sizes: {}, collapsed: {}, groupRatio: null };
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** Reads stored text; anything unexpected falls back to the defaults. */
export function parseLayout(text: string | null): PersistedLayout {
  const layout = emptyLayout();
  if (!text) return layout;
  let data: unknown;
  try {
    data = JSON.parse(text);
  } catch {
    return layout;
  }
  if (!isRecord(data) || data.version !== 1) return layout;
  if (isRecord(data.sizes)) {
    for (const [id, size] of Object.entries(data.sizes)) {
      if (typeof size === "number" && Number.isFinite(size) && size > 0) layout.sizes[id] = size;
    }
  }
  if (isRecord(data.collapsed)) {
    for (const [id, value] of Object.entries(data.collapsed)) {
      if (value === true) layout.collapsed[id] = true;
    }
  }
  const ratio = data.groupRatio;
  if (typeof ratio === "number" && Number.isFinite(ratio) && ratio > 0 && ratio < 1) {
    layout.groupRatio = ratio;
  }
  return layout;
}

export function serializeLayout(layout: PersistedLayout): string {
  return JSON.stringify(layout);
}

/** Where the layout is stored (per window). */
export function storageKey(windowLabel: string): string {
  return `ferrule.layout.v1.${windowLabel}`;
}

/** Minimal storage the layout needs (localStorage, or a stub in tests). */
export interface LayoutStorage {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

/** localStorage, or null where it is blocked (the layout then just is not remembered). */
export function browserStorage(): LayoutStorage | null {
  try {
    const probe = window.localStorage;
    probe.getItem(storageKey("probe"));
    return probe;
  } catch {
    return null;
  }
}
