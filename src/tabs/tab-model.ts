// What a tab bar shows, decided without a DOM so it can be tested.

/** One open document of an editor group. */
export interface TabItem {
  path: string;
  name: string;
  dirty: boolean;
  readOnly: boolean;
  active: boolean;
}

/** An entry of the "all tabs" menu that opens when the strip overflows. */
export interface OverflowEntry {
  label: string;
  /** "●" for a modified document, shown right-aligned. */
  shortcut?: string;
  index: number;
}

/** Whether the strip holds more tabs than fit (a pixel of rounding is ignored). */
export function isOverflowing(scrollWidth: number, clientWidth: number): boolean {
  return clientWidth > 0 && scrollWidth - clientWidth > 1;
}

/**
 * The entries of the overflow menu: every tab, in order. Tabs that share a
 * file name carry their folder, so two `index.ts` can be told apart.
 */
export function overflowEntries(tabs: readonly TabItem[]): OverflowEntry[] {
  const counts = new Map<string, number>();
  for (const tab of tabs) counts.set(tab.name, (counts.get(tab.name) ?? 0) + 1);
  return tabs.map((tab, index) => {
    const shared = (counts.get(tab.name) ?? 0) > 1;
    const folder = tab.path.includes("/") ? tab.path.slice(0, tab.path.lastIndexOf("/")) : "";
    const entry: OverflowEntry = {
      label: shared && folder ? `${tab.name} — ${folder}` : tab.name,
      index,
    };
    if (tab.dirty) entry.shortcut = "●";
    return entry;
  });
}
