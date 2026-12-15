/**
 * Deterministic schema-tree layout and painter.
 *
 * The layout is pure: module roots in response order, children in cache order,
 * `x = 60 + depth * 200`, `y` from an in-order walk at 26 px per leaf row, and
 * an internal node at the midpoint of its first and last visible child. The
 * canvas and the DOM mirror read the same `TreeLayout`, so they cannot disagree.
 * At or below 0.3 scale the painter switches to one aggregate row per depth
 * with exact counts; 0.3..0.6 draws 2 px marks; 0.6..1 draws boxes; 1:1 draws
 * labels for at most 200 visible nodes. The draw loop allocates nothing.
 */

import type { NodeKind } from "../api/types";
import type { SchemaTreeData } from "../store/store";
import type { Camera } from "./camera";
import type { CanvasPalette } from "./palette";
import type { HitEdge, HitNode } from "./hit";
import { fitMiddleWith, monoFont } from "./text.ts";

export const NODE_WIDTH = 176;
export const NODE_HEIGHT = 20;
export const ROW_SPACING = 26;
export const DEPTH_STRIDE = 200;
export const TREE_MARGIN_X = 60;
export const TREE_MARGIN_Y = 40;
export const LABEL_LIMIT = 200;
export const NODE_BUDGET = 4_000;
export const BAND_SCALE = 0.3;
export const MARK_SCALE = 0.6;
export const LABEL_SCALE = 1;

export interface SchemaFilterValue {
  module: string | null;
  kind: NodeKind | null;
}

export interface LayoutNode {
  id: number;
  path: string;
  name: string;
  module: string | null;
  kind: NodeKind;
  type: string | null;
  config: boolean;
  mandatory: boolean;
  keys: readonly string[];
  depth: number;
  x: number;
  y: number;
  w: number;
  h: number;
  parentId: number;
  childCount: number;
  hiddenCount: number;
  expanded: boolean;
  hasChildren: boolean;
  labelName: string;
  labelType: string;
  pathLabel: string;
  pathLabelWidth: number;
}

export interface DepthBand {
  depth: number;
  count: number;
}

export interface TreeBounds {
  minX: number;
  minY: number;
  maxX: number;
  maxY: number;
}

export interface TreeLayout {
  nodes: LayoutNode[];
  byPath: ReadonlyMap<string, number>;
  edges: HitEdge[];
  hitNodes: HitNode[];
  bounds: TreeBounds;
  bands: DepthBand[];
  maxBandCount: number;
  depthIndex: number[][];
  bandDepthLabels: string[];
  bandCountLabels: string[];
  totalIncluded: number;
  visible: number;
  maxDepth: number;
}

export interface DrawStats {
  drawn: number;
  visible: number;
  /** Nodes whose box fell inside the viewport before any stride drop. */
  inView: number;
  /** Nodes inside the viewport skipped by the draw-budget stride. */
  strideDropped: number;
  labels: number;
  lod: "bands" | "marks" | "boxes" | "labels";
  sampled: boolean;
  bands: number;
}

export function emptyStats(): DrawStats {
  return {
    drawn: 0,
    visible: 0,
    inView: 0,
    strideDropped: 0,
    labels: 0,
    lod: "labels",
    sampled: false,
    bands: 0,
  };
}

const FONT_10 = monoFont(10);
const FONT_11 = monoFont(11, 500);

/**
 * Marks the selected node and every ancestor with 1 so the painter can stroke
 * that connector chain with `edgeActive`. Computed on selection or layout
 * change, never per frame; `reuse` is recycled when it is large enough.
 */
export function ancestorChain(
  layout: TreeLayout,
  selectedId: number | undefined,
  reuse: Uint8Array | null,
): Uint8Array {
  const size = layout.nodes.length;
  const chain = reuse !== null && reuse.length >= size ? reuse : new Uint8Array(size);
  chain.fill(0);
  let id = selectedId ?? -1;
  while (id >= 0) {
    chain[id] = 1;
    id = layout.nodes[id]?.parentId ?? -1;
  }
  return chain;
}

