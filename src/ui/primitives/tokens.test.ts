// The design tokens: both themes define the same colors, text pairs meet
// WCAG AA, and no component style carries a hardcoded color or size.
/// <reference types="node" />
import fs from "node:fs";
import path from "node:path";

import { describe, expect, it } from "vitest";

// Vitest runs from the repository root.
const here = path.join(process.cwd(), "src/ui/primitives");
const tokens = fs.readFileSync(path.join(process.cwd(), "src/styles/tokens.css"), "utf8");

/** The `--ui-*` declarations of the block that starts with `selector`. */
function block(selector: string): Map<string, string> {
  const start = tokens.indexOf(`${selector} {`);
  if (start < 0) throw new Error(`no block ${selector}`);
  const end = tokens.indexOf("}", start);
  const body = tokens.slice(start, end);
  const vars = new Map<string, string>();
  for (const m of body.matchAll(/(--ui-[\w-]+):\s*([^;]+);/g))
    vars.set(m[1] ?? "", (m[2] ?? "").trim());
  return vars;
}

const dark = block(":root");
const lightByMedia = block(':root:not([data-theme="dark"])');
const lightByAttribute = block(':root[data-theme="light"]');

function channel(value: number): number {
  const c = value / 255;
  return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
}

function luminance(hex: string): number {
  const n = Number.parseInt(hex.slice(1), 16);
  return (
    0.2126 * channel((n >> 16) & 255) + 0.7152 * channel((n >> 8) & 255) + 0.0722 * channel(n & 255)
  );
}

export function contrast(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return ((hi ?? 0) + 0.05) / ((lo ?? 0) + 0.05);
}

const COLORS = [
  "frame-bg",
  "panel-bg",
  "editor-bg",
  "editor-line-bg",
  "border",
  "text",
  "text-muted",
  "text-faint",
  "selection-bg",
  "hover-bg",
  "accent",
  "on-accent",
  "link",
  "error",
  "warning",
  "success",
  "popup-bg",
  "popup-border",
];

const themes = { dark, "light (OS)": lightByMedia, "light (attribute)": lightByAttribute };

describe("tokens.css", () => {
  it("defines every color in the dark theme with the values of the spec", () => {
    const spec: Record<string, string> = {
      "frame-bg": "#222428",
      "panel-bg": "#17181b",
      "editor-bg": "#17181b",
      "editor-line-bg": "#1d1e22",
      border: "#2e3036",
      text: "#d4d6dc",
      "text-muted": "#9aa0ab",
      "text-faint": "#4d525b",
      "selection-bg": "#34406b",
      "hover-bg": "#2d3036",
      accent: "#e8a33d",
      "on-accent": "#1a1204",
      link: "#5fa0f0",
      error: "#ec7a72",
      warning: "#e3b341",
      success: "#5fb878",
      "popup-bg": "#2a2c31",
      "popup-border": "#3a3d44",
    };
    for (const [name, value] of Object.entries(spec)) {
      expect(dark.get(`--ui-${name}`), name).toBe(value);
    }
  });

  it("defines the same colors in both themes, and the two light blocks agree", () => {
    for (const name of COLORS) {
      expect(lightByMedia.get(`--ui-${name}`), `light ${name}`).toMatch(/^#[0-9a-f]{6}$/);
    }
    expect([...lightByMedia.entries()].sort()).toEqual([...lightByAttribute.entries()].sort());
  });

  it("uses a 4px spacing scale", () => {
    for (const [name, value] of dark) {
      if (!/^--ui-space-\d+$/.test(name) || value === "0") continue;
      expect(Number.parseInt(value, 10) % 4, name).toBe(0);
    }
  });

  for (const [theme, vars] of Object.entries(themes)) {
    describe(theme, () => {
      const color = (name: string): string => vars.get(`--ui-${name}`) ?? "";

      it("text and muted text reach AA on the panel, editor and popup backgrounds", () => {
        for (const text of ["text", "text-muted"]) {
          for (const background of ["panel-bg", "editor-bg", "editor-line-bg", "popup-bg"]) {
            expect(
              contrast(color(text), color(background)),
              `${text} on ${background}`,
            ).toBeGreaterThanOrEqual(4.5);
          }
        }
      });

      it("text on the frame, hovered rows and selections reaches AA", () => {
        for (const background of ["frame-bg", "hover-bg", "selection-bg"]) {
          expect(contrast(color("text"), color(background)), background).toBeGreaterThanOrEqual(
            4.5,
          );
        }
        expect(contrast(color("text-muted"), color("frame-bg"))).toBeGreaterThanOrEqual(4.5);
      });

      it("buttons, links and states are readable", () => {
        expect(contrast(color("on-accent"), color("accent"))).toBeGreaterThanOrEqual(4.5);
        for (const state of ["link", "error", "warning", "success"]) {
          expect(
            contrast(color(state), color("panel-bg")),
            `${state} on panel`,
          ).toBeGreaterThanOrEqual(4.5);
          expect(
            contrast(color(state), color("popup-bg")),
            `${state} on popup`,
          ).toBeGreaterThanOrEqual(4.5);
        }
        // The focus ring and active tab underline are not text: 3:1 (WCAG 1.4.11).
        expect(contrast(color("accent"), color("panel-bg"))).toBeGreaterThanOrEqual(3);
        expect(contrast(color("accent"), color("frame-bg"))).toBeGreaterThanOrEqual(3);
      });

      it("layers are told apart: popup and panel differ from the frame", () => {
        expect(color("popup-bg")).not.toBe(color("frame-bg"));
        expect(color("panel-bg")).not.toBe(color("frame-bg"));
        expect(color("editor-line-bg")).not.toBe(color("editor-bg"));
      });
    });
  }
});

describe("component styles", () => {
  const sources = fs
    .readdirSync(here)
    .filter((f) => (f.endsWith(".css") || f.endsWith(".ts")) && !f.endsWith(".test.ts"))
    .map((name) => ({ name, text: fs.readFileSync(path.join(here, name), "utf8") }));

  it("have no hardcoded colors or pixel sizes (tokens only)", () => {
    expect(sources.some((s) => s.name === "primitives.css")).toBe(true);
    for (const { name, text } of sources) {
      const code = text.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");
      expect(code, name).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
      expect(code, name).not.toMatch(/\brgba?\(|\bhsla?\(/);
      expect(code, name).not.toMatch(/\d(\.\d+)?px\b/);
      // Only `place` in dom.ts positions floating elements, through custom properties.
      if (name !== "dom.ts") expect(code, name).not.toMatch(/\.style\./);
    }
  });

  it("keeps popup and tool-window styles on shared color and size tokens", () => {
    const sources = [
      { name: "styles.css", file: path.join(process.cwd(), "src/styles.css") },
      { name: "editor/chrome.css", file: path.join(process.cwd(), "src/editor/chrome.css") },
      { name: "editor/theme.ts", file: path.join(process.cwd(), "src/editor/theme.ts") },
    ];
    for (const { name, file } of sources) {
      const text = fs.readFileSync(file, "utf8");
      const code = text.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");
      expect(code, name).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
      expect(code, name).not.toMatch(/\brgba?\(|\bhsla?\(/);
      expect(code, name).not.toMatch(/(?<![A-Za-z0-9_$}])\d+(?:\.\d+)?px\b/);
    }
  });
});
