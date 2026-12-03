import { expect, test } from "@playwright/test";
import {
  ON_CHANGE_PATH,
  SAMPLE_PATH,
  THEME_KEY,
  expectWorkspace,
  gotoBoot,
  gotoView,
  waitSchemaReady,
  watchRuntime,
} from "./helpers";

test("persists the theme, the active workspace, the schema mode, and the gNMI paths", async ({
  page,
}) => {
  const issues = watchRuntime(page);
  await gotoBoot(page);

  const html = page.locator("html");
  const toggle = page.locator(".theme-toggle");
  const initial = (await html.getAttribute("data-theme")) ?? "light";
  const flipped = initial === "dark" ? "light" : "dark";
  await toggle.click();
  await expect(html).toHaveAttribute("data-theme", flipped);
  await expect(toggle).toHaveAttribute(
    "aria-label",
    flipped === "dark" ? "Switch to light theme" : "Switch to dark theme",
  );
  expect(await page.evaluate((key) => window.localStorage.getItem(key), THEME_KEY)).toBe(
    JSON.stringify({ v: 1, value: flipped }),
  );
  await page.reload();
  await expectWorkspace(page, "validate");
  await expect(html).toHaveAttribute("data-theme", flipped);

  await gotoView(page, "diff");
  await page.goto("/");
  await expectWorkspace(page, "diff");

  await gotoView(page, "schema");
  await waitSchemaReady(page);
  await page.locator(".schema-mode .seg-item", { hasText: "Graph" }).click();
  await page.reload();
  await expectWorkspace(page, "schema");
  await expect(page.locator(".schema-mode .seg-item", { hasText: "Graph" })).toHaveAttribute(
    "aria-pressed",
    "true",
  );
  await page.locator(".schema-mode .seg-item", { hasText: "Spec" }).click();

  await gotoView(page, "gnmi");
  await page.locator("#gnmi-path").fill(ON_CHANGE_PATH);
  await page.locator("#gnmi-path").press("Escape");
  await page.locator("#gnmi-sub-mode").selectOption("ON_CHANGE");
  await page.getByRole("button", { name: "Add path" }).click();
  await page.locator(".gnmi-run").getByRole("button", { name: "Start", exact: true }).click();
  await expect(page.locator(".gnmi-run-status")).toContainText("Open", { timeout: 25_000 });
  await page.locator(".gnmi-run").getByRole("button", { name: "Stop", exact: true }).click();

  await page.reload();
  await expectWorkspace(page, "gnmi");
  await expect(page.locator(".gnmi-path-name")).toHaveCount(2);
  await expect(page.locator(".gnmi-path-name").nth(0)).toHaveAttribute("title", SAMPLE_PATH);
  await expect(page.locator(".gnmi-path-name").nth(1)).toHaveAttribute("title", ON_CHANGE_PATH);
  await expect(page.getByLabel(`Mode for ${ON_CHANGE_PATH}`)).toHaveValue("ON_CHANGE");

  expect(issues).toEqual([]);
});
