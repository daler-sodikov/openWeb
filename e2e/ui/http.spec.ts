// .http language support: highlighting, diagnostics for undefined variables,
// variable completion and go to definition, on a copy of fixtures/http. All
// analysis happens in Rust; this checks that the view shows it.
import { activeTab, clickWord, editor, expect, keys, openApp, openFile, test } from "./harness";

test.use({ fixture: "http" });

test.describe(".http files", () => {
  test("highlight, report undefined variables and complete and navigate variables", async ({
    page,
    project,
  }) => {
    await openApp(page, project);
    await openFile(page, "intel.http");
    await expect(page.getByTestId("status-language")).toHaveText("HTTP");

    // Highlighting from Rust: method, variable names, header names, titles.
    const content = editor(page);
    await expect(content.locator(".tok-keyword", { hasText: /^GET$/ }).first()).toBeVisible();
    await expect(content.locator(".tok-variable", { hasText: /^base$/ }).first()).toBeVisible();
    await expect(content.locator(".tok-property", { hasText: /^Accept$/ })).toBeVisible();
    await expect(content.locator(".tok-heading", { hasText: /^Missing$/ })).toBeVisible();

    // `missing` is defined nowhere and `$nope` is not a supported dynamic
    // variable; the file's, the environment's and `$timestamp` are fine.
    const warnings = content.locator(".cm-diag-warning");
    await expect(warnings.filter({ hasText: /^missing$/ })).toBeVisible();
    await expect(warnings.filter({ hasText: /^\$nope$/ })).toBeVisible();
    await expect(warnings).toHaveCount(2);
    await warnings.filter({ hasText: /^missing$/ }).hover();
    await expect(page.getByTestId("insight")).toContainText("Undefined variable 'missing'");

    // Go to definition: Ctrl/Cmd+Click on a file variable lands on its line.
    await clickWord(page, "GET {{base}}{{path}}", "base", "ControlOrMeta");
    await expect(page.getByTestId("status-position")).toHaveText(/^2:/);

    // Ctrl/Cmd+B on an environment variable opens the environment file.
    await clickWord(page, "Authorization: Bearer {{token}}", "token");
    await page.keyboard.press(keys.gotoDeclaration);
    await expect(activeTab(page)).toHaveAttribute("data-path", "http-client.env.json");
    await expect(page.getByTestId("status-position")).toHaveText(/^3:/);

    // Completion: after `{{` the list offers the file's and the environment's
    // variables; accepting one writes the name and keeps the closing braces.
    await openFile(page, "intel.http");
    await content.click();
    await page.keyboard.press("ControlOrMeta+End");
    await page.keyboard.type("\n### Added\nGET {{");
    const list = page.locator(".cm-tooltip-autocomplete");
    await expect(list).toContainText("base", { timeout: 10_000 });
    await expect(list).toContainText("token");
    await expect(list).toContainText("$timestamp");
    await page.keyboard.type("hos");
    await expect(list.locator("li")).toHaveCount(1);
    // CodeMirror ignores Enter for a moment after the list (re)appears.
    await page.waitForTimeout(150);
    await page.keyboard.press("Enter");
    await expect(content).toContainText("GET {{host}}");
    await expect(content).not.toContainText("{{host}}}}");

    // The new reference is defined (by the environment): no new warning.
    await expect(content.locator(".cm-diag-warning")).toHaveCount(2);

    // Methods complete on an empty request line.
    await page.keyboard.press("ControlOrMeta+End");
    await page.keyboard.type("\n\n### Another\nPO");
    await expect(page.locator(".cm-tooltip-autocomplete")).toContainText("POST", {
      timeout: 10_000,
    });
  });
});
