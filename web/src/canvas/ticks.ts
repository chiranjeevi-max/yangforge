/**
 * Axis tick placement for the stream rail. The last label is anchored to the
 * right edge (its text ends at the playhead); the rest are left-anchored and
 * thinned so no two labels touch. A label that would run into the last one is
 * dropped rather than drawn over it.
 */

export interface AxisTick {
  index: number;
  label: string;
  x: number;
  align: "left" | "right";
}

export type TickMeasure = (label: string) => number;

export function plotTicks(
  labels: readonly string[],
  left: number,
  right: number,
  measure: TickMeasure,
  minGap = 10,
): AxisTick[] {
  if (labels.length === 0 || right <= left) {
    return [];
  }
  const lastIndex = labels.length - 1;
  const lastLabel = labels[lastIndex] ?? "";
  const lastWidth = measure(lastLabel);
  const lastLeft = right - lastWidth;
  const step = (right - left) / Math.max(1, lastIndex);
  let widest = 0;
  for (let index = 0; index < lastIndex; index += 1) {
    widest = Math.max(widest, measure(labels[index] ?? ""));
  }
  let stride = 1;
  while (step * stride < widest + minGap) {
    stride += 1;
  }
  const ticks: AxisTick[] = [];
  for (let index = 0; index < lastIndex; index += stride) {
    const label = labels[index] ?? "";
    const x = left + step * index;
    if (x + measure(label) + minGap <= lastLeft) {
      ticks.push({ index, label, x, align: "left" });
    }
  }
  ticks.push({ index: lastIndex, label: lastLabel, x: right, align: "right" });
  return ticks;
}
