import test from "node:test";
import assert from "node:assert/strict";
import { plotTicks } from "../src/canvas/ticks.ts";

const LABELS = ["-60s", "-50s", "-40s", "-30s", "-20s", "-10s", "now"];
const measure = (text) => text.length * 6;

function spans(ticks) {
  return ticks
    .map((tick) => {
      const width = measure(tick.label);
      return tick.align === "right" ? [tick.x - width, tick.x] : [tick.x, tick.x + width];
    })
    .sort((left, right) => left[0] - right[0]);
}

function assertNoOverlap(ticks, gap) {
  const boxes = spans(ticks);
  for (let index = 1; index < boxes.length; index += 1) {
    const previous = boxes[index - 1];
    const current = boxes[index];
    assert.ok(
      (current?.[0] ?? 0) >= (previous?.[1] ?? 0) + gap,
      `labels ${String(previous)} and ${String(current)} are ${String((current?.[0] ?? 0) - (previous?.[1] ?? 0))}px apart`,
    );
  }
}

test("seven ticks compact to non-overlapping labels at 116 px", () => {
  const ticks = plotTicks(LABELS, 0, 116, measure);
  assert.ok(ticks.length >= 2);
  assert.ok(ticks.length < LABELS.length);
  assert.ok(ticks.some((tick) => tick.label === "now"));
  assertNoOverlap(ticks, 8);
});

test("seven ticks compact without -10s colliding with now at 186 px", () => {
  const ticks = plotTicks(LABELS, 0, 186, measure);
  assert.ok(ticks.some((tick) => tick.label === "now"));
  assert.ok(!ticks.some((tick) => tick.label === "-10s"));
  assertNoOverlap(ticks, 8);
});

test("a wide rail keeps every tick", () => {
  const ticks = plotTicks(LABELS, 0, 640, measure);
  assert.equal(ticks.length, LABELS.length);
  assertNoOverlap(ticks, 8);
});
