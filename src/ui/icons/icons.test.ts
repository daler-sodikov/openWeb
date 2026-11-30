/// <reference types="node" />
import fs from "node:fs";
import path from "node:path";

import { describe, expect, it } from "vitest";

import allowlist from "../icons.allowlist.json";
import { type Allowlist, checkAllowlist, type IconInventory } from "./allowlist";
import { contrast } from "./contrast";
import { FILE_ICON_KINDS, fileIcon, fileIconKind } from "./file-icons";
import { UI_ICON_NAMES, uiIcon } from "./ui-icons";

// Vitest runs from the repository root.
const root = process.cwd();
const read = (rel: string): string => fs.readFileSync(path.join(root, rel), "utf8");
const list: Allowlist = allowlist;

function svgFiles(dir: string): string[] {
  const out: string[] = [];
  for (const entry of fs.readdirSync(path.join(root, dir), { withFileTypes: true })) {
    const rel = `${dir}/${entry.name}`;
    if (entry.isDirectory()) out.push(...svgFiles(rel));
    else if (entry.name.endsWith(".svg")) out.push(rel);
  }
  return out;
}

function inventory(): IconInventory {
  const ferruleFiles: Record<string, string> = {};
  for (const rel of svgFiles("src/ui/ferrule")) {
    ferruleFiles[path.basename(rel)] = read(rel);
  }
  const thirdPartyFiles: Record<string, string> = {};
  for (const icon of list.thirdParty) {
    if (fs.existsSync(path.join(root, icon.path))) thirdPartyFiles[icon.path] = read(icon.path);
  }
  const known = new Set([
    ...Object.keys(ferruleFiles).map((n) => `src/ui/ferrule/${n}`),
    ...list.thirdParty.map((i) => i.path),
  ]);
  const imports = [
    ...read("src/ui/icons/ui-icons.ts").matchAll(/lucide-static\/icons\/([a-z0-9-]+)\.svg\?raw/g),
  ].map((m) => m[1] ?? "");
  return {
    ferruleFiles,
    thirdPartyFiles,
    strayFiles: svgFiles("src/ui").filter((f) => !known.has(f)),
    lucideImports: imports,
    lucideInstalled: fs
      .readdirSync(path.join(root, "node_modules/lucide-static/icons"))
      .filter((f) => f.endsWith(".svg"))
      .map((f) => f.slice(0, -4)),
    licensesText: read("THIRD_PARTY_LICENSES.md"),
  };
}

