import { expect, test } from "@playwright/test";
import { gotoView, waitValidateReady, watchRuntime } from "./helpers";

test("finds a broken leafref, filters, jumps to the schema, and promotes strict", async ({
  page,
  isMobile,
}) => {
  const issues = watchRuntime(page);
  await gotoView(page, "validate");
  await waitValidateReady(page);

  await expect(page.locator(".summary-value").first()).toHaveText("22");
  await expect(page.locator(".coverage-strip")).toContainText("unmapped: MIRROR_TABLE");

  const broken = page.locator(".finding-row", { hasText: "broken_leafref" }).first();
  await broken.click();
  await expect(page.locator(".inspector-path-text")).toContainText("/");
  await expect(page.locator(".inspector-section").first()).toContainText("broken_leafref");
  await expect(page.locator(".inspector-section").first()).toContainText("ACL_RULE");
  if (isMobile) {
    await expect(page.locator(".inspector")).toHaveClass(/open/);
    await page.keyboard.press("Escape");
    await expect(page.locator(".inspector")).not.toHaveClass(/open/);
  }

  const severity = page.getByLabel("filter findings by severity");
  await severity.selectOption("warning");
  await expect(page.locator(".finding-row").first()).toBeVisible();
  await expect(page.locator(".finding-row .badge").first()).toHaveText("warning");
  const warningCount = await page.locator(".finding-row").count();
  expect(warningCount).toBeGreaterThan(0);
  await page.getByRole("button", { name: "clear", exact: true }).click();
  await expect(page.locator(".finding-row", { hasText: "error" }).first()).toBeVisible();

  const range = page.locator(".finding-row", { hasText: "range_violation" }).first();
  await range.click();
  if (isMobile) {
    await expect(page.locator(".inspector")).toHaveClass(/open/);
  }
  await expect(page.locator(".inspector-path-text")).toHaveText("/PORT/Ethernet1/mtu");
  await page.getByRole("button", { name: "open in schema" }).click();
  await expect(page.locator(".view-title:visible")).toHaveText("schema");
  if (isMobile) {
    await expect(
      page.locator('.tree-row[aria-selected="true"]').first(),
    ).toHaveAttribute("data-path", "/port:sonic-port/PORT/PORT_LIST/mtu");
  } else {
    await expect(page.locator(".inspector-path-text")).toHaveText(
      "/port:sonic-port/PORT/PORT_LIST/mtu",
    );
  }

  await gotoView(page, "validate");
  await waitValidateReady(page);
  await page.getByRole("button", { name: "strict", exact: true }).click();
  await expect(page.getByRole("button", { name: "strict", exact: true })).toHaveAttribute(
    "aria-pressed",
    "true",
  );
  await expect(page.locator(".summary-value").first()).toHaveText("24");
  await expect(page.locator(".validate-view .notice")).toBeHidden();

  expect(issues).toEqual([]);
});
