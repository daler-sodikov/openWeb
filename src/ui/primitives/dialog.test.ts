import { afterEach, describe, expect, it, vi } from "vitest";

import { dialog } from "./dialog";
import { input } from "./input";
import { key, need } from "./testing";

afterEach(() => {
  document.body.replaceChildren();
});

function build(extra: Partial<Parameters<typeof dialog>[0]> = {}) {
  const field = input({ label: "Name" });
  const content = document.createElement("div");
  content.append(field);
  const onOk = vi.fn();
  const onCancel = vi.fn();
  const handle = dialog({ title: "Rename", content, onOk, onCancel, ...extra });
  return { handle, field, onOk, onCancel };
}

describe("dialog", () => {
  it("is a labelled modal dialog with OK and Cancel, and focuses its first field", () => {
    const { handle, field } = build();
    handle.open();
    const box = document.querySelector("[role=dialog]");
    expect(box?.getAttribute("aria-modal")).toBe("true");
    const title = document.getElementById(box?.getAttribute("aria-labelledby") ?? "");
    expect(title?.textContent).toBe("Rename");
    expect(document.activeElement).toBe(field);
    const labels = [...document.querySelectorAll(".ui-dialog-footer button")].map(
      (b) => b.textContent,
    );
    expect(labels).toEqual(["Cancel", "OK"]);
  });

  it("shows Apply only when asked, between Cancel and OK", () => {
    const onApply = vi.fn();
    const { handle } = build({ apply: true, onApply });
    handle.open();
    const labels = [...document.querySelectorAll(".ui-dialog-footer button")].map(
      (b) => b.textContent,
    );
    expect(labels).toEqual(["Cancel", "Apply", "OK"]);
    document.querySelector<HTMLButtonElement>("[data-testid=dialog-apply]")?.click();
    expect(onApply).toHaveBeenCalledTimes(1);
    expect(document.querySelector("[role=dialog]")).not.toBeNull();
  });

  it("Enter in a field runs OK and closes; returning false keeps it open", () => {
    const { handle, field, onOk } = build();
    handle.open();
    key(field, "Enter");
    expect(onOk).toHaveBeenCalledTimes(1);
    expect(document.querySelector("[role=dialog]")).toBeNull();

    const refused = build({ onOk: () => false });
    refused.handle.open();
    key(refused.field, "Enter");
    expect(document.querySelector("[role=dialog]")).not.toBeNull();
  });

  it("Enter on a button keeps its own meaning, and in a text area adds a line", () => {
    const { handle, onOk } = build();
    handle.open();
    const cancel = document.querySelector<HTMLButtonElement>("[data-testid=dialog-cancel]");
    expect(key(cancel as HTMLElement, "Enter").defaultPrevented).toBe(false);
    expect(onOk).not.toHaveBeenCalled();
    const area = document.createElement("textarea");
    document.querySelector(".ui-dialog-body")?.append(area);
    expect(key(area, "Enter").defaultPrevented).toBe(false);
    expect(onOk).not.toHaveBeenCalled();
  });

  it("Escape cancels and closes", () => {
    const { handle, field, onCancel } = build();
    handle.open();
    expect(key(field, "Escape").defaultPrevented).toBe(true);
    expect(onCancel).toHaveBeenCalledTimes(1);
    expect(document.querySelector("[role=dialog]")).toBeNull();
  });

  it("Cancel and OK buttons work; a disabled OK does nothing, also from Enter", () => {
    const { handle, field, onOk, onCancel } = build();
    handle.open();
    handle.setOkEnabled(false);
    handle.okButton.click();
    key(field, "Enter");
    expect(onOk).not.toHaveBeenCalled();
    handle.setOkEnabled(true);
    handle.okButton.click();
    expect(onOk).toHaveBeenCalledTimes(1);
    expect(onCancel).not.toHaveBeenCalled();

    const other = build();
    other.handle.open();
    document.querySelector<HTMLButtonElement>("[data-testid=dialog-cancel]")?.click();
    expect(other.onCancel).toHaveBeenCalledTimes(1);
    expect(document.querySelector("[role=dialog]")).toBeNull();
  });

  it("traps Tab: from the last control to the first, and Shift+Tab the other way", () => {
    const { handle, field } = build();
    handle.open();
    const ok = handle.okButton;
    ok.focus();
    expect(key(ok, "Tab").defaultPrevented).toBe(true);
    expect(document.activeElement).toBe(field);
    expect(key(field, "Tab", { shiftKey: true }).defaultPrevented).toBe(true);
    expect(document.activeElement).toBe(ok);
    // In the middle the browser moves focus itself.
    const cancel = document.querySelector<HTMLElement>("[data-testid=dialog-cancel]");
    cancel?.focus();
    expect(key(need(cancel), "Tab").defaultPrevented).toBe(false);
  });

  it("pulls focus back when it was outside the dialog", () => {
    const { handle, field } = build();
    const outside = document.createElement("button");
    document.body.append(outside);
    handle.open();
    outside.focus();
    const event = key(need(document.querySelector("[role=dialog]")), "Tab");
    expect(event.defaultPrevented).toBe(true);
    expect(document.activeElement).toBe(field);
  });

  it("gives focus back to the opener when it closes", () => {
    const opener = document.createElement("button");
    document.body.append(opener);
    opener.focus();
    const { handle } = build();
    handle.open();
    expect(document.activeElement).not.toBe(opener);
    handle.close();
    expect(document.activeElement).toBe(opener);
  });
});
