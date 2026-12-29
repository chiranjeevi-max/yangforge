import { expect, test, type Page } from "@playwright/test";
import { expectWorkspace, gotoView, waitValidateReady, watchRuntime } from "./helpers";

const MTU_SCHEMA = "/port:sonic-port/PORT/PORT_LIST/mtu";

async function countOf(page: Page, severity: string): Promise<number> {
  const text = await page.locator(`.vl-count[data-severity="${severity}"] .vl-count-text`).innerText();
  return Number.parseInt(text.replaceAll(",", ""), 10);
}

test("downloads the visible validation after another run finishes", async ({ page }) => {
  await gotoView(page, "validate");
  await waitValidateReady(page);
  await page.getByRole("button", { name: "Run history and export" }).click();
  const menu = page.getByRole("group", { name: "Run history and export" });
  await expect(menu).toBeInViewport({ ratio: 1 });
  const link = menu.getByRole("link", { name: "Findings as JSON" });
  const href = await link.getAttribute("href");
  expect(href).toMatch(/^\/api\/config\/runs\/[^/]+\/export\?format=json$/);
  const newer = await page.request.post("/api/config/validate", { data: { snapshot: "config_db/clean.json" } });
  expect(newer.ok()).toBeTruthy();
  const response = await page.request.get(href ?? "");
  expect(await response.json()).toMatchObject({ total: 41 });
});

test("a keyboard snapshot change closes the previous run's export menu", async ({ page }) => {
  await gotoView(page, "validate");
  await waitValidateReady(page);
  const more = page.getByRole("button", { name: "Run history and export" });
  const link = page.getByRole("link", { name: "Findings as JSON" });
  await more.click();
  const previous = await link.getAttribute("href");
  const snapshot = page.getByLabel("Snapshot", { exact: true });
  await snapshot.focus();
  const validated = page.waitForResponse((response) => response.url().endsWith("/api/config/validate"));
  await snapshot.press("c");
  const { run_id } = await (await validated).json();
  await expect(snapshot).toHaveValue("clean.json");
  await waitValidateReady(page);
  await expect(more).toHaveAttribute("aria-expanded", "false");
  await more.click();
  const current = await link.getAttribute("href");
  expect(current).not.toBe(previous);
  expect(current).toBe(`/api/config/runs/${run_id}/export?format=json`);
});

test("finds the faults, filters by severity, reads the range violation, and opens it in Schema", async ({
  page,
}) => {
  const issues = watchRuntime(page);
  await gotoView(page, "validate");
  await waitValidateReady(page);

  await expect(page.getByLabel("Snapshot", { exact: true })).toHaveValue("faults.json");
  expect(await countOf(page, "error")).toBeGreaterThan(0);
  expect(await countOf(page, "warning")).toBeGreaterThan(0);
  await expect(page.locator(".vl-coverage-summary")).toContainText("unmapped");
  await page.locator(".vl-coverage-summary").click();
  await expect(page.locator(".vl-coverage-body")).toContainText("MIRROR_TABLE");
  await expect(page.locator(".vl-page-text")).toContainText(" of ");

  // Severity filter: the count button is a toggle.
  const warning = page.locator('.vl-count[data-severity="warning"]');
  await warning.click();
  await expect(warning).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator(".finding-row:not(.sev-warning)")).toHaveCount(0);
  await expect(page.locator(".finding-row.sev-warning").first()).toBeVisible();
  await warning.click();
  await expect(warning).toHaveAttribute("aria-pressed", "false");
  await expect(page.locator(".finding-row.sev-error").first()).toBeVisible();

  // The page search narrows to the out-of-range MTU.
  await page.getByLabel("Filter findings on this page by pointer, port, or class").fill("Ethernet1/mtu");
  const range = page.locator(".finding-row", { hasText: "range_violation" }).first();
  await expect(range).toBeVisible();
  await range.click();
  await expect(range).toHaveAttribute("aria-selected", "true");
  await expect(page.locator("h2.vl-pointer")).toHaveText("/PORT/Ethernet1/mtu");
  const cells = page.locator(".vl-readout .vl-readout-cell");
  await expect(cells).toHaveCount(3);
  await expect(cells.nth(0)).toContainText("99999");
  await expect(cells.nth(1)).toContainText("1..9216");
  await expect(cells.nth(2)).toContainText(MTU_SCHEMA);
  await expect(page.locator(".vl-code .code-line.is-hit")).toContainText("99999");
  await expect(page.getByRole("button", { name: "Copy pointer" })).toBeVisible();

  await page.getByRole("button", { name: "Open in Schema →" }).click();
  await expectWorkspace(page, "schema");
  await expect(page.locator("#schema-path-input")).toHaveValue(MTU_SCHEMA);
  await expect(page.locator('.tree-row[aria-selected="true"]').first()).toHaveAttribute(
    "data-path",
    MTU_SCHEMA,
  );

  expect(issues).toEqual([]);
});

