import { expect, test } from "@playwright/test";
import { gotoView, waitSchemaReady, watchRuntime } from "./helpers";

test("reduced motion still changes state and removes sheet travel", async ({ page }) => {
  const issues = watchRuntime(page);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await gotoView(page, "schema");
  await waitSchemaReady(page);

  await expect(page.locator(".schema-canvas")).toHaveAttribute("data-motion", "reduced");

  await page.locator(".modules-trigger").click();
  const sheet = page.locator("#modules-sheet");
  await expect(sheet).toBeVisible();
  const durations = await page.evaluate(() => {
    const read = (selector: string): string => {
      const node = document.querySelector(selector);
      return node === null ? "0s" : getComputedStyle(node).transitionDuration;
    };
    return { sheet: read("#modules-sheet"), button: read(".modules-trigger") };
  });
  const seconds = (value: string): number =>
    Math.max(...value.split(",").map((part) => Number.parseFloat(part.trim())));
  expect(seconds(durations.sheet)).toBeLessThanOrEqual(0.02);
  expect(seconds(durations.button)).toBeLessThanOrEqual(0.02);

  await page.keyboard.press("Escape");
  await expect(sheet).toBeHidden();
  await expect(page.locator(".modules-trigger")).toBeFocused();

  await page.emulateMedia({ reducedMotion: "no-preference" });
  await expect(page.locator(".schema-canvas")).toHaveAttribute("data-motion", "full");
  expect(issues).toEqual([]);
});
