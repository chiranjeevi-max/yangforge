import { expect, test } from "@playwright/test";
import { gotoBoot, waitSchemaReady, watchRuntime } from "./helpers";

test("reduced motion still changes state and removes panel travel", async ({ page }) => {
  const issues = watchRuntime(page);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await gotoBoot(page);
  await waitSchemaReady(page);

  await expect(page.locator(".schema-canvas")).toHaveAttribute("data-motion", "reduced");
  const durations = await page.evaluate(() => {
    const inspector = document.querySelector(".inspector");
    const rail = document.querySelector(".rail");
    const read = (element: Element | null): string =>
      element === null ? "" : getComputedStyle(element).transitionDuration;
    return { inspector: read(inspector), rail: read(rail) };
  });
  const seconds = (value: string): number =>
    Math.max(...value.split(",").map((part) => Number.parseFloat(part.trim())));
  expect(seconds(durations.inspector)).toBeLessThanOrEqual(0.02);
  expect(seconds(durations.rail)).toBeLessThanOrEqual(0.02);

  if (await page.locator(".rail-toggle-left").isVisible()) {
    await page.locator(".rail-toggle-left").click();
    await expect(page.locator("#rail-left")).toHaveClass(/open/);
    await page.keyboard.press("Escape");
    await expect(page.locator("#rail-left")).not.toHaveClass(/open/);
  }

  expect(issues).toEqual([]);
});
