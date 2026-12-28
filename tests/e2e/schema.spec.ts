import { expect, test, type Page } from "@playwright/test";
import { assertNoOverflow, gotoView, waitSchemaReady, watchRuntime } from "./helpers";

const ADMIN = "/port:sonic-port/PORT/PORT_LIST/admin_status";

async function treeHeight(page: Page): Promise<number> {
  return page
    .locator(".ws-schema .tree-mirror-inner")
    .evaluate((node) => Number.parseFloat((node as HTMLElement).style.height));
}

test("expands, jumps by path, mirrors keyboard selection, and switches modes", async ({ page }) => {
  const issues = watchRuntime(page);
  await gotoView(page, "schema");
  await waitSchemaReady(page);

  await expect(page.locator(".tree-mirror")).toHaveAttribute("role", "tree");
  await expect(page.locator(".tree-count")).toContainText("nodes");
  const before = await treeHeight(page);
  await page.getByRole("button", { name: "Expand all nodes" }).click();
  await expect.poll(async () => treeHeight(page)).toBeGreaterThan(before);
  await page.getByRole("button", { name: "Collapse all nodes" }).click();
  await expect.poll(async () => treeHeight(page)).toBeLessThan(before + 1);

  const input = page.locator("#schema-path-input");
  await input.fill(ADMIN);
  await input.press("Enter");
  await expect(page.locator(".spec-name")).toHaveText("admin_status");
  const selected = page.locator('.tree-row[aria-selected="true"]').first();
  await expect(selected).toHaveAttribute("data-path", ADMIN);

  await selected.focus();
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("Enter");
  const moved = await page.locator('.tree-row[aria-selected="true"]').first().getAttribute("data-path");
  expect(moved).not.toBeNull();
  expect(moved).not.toBe(ADMIN);
  await expect(page.locator(".spec-name")).toHaveText(moved?.split("/").pop() ?? "");
  await expect(input).toHaveValue(moved ?? "");

  for (const mode of ["Split", "Graph", "Spec"] as const) {
    const item = page.locator(".schema-mode .seg-item", { hasText: mode });
    await item.click();
    await expect(item).toHaveAttribute("aria-pressed", "true");
    await expect(page.locator(".schema-stage")).toHaveAttribute("data-mode", mode.toLowerCase());
  }

  await assertNoOverflow(page);
  expect(issues).toEqual([]);
});

test("the graph draws, pans, zooms, and fits", async ({ page, isMobile }) => {
  test.skip(isMobile, "the graph interaction is a pointer and wide-viewport case");
  const issues = watchRuntime(page);
  await gotoView(page, "schema");
  await waitSchemaReady(page);
  await page.locator(".schema-mode .seg-item", { hasText: "Split" }).click();

  const canvas = page.locator(".schema-canvas");
  await expect(canvas).toBeVisible();
  await expect.poll(async () => Number(await canvas.getAttribute("data-drawn"))).toBeGreaterThan(0);
  expect(Number(await canvas.getAttribute("data-visible"))).toBeGreaterThan(0);

  const box = await canvas.boundingBox();
  expect(box).not.toBeNull();
  const x = (box?.x ?? 0) + (box?.width ?? 0) / 2;
  const y = (box?.y ?? 0) + (box?.height ?? 0) / 2;
  await page.mouse.move(x, y);
  const zoomBefore = await canvas.getAttribute("data-zoom");
  await page.mouse.wheel(0, -260);
  await expect.poll(async () => canvas.getAttribute("data-zoom")).not.toBe(zoomBefore);

  await canvas.focus();
  await page.keyboard.press("0");
  // Fit animates; wait for the zoom to settle before recording it.
  let fitted: string | null = null;
  await expect
    .poll(async () => {
      const before = await canvas.getAttribute("data-zoom");
      await page.waitForTimeout(250);
      fitted = await canvas.getAttribute("data-zoom");
      return fitted === before;
    })
    .toBe(true);
  await page.keyboard.press("1");
  await expect.poll(async () => canvas.getAttribute("data-zoom")).toBe("1.000");
  await page.keyboard.press("+");
  await page.keyboard.press("+");
  await expect.poll(async () => Number(await canvas.getAttribute("data-zoom"))).toBeGreaterThan(1);
  const target = Number(fitted);
  expect(Math.abs(Number(await canvas.getAttribute("data-zoom")) - target)).toBeGreaterThan(0.1);
  await page.locator(".canvas-fit").click();
  await expect
    .poll(async () => Math.abs(Number(await canvas.getAttribute("data-zoom")) - target))
    .toBeLessThan(0.005);

  await assertNoOverflow(page);
  expect(issues).toEqual([]);
});

