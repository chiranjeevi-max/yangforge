import AxeBuilder from "@axe-core/playwright";
import { expect, type Page } from "@playwright/test";
import { mkdir } from "node:fs/promises";
import path from "node:path";

export const SAMPLE_PATH =
  "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu";
export const ON_CHANGE_PATH =
  "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/admin_status";
export const MINIMAL_MODULE = "yang/corpus/valid/minimal.yang";

export type ViewId = "schema" | "validate" | "diff" | "telemetry" | "modules";

export function shotDir(): string {
  const configured = process.env["SWSYF_SHOT_DIR"];
  if (configured !== undefined && configured.length > 0) {
    return path.resolve(configured);
  }
  // The control root holds .overnight-state for this session. Keep the literal
  // one-level default for consumers that run inside overnight-studio instead.
  const control = path.resolve(process.cwd(), "../../.overnight-state/screenshots/yangforge/round-0");
  return control;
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
    // A hash change aborts an in-flight node or view request; that is the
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
  expect(widths.document, "document horizontal overflow").toBeLessThanOrEqual(widths.viewport + 1);
  expect(widths.body, "body horizontal overflow").toBeLessThanOrEqual(widths.viewport + 1);
}

export async function gotoView(page: Page, view: ViewId): Promise<void> {
  await page.goto(`/#/${view}`);
  await expect(page.locator(".view-title:visible")).toHaveText(view);
  await page.locator(".topbar .brand-word").waitFor();
}

export async function waitTreeReady(page: Page): Promise<void> {
  // The rail is hidden below 720, so the status class is the signal that works
  // at every width without requiring the closed rail to be visible.
  await page.waitForFunction(() => document.querySelector(".rail-stat-value.tree-ready") !== null);
}

export async function gotoBoot(page: Page): Promise<void> {
  await page.goto("/");
  await expect(page.locator(".view-title:visible")).toHaveText("schema");
  await expect(page.locator(".schema-view .tree-row").first()).toBeVisible();
}

export async function waitSchemaReady(page: Page): Promise<void> {
  await expect(page.locator(".schema-view .tree-row").first()).toBeVisible();
  await expect(page.locator(".canvas-overlay .loading-panel")).toHaveCount(0);
}

export async function waitValidateReady(page: Page): Promise<void> {
  await expect(page.locator(".validate-view .finding-row").first()).toBeVisible();
  await expect(page.locator(".validate-view .summary-value").first()).toBeVisible();
}

export async function waitDiffReady(page: Page): Promise<void> {
  await expect(page.locator(".diff-view .plan-row").first()).toBeVisible();
}

export async function openPalette(page: Page): Promise<void> {
  await page.keyboard.press("ControlOrMeta+k");
  await expect(page.locator("dialog.palette-dialog")).toBeVisible();
  await expect(page.locator("#palette-input")).toBeFocused();
}

export async function openShortcuts(page: Page): Promise<void> {
  await page.keyboard.press("?");
  await expect(page.locator("dialog.shortcuts-dialog")).toBeVisible();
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

export async function setAdminStatus(page: Page, value: string): Promise<void> {
  const response = await page.request.post("/api/gnmi/set", {
    data: {
      update: [
        {
          path: ON_CHANGE_PATH,
          value,
        },
      ],
    },
  });
  expect(response.ok()).toBeTruthy();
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
