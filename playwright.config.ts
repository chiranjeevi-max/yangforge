import { defineConfig, devices } from "@playwright/test";

// The e2e server is the production Rust binary serving web/dist on 4473.
// A single worker keeps the simulated clock and the compile generation shared
// by every spec deterministic.
export default defineConfig({
  testDir: "./tests/e2e",
  outputDir: "test-results",
  fullyParallel: false,
  workers: 1,
  timeout: 180_000,
  expect: { timeout: 20_000 },
  reporter: [["list"]],
  use: {
    baseURL: "http://127.0.0.1:4473",
    trace: "retain-on-failure",
    testIdAttribute: "data-testid",
  },
  webServer: {
    command: "bash scripts/serve-e2e.sh",
    url: "http://127.0.0.1:4473/api/health",
    timeout: 180_000,
    reuseExistingServer: false,
    stdout: "pipe",
    stderr: "pipe",
  },
  projects: [
    {
      name: "desktop",
      use: {
        ...devices["Desktop Chrome"],
        viewport: { width: 1440, height: 900 },
        deviceScaleFactor: 2,
      },
    },
    {
      name: "mobile",
      use: {
        ...devices["Desktop Chrome"],
        viewport: { width: 390, height: 844 },
        deviceScaleFactor: 2,
        isMobile: true,
        hasTouch: true,
      },
    },
  ],
});
