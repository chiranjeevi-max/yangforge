import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";
import { expectNoSeriousA11y, gotoBoot, waitSchemaReady } from "./helpers";

test("VF-01: required schema states stay visible below 600", async ({ page, isMobile }) => {
  test.skip(!isMobile, "narrow widths are the mobile project");

  let delayed = false;
  await page.route("**/api/schema/tree**", async (route) => {
    if (!delayed) {
      delayed = true;
      await new Promise((resolve) => setTimeout(resolve, 2_500));
    }
    await route.continue();
  });
  await page.goto("/");
  await expect(page.locator(".canvas-overlay .loading-panel")).toBeVisible();
  await expect(page.locator(".canvas-overlay")).toContainText("crawling compiled schema");
  await expect(page.locator(".schema-canvas-wrap")).toBeHidden();
  await waitSchemaReady(page);

  await page.getByLabel("filter by node kind").selectOption("anyxml");
  const empty = page.locator(".canvas-overlay .empty-panel");
  await expect(empty).toBeVisible();
  await expect(empty).toContainText("no nodes match this filter");
  const clear = page.getByRole("button", { name: "clear filters" });
  await expect(clear).toBeVisible();
  await clear.click();
  await expect(page.locator(".canvas-overlay")).toBeHidden();

  await page.unroute("**/api/schema/tree**");
  await page.route("**/api/schema/tree**", async (route) => {
    await route.fulfill({
      status: 500,
      contentType: "application/json",
      body: JSON.stringify({
        error: {
          code: "INTERNAL",
          message: "forced tree failure",
          details: {},
          request_id: "r-test",
        },
      }),
    });
  });
  await page.setViewportSize({ width: 320, height: 700 });
  await page.goto("/");
  const failed = page.locator(".canvas-overlay .empty-panel");
  await expect(failed).toBeVisible();
  await expect(failed).toContainText("schema tree failed");
  await expect(page.getByRole("button", { name: "retry crawl" })).toBeVisible();
  await expect(page.getByRole("button", { name: "load minimal.yang" })).toBeVisible();
});

test("VF-02: selection reveals the details sheet with its actions", async ({
  page,
  isMobile,
}) => {
  test.skip(!isMobile, "the sheet only exists below 1024");

  await page.goto("/#/validate");
  await expect(page.locator(".validate-view .finding-row").first()).toBeVisible();
  await page.locator(".validate-view .finding-row").first().click();
  const inspector = page.locator(".inspector");
  await expect(inspector).toHaveClass(/open/);
  await inspector.evaluate(async (sheet) => {
    await Promise.all(sheet.getAnimations().map((animation) => animation.finished));
  });
  const box = await inspector.boundingBox();
  expect(box).not.toBeNull();
  expect(box?.width ?? 0).toBeGreaterThan(370);
  expect(box?.y ?? 0).toBeGreaterThan(300);
  expect(box?.y ?? 0).toBeLessThan(385);
  expect((box?.y ?? 0) + (box?.height ?? 0)).toBeLessThanOrEqual(820);
  await expect(page.locator(".inspector-sheet-head")).toBeVisible();
  await expect(page.locator(".inspector-sheet-head")).toContainText("details");
  await expect(page.locator(".inspector .inspector-path-text").first()).toBeVisible();

  await page.goto("/#/schema");
  await expect(page.locator(".schema-view .tree-row").first()).toBeVisible();
  await page.locator(".path-input").fill("/missing:node");
  await page.locator(".path-input").press("Enter");
  await expect(inspector).toHaveClass(/open/);
  await expect(
    page.locator(".inspector .empty-panel", { hasText: "path did not resolve" }),
  ).toBeVisible();
  await expect(
    page.locator(".inspector").getByRole("button", { name: "load minimal.yang" }),
  ).toBeVisible();
});

