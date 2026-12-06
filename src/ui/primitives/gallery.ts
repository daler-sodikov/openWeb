// A page that shows every primitive in its states, for looking at the design
// in both themes: open the app with `?primitives` (and `&theme=light` or
// `&theme=dark`). It uses the real primitives and tokens, nothing else.
import { button, iconButton } from "./button";
import { panelHeader, statusBarItem, tooltip } from "./chrome";
import { dialog } from "./dialog";
import { input } from "./input";
import { menu } from "./menu";
import { listRow, tab, treeRow } from "./rows";

function glyph(char: string): HTMLElement {
  const node = document.createElement("span");
  node.textContent = char;
  return node;
}

function section(title: string, ...content: HTMLElement[]): HTMLElement {
  const node = document.createElement("section");
  node.className = "ui-gallery-section";
  const heading = document.createElement("h2");
  heading.className = "ui-gallery-heading";
  heading.textContent = title;
  const row = document.createElement("div");
  row.className = "ui-gallery-row";
  row.append(...content);
  node.append(heading, row);
  return node;
}

/** Renders the gallery into `root`. */
export function renderGallery(root: HTMLElement): void {
  const theme = new URLSearchParams(window.location.search).get("theme");
  if (theme === "dark" || theme === "light") document.documentElement.dataset.theme = theme;
  const page = document.createElement("main");
  page.className = "ui-gallery";
  page.dataset.testid = "ui-gallery";

  const noop = (): void => undefined;
  const tabs = [
    tab({ label: "main.ts", icon: glyph("T"), active: true, onSelect: noop, onClose: noop }),
    tab({ label: "app.css", icon: glyph("C"), modified: true, onSelect: noop, onClose: noop }),
    tab({ label: "notes.md", icon: glyph("M"), onSelect: noop, onClose: noop }),
  ];
  const withTip = iconButton({ label: "Search Everywhere", icon: glyph("⌕"), onClick: noop });
  tooltip(withTip, "Search Everywhere (Shift Shift)");

  const tree = document.createElement("div");
  tree.className = "ui-gallery-panel";
  tree.setAttribute("role", "tree");
  tree.append(
    treeRow({
      label: "project",
      depth: 0,
      expandable: true,
      expanded: true,
      suffix: "~/work/project",
      onActivate: noop,
    }).element,
    treeRow({
      label: "src",
      depth: 1,
      expandable: true,
      expanded: true,
      icon: glyph("▪"),
      onActivate: noop,
    }).element,
    treeRow({
      label: "main.ts",
      depth: 2,
      icon: glyph("T"),
      selected: true,
      onActivate: noop,
    }).element,
    treeRow({ label: "util.ts", depth: 2, icon: glyph("T"), onActivate: noop }).element,
    treeRow({
      label: "node_modules",
      depth: 1,
      expandable: true,
      muted: true,
      suffix: "library root",
      onActivate: noop,
    }).element,
  );

  const list = document.createElement("div");
  list.className = "ui-gallery-panel";
  list.setAttribute("role", "listbox");
  list.append(
    listRow({
      label: "Go to File",
      detail: "Navigate",
      shortcut: "Ctrl+Shift+N",
      selected: true,
      onActivate: noop,
    }).element,
    listRow({ label: "Find in Files", shortcut: "Ctrl+Shift+F", onActivate: noop }).element,
    listRow({ label: "Rename…", detail: "Refactor", onActivate: noop }).element,
  );

  const sample = menu({
    label: "File",
    onClose: noop,
    items: [
      { label: "&New File", shortcut: "Ctrl+N" },
      { label: "&Open…", shortcut: "Ctrl+O" },
      { label: "Open &Recent", submenu: [{ label: "project" }] },
      { separator: true },
      { label: "&Save", shortcut: "Ctrl+S", disabled: true },
      { label: "E&xit" },
    ],
  });
  // Shown in flow in the gallery, not floating.
  sample.classList.add("ui-gallery-static");

  const header = panelHeader({
    title: "Problems",
    actions: [iconButton({ label: "Close", icon: glyph("×"), onClick: noop })],
  });

  const showDialog = button({
    label: "Open dialog",
    onClick: () => {
      const content = document.createElement("div");
      content.append(input({ label: "Name", value: "main.ts" }));
      dialog({ title: "Rename file", content, apply: true, onOk: noop }).open();
    },
  });

  const code = document.createElement("pre");
  code.className = "ui-gallery-code";
  code.textContent = "const sum = (a: number, b: number) => a + b; // 0O 1lI ->";

  page.append(
    section(
      "Buttons",
      button({ label: "Primary", variant: "primary", onClick: noop }),
      button({ label: "Secondary", onClick: noop }),
      button({ label: "Ghost", variant: "ghost", onClick: noop }),
      button({ label: "Disabled", disabled: true, onClick: noop }),
      iconButton({ label: "Split right", icon: glyph("▥"), onClick: noop }),
      iconButton({ label: "Toggled", icon: glyph("▤"), pressed: true, onClick: noop }),
      withTip,
    ),
    section("Tabs", ...tabs.map((t) => t.element)),
    section(
      "Input",
      input({ label: "Filter", placeholder: "Filter" }),
      input({ label: "Bad", value: "oops", invalid: true }),
    ),
    section("Tree and list", tree, list),
    section("Menu", sample),
    section("Panel header", header),
    section(
      "Status bar",
      statusBarItem({ text: "12:4" }).element,
      statusBarItem({ text: "UTF-8", onClick: noop }).element,
      statusBarItem({ text: "TypeScript", onClick: noop, icon: glyph("●") }).element,
    ),
    section("Dialog", showDialog),
    section("Code font", code),
  );
  root.replaceChildren(page);
}
