import { expect, test } from "@playwright/test";
import {
  gotoBoot,
  gotoView,
  openPalette,
  openShortcuts,
  watchRuntime,
} from "./helpers";

test("the palette filters, traps focus, restores focus, and runs a command", async ({
  page,
}) => {
  // The final command opens the declared blocked-diff 409 path.
  const issues = watchRuntime(page, [/\/api\/diff$/, /status of 409/]);
  await gotoBoot(page);
  await page.locator(".palette-button").click();
  await expect(page.locator("dialog.palette-dialog")).toBeVisible();
  await expect(page.locator("#palette-input")).toBeFocused();

  for (let step = 0; step < 6; step += 1) {
    await page.keyboard.press("Tab");
    const inside = await page.evaluate(() => {
      const dialog = document.querySelector("dialog[open]");
      return dialog !== null && dialog.contains(document.activeElement);
    });
    expect(inside).toBe(true);
  }

  await page.keyboard.press("Escape");
  await expect(page.locator("dialog.palette-dialog")).toHaveCount(0);
  await expect(page.locator(".palette-button")).toBeFocused();

  await openPalette(page);
  await page.locator("#palette-input").fill("blocked delete");
  await expect(page.locator(".palette-option").first()).toContainText("blocked delete");
  await page.keyboard.press("Enter");
  await expect(page.locator(".view-title:visible")).toHaveText("diff");
  await expect(page.locator(".blocked-panel")).toBeVisible();
  await expect(page.locator(".blocked-panel")).toContainText("delete_while_referenced");

  expect(issues).toEqual([]);
});

test("the shortcuts sheet is a dialog with two columns and a focus trap", async ({
  page,
  isMobile,
}) => {
  const issues = watchRuntime(page);
  await gotoView(page, "schema");
  await page.locator("body").click({ position: { x: 8, y: 8 } });
  await openShortcuts(page);

  const dialog = page.locator("dialog.shortcuts-dialog");
  await expect(dialog).toBeVisible();
  const columns = dialog.locator(".shortcut-column");
  await expect(columns).toHaveCount(2);
  if (!isMobile) {
    await expect(columns.first()).toBeVisible();
  }
  await expect(dialog).toContainText("command palette");

  for (let step = 0; step < 8; step += 1) {
    await page.keyboard.press("Tab");
    const inside = await page.evaluate(() => {
      const open = document.querySelector("dialog[open]");
      return open !== null && open.contains(document.activeElement);
    });
    expect(inside).toBe(true);
  }

  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  expect(issues).toEqual([]);
});
