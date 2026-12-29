import { expect, test, type Page } from "@playwright/test";
import {
  ON_CHANGE_PATH,
  SAMPLE_PATH,
  gotoView,
  readAdminStatus,
  watchRuntime,
} from "./helpers";

async function start(page: Page): Promise<void> {
  await page.locator(".gnmi-run").getByRole("button", { name: "Start", exact: true }).click();
  await expect(page.locator(".gnmi-run-status")).toContainText("Open", { timeout: 25_000 });
}

async function stop(page: Page): Promise<void> {
  await page.locator(".gnmi-run").getByRole("button", { name: "Stop", exact: true }).click();
  await expect(page.locator(".gnmi-run-status")).toHaveText("Idle");
}

test("Stop cancels a delayed subscription before the reader opens", async ({ page }) => {
  await gotoView(page, "gnmi");
  const pending = Promise.withResolvers<string>();
  const resume = Promise.withResolvers<void>();
  await page.route("**/api/gnmi/subscribe", async (route) => {
    const response = await route.fetch();
    pending.resolve((await response.json()).subscription);
    await resume.promise;
    await route.fulfill({ response });
  });
  await page.locator(".gnmi-run").getByRole("button", { name: "Start", exact: true }).click();
  const id = await pending.promise;
  await stop(page);
  const cancelled = page.waitForResponse((response) =>
    response.url().endsWith(`/api/gnmi/subscribe/${id}`) && response.request().method() === "DELETE",
  );
  resume.resolve();
  expect(await (await cancelled).json()).toMatchObject({ cancelled: true });
  await expect(page.locator(".gnmi-run-status")).toHaveText("Idle");
});

test("Stop retries a lost DELETE for the original subscription", async ({ page }) => {
  await gotoView(page, "gnmi");
  const attempts: string[] = [];
  await page.route("**/api/gnmi/subscribe/*", async (route) => {
    if (route.request().method() !== "DELETE") return route.continue();
    attempts.push(route.request().url());
    if (attempts.length === 1) return route.abort("failed");
    await route.continue();
  });
  const posted = page.waitForResponse((response) =>
    response.url().endsWith("/api/gnmi/subscribe") && response.request().method() === "POST",
  );
  await start(page);
  const id = (await (await posted).json()).subscription;
  const url = new URL(`/api/gnmi/subscribe/${id}`, page.url()).href;
  const cancelled = page.waitForResponse((response) =>
    response.url() === url && response.request().method() === "DELETE", { timeout: 5_000 },
  );
  await stop(page);
  expect(await (await cancelled).json()).toMatchObject({ cancelled: true });
  expect(attempts).toEqual([url, url]);
  expect((await page.request.get(`${url}/events`)).status()).toBe(404);
  await expect(page.locator(".gnmi-run-status")).toHaveText("Idle");
});

test("gNMI controls highlight the selected RPC and options", async ({ page }) => {
  await gotoView(page, "gnmi");
  const rpc = page.getByRole("group", { name: "gNMI RPC" });
  const activeRpc = rpc.getByRole("button", { pressed: true });
  await expect(activeRpc).toHaveText("Subscribe");

  await rpc.getByRole("button", { name: "Get", exact: true }).click();
  await expect(activeRpc).toHaveText("Get");
  const dataType = page.getByRole("group", { name: "Get data type" });
  await dataType.getByRole("button", { name: "STATE", exact: true }).click();
  await expect(dataType.getByRole("button", { pressed: true })).toHaveText("STATE");

  await rpc.getByRole("button", { name: "Set", exact: true }).click();
  await expect(activeRpc).toHaveText("Set");
  const operation = page.getByRole("group", { name: "Set operation" });
  await operation.getByRole("button", { name: "delete", exact: true }).click();
  await expect(operation.getByRole("button", { pressed: true })).toHaveText("delete");
  await expect(page.locator("#gnmi-set-value")).toBeHidden();

  await rpc.getByRole("button", { name: "Subscribe", exact: true }).click();
  await expect(activeRpc).toHaveText("Subscribe");
});

