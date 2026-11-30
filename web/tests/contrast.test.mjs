import test from "node:test";
import assert from "node:assert/strict";
import { CANVAS_LINE, CANVAS_STRUCTURE } from "../src/canvas/schema-tree.ts";

function channel(value) {
  const scaled = value / 255;
  return scaled <= 0.04045 ? scaled / 12.92 : ((scaled + 0.055) / 1.055) ** 2.4;
}

function luminance(hex) {
  const value = Number.parseInt(hex.slice(1), 16);
  const red = (value >> 16) & 0xff;
  const green = (value >> 8) & 0xff;
  const blue = value & 0xff;
  return 0.2126 * channel(red) + 0.7152 * channel(green) + 0.0722 * channel(blue);
}

function ratio(foreground, background) {
  const light = Math.max(luminance(foreground), luminance(background));
  const dark = Math.min(luminance(foreground), luminance(background));
  return (light + 0.05) / (dark + 0.05);
}

test("the boxes-LOD strokes clear 3:1 on the canvas and the node fill", () => {
  assert.ok(ratio(CANVAS_STRUCTURE, "#0a0c0e") >= 3);
  assert.ok(ratio(CANVAS_STRUCTURE, "#101418") >= 3);
});

test("the decorative hairline stays quiet on the canvas", () => {
  assert.ok(ratio(CANVAS_LINE, "#0a0c0e") < 1.5);
});
