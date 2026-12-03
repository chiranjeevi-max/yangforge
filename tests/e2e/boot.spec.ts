import { expect, test } from "@playwright/test";
import {
  MUTE_KEY,
  assertNoOverflow,
  gotoBoot,
  runPaletteCommand,
  waitValidateReady,
  watchRuntime,
} from "./helpers";

test("boots the production workbench on Validate without a runtime error", async ({ page }) => {
  const issues = watchRuntime(page);
  await gotoBoot(page);

  await expect(page.locator(".brand .brand-word")).toHaveText("yangforge");
  await expect(page.locator(".brand .brand-mark")).toBeAttached();
  await expect(page.locator("nav.tabs a.tab[data-view]")).toHaveText([
    "Validate",
    "Schema",
    "Diff",
    "gNMI",
  ]);
  await expect(page.locator(".modules-trigger")).toHaveAttribute("aria-controls", "modules-sheet");
  await expect(page.locator(".modules-trigger")).toContainText(/sonic · \d+ modules/);
  await expect(page.locator(".statusbar")).toBeVisible();
  await expect(page.locator(".statusbar")).toContainText(/schema [0-9a-z]+ · local sim/);
  await expect(page.locator(".statusbar .status-stream")).toBeHidden();
  await expect(page.locator(".statusbar").getByRole("button", { name: "? Shortcuts" })).toBeVisible();

  // The first activation of Validate runs the remembered fixture.
  await waitValidateReady(page);

  await assertNoOverflow(page);
  expect(issues).toEqual([]);
});

test("interface audio is muted by default and only the palette toggles it", async ({ page }) => {
  const issues = watchRuntime(page);
  await gotoBoot(page);

  await expect(page.locator(".topbar button")).toHaveCount(3);
  await expect(page.locator(".topbar").getByRole("button", { name: /mute|audio|sound/i })).toHaveCount(0);
  expect(await page.evaluate((key) => window.localStorage.getItem(key), MUTE_KEY)).toBeNull();

  await runPaletteCommand(page, "Toggle interface audio");
  await expect(page.locator("#live-polite")).toHaveText("interface audio on");
  expect(await page.evaluate((key) => window.localStorage.getItem(key), MUTE_KEY)).toBe("false");

  await runPaletteCommand(page, "Toggle interface audio");
  await expect(page.locator("#live-polite")).toHaveText("interface audio muted");
  expect(await page.evaluate((key) => window.localStorage.getItem(key), MUTE_KEY)).toBe("true");

  expect(issues).toEqual([]);
});
