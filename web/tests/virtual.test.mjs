import test from "node:test";
import assert from "node:assert/strict";
import { rowWindow } from "../src/util/virtual.ts";

test("a row window pads the visible range and clamps at both ends", () => {
  assert.deepEqual(rowWindow(0, 280, 28, 100, 2), { start: 0, end: 12 });
  assert.deepEqual(rowWindow(280, 280, 28, 100, 2), { start: 8, end: 22 });
  assert.deepEqual(rowWindow(2_800, 280, 28, 100, 2), { start: 98, end: 100 });
});

test("a taller viewport never requests rows past the total", () => {
  assert.deepEqual(rowWindow(0, 10_000, 28, 7, 2), { start: 0, end: 7 });
});
