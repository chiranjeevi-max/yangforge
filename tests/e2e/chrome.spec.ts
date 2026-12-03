import { expect, test, type Page } from "@playwright/test";
import {
  TITLES,
  blurToBody,
  expectWorkspace,
  gotoBoot,
  gotoView,
  openPalette,
  openShortcuts,
  seedTheme,
  waitValidateReady,
  watchRuntime,
  workspace,
  type Theme,
  type WorkspaceId,
} from "./helpers";

async function focusInsideOpenDialog(page: Page): Promise<boolean> {
  return page.evaluate(() => {
    const dialog = document.querySelector("dialog[open]");
    return dialog !== null && dialog.contains(document.activeElement);
  });
}

test("the palette filters, traps focus, restores focus, and runs a command", async ({ page }) => {
  // The command opens the declared blocked-diff 409 path.
  const issues = watchRuntime(page, [/\/api\/diff$/, /status of 409/]);
  await gotoBoot(page);
  await page.locator(".palette-button").click();
  await expect(page.locator("dialog.palette-dialog")).toBeVisible();
  await expect(page.locator("#palette-input")).toBeFocused();

  for (let step = 0; step < 6; step += 1) {
    await page.keyboard.press("Tab");
    expect(await focusInsideOpenDialog(page)).toBe(true);
  }

  await page.keyboard.press("Escape");
  await expect(page.locator("dialog.palette-dialog")).toHaveCount(0);
  await expect(page.locator(".palette-button")).toBeFocused();

  await openPalette(page);
  await page.locator("#palette-input").fill("blocked delete");
  await expect(page.locator(".palette-option").first()).toContainText("blocked delete");
  await page.keyboard.press("Enter");
  await expectWorkspace(page, "diff");
  await expect(page.locator(".blocked-panel")).toBeVisible();
  await expect(page.locator(".blocked-panel")).toContainText("delete_while_referenced");

  expect(issues).toEqual([]);
});

test("the shortcuts sheet is a dialog with two columns and a focus trap", async ({
  page,
  isMobile,
}) => {
  const issues = watchRuntime(page);
  await gotoView(page, "schema");
  await blurToBody(page);
  await openShortcuts(page);

  const dialog = page.locator("dialog.shortcuts-dialog");
  const columns = dialog.locator(".shortcut-column");
  await expect(columns).toHaveCount(2);
  if (!isMobile) {
    await expect(columns.first()).toBeVisible();
  }
  await expect(dialog).toContainText("command palette");
  await expect(dialog).toContainText("Modules & Features");

  for (let step = 0; step < 8; step += 1) {
    await page.keyboard.press("Tab");
    expect(await focusInsideOpenDialog(page)).toBe(true);
  }

  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);

  const button = page.locator(".statusbar").getByRole("button", { name: "? Shortcuts" });
  await button.click();
  await expect(dialog).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(button).toBeFocused();
  expect(issues).toEqual([]);
});

