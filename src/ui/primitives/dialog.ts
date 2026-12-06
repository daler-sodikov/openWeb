import { button } from "./button";
import { create, focusable, uid } from "./dom";

export interface DialogOptions {
  title: string;
  content: HTMLElement;
  /** Label of the primary button; default "OK". */
  okLabel?: string;
  cancelLabel?: string;
  /** Shows an Apply button between OK and Cancel. */
  apply?: boolean;
  /** OK, or Enter. Return false to keep the dialog open (validation). */
  onOk: () => unknown;
  onCancel?: () => void;
  onApply?: () => void;
  testId?: string;
}

export interface DialogHandle {
  readonly element: HTMLElement;
  readonly okButton: HTMLButtonElement;
  open(): void;
  close(): void;
  setOkEnabled(enabled: boolean): void;
}

/**
 * A modal dialog: title, content, OK / Cancel / (Apply). Focus moves into
 * the dialog, Tab and Shift+Tab stay inside it, Escape cancels, Enter runs
 * OK (except in a multi-line field or on another button, where Enter keeps
 * its own meaning), and focus returns to where it was when the dialog closes.
 */
export function dialog(options: DialogOptions): DialogHandle {
  const backdrop = create("div", "ui-dialog-backdrop");
  const titleId = uid("ui-dialog-title");
  const box = create("div", "ui-dialog", {
    role: "dialog",
    "aria-modal": "true",
    "aria-labelledby": titleId,
    tabindex: "-1",
  });
  const title = create("div", "ui-dialog-title", { id: titleId });
  title.textContent = options.title;
  const body = create("div", "ui-dialog-body");
  body.append(options.content);
  const footer = create("div", "ui-dialog-footer");

  let previous: HTMLElement | null = null;
  const handle: DialogHandle = {
    element: backdrop,
    okButton: button({
      label: options.okLabel ?? "OK",
      variant: "primary",
      onClick: () => {
        ok();
      },
      testId: "dialog-ok",
    }),
    open() {
      previous = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      document.body.append(backdrop);
      const first = focusable(body)[0];
      (first ?? handle.okButton).focus();
    },
    close() {
      backdrop.remove();
      previous?.focus();
      previous = null;
    },
    setOkEnabled(enabled) {
      handle.okButton.disabled = !enabled;
    },
  };
  function ok(): void {
    if (handle.okButton.disabled) return;
    if (options.onOk() === false) return;
    handle.close();
  }
  function cancel(): void {
    options.onCancel?.();
    handle.close();
  }

  const cancelButton = button({
    label: options.cancelLabel ?? "Cancel",
    onClick: cancel,
    testId: "dialog-cancel",
  });
  footer.append(cancelButton);
  if (options.apply) {
    const onApply = options.onApply;
    footer.append(
      button({
        label: "Apply",
        onClick: () => {
          onApply?.();
        },
        testId: "dialog-apply",
      }),
    );
  }
  footer.append(handle.okButton);
  box.append(title, body, footer);
  backdrop.append(box);
  if (options.testId) box.dataset.testid = options.testId;

  box.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      cancel();
      return;
    }
    if (event.key === "Enter" && !event.isComposing) {
      const target = event.target as HTMLElement;
      const keepsEnter =
        target instanceof HTMLTextAreaElement || target instanceof HTMLButtonElement;
      if (!keepsEnter) {
        event.preventDefault();
        ok();
      }
      return;
    }
    if (event.key === "Tab") {
      const stops = focusable(box);
      const first = stops[0];
      const last = stops[stops.length - 1];
      if (!first || !last) {
        event.preventDefault();
        return;
      }
      const active = document.activeElement;
      if (event.shiftKey && (active === first || active === box)) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && active === last) {
        event.preventDefault();
        first.focus();
      } else if (!box.contains(active)) {
        event.preventDefault();
        first.focus();
      }
    }
  });
  // A click on the backdrop outside the box does not close a modal dialog.
  return handle;
}
