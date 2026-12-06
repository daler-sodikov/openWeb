import { afterEach, describe, expect, it, vi } from "vitest";

import { StatusBar, type StatusBarParts } from "./status-bar";

afterEach(() => {
  document.body.replaceChildren();
});

function parts(): StatusBarParts {
  const make = (id: string): HTMLElement => {
    const element = document.createElement("span");
    element.dataset.testid = id;
    return element;
  };
  return {
    notice: make("status-notice"),
    index: make("status-index"),
    problems: make("status-problems"),
    branch: make("status-branch"),
    language: make("status-language"),
    state: make("status-state"),
    position: make("status-position"),
    server: make("status-server"),
  };
}

function bar() {
  const given = parts();
  const status = new StatusBar(given);
  document.body.append(status.element);
  const byId = (id: string): HTMLElement | null =>
    status.element.querySelector<HTMLElement>(`[data-testid="${id}"]`);
  return { status, given, byId };
}

describe("StatusBar", () => {
  it("is the footer of the window and holds the breadcrumbs first, then the notice", () => {
    const { status, byId } = bar();
    expect(status.element.tagName).toBe("FOOTER");
    expect(status.element.dataset.testid).toBe("status-bar");
    expect(status.element.classList.contains("statusbar")).toBe(true);
    const [first, second] = [...status.element.children];
    expect(first).toBe(byId("breadcrumbs"));
    expect(first?.getAttribute("aria-label")).toBe("Breadcrumbs");
    expect(second).toBe(byId("status-notice"));
  });

  it("keeps the facts on the right: position, encoding and indent, then the TypeScript server", () => {
    const { status } = bar();
    const right = status.element.querySelector(".statusbar-right");
    expect([...(right?.children ?? [])].map((n) => (n as HTMLElement).dataset.testid)).toEqual([
      "status-index",
      "status-problems",
      "status-branch",
      "status-language",
      "status-state",
      "status-position",
      "status-line-separator",
      "status-encoding",
      "status-indent",
      "status-server",
    ]);
  });

  it("uses the very elements it was given, so what updates them keeps working", () => {
    const { given, byId } = bar();
    given.position.textContent = "9:1";
    expect(byId("status-position")).toBe(given.position);
    expect(byId("status-position")?.textContent).toBe("9:1");
  });

  it("hides encoding and indent without a file and shows them for one", () => {
    const { status, byId } = bar();
    expect(byId("status-encoding")?.hidden).toBe(true);
    expect(byId("status-indent")?.hidden).toBe(true);

    status.setFile({ indentUnit: "  ", tabWidth: 2, lineSeparator: "lf" });
    expect(byId("status-line-separator")?.hidden).toBe(false);
    expect(byId("status-line-separator")?.textContent).toBe("LF");
    expect(byId("status-encoding")?.hidden).toBe(false);
    expect(byId("status-encoding")?.textContent).toBe("UTF-8");
    expect(byId("status-indent")?.hidden).toBe(false);
    expect(byId("status-indent")?.textContent).toBe("2 spaces");
    expect(byId("status-indent")?.title).toBe("Indent with 2 spaces");

    status.setFile({ indentUnit: "\t", tabWidth: 4, lineSeparator: "crLf" });
    expect(byId("status-line-separator")?.textContent).toBe("CRLF");
    expect(byId("status-line-separator")?.title).toBe("Line separator: CRLF (Windows)");
    expect(byId("status-indent")?.textContent).toBe("Tabs (4)");
    expect(byId("status-indent")?.title).toBe("Indent with tabs, tab width 4");

    status.setFile(null);
    expect(byId("status-line-separator")?.hidden).toBe(true);
    expect(byId("status-encoding")?.hidden).toBe(true);
    expect(byId("status-indent")?.hidden).toBe(true);
  });

  it("shows the breadcrumbs it is given and clears them for no file", () => {
    const { status, byId } = bar();
    const onScope = vi.fn();
    status.setBreadcrumbs(
      {
        project: "react-ts",
        path: "src/App.tsx",
        scopes: [{ label: "App", kind: "function", offset: 3 }],
      },
      onScope,
    );
    const crumbs = byId("breadcrumbs");
    expect(crumbs?.textContent).toBe("react-ts›src›App.tsx›App");
    crumbs?.querySelector<HTMLElement>('[data-testid="crumb"]')?.click();
    expect(onScope).toHaveBeenCalledExactlyOnceWith({ label: "App", kind: "function", offset: 3 });

    status.setBreadcrumbs(null, onScope);
    expect(crumbs?.childNodes).toHaveLength(0);
  });
});