function includedSet(
  source: SchemaTreeData,
  filter: SchemaFilterValue,
): ReadonlySet<string> {
  const included = new Set<string>();
  const visiting = new Set<string>();

  const visit = (path: string): boolean => {
    if (included.has(path)) {
      return true;
    }
    if (visiting.has(path)) {
      return false;
    }
    visiting.add(path);
    const row = source.nodes.get(path);
    if (row === undefined) {
      visiting.delete(path);
      return false;
    }
    let childIncluded = false;
    for (const child of source.children.get(path) ?? []) {
      if (visit(child)) {
        childIncluded = true;
      }
    }
    const moduleOk = filter.module === null || row.module === filter.module;
    const kindOk =
      filter.kind === null ||
      row.kind === filter.kind ||
      source.unloaded.has(path) ||
      childIncluded;
    const include = moduleOk && kindOk;
    visiting.delete(path);
    if (include) {
      included.add(path);
    }
    return include;
  };

  for (const root of source.roots) {
    visit(root);
  }
  return included;
}

interface BuildContext {
  source: SchemaTreeData;
  included: ReadonlySet<string>;
  expanded: ReadonlySet<string>;
  measure: (text: string, font: string) => number;
  nodes: LayoutNode[];
  byPath: Map<string, number>;
  edges: HitEdge[];
  ordinal: number;
}

function buildNode(
  context: BuildContext,
  path: string,
  depth: number,
  parentId: number,
): number {
  const row = context.source.nodes.get(path);
  if (row === undefined) {
    return -1;
  }
  const childPaths = (context.source.children.get(path) ?? []).filter((child) =>
    context.included.has(child),
  );
  const hasChildren = childPaths.length > 0;
  const expanded = hasChildren && context.expanded.has(path);
  const id = context.nodes.length;
  const node: LayoutNode = {
    id,
    path,
    name: row.name,
    module: row.module,
    kind: row.kind,
    type: row.type,
    config: row.config,
    mandatory: row.mandatory,
    keys: row.keys,
    depth,
    x: 0,
    y: 0,
    w: NODE_WIDTH,
    h: NODE_HEIGHT,
    parentId,
    childCount: row.children,
    hiddenCount: childPaths.length,
    expanded,
    hasChildren,
    labelName: "",
    labelType: "",
    pathLabel: "",
    pathLabelWidth: 0,
  };
  context.nodes.push(node);
  context.byPath.set(path, id);

  const childIds: number[] = [];
  if (expanded) {
    for (const child of childPaths) {
      const childId = buildNode(context, child, depth + 1, id);
      if (childId >= 0) {
        childIds.push(childId);
      }
    }
  }

  const firstChild = childIds[0];
  const lastChild = childIds[childIds.length - 1];
  const firstNode = firstChild === undefined ? undefined : context.nodes[firstChild];
  const lastNode = lastChild === undefined ? undefined : context.nodes[lastChild];
  if (firstNode !== undefined && lastNode !== undefined) {
    node.y = (firstNode.y + lastNode.y) / 2;
  } else {
    node.y = TREE_MARGIN_Y + context.ordinal * ROW_SPACING;
    context.ordinal += 1;
  }
  node.x = TREE_MARGIN_X + depth * DEPTH_STRIDE;

  node.labelName = fitMiddleWith(
    context.measure,
    row.name,
    102,
    FONT_10,
  );
  let typeText = row.type ?? "";
  if (row.kind === "list" && row.keys.length > 0) {
    typeText = `[${row.keys.join(",")}]`;
  } else if (!expanded && hasChildren) {
    typeText = `+${String(childPaths.length)}`;
  } else if (expanded && hasChildren) {
    typeText = `\u2212${String(childPaths.length)}`;
  } else if (row.kind === "leaf-list") {
    typeText = `[0..n]${row.type === null ? "" : ` ${row.type}`}`;
  }
  node.labelType = fitMiddleWith(context.measure, typeText, 58, FONT_10);
  node.pathLabel = fitMiddleWith(context.measure, path, 320, FONT_11);
  node.pathLabelWidth = context.measure(node.pathLabel, FONT_11);

  if (expanded) {
    for (const childId of childIds) {
      const child = context.nodes[childId];
      if (child === undefined) {
        continue;
      }
      const x1 = node.x + node.w / 2;
      const x2 = child.x - child.w / 2;
      const midX = (x1 + x2) / 2;
      context.edges.push({
        id: context.edges.length,
        from: id,
        to: childId,
        x1,
        y1: node.y,
        midX,
        midY: node.y,
        x2,
        y2: child.y,
      });
    }
  }

  return id;
}