test("an unknown path shows an inline error with Clear path and Retry", async ({ page }) => {
  // The unresolved node lookup is the declared 404 this test provokes.
  const issues = watchRuntime(page, [/\/api\/schema\/node/, /status of 404/]);
  await gotoView(page, "schema");
  await waitSchemaReady(page);

  const input = page.locator("#schema-path-input");
  await input.fill("/missing:node");
  await input.press("Enter");
  const error = page.locator(".schema-error[role=alert]");
  await expect(error).toBeVisible();
  await expect(error).toContainText("Path did not resolve");
  await expect(input).toHaveAttribute("aria-invalid", "true");
  await expect(error.getByRole("button", { name: "Retry" })).toBeVisible();
  await expect(page.getByRole("button", { name: /minimal\.yang/ })).toHaveCount(0);

  await error.getByRole("button", { name: "Clear path" }).click();
  await expect(error).toHaveCount(0);
  await expect(input).toHaveValue("");
  await expect(input).toBeFocused();
  expect(issues).toEqual([]);
});

test("Back closes the Watch dialog when leaving Schema", async ({ page }) => {
  await gotoView(page, "validate");
  await gotoView(page, "schema");
  await waitSchemaReady(page);
  const input = page.locator("#schema-path-input");
  await input.fill(ADMIN);
  await input.press("Enter");
  await expect(page.locator(".spec-name")).toHaveText("admin_status");
  await page.locator(".spec-watch").click();
  const dialog = page.getByRole("dialog", { name: "List keys" });
  await expect(dialog).toBeVisible();
  await page.goBack();
  await expect(page).toHaveURL(/#\/validate$/);
  await expect(dialog).toHaveCount(0);
  await page.getByRole("button", { name: "Run history and export" }).click();
});

test("Watch keeps an explicitly empty string key in a composite path", async ({ page }) => {
  await gotoView(page, "schema");
  await waitSchemaReady(page);
  const input = page.locator("#schema-path-input");
  await input.fill("/pg:sonic-bgp-peergroup/BGP_PEER_GROUP/BGP_PEER_GROUP_LIST/peer_group_name");
  await input.press("Enter");
  await expect(page.locator(".spec-name")).toHaveText("peer_group_name");
  await page.locator(".spec-watch").click();
  await page.getByRole("textbox", { name: "BGP_PEER_GROUP_LIST / vrf_name" }).fill("default");
  await page.getByRole("textbox", { name: "BGP_PEER_GROUP_LIST / peer_group_name" }).press("Enter");
  await expect(page.locator(".gnmi-path-name").first()).toHaveAttribute(
    "title",
    "sonic-bgp-peergroup:/sonic-bgp-peergroup/BGP_PEER_GROUP/BGP_PEER_GROUP_LIST[vrf_name=default][peer_group_name=]/peer_group_name",
  );
  await page.locator(".gnmi-run button").click();
  await expect(page.locator(".gnmi-run-status")).toContainText("Open");
  await page.locator(".gnmi-run button").click();
});

test("Watch uses the loaded tree when older node details omit ancestor keys", async ({ page }) => {
  await page.route("**/api/schema/node?*", async (route) => {
    const response = await route.fetch();
    const json = await response.json();
    delete json.required_keys;
    await route.fulfill({ response, json });
  });
  await gotoView(page, "schema");
  await waitSchemaReady(page);
  const input = page.locator("#schema-path-input");
  await input.fill(ADMIN);
  await input.press("Enter");
  await expect(page.locator(".spec-name")).toHaveText("admin_status");
  await page.locator(".spec-watch").click();
  const key = page.getByRole("textbox", { name: "PORT_LIST / name" });
  await key.fill("Ethernet0");
  await key.press("Enter");
  await expect(page.locator(".gnmi-path-name").first()).toHaveAttribute(
    "title", "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/admin_status",
  );
});

test("watching a list leaf collects the ancestor keys before subscribing", async ({ page }) => {
  await gotoView(page, "schema");
  await waitSchemaReady(page);
  const input = page.locator("#schema-path-input");
  await input.fill(ADMIN);
  await input.press("Enter");
  await page.locator(".spec-watch").click();
  const key = page.getByRole("textbox", { name: "PORT_LIST / name" });
  await expect(key).toBeFocused();
  await expect(key).toHaveAttribute("required", "");
  await key.fill("Ethernet0");
  await key.press("Enter");
  await expect(page.locator(".gnmi-path-name").first()).toHaveAttribute(
    "title", "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/admin_status",
  );
  await page.locator(".gnmi-run button").click();
  await expect(page.locator(".gnmi-run-status")).toContainText("Open");
  await page.locator(".gnmi-run button").click();
});