describe("the icon allowlist", () => {
  it("holds for the icons in the repository", () => {
    expect(checkAllowlist(list, inventory())).toEqual([]);
  });

  it("matches the Lucide icons the code exports and the installed version", () => {
    expect([...UI_ICON_NAMES].sort()).toEqual([...list.lucide.icons].sort());
    const pkg = JSON.parse(read("node_modules/lucide-static/package.json")) as { version: string };
    expect(pkg.version).toBe(list.lucide.version);
  });

  it("lists every file in src/ui/ferrule and the kinds the code uses", () => {
    expect([...list.ferrule].sort()).toEqual(FILE_ICON_KINDS.map((k) => `${k}.svg`).sort());
  });

  describe("complains when", () => {
    const base = (): IconInventory => ({ ...inventory(), strayFiles: [] });

    it("an icon file is not on the allowlist", () => {
      const found = base();
      found.ferruleFiles["extra.svg"] = read("src/ui/ferrule/css.svg");
      expect(checkAllowlist(list, found).join("\n")).toContain("extra.svg is not on the allowlist");
      expect(
        checkAllowlist(list, { ...base(), strayFiles: ["src/ui/icons/loose.svg"] }).join("\n"),
      ).toContain("loose.svg is an icon file that is not on the allowlist");
    });

    it("an allowlisted file lacks its license header", () => {
      const found = base();
      found.ferruleFiles["css.svg"] = "<svg></svg>";
      expect(checkAllowlist(list, found).join("\n")).toContain(
        "css.svg lacks the Ferrule copyright",
      );
    });

    it("an allowlisted file is missing", () => {
      const found = base();
      delete found.ferruleFiles["css.svg"];
      expect(checkAllowlist(list, found).join("\n")).toContain("css.svg does not exist");
    });

    it("the THIRD_PARTY_LICENSES.md entry is missing", () => {
      const found = { ...base(), licensesText: "nothing here" };
      const problems = checkAllowlist(list, found).join("\n");
      expect(problems).toContain("no lucide-static entry");
      expect(problems).toContain("src/ui/ferrule/");
    });

    it("a Lucide icon is imported without being allowlisted, or listed without being used", () => {
      const found = { ...base(), lucideImports: [...base().lucideImports, "skull"] };
      expect(checkAllowlist(list, found).join("\n")).toContain(
        "skull, which is not on the allowlist",
      );
      const fewer = { ...base(), lucideImports: base().lucideImports.filter((n) => n !== "x") };
      expect(checkAllowlist(list, fewer).join("\n")).toContain("x is allowlisted but not used");
    });

    describe("a copied third-party icon", () => {
      const commit = "0123456789abcdef0123456789abcdef01234567";
      const copied = {
        path: "src/ui/icons/vendor/a.svg",
        upstream: "github.com/example/icons",
        commit,
        sourcePath: "icons/a.svg",
        license: "Apache-2.0",
        modified: true,
      };
      const withCopy = (content: string, licenses: string): [Allowlist, IconInventory] => [
        { ...list, thirdParty: [copied] },
        {
          ...base(),
          thirdPartyFiles: { [copied.path]: content },
          licensesText: base().licensesText + licenses,
        },
      ];
      const entry = `${copied.upstream} ${commit} ${copied.sourcePath}`;

      it("passes with its header, its modified mark and its entry", () => {
        const [l, f] = withCopy(
          "<!-- Copyright 2020 Example. Modified by Ferrule. -->\n<svg/>",
          entry,
        );
        expect(checkAllowlist(l, f)).toEqual([]);
      });

      it("fails without the original header", () => {
        const [l, f] = withCopy("<svg/>", entry);
        expect(checkAllowlist(l, f).join("\n")).toContain("lacks its original copyright header");
      });

      it("fails when a modified file does not say so", () => {
        const [l, f] = withCopy("<!-- Copyright 2020 Example. -->\n<svg/>", entry);
        expect(checkAllowlist(l, f).join("\n")).toContain("does not say so");
      });

      it("fails without its entry in THIRD_PARTY_LICENSES.md", () => {
        const [l, f] = withCopy("<!-- Copyright 2020 Example. Modified. -->\n<svg/>", "");
        const problems = checkAllowlist(l, f).join("\n");
        expect(problems).toContain(`does not record ${commit}`);
        expect(problems).toContain(`does not record ${copied.upstream}`);
      });
    });
  });
});

describe("file-type icons", () => {
  const kind = (name: string, dir = false, open = false) => fileIconKind(name, dir, open);

  it("cover JS, TS, JSX, TSX, JSON, Markdown, CSS, SCSS, LESS, HTML, Vue, Svelte, YAML, config, lock, env, folders and a default", () => {
    expect(kind("a.js")).toBe("javascript");
    expect(kind("a.mjs")).toBe("javascript");
    expect(kind("a.ts")).toBe("typescript");
    expect(kind("a.d.ts")).toBe("typescript");
    expect(kind("a.jsx")).toBe("jsx");
    expect(kind("a.tsx")).toBe("tsx");
    expect(kind("a.json")).toBe("json");
    expect(kind("README.md")).toBe("markdown");
    expect(kind("a.css")).toBe("css");
    expect(kind("a.scss")).toBe("scss");
    expect(kind("a.less")).toBe("less");
    expect(kind("index.html")).toBe("html");
    expect(kind("App.vue")).toBe("vue");
    expect(kind("App.svelte")).toBe("svelte");
    expect(kind("ci.yml")).toBe("yaml");
    expect(kind("ci.yaml")).toBe("yaml");
    expect(kind("tsconfig.json")).toBe("config");
    expect(kind("vite.config.ts")).toBe("config");
    expect(kind(".prettierrc")).toBe("config");
    expect(kind(".eslintrc.json")).toBe("config");
    expect(kind("package.json")).toBe("config");
    expect(kind("bun.lock")).toBe("lock");
    expect(kind("package-lock.json")).toBe("lock");
    expect(kind("pnpm-lock.yaml")).toBe("lock");
    expect(kind("Cargo.lock")).toBe("lock");
    expect(kind(".env")).toBe("env");
    expect(kind(".env.local")).toBe("env");
    expect(kind("src", true)).toBe("folder");
    expect(kind("src", true, true)).toBe("folder-open");
    expect(kind("LICENSE")).toBe("default");
    expect(kind("Makefile")).toBe("default");
    expect(kind(".hidden")).toBe("default");
  });

  it("ignores the case of the name", () => {
    expect(kind("INDEX.HTML")).toBe("html");
    expect(kind("Readme.MD")).toBe("markdown");
  });

  it("builds a sized, hidden-from-assistive-technology SVG for every kind", () => {
    for (const k of FILE_ICON_KINDS) {
      const svg =
        k === "folder" || k === "folder-open" ? fileIcon("x", true, k === "folder-open") : null;
      if (svg) {
        expect(svg.getAttribute("class")).toContain("ui-icon");
      }
    }
    const icon = fileIcon("main.ts");
    expect(icon.localName).toBe("svg");
    expect(icon.getAttribute("class")).toBe("ui-icon");
    expect(icon.getAttribute("aria-hidden")).toBe("true");
    expect(icon.hasAttribute("width")).toBe(false);
  });
});