/**
 * `fitMiddleWith` measures through the same callback the caller uses for the
 * real canvas context, so the fit cache is warmed for the draw loop.
 */

export function buildSchemaLayout(
  source: SchemaTreeData,
  expanded: ReadonlySet<string>,
  filter: SchemaFilterValue,
  measure: (text: string, font: string) => number,
): TreeLayout {
  const included = includedSet(source, filter);
  const context: BuildContext = {
    source,
    included,
    expanded,
    measure,
    nodes: [],
    byPath: new Map<string, number>(),
    edges: [],
    ordinal: 0,
  };
  for (const root of source.roots) {
    if (included.has(root)) {
      buildNode(context, root, 0, -1);
    }
  }

  const nodes = context.nodes;
  let minX = Number.POSITIVE_INFINITY;
  let minY = Number.POSITIVE_INFINITY;
  let maxX = Number.NEGATIVE_INFINITY;
  let maxY = Number.NEGATIVE_INFINITY;
  let maxDepth = 0;
  const depthIndex: number[][] = [];
  const hitNodes: HitNode[] = [];
  for (const node of nodes) {
    if (node.x - node.w / 2 < minX) minX = node.x - node.w / 2;
    if (node.y - node.h / 2 < minY) minY = node.y - node.h / 2;
    if (node.x + node.w / 2 > maxX) maxX = node.x + node.w / 2;
    if (node.y + node.h / 2 > maxY) maxY = node.y + node.h / 2;
    if (node.depth > maxDepth) maxDepth = node.depth;
    let byDepth = depthIndex[node.depth];
    if (byDepth === undefined) {
      byDepth = [];
      depthIndex[node.depth] = byDepth;
    }
    byDepth.push(node.id);
    hitNodes.push({ id: node.id, x: node.x, y: node.y, w: node.w, h: node.h });
  }
  for (const byDepth of depthIndex) {
    byDepth?.sort((left, right) => (nodes[left]?.y ?? 0) - (nodes[right]?.y ?? 0));
  }

  const counts: number[] = [];
  for (const node of nodes) {
    counts[node.depth] = (counts[node.depth] ?? 0) + 1;
  }
  const bands: DepthBand[] = [];
  const bandDepthLabels: string[] = [];
  const bandCountLabels: string[] = [];
  let maxBandCount = 0;
  for (let depth = 0; depth < counts.length; depth += 1) {
    const count = counts[depth] ?? 0;
    if (count > 0) {
      bands.push({ depth, count });
      bandDepthLabels.push(`depth ${String(depth)}`);
      bandCountLabels.push(`${String(count)} nodes`);
      if (count > maxBandCount) maxBandCount = count;
    }
  }

  const bounds: TreeBounds = nodes.length === 0
    ? { minX: 0, minY: 0, maxX: 0, maxY: 0 }
    : { minX, minY, maxX, maxY };

  return {
    nodes,
    byPath: context.byPath,
    edges: context.edges,
    hitNodes,
    bounds,
    bands,
    maxBandCount,
    depthIndex,
    bandDepthLabels,
    bandCountLabels,
    totalIncluded: included.size,
    visible: nodes.length,
    maxDepth,
  };
}

