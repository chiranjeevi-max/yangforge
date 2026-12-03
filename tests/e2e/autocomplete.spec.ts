import { expect, test } from "@playwright/test";
import { expectWorkspace, gotoView, waitSchemaReady, watchRuntime } from "./helpers";

test("the gNMI path combobox completes an origin, a child, and resolves the chosen path", async ({
  page,
}) => {
  const issues = watchRuntime(page);
  // Completions come from the crawled tree; the Schema tree proves it is ready.
  await gotoView(page, "schema");
  await waitSchemaReady(page);
  await page.locator('nav.tabs a.tab[data-view="gnmi"]').click();
  await expectWorkspace(page, "gnmi");

  const input = page.locator("#gnmi-path");
  await expect(input).toHaveAttribute("role", "combobox");
  const options = page.locator("#gnmi-path-list .combo-option");

  await input.fill("sonic-port/");
  await expect(options.first()).toBeVisible();
  await expect(input).toHaveAttribute("aria-expanded", "true");
  await expect(options.first()).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("Enter");
  await expect(input).toHaveValue("sonic-port:/sonic-port");
  await expect(page.locator("#gnmi-path-list")).toBeHidden();

  await input.fill("sonic-port:/sonic-port/PORT/");
  const portList = options.filter({ hasText: "PORT_LIST" }).first();
  await expect(portList).toBeVisible();
  await expect(portList.locator(".combo-detail")).toHaveText("list · [name]");
  await portList.click();
  await expect(input).toHaveValue("sonic-port:/sonic-port/PORT/PORT_LIST");
  await expect(page.locator("#gnmi-path-list")).toBeHidden();

  await input.press("Escape");
  const resolved = await page.request.get(
    `/api/schema/node?path=${encodeURIComponent("sonic-port:/sonic-port/PORT/PORT_LIST")}`,
  );
  expect(resolved.ok()).toBeTruthy();
  const body = (await resolved.json()) as { kind: string; path: string };
  expect(body.kind).toBe("list");
  expect(body.path).toContain("PORT_LIST");

  expect(issues).toEqual([]);
});

test("the Schema path combobox suggests, moves with arrows, and jumps on Enter", async ({ page }) => {
  const issues = watchRuntime(page);
  await gotoView(page, "schema");
  await waitSchemaReady(page);

  const input = page.locator("#schema-path-input");
  await input.fill("/port:sonic-port/PORT/PORT_LIST/adm");
  const options = page.locator("#schema-path-options .path-option");
  await expect(options.first()).toBeVisible();
  await expect(input).toHaveAttribute("aria-expanded", "true");
  await page.keyboard.press("ArrowDown");
  await expect(options.first()).toHaveAttribute("aria-selected", "true");
  await expect(input).toHaveAttribute("aria-activedescendant", "schema-path-option-0");
  await page.keyboard.press("Enter");
  await expect(input).toHaveAttribute("aria-expanded", "false");
  await expect(page.locator(".spec-name")).toHaveText("admin_status");

  // A keyed gNMI path resolves to its display path.
  await input.fill("sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu");
  await page.keyboard.press("Enter");
  await expect(page.locator(".spec-name")).toHaveText("mtu");
  await expect(input).toHaveValue("/port:sonic-port/PORT/PORT_LIST/mtu");

  expect(issues).toEqual([]);
});
