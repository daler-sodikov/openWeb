// Push dialog: the commits a push would send (from local data), then Push.
// A branch without upstream says so and needs the user's confirmation before
// the remote branch is created and tracked.
import { commands, type GitOutgoing } from "../ipc/bindings";
import { errorMessage, unwrap } from "../ipc/result";
import { Popup } from "../popup/popup";

/** The heading for what a push would send. */
export function pushSummary(outgoing: GitOutgoing): string {
  const n = outgoing.commits.length;
  if (!outgoing.hasUpstream) {
    return "This branch has no upstream yet. Pushing publishes it and makes the remote branch its upstream.";
  }
  if (n === 0) return "Nothing to push: the branch has no commits its upstream lacks.";
  return `${String(n)} commit${n === 1 ? "" : "s"} to push`;
}

export class PushPopup extends Popup {
  private readonly summary = document.createElement("div");
  private readonly list = document.createElement("div");
  private readonly confirm = document.createElement("button");
  private outgoing: GitOutgoing | null = null;

  /** `start(setUpstream)` runs the push; the popup closes first. */
  constructor(private readonly start: (setUpstream: boolean) => void) {
    super("push-popup", "push-popup", "Push");
    this.summary.className = "push-summary";
    this.summary.dataset.testid = "push-summary";
    this.list.className = "push-commits";
    this.list.dataset.testid = "push-commits";
    const footer = document.createElement("div");
    footer.className = "hunk-actions";
    this.confirm.type = "button";
    this.confirm.className = "toolbar-button";
    this.confirm.dataset.testid = "push-confirm";
    this.confirm.textContent = "Push";
    this.confirm.disabled = true;
    this.confirm.addEventListener("click", () => {
      const outgoing = this.outgoing;
      if (!outgoing) return;
      this.close();
      this.start(!outgoing.hasUpstream);
    });
    const cancel = document.createElement("button");
    cancel.type = "button";
    cancel.className = "toolbar-button";
    cancel.dataset.testid = "push-cancel";
    cancel.textContent = "Cancel";
    cancel.addEventListener("click", () => {
      this.close();
    });
    footer.append(this.confirm, cancel);
    this.element.append(this.summary, this.list, footer);
    this.summary.textContent = "Looking at what would be pushed…";
    this.open();
    this.confirm.focus();
    void this.load();
  }

  private async load(): Promise<void> {
    try {
      const outgoing = unwrap(await commands.gitOutgoing());
      if (this.isClosed) return;
      this.outgoing = outgoing;
      this.summary.textContent = pushSummary(outgoing);
      this.list.replaceChildren(
        ...outgoing.commits.map((commit) => {
          const row = document.createElement("div");
          row.className = "push-commit";
          row.dataset.testid = "push-commit";
          const id = document.createElement("span");
          id.className = "se-detail";
          id.textContent = commit.shortId;
          const subject = document.createElement("span");
          subject.className = "se-name";
          subject.textContent = commit.subject;
          row.append(id, subject);
          return row;
        }),
      );
      // Nothing to push is a push git would answer "up to date" to; leave it
      // off unless the branch is new.
      this.confirm.disabled = outgoing.hasUpstream && outgoing.commits.length === 0;
    } catch (error: unknown) {
      this.summary.textContent = errorMessage(error);
    }
  }
}
