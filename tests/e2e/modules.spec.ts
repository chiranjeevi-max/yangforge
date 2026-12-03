import { expect, test, type Page } from "@playwright/test";
import { assertNoOverflow, expectWorkspace, gotoView, watchRuntime } from "./helpers";

async function openSheet(page: Page): Promise<void> {
  await page.locator(".modules-trigger").click();
  await expect(page.locator("#modules-sheet")).toBeVisible();
  await expect(page.locator(".ms-module").first()).toBeVisible();
}

async function recompile(page: Page): Promise<void> {
  const button = page.locator(".modules-sheet").getByRole("button", { name: /^Recompile/ });
  await expect(button).toHaveText("Recompile (1)");
  await button.click();
  await expect(button).toHaveText("Recompile (0)", { timeout: 30_000 });
  await expect(button).toBeDisabled();
}

async function firstFeature(page: Page) {
  const module = page.locator("li.ms-module", { has: page.locator("fieldset.ms-features") }).first();
  const label = module.locator("fieldset.ms-features .ms-feature").first();
  return { module, label, box: label.locator("input.check") };
}

test("the sheet lists modules and diagnostics, stages a feature edit, and resets it", async ({
  page,
}) => {
  const issues = watchRuntime(page);
  await gotoView(page, "validate");
  await openSheet(page);

  await expect(page.locator("#modules-sheet-title")).toHaveText("Modules & Features");
  await expect(page.locator(".ms-summary")).toContainText(/\d+ modules · [\d,]+ nodes/);
  await expect(page.locator('li.ms-module[data-module="sonic-port"]')).toBeVisible();
  await expect(page.locator(".modules-sheet")).toContainText("Diagnostics");
  await assertNoOverflow(page);

  const { label, box } = await firstFeature(page);
  await box.scrollIntoViewIfNeeded();
  const initial = await box.isChecked();
  const recompileButton = page.locator(".modules-sheet").getByRole("button", { name: /^Recompile/ });
  const reset = page.getByRole("button", { name: "Reset pending" });
  await expect(recompileButton).toHaveText("Recompile (0)");
  await expect(recompileButton).toBeDisabled();
  await expect(recompileButton).not.toHaveClass(/btn-primary/);
  await expect(reset).toBeDisabled();

  await box.click();
  await expect(label).toHaveAttribute("data-pending", "");
  await expect(recompileButton).toHaveText("Recompile (1)");
  await expect(recompileButton).toBeEnabled();
  await expect(recompileButton).toHaveClass(/btn-primary/);
  await expect(page.locator(".modules-trigger")).toContainText("1 unsaved feature edit");

  await reset.click();
  await expect(label).not.toHaveAttribute("data-pending", "");
  await expect(box).toBeChecked({ checked: initial });
  await expect(recompileButton).toHaveText("Recompile (0)");
  await expect(page.locator(".modules-trigger")).not.toContainText("unsaved feature edit");

  expect(issues).toEqual([]);
});

test("Recompile applies a staged feature and clears the pending edit", async ({ page }) => {
  const issues = watchRuntime(page);
  await gotoView(page, "validate");
  await openSheet(page);

  const { module, label, box } = await firstFeature(page);
  const moduleName = (await module.getAttribute("data-module")) ?? "";
  const initial = await box.isChecked();
  await box.click();
  await recompile(page);
  await expect(box).toBeChecked({ checked: !initial });
  await expect(label).not.toHaveAttribute("data-pending", "");
  const compiled = (await (await page.request.get("/api/schema")).json()) as {
    enabled_features: string[];
  };
  const name = (await label.locator("span.mono").getAttribute("title")) ?? "";
  expect(compiled.enabled_features.includes(name)).toBe(!initial);

  // Restore the shared server to its original feature set.
  const restore = page
    .locator(`li.ms-module[data-module="${moduleName}"] fieldset.ms-features input.check`)
    .first();
  await restore.click();
  await recompile(page);
  await expect(restore).toBeChecked({ checked: initial });
  expect(issues).toEqual([]);
});

test("Filter in Schema closes the sheet and scopes the tree to the module", async ({ page }) => {
  const issues = watchRuntime(page);
  await gotoView(page, "validate");
  await openSheet(page);

  await page.getByRole("button", { name: "Filter in Schema: sonic-port", exact: true }).click();
  await expect(page.locator("#modules-sheet")).toBeHidden();
  await expectWorkspace(page, "schema");
  await expect(page.getByLabel("Module", { exact: true })).toHaveValue("sonic-port");
  await expect(page.locator(".tree-count")).toContainText("sonic-port ·");
  expect(issues).toEqual([]);
});
