import { expect, test } from "@playwright/test";
import { waitSchemaReady } from "./helpers";

test("VF-01: required schema states stay visible below 600", async ({ page, isMobile }) => {
  test.skip(!isMobile, "narrow widths are the mobile project");

  let delayed = false;
  await page.route("**/api/schema/tree**", async (route) => {
    if (!delayed) {
      delayed = true;
      await new Promise((resolve) => setTimeout(resolve, 2_500));
    }
    await route.continue();
  });
  await page.goto("/");
  await expect(page.locator(".canvas-overlay .loading-panel")).toBeVisible();
  await expect(page.locator(".canvas-overlay")).toContainText("crawling compiled schema");
  await expect(page.locator(".schema-canvas-wrap")).toBeHidden();
  await waitSchemaReady(page);

  await page.getByLabel("filter by node kind").selectOption("anyxml");
  const empty = page.locator(".canvas-overlay .empty-panel");
  await expect(empty).toBeVisible();
  await expect(empty).toContainText("no nodes match this filter");
  const clear = page.getByRole("button", { name: "clear filters" });
  await expect(clear).toBeVisible();
  await clear.click();
  await expect(page.locator(".canvas-overlay")).toBeHidden();

  await page.unroute("**/api/schema/tree**");
  await page.route("**/api/schema/tree**", async (route) => {
    await route.fulfill({
      status: 500,
      contentType: "application/json",
      body: JSON.stringify({
        error: {
          code: "INTERNAL",
          message: "forced tree failure",
          details: {},
          request_id: "r-test",
        },
      }),
    });
  });
  await page.setViewportSize({ width: 320, height: 700 });
  await page.goto("/");
  const failed = page.locator(".canvas-overlay .empty-panel");
  await expect(failed).toBeVisible();
  await expect(failed).toContainText("schema tree failed");
  await expect(page.getByRole("button", { name: "retry crawl" })).toBeVisible();
  await expect(page.getByRole("button", { name: "load minimal.yang" })).toBeVisible();
});
