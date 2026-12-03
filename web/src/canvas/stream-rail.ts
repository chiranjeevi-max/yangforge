/**
 * The gNMI stream rail: one lane per subscribed path over a 60 s window that
 * ends at the simulated "now". Sync is a hollow square, update an amber fill,
 * delete a red fill; the selected event gets a frame. Hit positions are kept
 * in preallocated typed arrays, so the draw loop allocates nothing and a click
 * picks the nearest drawn event.
 */

import type { StreamEvent } from "../api/types";
import { onThemeChange } from "../app/theme.ts";
import { EVENT_RING } from "../store/store.ts";
import { createCanvasHost } from "./dpr.ts";
import { readCanvasPalette } from "./palette.ts";
import { fitMiddleWith, monoFont, sansFont, type MeasureFn } from "./text.ts";

const WINDOW_NS = 60_000_000_000;
const TICKS: readonly string[] = ["-60s", "-45s", "-30s", "-15s", "now"];
const HEAD = 28;
const LABEL_MAX = 192;
const PAD = 16;
const PICK_RADIUS = 12;
const FONT_MONO = monoFont(11);
const FONT_LABEL = sansFont(11, 500);
const RAIL_TITLE = "STREAM RAIL";
const NO_EVENTS: readonly StreamEvent[] = [];

export interface StreamRail {
  element: HTMLElement;
  update(
    lanes: readonly string[],
    events: readonly StreamEvent[],
    nowNs: number,
    selected: number | null,
    emptyText: string,
  ): void;
  refresh(): void;
  dispose(): void;
}

/** `…/PORT_LIST[name=Ethernet0]/mtu` → `Ethernet0/mtu`. */
export function laneLabel(path: string): string {
  const parts = path.split("/").slice(-2);
  return parts.map((part) => part.replace(/^[^[]*\[[^=\]]*=([^\]]*)\].*$/, "$1")).join("/");
}

const SLASH = 47;
const BRACKET = 91;

/**
 * The lane an event path draws on: the exact subscription, else the longest
 * subscribed container path that the event path continues with `/` or `[`.
 * Returns -1 when no lane covers the path.
 */
export function laneOf(lanes: readonly string[], path: string): number {
  let best = -1;
  let bestLength = -1;
  for (let i = 0; i < lanes.length; i += 1) {
    const lane = lanes[i] ?? "";
    if (lane === path) {
      return i;
    }
    if (lane.length > bestLength && path.length > lane.length && path.startsWith(lane)) {
      const next = path.charCodeAt(lane.length);
      if (next === SLASH || next === BRACKET) {
        best = i;
        bestLength = lane.length;
      }
    }
  }
  return best;
}