test("g chords switch workspaces, focus the heading, and announce the change", async ({
  page,
}) => {
  const issues = watchRuntime(page);
  await gotoBoot(page);
  const chords: readonly [string, WorkspaceId][] = [
    ["s", "schema"],
    ["d", "diff"],
    ["t", "gnmi"],
    ["v", "validate"],
  ];
  for (const [key, view] of chords) {
    await blurToBody(page);
    await page.keyboard.press("g");
    await page.keyboard.press(key);
    await expectWorkspace(page, view);
    await expect(page).toHaveURL(new RegExp(`#/${view}$`));
    await expect(workspace(page, view).locator("h1.view-title")).toBeFocused();
    await expect(page.locator("#live-polite")).toHaveText(`${TITLES[view]} workspace`);
  }

  // A pointer navigation focuses the heading without painting a focus ring.
  await page.locator('nav.tabs a.tab[data-view="diff"]').click();
  const heading = workspace(page, "diff").locator("h1.view-title");
  await expect(heading).toBeFocused();
  await expect(heading).toHaveAttribute("data-programmatic-focus", "");

  // The retired telemetry route answers as gNMI.
  await page.goto("/#/telemetry");
  await expectWorkspace(page, "gnmi");
  await expect(page).toHaveURL(/#\/gnmi$/);
  expect(issues).toEqual([]);
});

test("g m opens the Modules sheet modally and Escape returns focus", async ({ page }) => {
  const issues = watchRuntime(page);
  await gotoView(page, "diff");
  const sheet = page.locator("#modules-sheet");
  const trigger = page.locator(".modules-trigger");

  const plan = page.locator(".ws-diff .ws-head .btn-primary");
  await plan.focus();
  await page.keyboard.press("g");
  await page.keyboard.press("m");
  await expect(sheet).toBeVisible();
  await expect(sheet).toHaveAttribute("role", "dialog");
  await expect(sheet).toHaveAttribute("aria-modal", "true");
  await expect(trigger).toHaveAttribute("aria-expanded", "true");
  await expect(page.getByRole("button", { name: "Close Modules & Features" })).toBeFocused();
  for (const region of [".topbar", "main.main", ".statusbar"]) {
    await expect(page.locator(region)).toHaveAttribute("inert", "");
  }
  // The workspace underneath stays the one that was shown.
  await expect(workspace(page, "diff")).toBeVisible();

  for (let step = 0; step < 12; step += 1) {
    await page.keyboard.press("Tab");
    expect(
      await page.evaluate(
        () => document.getElementById("modules-sheet")?.contains(document.activeElement) ?? false,
      ),
      `tab stop ${String(step)} escaped the sheet`,
    ).toBe(true);
  }

  await page.keyboard.press("Escape");
  await expect(sheet).toBeHidden();
  await expect(trigger).toHaveAttribute("aria-expanded", "false");
  await expect(plan).toBeFocused();
  await expect(page.locator(".topbar")).not.toHaveAttribute("inert", "");
  await expect(page).toHaveURL(/#\/diff$/);

  await trigger.click();
  await expect(sheet).toBeVisible();
  await expect(page).toHaveURL(/#\/modules$/);
  await page.keyboard.press("Escape");
  await expect(sheet).toBeHidden();
  await expect(trigger).toBeFocused();
  expect(issues).toEqual([]);
});

for (const theme of ["light", "dark"] as const satisfies readonly Theme[]) {
  test(`primary actions are achromatic in the ${theme} theme`, async ({ page }) => {
    const issues = watchRuntime(page);
    await seedTheme(page, theme);
    await gotoBoot(page);
    await expect(page.locator("html")).toHaveAttribute("data-theme", theme);
    await waitValidateReady(page);

    const probes: readonly [WorkspaceId, string][] = [
      ["validate", ".ws-validate .vl-run"],
      ["diff", ".ws-diff .ws-head .btn-primary"],
      ["gnmi", ".ws-gnmi .gnmi-run .btn-primary"],
    ];
    for (const [view, selector] of probes) {
      await gotoView(page, view);
      const button = page.locator(selector);
      await expect(button).toBeVisible();
      await expect(button).toHaveClass(/btn-primary/);
      const colours = await button.evaluate((node) => {
        const probe = document.createElement("span");
        probe.style.backgroundColor = "var(--action-bg)";
        document.body.append(probe);
        const token = getComputedStyle(probe).backgroundColor;
        probe.remove();
        return { actual: getComputedStyle(node).backgroundColor, token };
      });
      expect(colours.actual, `${view} primary background`).toBe(colours.token);
      const channels = /rgba?\((\d+), (\d+), (\d+)/.exec(colours.actual);
      expect(channels, `${view} primary background is an rgb colour`).not.toBeNull();
      // Zinc neutrals: no channel strays more than a few steps from the others.
      const values = (channels ?? []).slice(1).map(Number);
      expect(Math.max(...values) - Math.min(...values)).toBeLessThanOrEqual(4);
    }
    expect(issues).toEqual([]);
  });
}
