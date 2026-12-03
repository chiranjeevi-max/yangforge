import AxeBuilder from "@axe-core/playwright";
import { expect, type Page } from "@playwright/test";
import { mkdir } from "node:fs/promises";
import path from "node:path";

export const SAMPLE_PATH =
  "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu";
export const ON_CHANGE_PATH =
  "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/admin_status";

export type WorkspaceId = "validate" | "schema" | "diff" | "gnmi";
export type Theme = "light" | "dark";

export const WORKSPACES: readonly WorkspaceId[] = ["validate", "schema", "diff", "gnmi"];

export const TITLES: Readonly<Record<WorkspaceId, string>> = {
  validate: "Validate",
  schema: "Schema",
  diff: "Diff",
  gnmi: "gNMI",
};

export const THEME_KEY = "yangforge.v1.theme";
export const MUTE_KEY = "yangforge.mute";

export function shotDir(): string {
  const configured = process.env["SWSYF_SHOT_DIR"];
  if (configured !== undefined && configured.length > 0) {
    return path.resolve(configured);
  }
  return path.resolve("test-results", "screenshots");
}

export async function settle(page: Page): Promise<void> {
  await page.evaluate(async () => {
    await document.fonts.ready;
    await new Promise<void>((resolve) => {
      requestAnimationFrame(() => requestAnimationFrame(() => resolve()));
    });
  });
  await page.waitForTimeout(120);
}

export async function shot(page: Page, name: string): Promise<string> {
  const directory = shotDir();
  await mkdir(directory, { recursive: true });
  await settle(page);
  const target = path.join(directory, name);
  await page.screenshot({ path: target, animations: "disabled" });
  return target;
}

export function watchRuntime(page: Page, allow: readonly RegExp[] = []): string[] {
  const issues: string[] = [];
  const allowed = (text: string): boolean => allow.some((pattern) => pattern.test(text));
  page.on("console", (message) => {
    if (message.type() === "error" && !allowed(message.text())) {
      issues.push(`console: ${message.text()}`);
    }
  });
  page.on("pageerror", (error) => {
    issues.push(`pageerror: ${error.message}`);
  });
  page.on("requestfailed", (request) => {
    const detail = request.failure()?.errorText ?? "failed";
    // A route change aborts an in-flight node or stream request; that is the
    // documented supersede path, not a failed request.
    if (detail.includes("ERR_ABORTED") || allowed(request.url())) {
      return;
    }
    issues.push(`requestfailed: ${request.method()} ${request.url()} ${detail}`);
  });
  page.on("response", (response) => {
    const status = response.status();
    if (status >= 400 && !allowed(response.url())) {
      issues.push(`response ${String(status)}: ${response.request().method()} ${response.url()}`);
    }
  });
  return issues;
}

export async function assertNoOverflow(page: Page): Promise<void> {
  const widths = await page.evaluate(() => ({
    document: document.documentElement.scrollWidth,
    body: document.body.scrollWidth,
    viewport: window.innerWidth,
  }));
  expect(widths.document, "document horizontal overflow").toBeLessThanOrEqual(widths.viewport);
  expect(widths.body, "body horizontal overflow").toBeLessThanOrEqual(widths.viewport);
}

/** Seeds the persisted theme before any page script runs. */
export async function seedTheme(page: Page, theme: Theme): Promise<void> {
  await page.addInitScript(
    ([key, value]) => {
      window.localStorage.setItem(key, JSON.stringify({ v: 1, value }));
    },
    [THEME_KEY, theme] as const,
  );
}

export function workspace(page: Page, view: WorkspaceId) {
  return page.locator(`section.workspace.ws-${view}`);
}

export async function expectWorkspace(page: Page, view: WorkspaceId): Promise<void> {
  await expect(workspace(page, view)).toBeVisible();
  await expect(workspace(page, view).locator("h1.view-title")).toHaveText(TITLES[view]);
  await expect(page.locator(`nav.tabs a.tab[data-view="${view}"]`)).toHaveAttribute(
    "aria-current",
    "page",
  );
}

export async function gotoView(page: Page, view: WorkspaceId): Promise<void> {
  await page.goto(`/#/${view}`);
  await page.locator(".topbar .brand-word").waitFor({ state: "attached" });
  await expectWorkspace(page, view);
}

