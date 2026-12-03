import { expect, test } from "@playwright/test";
import {
  WORKSPACES,
  gotoBoot,
  gotoView,
  openPalette,
  seedTheme,
  shot,
  waitDiffReady,
  waitSchemaReady,
  waitValidateReady,
} from "./helpers";

test("desktop states: validate, schema split, palette, focus, error", async ({ page, isMobile }) => {
  test.skip(isMobile, "desktop capture only");
  await gotoBoot(page);
  await waitValidateReady(page);
  await page.locator(".finding-row", { hasText: "range_violation" }).first().click();
  await shot(page, "validate-1440.png");

  await gotoView(page, "schema");
  await waitSchemaReady(page);
  await page.locator(".schema-mode .seg-item", { hasText: "Split" }).click();
  await page.locator(".canvas-fit").click();
  await shot(page, "schema-split-1440.png");
  await page.locator(".schema-mode .seg-item", { hasText: "Spec" }).click();

  await openPalette(page);
  await page.locator("#palette-input").fill("diff");
  await expect(page.locator(".palette-option").first()).toBeVisible();
  await shot(page, "palette-1440.png");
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
  await shot(page, "focus-1440.png");

  await page.locator("#schema-path-input").fill("/missing:node");
  await page.locator("#schema-path-input").press("Enter");
  await expect(page.locator(".schema-error")).toBeVisible();
  await shot(page, "schema-error-1440.png");

  await gotoView(page, "diff");
  await waitDiffReady(page);
  await page.locator(".plan-row").first().click();
  await shot(page, "diff-1440.png");
});

test("dark theme captures of every workspace", async ({ page, isMobile }) => {
  await seedTheme(page, "dark");
  const width = isMobile ? "390" : "1440";
  for (const view of WORKSPACES) {
    await gotoView(page, view);
    if (view === "validate") {
      await waitValidateReady(page);
    } else if (view === "schema") {
      await waitSchemaReady(page);
    }
    await shot(page, `${view}-dark-${width}.png`);
  }
});

test("mobile state", async ({ page, isMobile }) => {
  test.skip(!isMobile, "mobile capture only");
  await gotoBoot(page);
  await waitValidateReady(page);
  await shot(page, "validate-390.png");
  await page.locator(".modules-trigger").click();
  await expect(page.locator(".ms-module").first()).toBeVisible();
  await shot(page, "modules-390.png");
});
