import { expect, test } from "@playwright/test";
import { spawn, type ChildProcess } from "node:child_process";
import path from "node:path";
import { largeModule } from "./helpers";

const PORT = 4474;
const BASE = `http://127.0.0.1:${String(PORT)}`;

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

test("a generated 7,100-node schema proves the crawl cap, the 4,000-node draw budget, and error recovery", async ({
  page,
  isMobile,
}) => {
  test.skip(isMobile, "the draw-budget readout is the desktop canvas");
  const server = startServer();
  try {
    await waitHealth(30_000);
    const compileResponse = await fetch(`${BASE}/api/schema/compile`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        modules: [{ name: "stress-large.yang", source: largeModule() }],
        features: [],
      }),
    });
    expect(compileResponse.ok).toBeTruthy();
    const compiled = (await compileResponse.json()) as {
      counts: { nodes: number };
    };
    expect(compiled.counts.nodes).toBeGreaterThan(6_000);

    await page.goto(`${BASE}/`);
    await expect(page.locator(".view-title:visible")).toHaveText("schema");
    await expect(page.locator(".schema-view .tree-row").first()).toBeVisible({
      timeout: 60_000,
    });
    await expect(page.locator(".capped-badge")).toBeVisible({ timeout: 60_000 });
    await expect(page.locator(".schema-view .view-sub")).toContainText("1 module \u00b7");
    await expect(page.locator(".schema-view .view-sub")).not.toContainText("1 modules");

    await page.getByRole("button", { name: "expand", exact: true }).click();
    // At 1:1 the labels LOD is active and the layout is still 6,400 nodes;
    // the painter marks the frame as sampled because the layout crosses the
    // 4,000-node budget, while the viewport still bounds the drawn count.
    await page.getByRole("button", { name: "1:1", exact: true }).click();
    const lod = page.locator(".canvas-hud .hud-item").nth(1);
    await expect
      .poll(
        async () => {
          const value = await lod.innerText();
          return /sampled (\d+) of (\d+)/.exec(value.replaceAll(",", ""))?.[2] ?? "0";
        },
        { timeout: 30_000 },
      )
      .not.toBe("0");
    const text = (await lod.innerText()).replaceAll(",", "");
    const match = /sampled (\d+) of (\d+)/.exec(text);
    expect(match).not.toBeNull();
    const drawn = Number.parseInt(match?.[1] ?? "0", 10);
    const visible = Number.parseInt(match?.[2] ?? "0", 10);
    expect(drawn).toBeGreaterThan(0);
    expect(drawn).toBeLessThanOrEqual(4_000);
    expect(drawn).toBeLessThan(visible);
    expect(visible).toBeGreaterThan(6_000);

    await page.locator(".path-input").fill("/missing:node");
    await page.locator(".path-input").press("Enter");
    await expect(page.locator(".empty-panel", { hasText: "path did not resolve" })).toBeVisible();
    await page.getByRole("button", { name: "load minimal.yang" }).click();
    await expect(
      page.locator('.tree-row[data-path="/minimal:system"]'),
    ).toBeVisible({ timeout: 30_000 });
    await expect(page.locator(".schema-view .view-sub")).toContainText("1 module \u00b7");
    await expect(page.locator(".schema-view .view-sub")).not.toContainText("1 modules");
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
