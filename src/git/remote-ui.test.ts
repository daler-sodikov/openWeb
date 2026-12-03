import { describe, expect, it } from "vitest";

import { countsLabel, errorLabel, progressLabel } from "./remote-ui";
import { pushSummary } from "./push-popup";

describe("remote status", () => {
  it("shows ahead and behind counts, nothing when in sync", () => {
    expect(countsLabel({ ahead: 0, behind: 0 })).toBe("");
    expect(countsLabel({ ahead: 2, behind: 0 })).toBe("↑2");
    expect(countsLabel({ ahead: 0, behind: 3 })).toBe("↓3");
    expect(countsLabel({ ahead: 2, behind: 3 })).toBe("↑2 ↓3");
  });

  it("describes progress with the phase and percentage when git said them", () => {
    expect(progressLabel({ operation: "fetch", phase: null, percent: null })).toBe("Fetch…");
    expect(progressLabel({ operation: "push", phase: "Writing objects", percent: 40 })).toBe(
      "Push: Writing objects 40%",
    );
  });

  it("puts git's own message in the error", () => {
    expect(
      errorLabel("push", {
        kind: "nonFastForward",
        message: "rejected: fetch first",
        remote: "origin",
        branch: "main",
      }),
    ).toBe("Push failed: rejected: fetch first");
  });

  it("summarizes the push dialog", () => {
    const commit = {
      id: "a",
      shortId: "a",
      author: "",
      email: "",
      time: 0,
      subject: "x",
      parents: 1,
    };
    expect(pushSummary({ hasUpstream: true, commits: [] })).toContain("Nothing to push");
    expect(pushSummary({ hasUpstream: true, commits: [commit] })).toBe("1 commit to push");
    expect(pushSummary({ hasUpstream: true, commits: [commit, commit] })).toBe("2 commits to push");
    expect(pushSummary({ hasUpstream: false, commits: [] })).toContain("no upstream");
  });
});