function lowerBoundDepth(
  byDepth: readonly number[],
  target: number,
  nodes: readonly LayoutNode[],
): number {
  let low = 0;
  let high = byDepth.length;
  while (low < high) {
    const mid = (low + high) >>> 1;
    const node = nodes[byDepth[mid] ?? -1];
    if (node !== undefined && node.y < target) {
      low = mid + 1;
    } else {
      high = mid;
    }
  }
  return low;
}

/** Appends one elbow connector to the current path; allocates nothing. */
function traceEdge(
  ctx: CanvasRenderingContext2D,
  from: LayoutNode,
  to: LayoutNode,
  midWorldX: number,
  camera: Camera,
): void {
  const scale = camera.scale;
  // Match the node box's rounded left coordinate and width at fractional zoom.
  const fromWidth = from.w * scale;
  const fromLeft = Math.round(from.x * scale + camera.x - fromWidth / 2) + 0.5;
  const x1 = fromLeft + Math.max(2, Math.round(fromWidth));
  const y1 = Math.round(from.y * scale + camera.y) + 0.5;
  const x2 = Math.round(to.x * scale + camera.x - (to.w * scale) / 2) + 0.5;
  const y2 = Math.round(to.y * scale + camera.y) + 0.5;
  const midX = Math.round(midWorldX * scale + camera.x) + 0.5;
  ctx.moveTo(x1, y1);
  ctx.lineTo(midX, y1);
  ctx.lineTo(midX, y2);
  ctx.lineTo(x2, y2);
}

/**
 * Paints one frame. `stats` is reused by the caller; this function writes it
 * in place and creates no objects or arrays. `chain` comes from
 * `ancestorChain` (null draws no active connector chain).
 */