export async function gotoBoot(page: Page): Promise<void> {
  await page.goto("/");
  await page.locator(".topbar .brand-word").waitFor({ state: "attached" });
  await expectWorkspace(page, "validate");
}

export async function waitSchemaReady(page: Page): Promise<void> {
  await expect(page.locator(".ws-schema .tree-row").first()).toBeVisible();
  await expect(page.locator(".ws-schema .tree-mirror")).not.toHaveAttribute("aria-busy", "true");
}

export async function waitValidateReady(page: Page): Promise<void> {
  await expect(page.locator(".ws-validate .finding-row").first()).toBeVisible();
  await expect(page.locator(".ws-validate .vl-list")).toHaveAttribute("aria-busy", "false");
}

export async function planDiff(page: Page): Promise<void> {
  await page.locator(".ws-diff .ws-head .btn-primary").click();
  await expect(page.locator(".ws-diff .diff-verdict")).not.toHaveText("Planning…");
}

export async function waitDiffReady(page: Page): Promise<void> {
  await planDiff(page);
  await expect(page.locator(".ws-diff .plan-row").first()).toBeVisible();
}

export async function openPalette(page: Page): Promise<void> {
  await page.keyboard.press("ControlOrMeta+k");
  await expect(page.locator("dialog.palette-dialog")).toBeVisible();
  await expect(page.locator("#palette-input")).toBeFocused();
}

export async function runPaletteCommand(page: Page, query: string): Promise<void> {
  await openPalette(page);
  await page.locator("#palette-input").fill(query);
  await expect(page.locator(".palette-option").first()).toContainText(query, {
    ignoreCase: true,
  });
  await page.keyboard.press("Enter");
  await expect(page.locator("dialog.palette-dialog")).toHaveCount(0);
}

export async function openShortcuts(page: Page): Promise<void> {
  await page.keyboard.press("?");
  await expect(page.locator("dialog.shortcuts-dialog")).toBeVisible();
}

/** Moves focus off any text field so single-key shortcuts are honoured. */
export async function blurToBody(page: Page): Promise<void> {
  await page.evaluate(() => {
    if (document.activeElement instanceof HTMLElement) {
      document.activeElement.blur();
    }
  });
}

export async function expectNoSeriousA11y(page: Page, label: string): Promise<void> {
  const results = await new AxeBuilder({ page })
    .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"])
    .analyze();
  const serious = results.violations.filter(
    (violation) => violation.impact === "serious" || violation.impact === "critical",
  );
  const summary = serious.map((violation) => ({
    id: violation.id,
    impact: violation.impact,
    help: violation.help,
    nodes: violation.nodes.map((node) => node.target),
  }));
  expect(summary, `${label}: serious or critical axe violations`).toEqual([]);
}

export async function advanceClock(page: Page, milliseconds: number): Promise<void> {
  const response = await page.request.post("/api/gnmi/clock", {
    data: { advance_ms: milliseconds },
  });
  expect(response.ok()).toBeTruthy();
}

export async function readAdminStatus(page: Page): Promise<string> {
  const response = await page.request.post("/api/gnmi/get", {
    data: { path: ON_CHANGE_PATH, type: "ALL" },
  });
  expect(response.ok()).toBeTruthy();
  const payload = (await response.json()) as {
    notification: Array<{ update: Array<{ value: unknown }> }>;
  };
  const value = payload.notification[0]?.update[0]?.value;
  return typeof value === "string" ? value : "up";
}

/**
 * A generated module with many containers so the 6,000-node crawl cap is
 * reached between parent batches. The 7,000 leaves also cross the 4,000-node
 * draw budget once every container is expanded.
 */
export function largeModule(): string {
  const containers = 100;
  const leaves = 70;
  const parts: string[] = [
    "module stress-large {",
    '  yang-version 1.1;',
    '  namespace "urn:yangforge:stress:large";',
    '  prefix sl;',
    "",
  ];
  for (let group = 0; group < containers; group += 1) {
    parts.push(`  container g${String(group).padStart(3, "0")} {`);
    for (let leaf = 0; leaf < leaves; leaf += 1) {
      parts.push(`    leaf l${String(group).padStart(3, "0")}${String(leaf).padStart(2, "0")} {`);
      parts.push("      type string;");
      parts.push("    }");
    }
    parts.push("  }");
  }
  parts.push("}");
  parts.push("");
  return parts.join("\n");
}