test("VF-03: closed panels leave the tab order and open panels trap focus", async ({
  page,
  isMobile,
}) => {
  test.skip(!isMobile, "the closed rail and sheet only exist at narrow widths");
  await page.goto("/#/schema");
  await expect(page.locator(".schema-view .tree-row").first()).toBeVisible();

  const rail = page.locator(".rail");
  const inspector = page.locator(".inspector");
  await expect(rail).toHaveAttribute("inert", "");
  await expect(inspector).toHaveAttribute("inert", "");
  await page.evaluate(() => {
    if (document.activeElement instanceof HTMLElement) {
      document.activeElement.blur();
    }
  });
  for (let step = 0; step < 30; step += 1) {
    await page.keyboard.press("Tab");
    const stop = await page.evaluate(() => {
      const active = document.activeElement;
      if (!(active instanceof HTMLElement)) {
        return null;
      }
      return {
        inRail: document.querySelector(".rail")?.contains(active) ?? false,
        inInspector: document.querySelector(".inspector")?.contains(active) ?? false,
        position: active.getBoundingClientRect().x,
      };
    });
    expect(stop?.inRail, `tab stop ${String(step)} reached the closed rail`).toBe(false);
    expect(stop?.inInspector, `tab stop ${String(step)} reached the closed sheet`).toBe(false);
    expect(stop?.position ?? 0, `tab stop ${String(step)} is off-screen`).toBeGreaterThanOrEqual(0);
  }

  await page.locator(".rail-toggle-left").click();
  await expect(rail).not.toHaveAttribute("inert");
  await expect(page.locator(".topbar")).toHaveAttribute("inert", "");
  for (let step = 0; step < 7; step += 1) {
    await page.keyboard.press("Tab");
    expect(
      await page.evaluate(() => {
        const active = document.activeElement;
        return active instanceof HTMLElement && (document.querySelector(".rail")?.contains(active) ?? false);
      }),
      `rail tab stop ${String(step)} escaped the drawer`,
    ).toBe(true);
  }
  await page.keyboard.press("Escape");
  await expect(rail).toHaveAttribute("inert", "");
  await expect(page.locator(".rail-toggle-left")).toBeFocused();
  await expect(page.locator(".topbar")).not.toHaveAttribute("inert");

  await page.goto("/#/validate");
  await expect(page.locator(".validate-view .finding-row").first()).toBeVisible();
  const row = page.locator(".validate-view .finding-row").first();
  await row.click();
  await expect(inspector).toHaveAttribute("aria-modal", "true");
  await expect(page.locator(".topbar")).toHaveAttribute("inert", "");
  for (let step = 0; step < 7; step += 1) {
    await page.keyboard.press("Tab");
    expect(
      await page.evaluate(() => {
        const active = document.activeElement;
        return active instanceof HTMLElement && (document.querySelector(".inspector")?.contains(active) ?? false);
      }),
      `sheet tab stop ${String(step)} escaped the dialog`,
    ).toBe(true);
  }
  await page.keyboard.press("Escape");
  await expect(row).toBeFocused();
  await expect(page.locator(".topbar")).not.toHaveAttribute("inert");
});

test("VF-03: the closed inspector is inert at 1024 as well", async ({
  page,
  isMobile,
}) => {
  test.skip(isMobile, "desktop project with a tablet viewport");
  await page.setViewportSize({ width: 1_024, height: 800 });
  await page.goto("/#/schema");
  await expect(page.locator(".schema-view .tree-row").first()).toBeVisible();
  await expect(page.locator(".inspector")).toHaveAttribute("inert", "");
  await page.evaluate(() => {
    if (document.activeElement instanceof HTMLElement) {
      document.activeElement.blur();
    }
  });
  for (let step = 0; step < 60; step += 1) {
    await page.keyboard.press("Tab");
    expect(
      await page.evaluate(() => {
        const active = document.activeElement;
        return active instanceof HTMLElement && (document.querySelector(".inspector")?.contains(active) ?? false);
      }),
      `tab stop ${String(step)} reached the closed inspector`,
    ).toBe(false);
  }
});