export function createStreamRail(onPick: (seq: number) => void): StreamRail {
  const host = createCanvasHost({
    className: "gnmi-rail",
    label: "Stream rail",
    keys: "left and right arrows step through events; the event log lists every value",
  });
  let palette = readCanvasPalette();
  const stopTheme = onThemeChange(() => {
    palette = readCanvasPalette();
    host.requestDraw();
  });

  let lanes: readonly string[] = [];
  let labels: string[] = [];
  let labelWidth = -1;
  let events: readonly StreamEvent[] = NO_EVENTS;
  let nowNs = 0;
  let selected: number | null = null;
  let emptyText = "";

  const hitX = new Float32Array(EVENT_RING);
  const hitY = new Float32Array(EVENT_RING);
  const hitSeq = new Float64Array(EVENT_RING);
  let hitCount = 0;

  const measure: MeasureFn = (text, font) => {
    host.ctx.font = font;
    return host.ctx.measureText(text).width;
  };

  const fitLabels = (): void => {
    labels = lanes.map((path) => fitMiddleWith(measure, laneLabel(path), labelWidth - PAD - 8, FONT_MONO));
  };

  host.onDraw(({ ctx, width, height }) => {
    const p = palette;
    const nextLabelWidth = Math.min(LABEL_MAX, Math.max(88, Math.round(width * 0.3)));
    if (nextLabelWidth !== labelWidth) {
      labelWidth = nextLabelWidth;
      fitLabels();
    }
    const left = labelWidth + 12;
    const right = width - PAD;
    const plotW = Math.max(1, right - left);
    const laneCount = Math.max(1, lanes.length);
    const laneH = (height - HEAD) / laneCount;

    ctx.fillStyle = p.bg;
    ctx.fillRect(0, 0, width, height);

    // Hairlines: head rule, label column rule, tick gridlines, lane rules.
    ctx.strokeStyle = p.line;
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.moveTo(0, HEAD - 0.5);
    ctx.lineTo(width, HEAD - 0.5);
    ctx.moveTo(labelWidth + 0.5, 0);
    ctx.lineTo(labelWidth + 0.5, height);
    for (let i = 0; i < TICKS.length - 1; i += 1) {
      const x = Math.round(left + (plotW * i) / (TICKS.length - 1)) + 0.5;
      ctx.moveTo(x, HEAD);
      ctx.lineTo(x, height);
    }
    for (let lane = 1; lane < lanes.length; lane += 1) {
      const y = Math.round(HEAD + lane * laneH) - 0.5;
      ctx.moveTo(0, y);
      ctx.lineTo(width, y);
    }
    ctx.stroke();

    ctx.textBaseline = "middle";
    ctx.font = FONT_LABEL;
    ctx.textAlign = "left";
    ctx.fillStyle = p.ink3;
    ctx.fillText(RAIL_TITLE, PAD, HEAD / 2);
    ctx.font = FONT_MONO;
    for (let i = 0; i < TICKS.length; i += 1) {
      const x = left + (plotW * i) / (TICKS.length - 1);
      ctx.textAlign = i === 0 ? "left" : i === TICKS.length - 1 ? "right" : "center";
      ctx.fillStyle = i === TICKS.length - 1 ? p.ink : p.ink3;
      ctx.fillText(TICKS[i] ?? "", x, HEAD / 2);
    }

    ctx.textAlign = "left";
    ctx.fillStyle = p.ink2;
    if (laneH >= 12) {
      for (let lane = 0; lane < lanes.length; lane += 1) {
        ctx.fillText(labels[lane] ?? "", PAD, HEAD + lane * laneH + laneH / 2, labelWidth - PAD - 8);
      }
    }

    hitCount = 0;
    let selX = -1;
    let selY = -1;
    const size = Math.max(4, Math.min(10, Math.floor(laneH * 0.4)));
    const half = size / 2;
    const start = nowNs - WINDOW_NS;
    for (let i = 0; i < events.length && hitCount < EVENT_RING; i += 1) {
      const event = events[i];
      if (event === undefined || event.ts_ns < start || event.ts_ns > nowNs) {
        continue;
      }
      const lane = laneOf(lanes, event.path);
      if (lane < 0) {
        continue;
      }
      const x = Math.round(left + ((event.ts_ns - start) / WINDOW_NS) * plotW);
      const y = Math.round(HEAD + lane * laneH + laneH / 2);
      if (event.op === "sync") {
        ctx.strokeStyle = p.sync;
        ctx.strokeRect(x - half + 0.5, y - half + 0.5, size - 1, size - 1);
      } else {
        ctx.fillStyle = event.op === "delete" ? p.delete : p.update;
        ctx.fillRect(x - half, y - half, size, size);
      }
      hitX[hitCount] = x;
      hitY[hitCount] = y;
      hitSeq[hitCount] = event.seq;
      hitCount += 1;
      if (event.seq === selected) {
        selX = x;
        selY = y;
      }
    }
    if (selX >= 0) {
      ctx.strokeStyle = p.selected;
      ctx.lineWidth = 2;
      ctx.strokeRect(selX - half - 3, selY - half - 3, size + 6, size + 6);
      ctx.lineWidth = 1;
    }

    ctx.strokeStyle = p.ink;
    ctx.beginPath();
    ctx.moveTo(Math.round(right) + 0.5, HEAD);
    ctx.lineTo(Math.round(right) + 0.5, height);
    ctx.stroke();

    if (hitCount === 0 && emptyText.length > 0) {
      ctx.fillStyle = p.ink3;
      ctx.textAlign = "left";
      ctx.fillText(emptyText, left + 8, HEAD + (height - HEAD) / 2, plotW - 16);
    }
  });

  host.root.addEventListener("pointerdown", (event) => {
    const rect = host.root.getBoundingClientRect();
    const px = event.clientX - rect.left;
    const py = event.clientY - rect.top;
    let best = -1;
    let bestDist = PICK_RADIUS * PICK_RADIUS;
    for (let i = 0; i < hitCount; i += 1) {
      const dx = (hitX[i] ?? 0) - px;
      const dy = (hitY[i] ?? 0) - py;
      const dist = dx * dx + dy * dy;
      if (dist <= bestDist) {
        bestDist = dist;
        best = i;
      }
    }
    if (best >= 0) {
      onPick(hitSeq[best] ?? 0);
    }
  });

  return {
    element: host.root,
    update(nextLanes, nextEvents, nextNow, nextSelected, nextEmpty) {
      if (nextLanes !== lanes) {
        lanes = nextLanes;
        if (labelWidth > 0) {
          fitLabels();
        }
      }
      events = nextEvents;
      nowNs = nextNow;
      selected = nextSelected;
      emptyText = nextEmpty;
      host.requestDraw();
    },
    refresh() {
      host.refresh();
    },
    dispose() {
      stopTheme();
      host.dispose();
    },
  };
}
