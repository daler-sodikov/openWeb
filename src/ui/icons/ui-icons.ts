// UI icons (toolbar, chevrons, tool window stripes, menus, status bar):
// Lucide, ISC (see THIRD_PARTY_LICENSES.md), imported as raw SVG so only the
// ones listed here reach the bundle. `icons.allowlist.json` must list exactly
// these names (icons.test.ts checks it).
import "./icons.css";

import bug from "lucide-static/icons/bug.svg?raw";
import check from "lucide-static/icons/check.svg?raw";
import chevronDown from "lucide-static/icons/chevron-down.svg?raw";
import chevronRight from "lucide-static/icons/chevron-right.svg?raw";
import chevronUp from "lucide-static/icons/chevron-up.svg?raw";
import circleAlert from "lucide-static/icons/circle-alert.svg?raw";
import circleX from "lucide-static/icons/circle-x.svg?raw";
import columns2 from "lucide-static/icons/columns-2.svg?raw";
import ellipsis from "lucide-static/icons/ellipsis.svg?raw";
import folderTree from "lucide-static/icons/folder-tree.svg?raw";
import gitBranch from "lucide-static/icons/git-branch.svg?raw";
import info from "lucide-static/icons/info.svg?raw";
import minus from "lucide-static/icons/minus.svg?raw";
import panelBottom from "lucide-static/icons/panel-bottom.svg?raw";
import panelLeft from "lucide-static/icons/panel-left.svg?raw";
import play from "lucide-static/icons/play.svg?raw";
import plus from "lucide-static/icons/plus.svg?raw";
import refreshCw from "lucide-static/icons/refresh-cw.svg?raw";
import rotateCw from "lucide-static/icons/rotate-cw.svg?raw";
import search from "lucide-static/icons/search.svg?raw";
import settings from "lucide-static/icons/settings.svg?raw";
import square from "lucide-static/icons/square.svg?raw";
import terminal from "lucide-static/icons/terminal.svg?raw";
import triangleAlert from "lucide-static/icons/triangle-alert.svg?raw";
import x from "lucide-static/icons/x.svg?raw";

import { parseSvg } from "./svg";

const UI_ICON_MARKUP = {
  bug,
  check,
  "chevron-down": chevronDown,
  "chevron-right": chevronRight,
  "chevron-up": chevronUp,
  "circle-alert": circleAlert,
  "circle-x": circleX,
  "columns-2": columns2,
  ellipsis,
  "folder-tree": folderTree,
  "git-branch": gitBranch,
  info,
  minus,
  "panel-bottom": panelBottom,
  "panel-left": panelLeft,
  play,
  plus,
  "refresh-cw": refreshCw,
  "rotate-cw": rotateCw,
  search,
  settings,
  square,
  terminal,
  "triangle-alert": triangleAlert,
  x,
} as const;

export type UiIconName = keyof typeof UI_ICON_MARKUP;

/** Every UI icon name (the allowlist test compares it with the allowlist). */
export const UI_ICON_NAMES = Object.keys(UI_ICON_MARKUP) as UiIconName[];

/** A fresh 16px line icon in the current text color. */
export function uiIcon(name: UiIconName): SVGElement {
  return parseSvg(UI_ICON_MARKUP[name], "ui-icon-line");
}