test("VF-03: a scroll slice keeps the focused tree row", async ({ page, isMobile }) => {
  await page.goto("/#/schema");
  await expect(page.locator(".schema-view .tree-row").first()).toBeVisible();
  const firstRow = page.locator(".schema-view .tree-row").first();
  await firstRow.focus();
  if (isMobile) {
    await page.keyboard.press("*");
  } else {
    await page.getByRole("button", { name: "expand", exact: true }).click();
  }
  if (await page.locator(".outline-toggle").isVisible()) {
    await page.locator(".outline-toggle").click();
  }
  await expect(page.locator(".schema-outline")).toBeVisible();
  const row = page.locator(".schema-view .tree-row").nth(5);
  await row.focus();
  const index = await row.getAttribute("data-index");
  expect(index).not.toBeNull();
  await page.evaluate(() => {
    const mirror = document.querySelector(".tree-mirror");
    if (mirror !== null) {
      mirror.scrollTop += 22;
      mirror.dispatchEvent(new Event("scroll"));
    }
  });
  await page.waitForTimeout(150);
  const focused = await page.evaluate(() => {
    const active = document.activeElement;
    return active instanceof HTMLElement ? active.dataset["index"] ?? null : null;
  });
  expect(focused).toBe(index);
});

test("VF-04: wide tables scroll from the keyboard and pin their key column", async ({
  page,
  isMobile,
}) => {
  test.skip(!isMobile, "the narrow table overflow is a mobile case");
  await page.goto("/#/validate");
  await expect(page.locator(".validate-view .finding-row").first()).toBeVisible();

  const wrapper = page.locator(".findings-table-scroll");
  await expect(wrapper).toHaveAttribute("tabindex", "0");
  await page.waitForTimeout(250);
  const initial = await page.evaluate(() => {
    const node = document.querySelector(".findings-table-scroll");
    const cell = node?.querySelector(".finding-row td:nth-child(3)");
    return {
      position: cell === null || cell === undefined ? "" : getComputedStyle(cell).position,
      overflowing: node !== null && node.scrollWidth > node.clientWidth,
      left: node?.scrollLeft ?? 0,
      top: node?.scrollTop ?? 0,
    };
  });
  expect(initial.position).toBe("sticky");
  expect(initial.overflowing).toBe(true);

  await wrapper.focus();
  for (let step = 0; step < 6; step += 1) {
    await page.keyboard.press("ArrowRight");
  }
  const after = await page.evaluate(() => {
    const node = document.querySelector(".findings-table-scroll");
    const cell = node?.querySelector(".finding-row td:nth-child(3)");
    if (node === null || node === undefined || cell === null || cell === undefined) {
      return null;
    }
    return {
      left: node.scrollLeft,
      pinned: cell.getBoundingClientRect().x - node.getBoundingClientRect().x,
    };
  });
  expect(after).not.toBeNull();
  expect(after?.left ?? 0).toBeGreaterThan(initial.left);
  expect(Math.abs(after?.pinned ?? -1)).toBeLessThanOrEqual(1);

  await page.keyboard.press("PageDown");
  const scrolledTop = await page.evaluate(
    () => document.querySelector(".findings-table-scroll")?.scrollTop ?? 0,
  );
  expect(scrolledTop).toBeGreaterThan(initial.top);
});

test("VF-05: the stream button keeps its visible text in its accessible name", async ({
  page,
}) => {
  await page.goto("/#/telemetry");
  await page.locator("#telemetry-path").fill(
    "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu",
  );
  await page.getByRole("button", { name: "start stream" }).click();
  await expect(page.locator(".stream-badge-box .badge").first()).toHaveText("open", {
    timeout: 25_000,
  });

  const start = page.locator(".telemetry-start .btn-primary");
  await expect(start).toContainText("start stream");
  const name = await start.evaluate((node) => node.getAttribute("aria-label"));
  const visible = (await start.innerText()).trim().toLowerCase();
  if (name !== null) {
    expect(name.toLowerCase()).toContain(visible);
  }
  await expectNoSeriousA11y(page, "telemetry stream open");
  await page.getByRole("button", { name: "stop" }).click();
});

