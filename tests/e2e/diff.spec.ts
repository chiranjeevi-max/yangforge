import { expect, test, type Page } from "@playwright/test";
import {
  expectWorkspace,
  gotoView,
  runPaletteCommand,
  waitDiffReady,
  watchRuntime,
} from "./helpers";

const CREATE_BEFORE = "diff/create-target-before.json";
const CREATE_AFTER = "diff/create-target-after.json";
const DETACH_BEFORE = "diff/detach-before.json";
const DETACH_AFTER = "diff/detach-after.json";
const BLOCKED_BEFORE = "diff/blocked-delete-before.json";
const BLOCKED_AFTER = "diff/blocked-delete-after.json";

test("the paste dialog reveals Plan when focus wraps from the header", async ({ page }) => {
  await page.setViewportSize({ width: 800, height: 500 });
  await gotoView(page, "diff");
  await page.getByRole("button", { name: "Paste / Drop", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Paste or drop snapshots" });
  const close = dialog.getByRole("button", { name: "close dialog" });
  const plan = dialog.getByRole("button", { name: "Plan", exact: true });
  await close.focus();
  await expect(plan).not.toBeInViewport();
  await page.keyboard.press("Shift+Tab");
  await expect(plan).toBeFocused();
  await expect(plan).toBeInViewport({ ratio: 1 });
});

async function choosePair(page: Page, before: string, after: string): Promise<void> {
  await page.getByLabel("before snapshot").selectOption(before);
  await page.getByLabel("after snapshot").selectOption(after);
  await expect(page.locator(".ws-diff")).toHaveAttribute("data-pair", `${before}|${after}`);
}

test("plans on demand, orders phases, and shows dependency order and field deltas", async ({
  page,
}) => {
  const issues = watchRuntime(page);
  await gotoView(page, "diff");
  // Diff does not plan on activation.
  await expect(page.locator(".plan-row")).toHaveCount(0);
  await expect(page.locator(".ws-diff .diff-verdict")).toHaveText("");
  await waitDiffReady(page);
  await expect(page.locator(".diff-verdict")).toHaveText("✓ Replay converges");
  await expect(page.locator(".diff-verdict")).toHaveClass(/is-ok/);
  await expect(page.getByRole("listbox", { name: "Plan operations in execution order" })).toBeVisible();

  await choosePair(page, DETACH_BEFORE, DETACH_AFTER);
  await expect(page.locator(".plan-row")).toHaveCount(2);
  const phases = await page.locator(".diff-group-head.phase-name").allTextContents();
  const detach = phases.findIndex((name) => name.startsWith("DETACH"));
  const remove = phases.findIndex((name) => name.startsWith("DELETE"));
  expect(detach).toBeGreaterThanOrEqual(0);
  expect(detach).toBeLessThan(remove);

  await choosePair(page, CREATE_BEFORE, CREATE_AFTER);
  const rows = page.locator(".plan-row");
  await expect(rows).toHaveCount(3);
  expect(await page.locator(".plan-row .diff-table").allTextContents()).toEqual([
    "PORT",
    "VLAN",
    "VLAN_MEMBER",
  ]);
  await expect(page.locator(".diff-tally")).toContainText("+3 create");
  await expect(page.locator(".diff-verdict")).toHaveText("✓ Replay converges");

  await rows.last().click();
  await expect(rows.last()).toHaveAttribute("aria-selected", "true");
  await expect(page.locator(".diff-op-reason")).toContainText("VLAN_MEMBER references Ethernet0 in PORT");
  await expect(rows.first()).toHaveAttribute("data-rel", "up");
  await expect(page.locator(".diff-dep").first()).toBeVisible();

  await page.keyboard.press("Home");
  await expect(rows.first()).toHaveAttribute("aria-selected", "true");
  await expect(rows.first()).toBeFocused();
  await expect(page.locator(".diff-op-title")).toContainText("PORT / Ethernet0");
  await expect(page.locator(".diff-fields .diff-line").first()).toBeVisible();
  await expect(rows.last()).toHaveAttribute("data-rel", "down");
  await page.keyboard.press("ArrowDown");
  await expect(rows.nth(1)).toHaveAttribute("aria-selected", "true");

  // The summary popover reads the plan counts.
  const summary = page.getByRole("button", { name: /plan summary and trimmed edges$/ });
  await expect(summary).toContainText("3 ops");

  await page.getByRole("button", { name: "swap before and after" }).click();
  await expect(page.locator(".ws-diff")).toHaveAttribute("data-pair", `${CREATE_AFTER}|${CREATE_BEFORE}`);
  await expect(page.locator(".diff-tally")).toContainText("−3 delete");

  expect(issues).toEqual([]);
});

test("a referenced delete is blocked and offers validation of the after snapshot", async ({
  page,
}) => {
  // The blocked pair is a declared 409 with a typed envelope.
  const issues = watchRuntime(page, [/\/api\/diff$/, /status of 409/]);
  await gotoView(page, "diff");
  await runPaletteCommand(page, "blocked delete");
  await expect(page.locator(".ws-diff")).toHaveAttribute(
    "data-pair",
    `${BLOCKED_BEFORE}|${BLOCKED_AFTER}`,
  );
  const panel = page.locator(".blocked-panel");
  await expect(panel).toBeVisible();
  await expect(panel).toContainText("delete_while_referenced");
  await expect(panel).toContainText("/ACL_TABLE/DATAACL");
  await expect(page.locator(".plan-row")).toHaveCount(0);
  await expect(page.locator(".diff-verdict")).toHaveText("✕ Blocked");
  await expect(page.locator(".diff-verdict")).toHaveClass(/is-critical/);

  await panel.getByRole("button", { name: "Validate After Snapshot →" }).click();
  await expectWorkspace(page, "validate");
  await expect(page.locator(".ws-validate .vl-list")).toHaveAttribute("aria-busy", "false");
  await expect(page.locator(".ws-validate .vl-stage")).not.toContainText("Validation failed");
  // Only a completed run fills the coverage summary and the checked history entry.
  await expect(page.locator(".ws-validate .vl-coverage-summary")).toContainText("tables mapped");
  await page.getByRole("button", { name: "Run history and export" }).click();
  await expect(
    page.locator('.ws-validate .menu-item[aria-pressed="true"]', { hasText: BLOCKED_AFTER }),
  ).toBeVisible();
  await page.keyboard.press("Escape");
  expect(issues).toEqual([]);
});
