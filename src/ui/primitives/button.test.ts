import { describe, expect, it, vi } from "vitest";

import { button, iconButton } from "./button";
import { input } from "./input";
import { key } from "./testing";

describe("button", () => {
  it("shows its label, runs onClick, and honours disabled", () => {
    const onClick = vi.fn();
    const b = button({ label: "Save", onClick });
    expect(b.type).toBe("button");
    expect(b.textContent).toBe("Save");
    expect(b.className).toContain("ui-button-secondary");
    b.click();
    expect(onClick).toHaveBeenCalledTimes(1);
    const off = button({ label: "x", onClick, disabled: true });
    off.click();
    expect(onClick).toHaveBeenCalledTimes(1);
  });

  it("has a primary variant and an optional icon", () => {
    const icon = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    const b = button({ label: "Run", variant: "primary", icon, onClick: () => undefined });
    expect(b.classList.contains("ui-button-primary")).toBe(true);
    expect(b.querySelector(".ui-button-icon")?.getAttribute("aria-hidden")).toBe("true");
    expect(b.querySelector("svg")).toBe(icon);
  });
});

describe("iconButton", () => {
  it("is named for screen readers, has a tooltip title, and toggles aria-pressed", () => {
    const onClick = vi.fn();
    const b = iconButton({
      label: "Split right",
      icon: document.createElement("span"),
      pressed: false,
      onClick,
    });
    expect(b.getAttribute("aria-label")).toBe("Split right");
    expect(b.title).toBe("Split right");
    expect(b.getAttribute("aria-pressed")).toBe("false");
    b.click();
    expect(onClick).toHaveBeenCalledTimes(1);
  });

  it("has no aria-pressed unless it is a toggle", () => {
    const b = iconButton({
      label: "Search",
      icon: document.createElement("span"),
      onClick: () => undefined,
    });
    expect(b.hasAttribute("aria-pressed")).toBe(false);
  });
});

describe("input", () => {
  it("reports typing, submits on Enter and cancels on Escape", () => {
    const onInput = vi.fn();
    const onSubmit = vi.fn();
    const onCancel = vi.fn();
    const field = input({ label: "Filter", value: "a", onInput, onSubmit, onCancel });
    expect(field.getAttribute("aria-label")).toBe("Filter");
    field.value = "ab";
    field.dispatchEvent(new Event("input"));
    expect(onInput).toHaveBeenCalledWith("ab");
    expect(key(field, "Enter").defaultPrevented).toBe(true);
    expect(onSubmit).toHaveBeenCalledWith("ab");
    key(field, "Escape");
    expect(onCancel).toHaveBeenCalledTimes(1);
  });

  it("leaves Enter and Escape alone when there is no handler, and marks invalid input", () => {
    const field = input({ label: "Name", invalid: true });
    expect(key(field, "Enter").defaultPrevented).toBe(false);
    expect(key(field, "Escape").defaultPrevented).toBe(false);
    expect(field.getAttribute("aria-invalid")).toBe("true");
  });
});
