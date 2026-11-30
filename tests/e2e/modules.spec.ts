import { expect, test } from "@playwright/test";
import { assertNoOverflow, gotoView, watchRuntime } from "./helpers";

test("reads module provenance from the server manifest", async ({ page, isMobile }) => {
  const issues = watchRuntime(page);
  await gotoView(page, "modules");
  await expect(page.locator(".module-row").first()).toBeVisible();

  const sonic = page.locator('.module-row[data-module="sonic-port"]');
  await expect(sonic).toContainText("SONiC");
  await sonic.click();
  await expect(page.locator(".inspector-section", { hasText: "module" })).toContainText(
    "sonic-net/sonic-buildimage",
  );
  await expect(page.locator(".inspector-section", { hasText: "module" })).toContainText(
    "Apache-2.0",
  );
  await expect(page.locator(".inspector-section", { hasText: "module" })).toContainText(
    "yang/sonic/sonic-port.yang",
  );
  if (isMobile) {
    await expect(page.locator(".inspector")).toHaveClass(/open/);
    await page.keyboard.press("Escape");
    await expect(page.locator(".inspector")).not.toHaveClass(/open/);
  }

  const ietf = page.locator('.module-row[data-module="ietf-yang-types"]');
  await expect(ietf).toContainText("IETF");
  await expect(ietf).not.toContainText("SONiC");

  const filter = page.getByLabel("filter modules");
  await filter.fill("openconfig");
  await expect(page.locator('.module-row[data-module="openconfig-interfaces"]')).toBeVisible();
  await expect(page.locator('.module-row[data-module="sonic-port"]')).toHaveCount(0);
  await filter.fill("SONiC");
  await expect(page.locator('.module-row[data-module="sonic-port"]')).toBeVisible();
  await expect(page.locator('.module-row[data-module="ietf-yang-types"]')).toHaveCount(0);

  await assertNoOverflow(page);
  expect(issues).toEqual([]);
});
