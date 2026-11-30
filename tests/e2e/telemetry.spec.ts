import { expect, test } from "@playwright/test";
import {
  ON_CHANGE_PATH,
  SAMPLE_PATH,
  gotoView,
  setAdminStatus,
  watchRuntime,
} from "./helpers";

async function startStream(page: import("@playwright/test").Page): Promise<void> {
  await page.getByRole("button", { name: "start stream" }).click();
  await expect(page.locator(".stream-badge-box .badge").first()).toHaveText("open", {
    timeout: 25_000,
  });
}

function subscriptionBadge(page: import("@playwright/test").Page) {
  return page.locator(".stream-badge-box .badge").nth(1);
}

test("SAMPLE emits at least two clock-driven events, stops, and reconnects", async ({
  page,
}) => {
  const issues = watchRuntime(page);
  await gotoView(page, "telemetry");
  await expect(page.locator(".single-path-badge")).toHaveText("single path");
  await page.locator("#telemetry-path").fill(SAMPLE_PATH);
  await startStream(page);

  const firstId = await subscriptionBadge(page).innerText();
  expect(firstId).toMatch(/^S-\d+$/);
  await expect(page.locator(".stream-badge-box").nth(1)).toContainText("history from seq");

  await page.getByRole("button", { name: "+10s" }).click();
  await expect
    .poll(async () => page.locator(".event-row").count(), { timeout: 25_000 })
    .toBeGreaterThanOrEqual(3);
  await expect(page.locator(".event-table-scroll tbody")).toContainText("sample");
  await expect(page.locator(".event-table-scroll tbody")).toContainText("Ethernet0");

  await page.getByRole("button", { name: "stop" }).click();
  await expect(page.locator(".event-table-scroll tbody")).toContainText("no subscription");
  await expect(page.locator(".stream-badge-box .badge").first()).toHaveText("idle");

  await startStream(page);
  const secondId = await subscriptionBadge(page).innerText();
  expect(secondId).not.toBe(firstId);
  await page.getByRole("button", { name: "stop" }).click();

  expect(issues).toEqual([]);
});

test("ON_CHANGE accepts admin_status and shows the changed field", async ({
  page,
  isMobile,
}) => {
  const issues = watchRuntime(page);
  await gotoView(page, "telemetry");
  await page.locator(".seg-item", { hasText: "ON_CHANGE" }).click();
  await expect(page.locator("#telemetry-path")).toHaveValue(ON_CHANGE_PATH);
  await expect(page.locator(".path-hint")).toContainText("ON_CHANGE needs a config leaf");

  await startStream(page);

  const response = await page.request.post("/api/gnmi/get", {
    data: { path: ON_CHANGE_PATH, type: "ALL" },
  });
  expect(response.ok()).toBeTruthy();
  const payload = (await response.json()) as {
    notification: Array<{ update: Array<{ value: unknown }> }>;
  };
  const currentValue = payload.notification[0]?.update[0]?.value;
  const current = typeof currentValue === "string" ? currentValue : "up";
  const next = current === "down" ? "up" : "down";
  await setAdminStatus(page, next);

  const row = page.locator(".event-row", { hasText: next }).first();
  await expect(row).toBeVisible({ timeout: 25_000 });
  await row.click();
  await expect(page.locator(".telemetry-delta .before .compare-value")).toHaveText(current);
  await expect(page.locator(".telemetry-delta .after .compare-value")).toHaveText(next);
  if (isMobile) {
    await page.keyboard.press("Escape");
    await expect(page.locator(".inspector")).not.toHaveClass(/open/);
  }

  await page.getByRole("button", { name: "stop" }).click();
  expect(issues).toEqual([]);
});
