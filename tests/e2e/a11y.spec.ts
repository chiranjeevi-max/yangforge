import { test } from "@playwright/test";
import {
  expectNoSeriousA11y,
  gotoBoot,
  gotoView,
  openPalette,
  openShortcuts,
  waitDiffReady,
  waitSchemaReady,
  waitValidateReady,
} from "./helpers";

test("axe: schema", async ({ page }) => {
  await gotoBoot(page);
  await waitSchemaReady(page);
  await expectNoSeriousA11y(page, "schema");
});

test("axe: validate", async ({ page }) => {
  await gotoView(page, "validate");
  await waitValidateReady(page);
  await expectNoSeriousA11y(page, "validate");
});

test("axe: diff", async ({ page }) => {
  await gotoView(page, "diff");
  await waitDiffReady(page);
  await expectNoSeriousA11y(page, "diff");
});

test("axe: telemetry", async ({ page }) => {
  await gotoView(page, "telemetry");
  await expectNoSeriousA11y(page, "telemetry");
});

test("axe: modules", async ({ page }) => {
  await gotoView(page, "modules");
  await page.locator(".module-row").first().waitFor();
  await expectNoSeriousA11y(page, "modules");
});

test("axe: command palette", async ({ page }) => {
  await gotoBoot(page);
  await openPalette(page);
  await expectNoSeriousA11y(page, "command palette");
});

test("axe: shortcuts sheet", async ({ page }) => {
  await gotoBoot(page);
  await openShortcuts(page);
  await expectNoSeriousA11y(page, "shortcuts");
});