test("the findings list moves selection from the keyboard", async ({ page }) => {
  const issues = watchRuntime(page);
  await gotoView(page, "validate");
  await waitValidateReady(page);

  const rows = page.locator(".vl-list .finding-row");
  await rows.first().click();
  await expect(rows.first()).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("ArrowDown");
  await expect(rows.nth(1)).toHaveAttribute("aria-selected", "true");
  await expect(rows.nth(1)).toBeFocused();
  await expect(rows.first()).toHaveAttribute("aria-selected", "false");
  await page.keyboard.press("Home");
  await expect(rows.first()).toBeFocused();
  expect(issues).toEqual([]);
});

test("strict promotes unknown fields and unmapped tables to errors", async ({ page }) => {
  const issues = watchRuntime(page);
  await gotoView(page, "validate");
  await waitValidateReady(page);

  const before = await countOf(page, "error");
  const strict = page.getByRole("switch", { name: "Strict" });
  await expect(strict).toHaveAttribute("aria-checked", "false");
  await strict.click();
  await expect(strict).toHaveAttribute("aria-checked", "true");
  await expect.poll(async () => countOf(page, "error")).toBeGreaterThan(before);

  await strict.click();
  await expect(strict).toHaveAttribute("aria-checked", "false");
  await expect.poll(async () => countOf(page, "error")).toBe(before);
  expect(issues).toEqual([]);
});

test("unverifiable findings are never styled as errors", async ({ page }) => {
  const issues = watchRuntime(page);
  await gotoView(page, "validate");
  await waitValidateReady(page);

  expect(await countOf(page, "unverifiable")).toBeGreaterThan(0);
  const filter = page.locator('.vl-count[data-severity="unverifiable"]');
  await filter.click();
  await expect(filter).toHaveAttribute("aria-pressed", "true");
  const rows = page.locator(".vl-list .finding-row");
  await expect(page.locator(".vl-list .finding-row:not(.is-unverifiable)")).toHaveCount(0);
  await expect(rows.first()).toBeVisible();
  await expect(page.locator(".vl-list .finding-row.sev-error")).toHaveCount(0);

  // A selected row trades the dashed rule for the solid selection rule.
  const row = page.locator('.vl-list .finding-row[aria-selected="false"]').first();
  const style = await row.evaluate((node) => {
    const computed = getComputedStyle(node);
    const token = (name: string): string => {
      const probe = document.createElement("span");
      probe.style.color = `var(${name})`;
      document.body.append(probe);
      const value = getComputedStyle(probe).color;
      probe.remove();
      return value;
    };
    return {
      leftStyle: computed.borderLeftStyle,
      leftColor: computed.borderLeftColor,
      unverifiable: token("--unverifiable"),
      critical: token("--critical"),
    };
  });
  expect(style.leftStyle).toBe("dashed");
  expect(style.leftColor).toBe(style.unverifiable);
  expect(style.leftColor).not.toBe(style.critical);

  await row.click();
  await expect(page.locator(".vl-diag")).toHaveClass(/unverifiable-rule/);
  await expect(page.locator(".vl-diag .vl-sev")).toHaveText("unverifiable");
  await expect(page.locator(".vl-diag .vl-sev")).not.toHaveClass(/tone-error/);
  await expect(page.locator(".vl-reason")).toContainText("not a pass and not an error");
  await expect(page.locator(".vl-code .code-line.is-hit")).toHaveCount(0);

  // Another severity filter reports how many unverifiable findings it hides.
  await page.locator('.vl-count[data-severity="error"]').click();
  await expect(page.locator(".hidden-notice")).toContainText("unverifiable hidden");
  expect(issues).toEqual([]);
});
