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

async function openModulePaste(page: Page) {
  await gotoView(page, "schema");
  await openSheet(page);
  await page.getByRole("button", { name: "+ Paste / Upload .yang" }).click();
  const dialog = page.getByRole("dialog", { name: "Compile a .yang module" });
  const discard = dialog.getByRole("checkbox", { name: /Discard stored/ });
  await expect(discard).not.toBeChecked();
  await dialog.getByRole("textbox", { name: /File name/ }).fill("probe.yang");
  await dialog.locator("textarea").fill('module probe { namespace "urn:probe"; prefix p; }');
  return { dialog, discard };
}

test("pasting a module requires an explicit choice to discard stored paths", async ({ page }) => {
  const { dialog, discard } = await openModulePaste(page);
  const compile = dialog.getByRole("button", { name: "Compile", exact: true });
  // Keep the shared test server on its fixture schema.
  const path = "sonic-acl:/sonic-acl/ACL_RULE/ACL_RULE_LIST[ACL_TABLE_NAME=DATA][RULE_NAME=RULE_1]/ACL_TABLE_NAME";
  await page.route("**/api/schema/replace", (route) =>
    route.fulfill({
      status: 422,
      json: { error: { code: "COMPILE_ERROR", request_id: "R-1", message: `Unresolved stored path ${path}` } },
    }),
  );
  for (const choice of [false, true]) {
    await discard.setChecked(choice);
    const request = page.waitForRequest("**/api/schema/replace");
    await compile.click();
    expect((await request).postDataJSON()).toMatchObject({ discard_unresolved: choice });
    await expect(compile).toBeEnabled();
    await expect(dialog.getByRole("alert")).toContainText(path);
    const body = dialog.locator(".dialog-body");
    expect(await body.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  }
});

test("an older server cannot replace the schema when the discard option is off", async ({ page }) => {
  const { dialog } = await openModulePaste(page);
  const requests: string[] = [];
  await page.route("**/api/schema/*", (route) => {
    if (route.request().method() !== "POST") {
      return route.continue();
    }
    requests.push(new URL(route.request().url()).pathname);
    return route.fulfill({
      status: 404,
      json: { error: { code: "NOT_FOUND", request_id: "R-2", message: "no route" } },
    });
  });
  await dialog.getByRole("button", { name: "Compile", exact: true }).click();
  await expect(dialog.getByRole("alert")).toBeVisible();
  expect(requests).toEqual(["/api/schema/replace"]);
  await expect(dialog.getByRole("alert")).toContainText("stored paths");
});

test("feature recompilation keeps the draft and explains a missing replacement route", async ({ page }) => {
  await gotoView(page, "schema");
  await openSheet(page);
  const { box } = await firstFeature(page);
  await box.click();
  await page.route("**/api/schema/replace", (route) => route.fulfill({ status: 404 }));
  await page.getByRole("button", { name: "Recompile (1)" }).click();
  const error = page.locator(".modules-sheet").getByRole("alert");
  await expect(error).toContainText("stored paths");
  await expect(page.getByRole("button", { name: "Recompile (1)" })).toBeEnabled();
  await page.getByRole("button", { name: "Reset pending" }).click();
  await expect(error).toBeHidden();
});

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
