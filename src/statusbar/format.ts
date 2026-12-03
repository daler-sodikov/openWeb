// Text of the status bar items that are plain facts about the open file.

/**
 * The only encoding Ferrule reads and writes: a file that is not valid UTF-8
 * is refused when it is opened (`ferrule_vfs::decode`), so every open file is
 * UTF-8 and the label is never a guess.
 */
export const ENCODING_LABEL = "UTF-8";

/** What the indent item shows for an indentation unit (a tab or spaces). */
export interface IndentLabel {
  text: string;
  title: string;
}

/** The status bar label for the indentation unit of the active file. */
export function indentLabel(unit: string, tabWidth: number): IndentLabel {
  if (unit === "\t") {
    return {
      text: `Tabs (${String(tabWidth)})`,
      title: `Indent with tabs, tab width ${String(tabWidth)}`,
    };
  }
  if (unit.length > 0 && /^ +$/.test(unit)) {
    const count = unit.length;
    const text = count === 1 ? "1 space" : `${String(count)} spaces`;
    return { text, title: `Indent with ${text}` };
  }
  return { text: "Indent", title: "Mixed indentation unit" };
}
