// File-type icons for the project tree, tabs and search results: our own
// artwork in src/ui/ferrule/ (original, Apache-2.0 with the project).
import "./icons.css";

import config from "../ferrule/config.svg?raw";
import css from "../ferrule/css.svg?raw";
import defaultFile from "../ferrule/default.svg?raw";
import env from "../ferrule/env.svg?raw";
import folderOpen from "../ferrule/folder-open.svg?raw";
import folder from "../ferrule/folder.svg?raw";
import html from "../ferrule/html.svg?raw";
import javascript from "../ferrule/javascript.svg?raw";
import json from "../ferrule/json.svg?raw";
import jsx from "../ferrule/jsx.svg?raw";
import less from "../ferrule/less.svg?raw";
import lock from "../ferrule/lock.svg?raw";
import markdown from "../ferrule/markdown.svg?raw";
import scss from "../ferrule/scss.svg?raw";
import svelte from "../ferrule/svelte.svg?raw";
import tsx from "../ferrule/tsx.svg?raw";
import typescript from "../ferrule/typescript.svg?raw";
import vue from "../ferrule/vue.svg?raw";
import yaml from "../ferrule/yaml.svg?raw";

import { parseSvg } from "./svg";

const FILE_ICON_MARKUP = {
  config,
  css,
  default: defaultFile,
  env,
  folder,
  "folder-open": folderOpen,
  html,
  javascript,
  json,
  jsx,
  less,
  lock,
  markdown,
  scss,
  svelte,
  tsx,
  typescript,
  vue,
  yaml,
} as const;

export type FileIconKind = keyof typeof FILE_ICON_MARKUP;

/** Every kind, in file-name order of src/ui/ferrule/ (the allowlist test uses it). */
export const FILE_ICON_KINDS = Object.keys(FILE_ICON_MARKUP) as FileIconKind[];

const LOCK_FILES = new Set([
  "package-lock.json",
  "npm-shrinkwrap.json",
  "pnpm-lock.yaml",
  "yarn.lock",
  "bun.lock",
  "bun.lockb",
]);

const CONFIG_FILES = new Set([
  "package.json",
  ".editorconfig",
  ".gitignore",
  ".gitattributes",
  ".npmrc",
  ".nvmrc",
  ".browserslistrc",
]);

const BY_EXTENSION: Record<string, FileIconKind> = {
  js: "javascript",
  mjs: "javascript",
  cjs: "javascript",
  jsx: "jsx",
  ts: "typescript",
  mts: "typescript",
  cts: "typescript",
  tsx: "tsx",
  json: "json",
  jsonc: "json",
  json5: "json",
  md: "markdown",
  mdx: "markdown",
  markdown: "markdown",
  css: "css",
  scss: "scss",
  sass: "scss",
  less: "less",
  html: "html",
  htm: "html",
  xhtml: "html",
  vue: "vue",
  svelte: "svelte",
  yaml: "yaml",
  yml: "yaml",
  toml: "config",
  ini: "config",
  conf: "config",
  cfg: "config",
  properties: "config",
};

/** Which icon a file or folder gets, from its name only (no IO, no guessing from content). */
export function fileIconKind(name: string, isDirectory = false, expanded = false): FileIconKind {
  if (isDirectory) return expanded ? "folder-open" : "folder";
  const lower = name.toLowerCase();
  if (lower === ".env" || lower.startsWith(".env.")) return "env";
  if (LOCK_FILES.has(lower) || lower.endsWith(".lock")) return "lock";
  if (CONFIG_FILES.has(lower)) return "config";
  if (/^(ts|js)config(\..+)?\.json$/.test(lower)) return "config";
  if (/^\.(prettier|eslint|babel|stylelint)rc(\..+)?$/.test(lower)) return "config";
  if (/\.config\.(c|m)?(js|ts)$/.test(lower) || lower.endsWith(".config.json")) return "config";
  const dot = lower.lastIndexOf(".");
  const extension = dot > 0 ? lower.slice(dot + 1) : "";
  return BY_EXTENSION[extension] ?? "default";
}

/** A fresh 16px icon for a file or folder. */
export function fileIcon(name: string, isDirectory = false, expanded = false): SVGElement {
  return parseSvg(FILE_ICON_MARKUP[fileIconKind(name, isDirectory, expanded)]);
}
