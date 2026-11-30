import { expect, test } from "@playwright/test";
import {
  assertNoOverflow,
  gotoBoot,
  waitSchemaReady,
  watchRuntime,
} from "./helpers";

const ADMIN = "/port:sonic-port/PORT/PORT_LIST/admin_status";

test("expands, selects, mirrors the keyboard, pans, zooms, and shows depth bands", async ({
  page,
  isMobile,
}) => {
  test.skip(isMobile, "the canvas is replaced by the outline below 600px");
  const issues = watchRuntime(page);
  await gotoBoot(page);
  await waitSchemaReady(page);

  const before = await page.locator(".tree-row").count();
  await page.getByRole("button", { name: "expand", exact: true }).click();
  await expect
    .poll(async () => page.locator(".tree-row").count())
    .toBeGreaterThan(before);
  await page.getByRole("button", { name: "toggle outline" }).click();

  await page.locator(".path-input").fill(ADMIN);
  await page.locator(".path-input").press("Enter");
  await expect(page.locator(".inspector-path-text")).toHaveText(ADMIN);
  await expect(page.locator(".canvas-selection")).toHaveText(ADMIN);

  const selectedRow = page.locator('.tree-row[aria-selected="true"]').first();
  await expect(selectedRow).toHaveAttribute("data-path", ADMIN);
  await selectedRow.focus();
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("Enter");
  const selectedPath = await page
    .locator('.tree-row[aria-selected="true"]')
    .first()
    .getAttribute("data-path");
  expect(selectedPath).not.toBe(ADMIN);
  await expect(page.locator(".canvas-selection")).toHaveText(selectedPath ?? "");

  const canvas = page.locator(".schema-canvas");
  await canvas.hover({ position: { x: 320, y: 240 } });
  const cameraBefore = await canvas.getAttribute("data-camera");
  await page.mouse.down();
  await page.mouse.move(390, 290, { steps: 4 });
  await page.mouse.up();
  await expect
    .poll(async () => canvas.getAttribute("data-camera"))
    .not.toBe(cameraBefore);

  const zoomBefore = await canvas.getAttribute("data-zoom");
  await page.mouse.wheel(0, -260);
  await expect.poll(async () => canvas.getAttribute("data-zoom")).not.toBe(zoomBefore);

  await canvas.focus();
  for (let step = 0; step < 10; step += 1) {
    await page.keyboard.press("-");
  }
  await expect(page.locator(".hud-item").nth(1)).toContainText("depth bands");

  await page.getByRole("button", { name: "1:1", exact: true }).click();
  await expect(page.locator(".hud-item").first()).toHaveText("1.00\u00d7");
  await expect(page.locator(".hud-item").nth(1)).not.toContainText("depth bands");

  await assertNoOverflow(page);
  expect(issues).toEqual([]);
});

test("the outline mirrors the canvas selection and keeps focus", async ({ page }) => {
  const issues = watchRuntime(page);
  await gotoBoot(page);
  await waitSchemaReady(page);

  const rows = page.locator(".schema-view .tree-row");
  const firstPath = await rows.first().getAttribute("data-path");
  expect(firstPath).not.toBeNull();
  await rows.first().focus();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  const selected = page.locator('.tree-row[aria-selected="true"]').first();
  await expect(selected).toBeVisible();
  const selectedPath = await selected.getAttribute("data-path");
  await expect(
    page.locator(`.tree-mirror [data-path="${selectedPath ?? ""}"]`),
  ).toHaveAttribute("aria-selected", "true");
  await expect(page.locator(".canvas-selection")).toHaveText(selectedPath ?? "");

  await assertNoOverflow(page);
  expect(issues).toEqual([]);
});
