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

test("VF-02: selection reveals the details sheet with its actions", async ({
  page,
  isMobile,
}) => {
  test.skip(!isMobile, "the sheet only exists below 1024");

  await page.goto("/#/validate");
  await expect(page.locator(".validate-view .finding-row").first()).toBeVisible();
  await page.locator(".validate-view .finding-row").first().click();
  const inspector = page.locator(".inspector");
  await expect(inspector).toHaveClass(/open/);
  await expect
    .poll(async () => (await inspector.boundingBox())?.y ?? 0)
    .toBeLessThan(385);
  const box = await inspector.boundingBox();
  expect(box).not.toBeNull();
  expect(box?.width ?? 0).toBeGreaterThan(370);
  expect(box?.y ?? 0).toBeGreaterThan(300);
  expect((box?.y ?? 0) + (box?.height ?? 0)).toBeLessThanOrEqual(820);
  await expect(page.locator(".inspector-sheet-head")).toBeVisible();
  await expect(page.locator(".inspector-sheet-head")).toContainText("details");
  await expect(page.locator(".inspector .inspector-path-text").first()).toBeVisible();

  await page.goto("/#/schema");
  await expect(page.locator(".schema-view .tree-row").first()).toBeVisible();
  await page.locator(".path-input").fill("/missing:node");
  await page.locator(".path-input").press("Enter");
  await expect(inspector).toHaveClass(/open/);
  await expect(
    page.locator(".inspector .empty-panel", { hasText: "path did not resolve" }),
  ).toBeVisible();
  await expect(
    page.locator(".inspector").getByRole("button", { name: "load minimal.yang" }),
  ).toBeVisible();
});
