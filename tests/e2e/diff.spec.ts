import { expect, test } from "@playwright/test";
import { gotoView, waitDiffReady, watchRuntime } from "./helpers";

const CREATE_BEFORE = "diff/create-target-before.json";
const CREATE_AFTER = "diff/create-target-after.json";
const DETACH_BEFORE = "diff/detach-before.json";
const DETACH_AFTER = "diff/detach-after.json";
const BLOCKED_BEFORE = "diff/blocked-delete-before.json";
const BLOCKED_AFTER = "diff/blocked-delete-after.json";

async function choosePair(page: import("@playwright/test").Page, before: string, after: string) {
  await page.getByLabel("before snapshot").selectOption(before);
  await page.getByLabel("after snapshot").selectOption(after);
  await expect(page.locator(".diff-view")).toHaveAttribute(
    "data-pair",
    `${before}|${after}`,
  );
}

test("orders phases, shows dependency order, blocks a referenced delete, and proves replay", async ({
  page,
}) => {
  // The blocked pair is a declared 409 with a typed envelope.
  const issues = watchRuntime(page, [/\/api\/diff$/, /status of 409/]);
  await gotoView(page, "diff");
  await waitDiffReady(page);
  await expect(page.locator(".convergence")).toContainText("replay converges");

  await choosePair(page, DETACH_BEFORE, DETACH_AFTER);
  await expect(page.locator(".plan-row")).toHaveCount(2);
  await expect(page.locator(".phase-name")).toHaveText(["detach", "delete"]);
  const phases = await page.locator(".phase-name").allTextContents();
  expect(phases.indexOf("detach")).toBeLessThan(phases.indexOf("delete"));

  await choosePair(page, CREATE_BEFORE, CREATE_AFTER);
  await expect(page.locator(".plan-row")).toHaveCount(3);
  const tables = await page
    .locator(".plan-row td:nth-child(4)")
    .allTextContents();
  expect(tables).toEqual(["PORT", "VLAN", "VLAN_MEMBER"]);
  await expect(page.locator(".plan-row").last()).toContainText(
    "VLAN_MEMBER references Ethernet0 in PORT",
  );
  await expect(page.locator(".convergence")).toContainText("replay converges");

  await page.locator(".plan-row").first().click();
  await expect(page.locator(".inspector-path-text")).toContainText("PORT/Ethernet0");
  await expect(
    page.locator(".inspector-section", { hasText: "field delta" }),
  ).toBeVisible();

  await page.keyboard.press("ControlOrMeta+k");
  await expect(page.locator("dialog.palette-dialog")).toBeVisible();
  await page.locator("#palette-input").fill("blocked delete");
  await page.keyboard.press("Enter");
  await expect(page.locator(".diff-view")).toHaveAttribute(
    "data-pair",
    `${BLOCKED_BEFORE}|${BLOCKED_AFTER}`,
  );
  await expect(page.locator(".blocked-panel")).toBeVisible();
  await expect(page.locator(".blocked-panel")).toContainText("delete_while_referenced");
  await expect(page.locator(".blocked-panel")).toContainText("/ACL_TABLE/DATAACL");
  await expect(page.locator(".plan-row")).toHaveCount(0);
  await expect(page.locator(".convergence")).toContainText("blocked");

  expect(issues).toEqual([]);
});
