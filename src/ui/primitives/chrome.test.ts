import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { panelHeader, statusBarItem, tooltip } from "./chrome";
import { key } from "./testing";

afterEach(() => {
  document.body.replaceChildren();
  vi.useRealTimers();
});

describe("panelHeader", () => {
  it("shows the title and the action buttons on the right", () => {
    const action = document.createElement("button");
    const header = panelHeader({ title: "Problems", actions: [action] });
    expect(header.querySelector(".ui-panel-title")?.textContent).toBe("Problems");
    expect(header.querySelector(".ui-panel-actions")?.contains(action)).toBe(true);
  });

  it("has no action area without actions", () => {
    expect(panelHeader({ title: "Project" }).querySelector(".ui-panel-actions")).toBeNull();
  });
});

describe("statusBarItem", () => {
  it("is plain text unless it has a click handler, and text can change", () => {
    const item = statusBarItem({ text: "1:1", title: "Cursor position" });
    expect(item.element.tagName).toBe("SPAN");
    expect(item.element.title).toBe("Cursor position");
    item.setText("12:4");
    expect(item.element.textContent).toBe("12:4");
  });

  it("is a button when clickable", () => {
    const onClick = vi.fn();
    const item = statusBarItem({ text: "UTF-8", onClick });
    expect(item.element.tagName).toBe("BUTTON");
    item.element.click();
    expect(onClick).toHaveBeenCalledTimes(1);
  });
});

describe("tooltip", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  it("appears after the delay on hover and goes away on leave", () => {
    const target = document.createElement("button");
    document.body.append(target);
    tooltip(target, "Search Everywhere", 500);
    target.dispatchEvent(new MouseEvent("mouseenter"));
    expect(document.querySelector("[role=tooltip]")).toBeNull();
    vi.advanceTimersByTime(500);
    const bubble = document.querySelector("[role=tooltip]");
    expect(bubble?.textContent).toBe("Search Everywhere");
    expect(target.getAttribute("aria-describedby")).toBe(bubble?.id);
    target.dispatchEvent(new MouseEvent("mouseleave"));
    expect(document.querySelector("[role=tooltip]")).toBeNull();
    expect(target.hasAttribute("aria-describedby")).toBe(false);
  });

  it("does not appear when the mouse leaves before the delay", () => {
    const target = document.createElement("button");
    document.body.append(target);
    tooltip(target, "x", 500);
    target.dispatchEvent(new MouseEvent("mouseenter"));
    vi.advanceTimersByTime(200);
    target.dispatchEvent(new MouseEvent("mouseleave"));
    vi.advanceTimersByTime(1000);
    expect(document.querySelector("[role=tooltip]")).toBeNull();
  });

  it("shows at once on keyboard focus and hides on Escape or blur", () => {
    const target = document.createElement("button");
    document.body.append(target);
    tooltip(target, "Run");
    target.dispatchEvent(new FocusEvent("focus"));
    expect(document.querySelector("[role=tooltip]")).not.toBeNull();
    key(target, "Escape");
    expect(document.querySelector("[role=tooltip]")).toBeNull();
    target.dispatchEvent(new FocusEvent("focus"));
    target.dispatchEvent(new FocusEvent("blur"));
    expect(document.querySelector("[role=tooltip]")).toBeNull();
  });

  it("the returned function removes the tooltip and the listeners", () => {
    const target = document.createElement("button");
    document.body.append(target);
    const dispose = tooltip(target, "Run", 0);
    target.dispatchEvent(new FocusEvent("focus"));
    dispose();
    expect(document.querySelector("[role=tooltip]")).toBeNull();
    target.dispatchEvent(new FocusEvent("focus"));
    expect(document.querySelector("[role=tooltip]")).toBeNull();
  });
});
