import { expect, test } from "@playwright/test";
import { assertNoOverflow, gotoBoot, gotoView, watchRuntime } from "./helpers";

test("boots the production workbench without a runtime error", async ({ page, isMobile }) => {
  const issues = watchRuntime(page);
  await gotoBoot(page);

  await expect(page.locator(".brand-word")).toHaveText("yangforge");
  await expect(page.locator(".status-id")).not.toHaveText("no schema");
  await expect(page.locator(".statusbar .status-value").first()).toBeVisible();
  await expect(page.locator(".statusbar")).toBeVisible();

  if (isMobile) {
    await expect(page.locator(".schema-outline")).toBeVisible();
    await expect(page.locator(".schema-canvas-wrap")).toBeHidden();
  } else {
    await expect(page.locator(".schema-canvas")).toBeVisible();
    await expect(page.locator(".schema-canvas")).toHaveAttribute("data-measured", /@2$/);
  }

  await assertNoOverflow(page);
  expect(issues).toEqual([]);
});

test("mobile views do not scroll horizontally at 390 px", async ({ page, isMobile }) => {
  test.skip(!isMobile, "mobile viewport only");
  for (const view of ["schema", "validate", "diff", "telemetry", "modules"] as const) {
    await gotoView(page, view);
    await assertNoOverflow(page);
  }
});