test("VF-06: the selected completion detail clears AA on its tinted surface", async ({
  page,
}) => {
  await page.goto("/#/telemetry");
  await page.waitForFunction(() => document.querySelector(".rail-stat-value.tree-ready") !== null);
  await page.locator("#telemetry-path").fill("sonic-port:/sonic-port/PORT/");
  const first = page.locator("#telemetry-combo-list .combo-option").first();
  await expect(first).toBeVisible();
  await expect(first).toHaveAttribute("aria-selected", "true");

  const ratio = await page.evaluate(() => {
    const option = document.querySelector('.combo-option[aria-selected="true"]');
    const detail = option?.querySelector(".combo-detail");
    const list = option?.closest(".combo-list");
    if (option === null || detail === null || list === null) {
      return 0;
    }
    const parse = (value: string): number[] => {
      const match = /rgba?\(([^)]+)\)/.exec(value);
      if (match === null) {
        return [0, 0, 0, 0];
      }
      const parts = (match[1] ?? "").split(",").map((part) => Number.parseFloat(part.trim()));
      return [parts[0] ?? 0, parts[1] ?? 0, parts[2] ?? 0, parts[3] ?? 1];
    };
    const base = parse(getComputedStyle(list).backgroundColor);
    const tint = parse(getComputedStyle(option).backgroundColor);
    const alpha = tint[3] ?? 1;
    const background = [0, 1, 2].map(
      (index) => (tint[index] ?? 0) * alpha + (base[index] ?? 0) * (1 - alpha),
    );
    const foreground = parse(getComputedStyle(detail).color);
    const luminance = (rgb: number[]): number => {
      const channel = (value: number): number => {
        const scaled = value / 255;
        return scaled <= 0.04045 ? scaled / 12.92 : ((scaled + 0.055) / 1.055) ** 2.4;
      };
      return 0.2126 * channel(rgb[0] ?? 0) + 0.7152 * channel(rgb[1] ?? 0) + 0.0722 * channel(rgb[2] ?? 0);
    };
    const light = Math.max(luminance(foreground), luminance(background));
    const dark = Math.min(luminance(foreground), luminance(background));
    return (light + 0.05) / (dark + 0.05);
  });
  expect(ratio).toBeGreaterThanOrEqual(4.5);
  await expectNoSeriousA11y(page, "autocomplete selected");
  await page.keyboard.press("Escape");
});

test("VF-07: the rail compacts its ticks when the plot narrows", async ({
  page,
  isMobile,
}) => {
  test.skip(isMobile, "the desktop project can host the 320 px viewport");
  await page.setViewportSize({ width: 320, height: 700 });
  await page.goto("/#/telemetry");
  await page.locator(".stream-canvas").waitFor();
  await expect(page.locator(".stream-canvas")).toHaveAttribute("data-axis", /now/);
  const axis = (await page.locator(".stream-canvas").getAttribute("data-axis")) ?? "";
  const labels = axis.split(" ").filter((label) => label.length > 0);
  expect(labels).toContain("now");
  expect(labels).not.toContain("-10s");
  expect(labels.length).toBeLessThan(7);
});

test("VF-10: a module revision stays on one line at 320", async ({ page, isMobile }) => {
  test.skip(isMobile, "the desktop project can host the 320 px viewport");
  await page.setViewportSize({ width: 320, height: 700 });
  await page.goto("/#/modules");
  await expect(page.locator(".module-row").first()).toBeVisible();
  await page.waitForTimeout(250);
  const revision = await page.evaluate(() => {
    const row = document.querySelector('.module-row[data-module="ietf-yang-types"]');
    const cell = row?.children[1] ?? null;
    return {
      text: cell?.textContent ?? "",
      whiteSpace: cell === null ? "" : getComputedStyle(cell).whiteSpace,
      rowHeight: row === null ? 0 : row.getBoundingClientRect().height,
    };
  });
  expect(revision.text).toBe("2013-07-15");
  expect(revision.whiteSpace).toBe("nowrap");
  expect(revision.rowHeight).toBeLessThanOrEqual(30);
});