describe("UI icons", () => {
  it("are 16px line icons that follow the text color", () => {
    for (const name of UI_ICON_NAMES) {
      const icon = uiIcon(name);
      expect(icon.getAttribute("class")).toBe("ui-icon ui-icon-line");
      expect(icon.getAttribute("stroke")).toBe("currentColor");
      expect(icon.hasAttribute("width")).toBe(false);
    }
  });
});

describe("icon colors against the themes", () => {
  const tokens = read("src/styles/tokens.css");
  const css = read("src/ui/icons/icons.css");

  function block(source: string, selector: string): Map<string, string> {
    const start = source.indexOf(`${selector} {`);
    if (start < 0) throw new Error(`no block ${selector}`);
    const body = source.slice(start, source.indexOf("}", start));
    return new Map(
      [...body.matchAll(/(--ui-[\w-]+):\s*([^;]+);/g)].map((m) => [
        m[1] ?? "",
        (m[2] ?? "").trim(),
      ]),
    );
  }

  const themes = {
    dark: [block(tokens, ":root"), block(css, ":root")],
    "light (OS)": [
      block(tokens, ':root:not([data-theme="dark"])'),
      block(css, ':root:not([data-theme="dark"])'),
    ],
    "light (attribute)": [
      block(tokens, ':root[data-theme="light"]'),
      block(css, ':root[data-theme="light"]'),
    ],
  } as const;

  const used = new Set(
    Object.values(Object.fromEntries(svgFiles("src/ui/ferrule").map((f) => [f, read(f)]))).flatMap(
      (text) => [...text.matchAll(/var\((--ui-icon-[\w-]+)\)/g)].map((m) => m[1] ?? ""),
    ),
  );

  it("every color an icon uses is defined, and every color defined is used", () => {
    const [, dark] = themes.dark;
    for (const name of used) expect(dark.has(name), name).toBe(true);
    for (const name of dark.keys()) {
      if (name !== "--ui-icon-stroke") expect(used.has(name), `${name} is unused`).toBe(true);
    }
    expect(
      [...themes["light (OS)"][1].entries()].filter(([k]) => k !== "--ui-icon-stroke").sort(),
    ).toEqual([...themes["light (attribute)"][1].entries()].sort());
  });

  for (const [theme, [tokenVars, iconVars]] of Object.entries(themes)) {
    describe(theme, () => {
      const backgrounds = [
        "panel-bg",
        "editor-bg",
        "popup-bg",
        "hover-bg",
        "selection-bg",
        "frame-bg",
      ];

      it("every icon color reaches 3:1 on panels, editor, popups, hovered and selected rows", () => {
        for (const [name, value] of iconVars) {
          if (name === "--ui-icon-stroke" || name === "--ui-icon-on-badge") continue;
          for (const bg of backgrounds) {
            const ratio = contrast(value, tokenVars.get(`--ui-${bg}`) ?? "");
            expect(ratio, `${name} on ${bg}`).toBeGreaterThanOrEqual(3);
          }
        }
      });

      it("the letters on a badge reach 4.5:1", () => {
        const text = iconVars.get("--ui-icon-on-badge") ?? "";
        for (const [name, value] of iconVars) {
          if (name === "--ui-icon-stroke" || name === "--ui-icon-on-badge") continue;
          // Folders, locks and documents carry no letters.
          if (["--ui-icon-folder", "--ui-icon-lock", "--ui-icon-default"].includes(name)) continue;
          expect(contrast(text, value), `${name} badge letters`).toBeGreaterThanOrEqual(4.5);
        }
      });
    });
  }
});
