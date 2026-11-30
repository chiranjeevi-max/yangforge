import { expect, test } from "@playwright/test";
import { gotoBoot, gotoView, watchRuntime } from "./helpers";

test("persists mute, the active view, and the telemetry draft", async ({ page }) => {
  const issues = watchRuntime(page);
  await gotoBoot(page);

  const mute = page.locator(".mute-button");
  await mute.click();
  await expect(mute).toHaveAttribute("aria-pressed", "true");
  expect(
    await page.evaluate(() => window.localStorage.getItem("yangforge.mute")),
  ).toBe("true");

  await page.reload();
  await expect(page.locator(".view-title:visible")).toHaveText("schema");
  await expect(page.locator(".mute-button")).toHaveAttribute("aria-pressed", "true");

  await gotoView(page, "modules");
  await page.goto("/");
  await expect(page.locator(".view-title:visible")).toHaveText("modules");

  await gotoView(page, "telemetry");
  await page.locator(".seg-item", { hasText: "ON_CHANGE" }).click();
  await expect(page.locator("#telemetry-path")).toHaveValue(
    "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/admin_status",
  );
  await page.getByRole("button", { name: "start stream" }).click();
  await expect(page.locator(".stream-badge-box .badge").first()).toHaveText("open", {
    timeout: 25_000,
  });
  await page.getByRole("button", { name: "stop" }).click();

  await page.reload();
  await expect(page.locator(".view-title:visible")).toHaveText("telemetry");
  await expect(page.locator(".seg-item[aria-pressed='true']")).toHaveText("ON_CHANGE");
  await expect(page.locator("#telemetry-path")).toHaveValue(
    "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/admin_status",
  );

  expect(issues).toEqual([]);
});
