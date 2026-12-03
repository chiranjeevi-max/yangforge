import { expect, test, type Page } from "@playwright/test";
import {
  WORKSPACES,
  assertNoOverflow,
  blurToBody,
  expectNoSeriousA11y,
  gotoBoot,
  gotoView,
  openPalette,
  openShortcuts,
  seedTheme,
  waitDiffReady,
  waitSchemaReady,
  waitValidateReady,
  type Theme,
  type WorkspaceId,
} from "./helpers";

const THEMES: readonly Theme[] = ["light", "dark"];

async function populate(page: Page, view: WorkspaceId): Promise<void> {
  switch (view) {
    case "validate":
      await waitValidateReady(page);
      await page.locator(".finding-row").first().click();
      await expect(page.locator(".vl-diag")).toBeVisible();
      break;
    case "schema":
      await waitSchemaReady(page);
      await expect(page.locator(".spec-name")).toBeVisible();
      break;
    case "diff":
      await waitDiffReady(page);
      await page.locator(".plan-row").first().click();
      await expect(page.locator(".diff-op-title")).toBeVisible();
      break;
    case "gnmi":
      await expect(page.locator(".gnmi-run-status")).toHaveText("Idle");
      break;
  }
}

for (const theme of THEMES) {
  test.describe(`${theme} theme`, () => {
    test.beforeEach(async ({ page }) => {
      await seedTheme(page, theme);
    });

    for (const view of WORKSPACES) {
      test(`axe and overflow: ${view}`, async ({ page }) => {
        await gotoView(page, view);
        await expect(page.locator("html")).toHaveAttribute("data-theme", theme);
        await populate(page, view);
        await expectNoSeriousA11y(page, `${view} (${theme})`);
        await assertNoOverflow(page);
      });
    }

    test("axe and overflow: Modules sheet", async ({ page }) => {
      await gotoBoot(page);
      await page.locator(".modules-trigger").click();
      await expect(page.locator(".ms-module").first()).toBeVisible();
      await expectNoSeriousA11y(page, `modules sheet (${theme})`);
      await assertNoOverflow(page);
    });

    test("axe: command palette", async ({ page }) => {
      await gotoBoot(page);
      await openPalette(page);
      await expectNoSeriousA11y(page, `command palette (${theme})`);
      await assertNoOverflow(page);
    });

    test("axe: shortcuts sheet", async ({ page }) => {
      await gotoBoot(page);
      await blurToBody(page);
      await openShortcuts(page);
      await expectNoSeriousA11y(page, `shortcuts (${theme})`);
      await assertNoOverflow(page);
    });
  });
}
