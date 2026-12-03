import { afterEach, describe, expect, it, vi } from "vitest";

import { isAbsolutePath, pathSegments, renderBreadcrumbs, type Scope } from "./breadcrumbs";

afterEach(() => {
  document.body.replaceChildren();
});

const APP: Scope = { label: "App", kind: "function", offset: 10 };
const MAIN: Scope = { label: "main", kind: "arrow function", offset: 42 };

function render(model: Parameters<typeof renderBreadcrumbs>[1], onScope = vi.fn()) {
  const target = document.createElement("div");
  document.body.append(target);
  renderBreadcrumbs(target, model, onScope);
  const texts = (testid: string): string[] =>
    [...target.querySelectorAll(`[data-testid="${testid}"]`)].map((n) => n.textContent);
  return { target, onScope, texts };
}

describe("pathSegments and isAbsolutePath", () => {
  it("split a path on either separator and drop empty parts", () => {
    expect(pathSegments("src/utils/format.ts")).toEqual(["src", "utils", "format.ts"]);
    expect(pathSegments("src\\utils//format.ts")).toEqual(["src", "utils", "format.ts"]);
    expect(pathSegments("/home/me/lib.d.ts")).toEqual(["home", "me", "lib.d.ts"]);
    expect(pathSegments("")).toEqual([]);
  });

  it("recognize absolute paths of every OS", () => {
    for (const path of ["/a/b", "C:\\x\\y", "C:/x/y", "\\\\server\\share\\y"]) {
      expect(isAbsolutePath(path), path).toBe(true);
    }
    for (const path of ["src/a.ts", "a.ts", "./a.ts", ""]) {
      expect(isAbsolutePath(path), path).toBe(false);
    }
  });
});

describe("renderBreadcrumbs", () => {
  it("shows project, folders and file as text, then the scopes as buttons", () => {
    const { target, texts } = render({
      project: "react-ts",
      path: "src/App.tsx",
      scopes: [APP, MAIN],
    });
    expect(texts("crumb-project")).toEqual(["react-ts"]);
    expect(texts("crumb-path")).toEqual(["src", "App.tsx"]);
    expect(texts("crumb")).toEqual(["App", "main"]);
    expect(target.querySelectorAll("button")).toHaveLength(2);
    // Only the scopes can be clicked: the path has no action, so it is not a button.
    expect(target.querySelectorAll('[data-testid="crumb-path"] button')).toHaveLength(0);
    expect(target.querySelector('[data-testid="crumb-project"]')?.tagName).toBe("SPAN");
  });

  it("reads left to right as project, folders, file, scopes with a separator between each", () => {
    const { target } = render({ project: "p", path: "src/a.ts", scopes: [APP] });
    expect(target.textContent).toBe("p›src›a.ts›App");
  });

  it("marks the file, the last part of the path, as the current page", () => {
    const { target } = render({ project: "p", path: "src/a.ts", scopes: [] });
    const current = target.querySelectorAll('[aria-current="page"]');
    expect(current).toHaveLength(1);
    expect(current[0]?.textContent).toBe("a.ts");
  });

  it("shows only the path of a library file, without the project", () => {
    const { texts } = render({
      project: "react-ts",
      path: "/home/me/node_modules/pkg/index.d.ts",
      scopes: [],
    });
    expect(texts("crumb-project")).toEqual([]);
    expect(texts("crumb-path")).toEqual(["home", "me", "node_modules", "pkg", "index.d.ts"]);
  });

  it("has no scopes and no separator after the file when the caret is in none", () => {
    const { target, texts } = render({ project: "p", path: "a.ts", scopes: [] });
    expect(texts("crumb")).toEqual([]);
    expect(target.textContent).toBe("p›a.ts");
  });

  it("skips the project part when the project has no name", () => {
    const { texts } = render({ project: "", path: "a.ts", scopes: [] });
    expect(texts("crumb-project")).toEqual([]);
    expect(texts("crumb-path")).toEqual(["a.ts"]);
  });

  it("calls back with the scope that was clicked, and gives the kind as its tooltip", () => {
    const { target, onScope } = render({ project: "p", path: "a.ts", scopes: [APP, MAIN] });
    const buttons = target.querySelectorAll<HTMLButtonElement>("button");
    expect(buttons[1]?.title).toBe("arrow function");
    buttons[1]?.click();
    expect(onScope).toHaveBeenCalledExactlyOnceWith(MAIN);
  });

  it("clears everything for no file, and replaces what was there on a second render", () => {
    const { target, texts } = render({ project: "p", path: "a.ts", scopes: [APP] });
    renderBreadcrumbs(target, { project: "p", path: "b.ts", scopes: [] }, vi.fn());
    expect(texts("crumb-path")).toEqual(["b.ts"]);
    expect(texts("crumb")).toEqual([]);
    renderBreadcrumbs(target, null, vi.fn());
    expect(target.childNodes).toHaveLength(0);
  });
});
