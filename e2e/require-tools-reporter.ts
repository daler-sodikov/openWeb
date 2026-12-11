// Playwright reporter for CI (`FERRULE_REQUIRE_TOOLS=1`): a test skipped
// because a tool is missing (Node, typescript-language-server, the
// repository's or the fixtures' packages) fails the run, so a runner that
// lost a tool cannot turn real tests into silent skips. Skips that are about
// the platform or the mode (macOS has no Alt mnemonics, fake or real runs)
// are fine. Every skip and its reason also goes to the job summary.
import fs from "node:fs";

import type { FullResult, Reporter, TestCase, TestResult } from "@playwright/test/reporter";

/** Skip reasons that say a tool or package is missing. */
const MISSING_TOOL = /not on PATH|not installed|install .* first|bun (install|add)/i;

class RequireToolsReporter implements Reporter {
  private readonly skipped: { title: string; reason: string; missing: boolean }[] = [];

  onTestEnd(test: TestCase, result: TestResult): void {
    if (result.status !== "skipped") return;
    const reason = test.annotations.find((a) => a.type === "skip")?.description ?? "";
    this.skipped.push({
      title: test.titlePath().slice(1).join(" › "),
      reason,
      missing: MISSING_TOOL.test(reason),
    });
  }

  onEnd(): Promise<{ status: FullResult["status"] } | undefined> {
    const missing = this.skipped.filter((s) => s.missing);
    const summary = process.env.GITHUB_STEP_SUMMARY;
    if (summary && this.skipped.length > 0) {
      const rows = this.skipped.map(
        (s) => `| ${s.missing ? "**missing tool**" : "n/a"} | ${s.title} | ${s.reason} |`,
      );
      fs.appendFileSync(
        summary,
        `\n#### Skipped Playwright tests (${process.platform})\n\n| Kind | Test | Reason |\n| --- | --- | --- |\n${rows.join("\n")}\n`,
      );
    }
    if (missing.length === 0) return Promise.resolve(undefined);
    for (const s of missing) {
      process.stderr.write(`::error::skipped for a missing tool: ${s.title}: ${s.reason}\n`);
    }
    return Promise.resolve({ status: "failed" });
  }
}

export default RequireToolsReporter;
