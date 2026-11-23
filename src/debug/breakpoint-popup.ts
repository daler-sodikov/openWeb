// Edits one breakpoint: a condition (pause only when it is true), a log
// message (print instead of pausing, `text {expr} text`) and whether it is
// enabled. Rust validates and stores them; this is only the form.
import type { BreakpointInfo_Deserialize as BreakpointInfo } from "../ipc/bindings";
import { input, Popup } from "../popup/popup";

export interface BreakpointEdit {
  condition: string | null;
  logMessage: string | null;
  enabled: boolean;
}

export class BreakpointPopup extends Popup {
  private readonly condition = input("popup-input", "breakpoint-condition", "Condition");
  private readonly log = input("popup-input", "breakpoint-log", "Log message: text {expression}");
  private readonly enabled = document.createElement("input");

  constructor(
    private readonly info: BreakpointInfo,
    private readonly actions: {
      save(edit: BreakpointEdit): Promise<boolean>;
      remove(): void;
    },
  ) {
    super("breakpoint-popup", "breakpoint-popup", "Breakpoint");
    const title = document.createElement("div");
    title.className = "popup-title";
    title.textContent = `Breakpoint at ${info.path}:${String(info.line + 1)}`;
    this.condition.value = info.condition ?? "";
    this.log.value = info.logMessage ?? "";
    this.enabled.type = "checkbox";
    this.enabled.checked = info.enabled;
    this.enabled.dataset.testid = "breakpoint-enabled";
    const enabledLabel = document.createElement("label");
    enabledLabel.className = "breakpoint-enabled";
    enabledLabel.append(this.enabled, " Enabled");
    const buttons = document.createElement("div");
    buttons.className = "popup-buttons";
    const done = document.createElement("button");
    done.type = "button";
    done.className = "toolbar-button";
    done.textContent = "Done";
    done.dataset.testid = "breakpoint-done";
    done.addEventListener("click", () => {
      void this.save();
    });
    const remove = document.createElement("button");
    remove.type = "button";
    remove.className = "toolbar-button";
    remove.textContent = "Remove";
    remove.dataset.testid = "breakpoint-remove";
    remove.addEventListener("click", () => {
      this.close();
      this.actions.remove();
    });
    buttons.append(done, remove);
    this.element.append(title, this.condition, this.log, enabledLabel, buttons);
    for (const field of [this.condition, this.log]) {
      field.addEventListener("keydown", (event) => {
        if (event.key === "Enter") {
          event.preventDefault();
          void this.save();
        }
      });
    }
  }

  override open(): void {
    super.open();
    this.condition.focus();
  }

  private async save(): Promise<void> {
    const condition = this.condition.value.trim();
    const logMessage = this.log.value.trim();
    const saved = await this.actions.save({
      condition: condition === "" ? null : condition,
      logMessage: logMessage === "" ? null : logMessage,
      enabled: this.enabled.checked,
    });
    if (saved) this.close();
  }

  /** The breakpoint being edited. */
  get breakpoint(): BreakpointInfo {
    return this.info;
  }
}