export function drawSchemaTree(
  ctx: CanvasRenderingContext2D,
  width: number,
  height: number,
  layout: TreeLayout,
  camera: Camera,
  palette: CanvasPalette,
  selectedPath: string | null,
  hoveredPath: string | null,
  chain: Uint8Array | null,
  stats: DrawStats,
): void {
  stats.drawn = 0;
  stats.labels = 0;
  stats.sampled = false;
  stats.bands = 0;
  stats.inView = 0;
  stats.strideDropped = 0;
  stats.visible = layout.visible;
  const scale = camera.scale;
  const selected = selectedPath === null ? undefined : layout.byPath.get(selectedPath);
  const hovered = hoveredPath === null ? undefined : layout.byPath.get(hoveredPath);

  if (scale < BAND_SCALE) {
    stats.lod = "bands";
    drawBands(ctx, width, height, layout, palette, selected, stats);
    return;
  }

  const worldTop = (0 - camera.y) / scale;
  const worldBottom = (height - camera.y) / scale;
  const marks = scale < MARK_SCALE;
  const showBoxes = scale < LABEL_SCALE;

  // Edges first, batched into one stroke. Marks LOD omits them entirely;
  // boxes LOD draws them as structure so the tree does not fall apart. The
  // selected node's ancestor chain is stroked separately on top.
  if (!marks) {
    ctx.strokeStyle = showBoxes ? palette.structure : palette.line;
    ctx.lineWidth = 1;
    ctx.beginPath();
    const edgeStride =
      layout.visible > NODE_BUDGET ? Math.ceil(layout.visible / NODE_BUDGET) : 1;
    let chainEdges = 0;
    for (let edgeIndex = 0; edgeIndex < layout.edges.length; edgeIndex += 1) {
      const edge = layout.edges[edgeIndex];
      if (edge === undefined) {
        continue;
      }
      if (chain !== null && chain[edge.to] === 1) {
        chainEdges += 1;
        continue;
      }
      if (edgeStride > 1 && edge.from % edgeStride !== 0 && edge.to % edgeStride !== 0) {
        continue;
      }
      const from = layout.nodes[edge.from];
      const to = layout.nodes[edge.to];
      if (from === undefined || to === undefined) {
        continue;
      }
      if (
        (from.y < worldTop - 40 && to.y < worldTop - 40) ||
        (from.y > worldBottom + 40 && to.y > worldBottom + 40)
      ) {
        continue;
      }
      traceEdge(ctx, from, to, edge.midX, camera);
    }
    ctx.stroke();
    if (chain !== null && chainEdges > 0) {
      ctx.strokeStyle = palette.edgeActive;
      ctx.lineWidth = 1.5;
      ctx.beginPath();
      for (let edgeIndex = 0; edgeIndex < layout.edges.length; edgeIndex += 1) {
        const edge = layout.edges[edgeIndex];
        if (edge === undefined || chain[edge.to] !== 1) {
          continue;
        }
        const from = layout.nodes[edge.from];
        const to = layout.nodes[edge.to];
        if (from !== undefined && to !== undefined) {
          traceEdge(ctx, from, to, edge.midX, camera);
        }
      }
      ctx.stroke();
      ctx.lineWidth = 1;
    }
  }

  const labelStride =
    layout.visible > LABEL_LIMIT ? Math.ceil(layout.visible / LABEL_LIMIT) : 1;
  const nodeStride =
    layout.visible > NODE_BUDGET ? Math.ceil(layout.visible / NODE_BUDGET) : 1;
  if (nodeStride > 1) {
    stats.sampled = true;
  }
  stats.lod = marks ? "marks" : showBoxes ? "boxes" : "labels";

  ctx.font = FONT_10;
  ctx.textBaseline = "middle";

  for (let depth = 0; depth < layout.depthIndex.length; depth += 1) {
    const byDepth = layout.depthIndex[depth];
    if (byDepth === undefined || byDepth.length === 0) {
      continue;
    }
    const start = lowerBoundDepth(byDepth, worldTop - 30, layout.nodes);
    for (let index = start; index < byDepth.length; index += 1) {
      const id = byDepth[index];
      if (id === undefined) {
        continue;
      }
      const node = layout.nodes[id];
      if (node === undefined) {
        continue;
      }
      if (node.y > worldBottom + 30) {
        break;
      }
      const screenX = node.x * scale + camera.x;
      const screenY = node.y * scale + camera.y;
      if (screenX < -120 || screenX > width + 120) {
        continue;
      }
      if (screenY < -40 || screenY > height + 40) {
        continue;
      }
      stats.inView += 1;
      const isSelected = id === selected;
      const isHovered = id === hovered;
      if (nodeStride > 1 && id % nodeStride !== 0 && !isSelected && !isHovered) {
        stats.strideDropped += 1;
        continue;
      }
      stats.drawn += 1;

      if (marks) {
        ctx.fillStyle = isSelected ? palette.selected : palette.ink3;
        ctx.fillRect(Math.round(screenX) - 1, Math.round(screenY) - 1, 2, 2);
        if (isSelected) {
          ctx.strokeStyle = palette.edgeActive;
          ctx.lineWidth = 1;
          ctx.strokeRect(Math.round(screenX) - 4.5, Math.round(screenY) - 4.5, 9, 9);
        }
        continue;
      }

      const boxX = Math.round(screenX - (node.w * scale) / 2) + 0.5;
      const boxY = Math.round(screenY - (node.h * scale) / 2) + 0.5;
      const boxW = Math.max(2, Math.round(node.w * scale));
      const boxH = Math.max(2, Math.round(node.h * scale));
      ctx.fillStyle = isSelected ? palette.selected : isHovered ? palette.nodeHover : palette.node;
      ctx.fillRect(boxX, boxY, boxW, boxH);
      ctx.strokeStyle = isSelected
        ? palette.selected
        : isHovered || showBoxes || (chain !== null && chain[id] === 1)
          ? palette.structure
          : palette.line;
      ctx.lineWidth = 1;
      ctx.strokeRect(boxX, boxY, boxW, boxH);

      // A 3 px square at the left edge marks config (filled) versus state
      // (hollow). It is drawn at every box LOD, not only 1:1.
      const markerX = screenX - (node.w * scale) / 2 + 7;
      if (node.config) {
        ctx.fillStyle = isSelected ? palette.bg : palette.ink2;
        ctx.fillRect(Math.round(markerX), Math.round(screenY) - 1, 3, 3);
      } else {
        ctx.strokeStyle = isSelected ? palette.bg : palette.ink3;
        ctx.lineWidth = 1;
        ctx.strokeRect(Math.round(markerX) + 0.5, Math.round(screenY) - 0.5, 2, 2);
      }

      const drawLabel =
        isSelected ||
        isHovered ||
        (!showBoxes &&
          stats.lod === "labels" &&
          stats.labels < LABEL_LIMIT &&
          index % labelStride === 0);
      if (node.hasChildren && node.kind === "list") {
        ctx.fillStyle = isSelected ? palette.bg : palette.ink3;
        ctx.textAlign = "center";
        ctx.fillText(node.expanded ? "−" : "+", boxX + boxW - 8, screenY + 0.5);
      }
      if (!drawLabel) {
        continue;
      }
      stats.labels += 1;
      const textX = screenX - (node.w * scale) / 2 + 14;
      const textY = screenY;
      ctx.fillStyle = isSelected
        ? palette.bg
        : node.kind === "choice" || node.kind === "case"
          ? palette.ink3
          : node.hasChildren
            ? palette.ink2
            : palette.ink;
      ctx.textAlign = "left";
      ctx.fillText(node.labelName, textX, textY + 0.5);
      if (node.labelType.length > 0 && node.w * scale > 150) {
        ctx.fillStyle = isSelected ? palette.bg : palette.ink3;
        ctx.textAlign = "right";
        ctx.fillText(
          node.labelType,
          screenX + (node.w * scale) / 2 - 16,
          textY + 0.5,
        );
      }
    }
  }
  stats.sampled = stats.sampled || (layout.visible > LABEL_LIMIT && stats.labels >= LABEL_LIMIT);
}

