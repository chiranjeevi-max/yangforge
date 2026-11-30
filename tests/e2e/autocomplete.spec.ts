import { expect, test } from "@playwright/test";
import { gotoView, waitTreeReady, watchRuntime } from "./helpers";

test("completes an origin, a child, and resolves the chosen path", async ({ page }) => {
  const issues = watchRuntime(page);
  await gotoView(page, "telemetry");
  await waitTreeReady(page);
  const input = page.locator("#telemetry-path");
  await expect(input).toBeVisible();

  await input.fill("sonic-port/");
  const options = page.locator("#telemetry-combo-list .combo-option");
  await expect(options.first()).toBeVisible();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(input).toHaveValue("sonic-port:/sonic-port");

  await input.fill("sonic-port:/sonic-port/PORT/");
  await expect(options.filter({ hasText: "PORT_LIST" }).first()).toBeVisible();
  await expect(
    options.filter({ hasText: "PORT_LIST" }).first().locator(".combo-detail"),
  ).toHaveText("list \u00b7 [name]");
  await page.keyboard.press("Enter");
  await expect(input).toHaveValue("sonic-port:/sonic-port/PORT/PORT_LIST");
  await expect(page.locator("#telemetry-combo-list")).toBeHidden();

  const resolved = await page.request.get(
    `/api/schema/node?path=${encodeURIComponent("sonic-port:/sonic-port/PORT/PORT_LIST")}`,
  );
  expect(resolved.ok()).toBeTruthy();
  const body = (await resolved.json()) as { kind: string; path: string };
  expect(body.kind).toBe("list");
  expect(body.path).toContain("PORT_LIST");

  expect(issues).toEqual([]);
});
