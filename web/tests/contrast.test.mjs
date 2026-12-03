import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { CANVAS_TOKENS } from "../src/canvas/palette.ts";

const css = readFileSync(new URL("../src/styles/tokens.css", import.meta.url), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");

/** Collects `--name: #hex;` declarations from the block opened by `selector`. */
function theme(selector) {
  const start = css.indexOf(`${selector} {`);
  assert.ok(start >= 0, `tokens.css declares ${selector}`);
  const body = css.slice(start, css.indexOf("}", start));
  const vars = new Map();
  for (const match of body.matchAll(/(--[\w-]+):\s*(#[0-9a-fA-F]{6})\s*;/g)) {
    vars.set(match[1], match[2]);
  }
  return vars;
}

function channel(value) {
  const scaled = value / 255;
  return scaled <= 0.04045 ? scaled / 12.92 : ((scaled + 0.055) / 1.055) ** 2.4;
}

function luminance(hex) {
  const value = Number.parseInt(hex.slice(1), 16);
  return 0.2126 * channel((value >> 16) & 0xff) + 0.7152 * channel((value >> 8) & 0xff) + 0.0722 * channel(value & 0xff);
}

function ratio(a, b) {
  const hi = Math.max(luminance(a), luminance(b));
  const lo = Math.min(luminance(a), luminance(b));
  return (hi + 0.05) / (lo + 0.05);
}

const THEMES = { light: theme(':root[data-theme="light"]'), dark: theme(':root[data-theme="dark"]') };

for (const [name, vars] of Object.entries(THEMES)) {
  const get = (token) => {
    const value = vars.get(token);
    assert.ok(value !== undefined, `${name} defines ${token}`);
    return value;
  };

  test(`${name}: every canvas token is defined`, () => {
    for (const token of Object.values(CANVAS_TOKENS)) {
      get(token);
    }
  });

  test(`${name}: text and status tones clear 4.5:1 on the page and the subtle pane`, () => {
    for (const fg of ["--ink", "--ink-2", "--ink-3", "--critical", "--warn", "--ok", "--unverifiable"]) {
      for (const bg of ["--bg", "--bg-subtle"]) {
        assert.ok(ratio(get(fg), get(bg)) >= 4.5, `${fg} on ${bg}: ${ratio(get(fg), get(bg)).toFixed(2)}`);
      }
    }
    assert.ok(ratio(get("--action-ink"), get("--action-bg")) >= 4.5);
  });

  test(`${name}: a selected row is distinct from the page and keeps its metadata readable`, () => {
    assert.notEqual(get("--bg-selected").toLowerCase(), get("--bg").toLowerCase());
    for (const fg of ["--ink", "--ink-2", "--ink-3"]) {
      assert.ok(ratio(get(fg), get("--bg-selected")) >= 4.5, `${fg} on --bg-selected`);
    }
  });

  test(`${name}: canvas strokes and event marks clear 3:1, the hairline stays quiet`, () => {
    for (const fg of ["--canvas-structure", "--canvas-sync", "--canvas-update", "--canvas-delete", "--canvas-edge-active"]) {
      for (const bg of ["--canvas-bg", "--canvas-node"]) {
        assert.ok(ratio(get(fg), get(bg)) >= 3, `${fg} on ${bg}`);
      }
    }
    assert.ok(ratio(get("--canvas-line"), get("--canvas-bg")) < 1.5);
  });
}