function drawBands(
  ctx: CanvasRenderingContext2D,
  width: number,
  height: number,
  layout: TreeLayout,
  palette: CanvasPalette,
  selected: number | undefined,
  stats: DrawStats,
): void {
  const rowH = 24;
  const startY = 36;
  const labelWidth = 82;
  const countWidth = 150;
  const available = Math.max(40, width - labelWidth - countWidth - 48);
  let selectedDepth = -1;
  if (selected !== undefined) {
    selectedDepth = layout.nodes[selected]?.depth ?? -1;
  }
  ctx.font = FONT_10;
  ctx.textBaseline = "middle";
  for (let index = 0; index < layout.bands.length; index += 1) {
    const band = layout.bands[index];
    if (band === undefined) {
      continue;
    }
    const y = startY + index * rowH;
    if (y > height - 46) {
      break;
    }
    const isSelected = band.depth === selectedDepth;
    const ratio = layout.maxBandCount === 0 ? 0 : band.count / layout.maxBandCount;
    const barWidth = Math.max(2, Math.round(available * ratio));
    ctx.fillStyle = isSelected ? palette.selected : palette.band;
    ctx.fillRect(16, y + 7, barWidth, 8);
    ctx.fillStyle = isSelected ? palette.ink : palette.ink2;
    ctx.textAlign = "left";
    ctx.fillText(layout.bandDepthLabels[index] ?? "", 16, y + 1);
    ctx.fillStyle = palette.ink3;
    ctx.textAlign = "right";
    ctx.fillText(layout.bandCountLabels[index] ?? "", 16 + available, y + 1);
  }
  stats.bands = layout.bands.length;
  stats.drawn = layout.bands.length;
  stats.lod = "bands";
  ctx.strokeStyle = palette.line;
  ctx.lineWidth = 1;
  ctx.beginPath();
  ctx.moveTo(16, startY + layout.bands.length * rowH + 2.5);
  ctx.lineTo(width - 16, startY + layout.bands.length * rowH + 2.5);
  ctx.stroke();
}

/** Builds the reusable spatial index input for the current layout. */
export function hitNodesOf(layout: TreeLayout): readonly HitNode[] {
  return layout.hitNodes;
}