test("SAMPLE emits clock-driven events, shows the stream in the status bar, stops, and restarts", async ({
  page,
}) => {
  const issues = watchRuntime(page);
  await gotoView(page, "gnmi");
  await expect(page.locator(".gnmi-path-name").first()).toHaveAttribute("title", SAMPLE_PATH);
  await expect(page.locator(".gnmi-run-status")).toHaveText("Idle");
  await expect(page.locator(".gnmi-rail")).toBeVisible();

  await start(page);
  const stream = page.locator(".statusbar .status-stream");
  await expect(stream).toBeVisible();
  await expect(stream).toContainText("SSE open · 1 path");

  const clock = page.locator(".gnmi-clock-time");
  const before = await clock.innerText();
  await page.getByRole("button", { name: "+10s" }).click();
  await expect(clock).not.toHaveText(before);
  await expect
    .poll(async () => page.locator(".event-row").count(), { timeout: 25_000 })
    .toBeGreaterThanOrEqual(3);
  await expect(page.locator(".event-row.op-update").first()).toBeVisible();
  await expect(page.locator(".gnmi-delta .gnmi-delta-path")).toHaveText(SAMPLE_PATH);

  // The log is a listbox driven from the keyboard.
  const log = page.getByRole("listbox", { name: "Stream events, newest first" });
  await log.focus();
  const selectedBefore = await log.getAttribute("aria-activedescendant");
  await page.keyboard.press("Home");
  await expect(log).not.toHaveAttribute("aria-activedescendant", selectedBefore ?? "");

  const filter = page.getByLabel("Filter events");
  await filter.fill("no-such-path");
  await expect(page.locator(".event-row")).toHaveCount(0);
  await expect(page.locator(".gnmi-log-empty")).toHaveText("No events match the filter.");
  await filter.fill("");
  const pause = page.getByRole("button", { name: "Pause auto-scroll" });
  await pause.click();
  await expect(pause).toHaveAttribute("aria-pressed", "true");
  await pause.click();
  await expect(pause).toHaveAttribute("aria-pressed", "false");

  await stop(page);
  await expect(stream).toBeHidden();
  await start(page);
  await stop(page);

  // The status-bar clock leads back to gNMI from another workspace; it is
  // hidden on narrow viewports.
  await gotoView(page, "validate");
  const clockLink = page.locator(".statusbar").getByRole("button", { name: /^simulated clock/ });
  if (await clockLink.isVisible()) {
    await clockLink.click();
    await expect(page.locator(".ws-gnmi")).toBeVisible();
  }

  expect(issues).toEqual([]);
});

test("ON_CHANGE follows a Set from the composer and shows the changed field", async ({ page }) => {
  const issues = watchRuntime(page);
  await gotoView(page, "gnmi");

  await page.getByRole("button", { name: `Remove ${SAMPLE_PATH}` }).click();
  await expect(page.locator(".gnmi-path-name")).toHaveCount(0);
  const path = page.locator("#gnmi-path");
  await path.fill(ON_CHANGE_PATH);
  await path.press("Escape");
  await page.locator("#gnmi-sub-mode").selectOption("ON_CHANGE");
  await expect(page.locator("#gnmi-sub-interval")).toBeDisabled();
  await page.getByRole("button", { name: "Add path" }).click();
  await expect(page.locator(".gnmi-path-name").first()).toHaveAttribute("title", ON_CHANGE_PATH);
  await start(page);

  const current = await readAdminStatus(page);
  const next = current === "down" ? "up" : "down";

  await page.locator(".gnmi-rpc-seg .seg-item", { hasText: "Set" }).click();
  await page.locator("#gnmi-set-path").fill(ON_CHANGE_PATH);
  await page.locator("#gnmi-set-path").press("Escape");
  await page.locator("#gnmi-set-value").fill(next);
  await page.getByRole("button", { name: "Apply Set" }).click();
  await expect(page.locator(".gnmi-set-result")).toContainText("Applied · 1 change");
  await expect(page.locator(".gnmi-notice")).toBeVisible();

  const row = page.locator(".event-row.op-update", { hasText: next }).first();
  await expect(row).toBeVisible({ timeout: 25_000 });
  await row.click();
  await expect(row).toHaveAttribute("aria-selected", "true");
  await expect(page.locator(".gnmi-delta .gnmi-delta-path")).toHaveText(ON_CHANGE_PATH);
  await expect(page.locator(".gnmi-delta .gnmi-prev")).toHaveText(current);
  await expect(page.locator(".gnmi-delta .gnmi-val")).toHaveText(next);

  await page.locator(".gnmi-rpc-seg .seg-item", { hasText: "Get" }).click();
  await page.locator("#gnmi-get-path").fill(ON_CHANGE_PATH);
  await page.locator("#gnmi-get-path").press("Escape");
  await page.getByRole("button", { name: "Execute Get" }).click();
  await expect(page.locator(".gnmi-readout")).toContainText(`"${next}"`);

  await stop(page);
  expect(issues).toEqual([]);
});