test("VF-11: a long finding id keeps its discriminating tail", async ({
  page,
  isMobile,
}) => {
  test.skip(!isMobile, "the sheet is the narrow inspector");
  await page.goto("/#/validate");
  const row = page.locator('.finding-row[data-finding="F-ref_ambiguous-f08c9336"]');
  await expect(row).toBeVisible();
  await row.click();
  await expect(page.locator(".inspector")).toHaveClass(/open/);
  const id = page.locator(".inspector-id");
  await expect(id).toHaveAttribute("title", "F-ref_ambiguous-f08c9336");
  const shown = await id.evaluate((node) => {
    const visible = node.querySelector('[aria-hidden="true"]');
    return {
      text: visible?.textContent ?? "",
      overflow: node.scrollWidth > node.clientWidth + 1,
    };
  });
  expect(shown.text).toContain("\u2026");
  expect(shown.text.endsWith("f08c9336")).toBe(true);
  expect(shown.overflow).toBe(false);
});

test("VF-12: a route change moves focus to the view heading and announces it", async ({
  page,
  isMobile,
}) => {
  await page.goto("/#/schema");
  await expect(page.locator(".schema-view .tree-row").first()).toBeVisible();

  await page.keyboard.press("ControlOrMeta+k");
  await page.locator("#palette-input").fill("go to modules");
  await expect(page.locator(".palette-option").first()).toContainText("go to modules");
  await page.keyboard.press("Enter");
  await expect(page.locator(".view-title:visible")).toHaveText("modules");
  await expect(page.locator(".view-title:visible")).toBeFocused();
  await expect(page.locator("#live-polite")).toHaveText("modules view");

  if (isMobile) {
    await page.locator(".rail-toggle-left").click();
  }
  await page.locator('.view-link[data-view="validate"]').click();
  const heading = page.locator(".view-title:visible");
  await expect(heading).toHaveText("validate");
  await expect(heading).toBeFocused();
  await expect(heading).toHaveAttribute("data-programmatic-focus", "");
  expect(await heading.evaluate((node) => getComputedStyle(node).outlineStyle)).toBe("none");
});

test("VF-13: the visible tooltip sits inside the topbar landmark", async ({ page }) => {
  await gotoBoot(page);
  await page.locator(".palette-button").focus();
  const tooltip = page.locator(".tooltip");
  await expect(tooltip).toBeVisible();
  expect(await tooltip.evaluate((node) => node.closest("header.topbar") !== null)).toBe(true);
  const results = await new AxeBuilder({ page }).withTags([
    "wcag2a",
    "wcag2aa",
    "wcag21a",
    "wcag21aa",
    "best-practice",
  ]).analyze();
  expect(results.violations.map((violation) => violation.id)).not.toContain("region");
});

test("VF-14: metadata numerals render in tabular mono", async ({ page, isMobile }) => {
  test.skip(isMobile, "the subtitle is hidden at 390");
  await page.setViewportSize({ width: 1_440, height: 900 });
  await page.goto("/#/validate");
  await expect(page.locator(".validate-view .table-foot-cell").first()).toBeVisible();
  const styles = await page.evaluate(() => {
    const read = (selector: string): { family: string; numeric: string } => {
      const node = document.querySelector(selector);
      if (node === null) {
        return { family: "", numeric: "" };
      }
      const style = getComputedStyle(node);
      return { family: style.fontFamily, numeric: style.fontVariantNumeric };
    };
    return {
      subtitle: read(".schema-view .view-sub"),
      coverage: read(".validate-view .coverage-note"),
      foot: read(".validate-view .table-foot-cell"),
    };
  });
  for (const sample of [styles.subtitle, styles.coverage, styles.foot]) {
    expect(sample.family).toContain("mono");
    expect(sample.numeric).toBe("tabular-nums");
  }
});


