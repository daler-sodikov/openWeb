// M6-4b: the status bar shows the line separator that Rust reports for the
// active file. The tests write LF, CRLF and mixed files into the project.
// Written, not run: CI and local runs are frozen until 7 December 2026.
import fs from "node:fs";
import path from "node:path";

import { caretToStart, expect, openApp, openFile, test } from "./harness";

test("shows LF, CRLF and the dominant separator of a mixed file", async ({ page, project }) => {
  fs.writeFileSync(path.join(project, "unix.ts"), "export const a = 1;\nexport const b = 2;\n");
  fs.writeFileSync(
    path.join(project, "windows.ts"),
    "export const a = 1;\r\nexport const b = 2;\r\n",
  );
  // Two CRLF against one LF is CRLF; one against two is LF (a tie is LF).
  fs.writeFileSync(path.join(project, "mostly-crlf.ts"), "a\r\nb\r\nc\n");
  fs.writeFileSync(path.join(project, "mostly-lf.ts"), "a\r\nb\nc\n");
  await openApp(page, project);
  const bar = page.getByTestId("status-bar");
  const separator = bar.getByTestId("status-line-separator");
  await expect(separator).toBeHidden();

  await openFile(page, "unix.ts");
  await expect(separator).toHaveText("LF");
  await openFile(page, "windows.ts");
  await expect(separator).toHaveText("CRLF");
  await expect(separator).toHaveAttribute("title", "Line separator: CRLF (Windows)");
  await openFile(page, "mostly-crlf.ts");
  await expect(separator).toHaveText("CRLF");
  await openFile(page, "mostly-lf.ts");
  await expect(separator).toHaveText("LF");
});

test("follows the active tab, sits between line:col and the encoding, and hides with no file", async ({
  page,
  project,
}) => {
  fs.writeFileSync(path.join(project, "windows.ts"), "export const a = 1;\r\n");
  await openApp(page, project);
  const bar = page.getByTestId("status-bar");
  await openFile(page, "windows.ts");
  await caretToStart(page);
  await expect(bar.getByTestId("status-line-separator")).toHaveText("CRLF");
  // The text the editor shows has no carriage return: it is a fact of the file on disk.
  await openFile(page, "src/App.tsx");
  await expect(bar.getByTestId("status-line-separator")).toHaveText("LF");

  const left = async (id: string): Promise<number> =>
    (await bar.getByTestId(id).boundingBox())?.x ?? Number.NaN;
  const [position, separator, encoding] = [
    await left("status-position"),
    await left("status-line-separator"),
    await left("status-encoding"),
  ];
  expect(position).toBeLessThan(separator);
  expect(separator).toBeLessThan(encoding);

  await page.getByTestId("tab-close").first().click();
  await page.getByTestId("tab-close").first().click();
  await expect(bar.getByTestId("status-line-separator")).toBeHidden();
});
