import { expect, test } from "@playwright/test";
import { spawn, type ChildProcess } from "node:child_process";
import { readFile } from "node:fs/promises";
import path from "node:path";
import { largeModule } from "./helpers";

const PORT = 4474;
const BASE = `http://127.0.0.1:${String(PORT)}`;
const DRAW_BUDGET = 4_000;

async function waitHealth(deadlineMs: number): Promise<void> {
  const deadline = Date.now() + deadlineMs;
  while (Date.now() < deadline) {
    try {
      const response = await fetch(`${BASE}/api/health`);
      if (response.ok) {
        return;
      }
    } catch {
      // The process is still opening its listener.
    }
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  throw new Error("the isolated e2e server did not answer /api/health");
}

function startServer(): ChildProcess {
  const binary = path.resolve(process.cwd(), "target/debug/yangforge-server");
  return spawn(
    binary,
    [
      "--bind",
      "127.0.0.1",
      "--port",
      String(PORT),
      "--allowed-host",
      `127.0.0.1:${String(PORT)}`,
      "--static-dir",
      "web/dist",
      "--fixtures-root",
      "fixtures",
      "--schema",
      "fixtures/yang/sonic",
      "--schema",
      "fixtures/yang/real",
      "--clock-manual",
    ],
    {
      cwd: process.cwd(),
      stdio: ["ignore", "pipe", "pipe"],
    },
  );
}

test("a generated 7,100-node schema caps the crawl, loads children lazily, bounds drawing, and recovers", async ({
  page,
  isMobile,
}) => {
  test.skip(isMobile, "the draw-budget readout is the desktop graph");
  const server = startServer();
  try {
    await waitHealth(30_000);
    const compileResponse = await fetch(`${BASE}/api/schema/compile`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        modules: [{ name: "stress-large.yang", source: largeModule() }],
        features: [],
        discard_unresolved: true,
      }),
    });
    expect(compileResponse.ok).toBeTruthy();
    const compiled = (await compileResponse.json()) as {
      counts: { nodes: number };
    };
    expect(compiled.counts.nodes).toBeGreaterThan(6_000);

    await page.goto(`${BASE}/#/schema`);
    await expect(page.locator(".ws-schema h1.view-title")).toHaveText("Schema");
    await expect(page.locator(".ws-schema .tree-row").first()).toBeVisible({ timeout: 60_000 });
    await expect(page.locator(".tree-count")).toContainText("crawl capped", { timeout: 60_000 });
    await expect(page.locator(".modules-trigger")).toContainText("1 module");
    await expect(page.locator(".modules-trigger")).not.toContainText("1 modules");

    // The last container sits past the crawl cap: expanding it fetches its children.
    await page.getByRole("button", { name: "Collapse all nodes" }).click();
    await page.locator(".ws-schema .tree-row").first().click();
    await page.keyboard.press("End");
    const focused = page.locator(".ws-schema .tree-row:focus");
    await expect(focused).toHaveAttribute("aria-expanded", "false");
    const parent = (await focused.getAttribute("data-path")) ?? "";
    expect(parent).toContain("g099");
    const last = page.locator(`.ws-schema .tree-row[data-path="${parent}"]`);
    await page.keyboard.press("ArrowRight");
    await expect(last).toHaveAttribute("aria-expanded", "true");
    await expect(page.locator(`.ws-schema .tree-row[data-path="${parent}/l09900"]`)).toBeAttached({
      timeout: 30_000,
    });
    await expect(last).toBeFocused();
    await page.keyboard.press("ArrowRight");
    await expect(page.locator(".ws-schema .tree-row:focus")).toHaveAttribute(
      "data-path",
      `${parent}/l09900`,
      { timeout: 30_000 },
    );

    // Everything loaded is expanded: the layout crosses the draw budget.
    await page.getByRole("button", { name: "Expand all nodes" }).click();
    await page.locator(".schema-mode .seg-item", { hasText: "Graph" }).click();
    const surface = page.locator(".schema-canvas");
    await expect(surface).toBeVisible();
    await expect
      .poll(async () => Number(await surface.getAttribute("data-visible")), { timeout: 30_000 })
      .toBeGreaterThan(6_000);
    await page.locator(".canvas-fit").click();
    await expect
      .poll(async () => Number(await surface.getAttribute("data-drawn")), { timeout: 30_000 })
      .toBeGreaterThan(0);
    const stats = await surface.evaluate((node) => ({
      drawn: Number(node.getAttribute("data-drawn")),
      visible: Number(node.getAttribute("data-visible")),
    }));
    expect(stats.drawn).toBeLessThanOrEqual(DRAW_BUDGET);
    expect(stats.drawn).toBeLessThan(stats.visible);

    // An unknown path is an inline error, and a pasted module replaces the set.
    await page.locator(".schema-mode .seg-item", { hasText: "Spec" }).click();
    const input = page.locator("#schema-path-input");
    await input.fill("/missing:node");
    await input.press("Enter");
    const error = page.locator(".schema-error[role=alert]");
    await expect(error).toContainText("Path did not resolve");
    await error.getByRole("button", { name: "Clear path" }).click();
    await expect(error).toHaveCount(0);

    const minimal = await readFile(
      path.resolve(process.cwd(), "fixtures/yang/corpus/valid/minimal.yang"),
      "utf8",
    );
    await page.locator(".modules-trigger").click();
    await expect(page.locator("#modules-sheet")).toBeVisible();
    await page.getByRole("button", { name: "+ Paste / Upload .yang" }).click();
    const dialog = page.locator("dialog[open]");
    await dialog.getByLabel("File name (<module>[@revision].yang)").fill("minimal.yang");
    await dialog.getByLabel("YANG source").fill(minimal);
    await dialog.getByRole("button", { name: "Compile" }).click();
    await expect(page.locator("dialog[open]")).toHaveCount(0, { timeout: 30_000 });
    await expect(page.locator(".ms-summary")).toContainText("1 module ·");
    await expect(page.locator('li.ms-module[data-module="minimal"]')).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.locator("#modules-sheet")).toBeHidden();
    await expect(page.locator('.tree-row[data-path="/minimal:system"]')).toBeVisible({
      timeout: 30_000,
    });

    const schema = (await (await fetch(`${BASE}/api/schema`)).json()) as {
      modules: Array<{ name: string }>;
      node_count: number;
    };
    expect(schema.modules.some((module) => module.name === "minimal")).toBe(true);
    expect(schema.node_count).toBeLessThan(10);
  } finally {
    server.kill("SIGTERM");
    await new Promise<void>((resolve) => {
      server.once("exit", () => resolve());
      setTimeout(resolve, 2_000);
    });
  }
});
