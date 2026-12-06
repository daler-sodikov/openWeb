// M6-6: the theme switch (system, dark, light). View > Theme sets `data-theme`
// on <html> (nothing for "system"), the choice survives a reload, and "system"
// follows the OS while a forced theme does not.
// Written, not run: CI and local runs are frozen until 7 December 2026.
import type { Page } from "@playwright/test";

import { expect, openApp, test } from "./harness";

/** The editor background token as the page computes it: the dark and the light value differ. */
const DARK_EDITOR_BG = "#17181b";
const LIGHT_EDITOR_BG = "#ffffff";

const editorBackground = (page: Page): Promise<string> =>
  page.evaluate(() =>
    getComputedStyle(document.documentElement).getPropertyValue("--ui-editor-bg").trim(),
  );

const theme = (page: Page): Promise<string | null> =>
  page.evaluate(() => document.documentElement.getAttribute("data-theme"));

/** View > Theme > <choice>, like a user. */
async function chooseTheme(page: Page, choice: "system" | "dark" | "light"): Promise<void> {
  await page.getByTestId("menu-bar-view").click();
  const dropdown = page.getByTestId("menu-dropdown-view");
  await expect(dropdown).toBeVisible();
  await dropdown.getByRole("menuitem", { name: "Theme", exact: true }).click();
  await page.getByTestId(`menu-theme-${choice}`).click();
  await expect(dropdown).toBeHidden();
}

test.describe("theme switch", () => {
  test("a forced theme wins over the OS, and system follows it", async ({ page, project }) => {
    await page.emulateMedia({ colorScheme: "dark" });
    await openApp(page, project);
    // System: no attribute, the OS decides.
    expect(await theme(page)).toBeNull();
    expect(await editorBackground(page)).toBe(DARK_EDITOR_BG);
    await page.emulateMedia({ colorScheme: "light" });
    await expect.poll(() => editorBackground(page)).toBe(LIGHT_EDITOR_BG);

    // Dark is dark whatever the OS says.
    await chooseTheme(page, "dark");
    await expect.poll(() => theme(page)).toBe("dark");
    expect(await editorBackground(page)).toBe(DARK_EDITOR_BG);

    // Light is light even when the OS is dark.
    await page.emulateMedia({ colorScheme: "dark" });
    await chooseTheme(page, "light");
    await expect.poll(() => theme(page)).toBe("light");
    expect(await editorBackground(page)).toBe(LIGHT_EDITOR_BG);

    // Back to system: the attribute goes and the OS decides again.
    await chooseTheme(page, "system");
    await expect.poll(() => theme(page)).toBeNull();
    expect(await editorBackground(page)).toBe(DARK_EDITOR_BG);
    await page.emulateMedia({ colorScheme: "light" });
    await expect.poll(() => editorBackground(page)).toBe(LIGHT_EDITOR_BG);
  });

  test("the menu shows which theme is in use", async ({ page, project }) => {
    await openApp(page, project);
    const checked = async (choice: string): Promise<string | null> => {
      await page.getByTestId("menu-bar-view").click();
      await page
        .getByTestId("menu-dropdown-view")
        .getByRole("menuitem", { name: "Theme", exact: true })
        .click();
      const value = await page.getByTestId(`menu-theme-${choice}`).getAttribute("aria-checked");
      await page.keyboard.press("Escape");
      await page.keyboard.press("Escape");
      return value;
    };
    expect(await checked("system")).toBe("true");
    expect(await checked("dark")).toBe("false");
    await chooseTheme(page, "light");
    expect(await checked("light")).toBe("true");
    expect(await checked("system")).toBe("false");
  });

  test("the choice persists across a reload", async ({ page, project }) => {
    await page.emulateMedia({ colorScheme: "dark" });
    await openApp(page, project);
    await chooseTheme(page, "light");
    await expect.poll(() => theme(page)).toBe("light");
    expect(await page.evaluate(() => window.localStorage.getItem("ferrule.theme.v1"))).toBe(
      "light",
    );

    await openApp(page, project);
    expect(await theme(page)).toBe("light");
    expect(await editorBackground(page)).toBe(LIGHT_EDITOR_BG);

    await chooseTheme(page, "system");
    await openApp(page, project);
    expect(await theme(page)).toBeNull();
    expect(await editorBackground(page)).toBe(DARK_EDITOR_BG);
  });

  test("a stored value that is not a theme falls back to system", async ({ page, project }) => {
    await page.addInitScript(() => {
      window.localStorage.setItem("ferrule.theme.v1", "purple");
    });
    await page.emulateMedia({ colorScheme: "light" });
    await openApp(page, project);
    expect(await theme(page)).toBeNull();
    expect(await editorBackground(page)).toBe(LIGHT_EDITOR_BG);
  });

  test("the whole page follows the theme: its text color changes with it", async ({
    page,
    project,
  }) => {
    await openApp(page, project);
    const color = (): Promise<string> => page.evaluate(() => getComputedStyle(document.body).color);
    await chooseTheme(page, "dark");
    const dark = await color();
    await chooseTheme(page, "light");
    await expect.poll(color).not.toBe(dark);
  });
});
