/**
 * Canvas text: one mono stack, a bounded measurement cache, and width-aware
 * middle ellipsis. Labels are fitted while a layout is built; the draw loop
 * reads cached strings and never builds a new one.
 */

export const MONO_STACK =
  'ui-monospace, SFMono-Regular, "SF Mono", Menlo, Consolas, "Liberation Mono", monospace';

export const MIN_CANVAS_PX = 10;

const measureCache = new Map<string, number>();
const fitCache = new Map<string, string>();
const CACHE_LIMIT = 4_096;

export function monoFont(px: number, weight = 400): string {
  return `${String(Math.max(MIN_CANVAS_PX, Math.round(px)))}px ${String(weight)} ${MONO_STACK}`;
}

export function sansFont(px: number, weight = 400): string {
  return `${String(Math.max(MIN_CANVAS_PX, Math.round(px)))}px ${String(weight)} ui-sans-serif, -apple-system, "Segoe UI", Roboto, sans-serif`;
}

function boundedSet<K, V>(map: Map<K, V>, key: K, value: V): void {
  if (map.size >= CACHE_LIMIT) {
    map.clear();
  }
  map.set(key, value);
}

export function measureText(
  ctx: CanvasRenderingContext2D,
  text: string,
  font: string,
): number {
  const key = `${font}\u0000${text}`;
  const cached = measureCache.get(key);
  if (cached !== undefined) {
    return cached;
  }
  ctx.font = font;
  const width = ctx.measureText(text).width;
  boundedSet(measureCache, key, width);
  return width;
}

export type MeasureFn = (text: string, font: string) => number;

/** Fits with a middle ellipsis so both the head and the tail survive. */
export function fitMiddleWith(
  measure: MeasureFn,
  text: string,
  maxWidth: number,
  font: string,
): string {
  if (maxWidth <= 0 || text.length === 0) {
    return "";
  }
  const key = `${font}\u0000${String(Math.round(maxWidth))}\u0000${text}`;
  const cached = fitCache.get(key);
  if (cached !== undefined) {
    return cached;
  }
  if (measure(text, font) <= maxWidth) {
    boundedSet(fitCache, key, text);
    return text;
  }
  let low = 2;
  let high = text.length - 1;
  let best = "\u2026";
  while (low <= high) {
    const keep = Math.floor((low + high) / 2);
    const head = Math.ceil(keep * 0.45);
    const tail = keep - head;
    const candidate = `${text.slice(0, head)}\u2026${text.slice(text.length - tail)}`;
    if (measure(candidate, font) <= maxWidth) {
      best = candidate;
      low = keep + 1;
    } else {
      high = keep - 1;
    }
  }
  boundedSet(fitCache, key, best);
  return best;
}

/** Fits with a middle ellipsis so both the head and the tail survive. */
export function fitMiddle(
  ctx: CanvasRenderingContext2D,
  text: string,
  maxWidth: number,
  font: string,
): string {
  return fitMiddleWith(
    (value, valueFont) => {
      ctx.font = valueFont;
      return ctx.measureText(value).width;
    },
    text,
    maxWidth,
    font,
  );
}

/** Draws a single left-aligned label with a vertical centre. */
export function drawLabel(
  ctx: CanvasRenderingContext2D,
  text: string,
  x: number,
  y: number,
  color: string,
  font: string,
  align: CanvasTextAlign = "left",
): void {
  ctx.font = font;
  ctx.fillStyle = color;
  ctx.textAlign = align;
  ctx.textBaseline = "middle";
  ctx.fillText(text, x, y);
}

/** Hairline helper: half-pixel coordinates, one device-independent pixel. */
export function hairline(
  ctx: CanvasRenderingContext2D,
  x1: number,
  y1: number,
  x2: number,
  y2: number,
  color: string,
): void {
  ctx.strokeStyle = color;
  ctx.lineWidth = 1;
  ctx.beginPath();
  ctx.moveTo(Math.round(x1) + 0.5, Math.round(y1) + 0.5);
  ctx.lineTo(Math.round(x2) + 0.5, Math.round(y2) + 0.5);
  ctx.stroke();
}
