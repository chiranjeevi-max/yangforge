import { expect, test } from "@playwright/test";
import {
  gotoBoot,
  openPalette,
  settle,
  shot,
  waitSchemaReady,
} from "./helpers";

test("desktop states: initial, inspect, palette, focus, error", async ({ page, isMobile }) => {
  test.skip(isMobile, "desktop capture only");
  await gotoBoot(page);
  await waitSchemaReady(page);
  await settle(page);
  await shot(page, "s8-initial-1440.png");

  await page.getByRole("button", { name: "expand", exact: true }).click();
  await page.getByRole("button", { name: "toggle outline" }).click();
  await page.locator(".path-input").fill("/port:sonic-port/PORT/PORT_LIST/admin_status");
  await page.locator(".path-input").press("Enter");
  await expect(page.locator(".inspector-path-text")).toBeVisible();
  await page.getByRole("button", { name: "fit", exact: true }).click();
  await shot(page, "s8-inspect-1440.png");

  await openPalette(page);
  await page.locator("#palette-input").fill("diff");
  await expect(page.locator(".palette-option").first()).toBeVisible();
  await shot(page, "s8-palette-1440.png");
  await page.keyboard.press("Escape");

  await page.locator(".palette-button").focus();
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Tab");
  await expect(page.locator(".palette-button")).toBeFocused();
  const outline = await page.evaluate(() => {
    const active = document.activeElement;
    return active === null ? "" : getComputedStyle(active).outlineStyle;
  });
  expect(outline).toBe("solid");
  await shot(page, "s8-focus-1440.png");

  await page.locator(".path-input").fill("/missing:node");
  await page.locator(".path-input").press("Enter");
  await expect(page.locator(".empty-panel", { hasText: "path did not resolve" })).toBeVisible();
  await shot(page, "s8-error-1440.png");
});

test("mobile state", async ({ page, isMobile }) => {
  test.skip(!isMobile, "mobile capture only");
  await gotoBoot(page);
  await waitSchemaReady(page);
  await settle(page);
  await shot(page, "s8-mobile-390.png");
});
