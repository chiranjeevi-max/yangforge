/** Inline SVG icon set. No sprite, no external asset, no icon font. */

import { svgEl } from "../util/dom.ts";

export type IconName =
  | "chevron-right"
  | "chevron-down"
  | "close"
  | "search"
  | "speaker"
  | "speaker-muted"
  | "panel-left"
  | "panel-right"
  | "check"
  | "alert"
  | "arrow-right"
  | "refresh"
  | "play"
  | "pause"
  | "clock"
  | "fit"
  | "copy"
  | "tree"
  | "list"
  | "menu"
  | "more"
  | "sun"
  | "moon"
  | "unfold"
  | "fold";

const PATHS: Record<IconName, readonly string[]> = {
  "chevron-right": ["M5 3l4 4-4 4"],
  "chevron-down": ["M3 5l4 4 4-4"],
  close: ["M3 3l8 8", "M11 3l-8 8"],
  search: ["M6.5 2.5a4 4 0 1 0 0 8 4 4 0 0 0 0-8z", "M9.5 9.5L13 13"],
  speaker: ["M2 5.5h2.5L8 3v8L4.5 8.5H2z", "M10 5a3 3 0 0 1 0 4", "M11.5 3.5a5 5 0 0 1 0 7"],
  "speaker-muted": ["M2 5.5h2.5L8 3v8L4.5 8.5H2z", "M10 5.5l3 3", "M13 5.5l-3 3"],
  "panel-left": ["M2 2h10v10H2z", "M6 2v10"],
  "panel-right": ["M2 2h10v10H2z", "M8 2v10"],
  check: ["M3 7.5l2.5 2.5L11 4"],
  alert: ["M7 2.5l5 9H2z", "M7 5.5v3", "M7 10.2v.3"],
  "arrow-right": ["M3 7h8", "M8 4l3 3-3 3"],
  refresh: ["M11.5 6a4.5 4.5 0 1 0-1 4", "M11.5 2.5V6H8"],
  play: ["M4 2.5l7 4.5-7 4.5z"],
  pause: ["M4 3v8", "M9 3v8"],
  clock: ["M7 2.5a4.5 4.5 0 1 0 0 9 4.5 4.5 0 0 0 0-9z", "M7 4.5V7l2 1"],
  fit: ["M2.5 5V2.5H5", "M9 2.5h2.5V5", "M11.5 9v2.5H9", "M5 11.5H2.5V9"],
  copy: ["M5 5h6v6H5z", "M3 9V3h6"],
  tree: ["M2.5 3h3", "M2.5 7h3", "M2.5 11h3", "M7 3v8", "M7 7h3"],
  list: ["M3 3h1", "M3 7h1", "M3 11h1", "M6 3h6", "M6 7h6", "M6 11h6"],
  menu: ["M2 4h10", "M2 7h10", "M2 10h10"],
  more: ["M3 6.4a.6.6 0 1 0 0 1.2.6.6 0 1 0 0-1.2z", "M7 6.4a.6.6 0 1 0 0 1.2.6.6 0 1 0 0-1.2z", "M11 6.4a.6.6 0 1 0 0 1.2.6.6 0 1 0 0-1.2z"],
  sun: [
    "M7 4.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5z",
    "M7 1v1.2",
    "M7 11.8V13",
    "M1 7h1.2",
    "M11.8 7H13",
    "M2.8 2.8l.85.85",
    "M10.35 10.35l.85.85",
    "M2.8 11.2l.85-.85",
    "M10.35 3.65l.85-.85",
  ],
  moon: ["M11.5 8.5A5 5 0 0 1 5.5 2.5a5 5 0 1 0 6 6z"],
  unfold: ["M4 5l3-3 3 3", "M4 9l3 3 3-3"],
  fold: ["M4 2l3 3 3-3", "M4 12l3-3 3 3"],
};

export function icon(name: IconName, size = 14): SVGSVGElement {
  const svg = svgEl("svg", {
    viewBox: "0 0 14 14",
    width: String(size),
    height: String(size),
    "aria-hidden": "true",
    focusable: "false",
    fill: "none",
    stroke: "currentColor",
    "stroke-width": "1.2",
    "stroke-linecap": "round",
    "stroke-linejoin": "round",
  });
  for (const d of PATHS[name]) {
    svg.append(svgEl("path", { d }));
  }
  return svg;
}
