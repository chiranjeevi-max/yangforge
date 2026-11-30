/**
 * Hit testing: a 64 px spatial hash of node boxes and edge probes restricted
 * to the hovered node's two-hop neighbourhood. Both probes are pure reads over
 * the layout, so a pointer move costs no DOM work and no canvas state.
 */

export const HIT_CELL = 64;
export const EDGE_HIT_RADIUS = 6;

export interface HitNode {
  id: number;
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface HitEdge {
  id: number;
  from: number;
  to: number;
  x1: number;
  y1: number;
  midX: number;
  midY: number;
  x2: number;
  y2: number;
}

export interface SpatialIndex {
  cell: number;
  nodes: HitNode[];
  cells: Map<number, number[]>;
  incident: number[][];
  neighbours: number[][];
  edges: HitEdge[];
  edgeStamp: Int32Array;
  stamp: number;
}

function cellKey(cellX: number, cellY: number): number {
  return (cellX + 16_384) * 32_768 + (cellY + 16_384);
}

export function buildSpatialIndex(
  nodes: readonly HitNode[],
  edges: readonly HitEdge[],
): SpatialIndex {
  const cells = new Map<number, number[]>();
  for (const node of nodes) {
    const left = Math.floor((node.x - node.w / 2) / HIT_CELL);
    const right = Math.floor((node.x + node.w / 2) / HIT_CELL);
    const top = Math.floor((node.y - node.h / 2) / HIT_CELL);
    const bottom = Math.floor((node.y + node.h / 2) / HIT_CELL);
    for (let cellY = top; cellY <= bottom; cellY += 1) {
      for (let cellX = left; cellX <= right; cellX += 1) {
        const key = cellKey(cellX, cellY);
        const bucket = cells.get(key);
        if (bucket === undefined) {
          cells.set(key, [node.id]);
        } else if (bucket[bucket.length - 1] !== node.id) {
          bucket.push(node.id);
        }
      }
    }
  }
  const incident: number[][] = nodes.map(() => []);
  const neighbours: number[][] = nodes.map(() => []);
  for (const edge of edges) {
    incident[edge.from]?.push(edge.id);
    incident[edge.to]?.push(edge.id);
    const fromNeighbours = neighbours[edge.from];
    if (fromNeighbours !== undefined && !fromNeighbours.includes(edge.to)) {
      fromNeighbours.push(edge.to);
    }
    const toNeighbours = neighbours[edge.to];
    if (toNeighbours !== undefined && !toNeighbours.includes(edge.from)) {
      toNeighbours.push(edge.from);
    }
  }
  return {
    cell: HIT_CELL,
    nodes: [...nodes],
    cells,
    incident,
    neighbours,
    edges: [...edges],
    edgeStamp: new Int32Array(edges.length),
    stamp: 0,
  };
}

/** Topmost node under a world point, or -1. */
export function nodeAt(index: SpatialIndex, x: number, y: number): number {
  const bucket = index.cells.get(
    cellKey(Math.floor(x / index.cell), Math.floor(y / index.cell)),
  );
  if (bucket === undefined) {
    return -1;
  }
  for (let position = bucket.length - 1; position >= 0; position -= 1) {
    const nodeId = bucket[position];
    if (nodeId === undefined) {
      continue;
    }
    const node = index.nodes[nodeId];
    if (node === undefined) {
      continue;
    }
    if (
      x >= node.x - node.w / 2 &&
      x <= node.x + node.w / 2 &&
      y >= node.y - node.h / 2 &&
      y <= node.y + node.h / 2
    ) {
      return nodeId;
    }
  }
  return -1;
}

export function distanceToSegment(
  px: number,
  py: number,
  x1: number,
  y1: number,
  x2: number,
  y2: number,
): number {
  const dx = x2 - x1;
  const dy = y2 - y1;
  if (dx === 0 && dy === 0) {
    return Math.hypot(px - x1, py - y1);
  }
  const lengthSquared = dx * dx + dy * dy;
  const t = Math.max(0, Math.min(1, ((px - x1) * dx + (py - y1) * dy) / lengthSquared));
  return Math.hypot(px - (x1 + t * dx), py - (y1 + t * dy));
}

export function createHoverMask(index: SpatialIndex): Uint8Array {
  return new Uint8Array(index.nodes.length);
}

/** Marks the hovered node plus `hops` hops; fills the mask in place. */
export function markNeighbourhood(
  index: SpatialIndex,
  start: number,
  hops: number,
  mask: Uint8Array,
): void {
  mask.fill(0);
  if (start < 0 || start >= index.nodes.length) {
    return;
  }
  mask[start] = 1;
  let frontier: number[] = [start];
  for (let hop = 0; hop < hops; hop += 1) {
    const next: number[] = [];
    for (const node of frontier) {
      for (const neighbour of index.neighbours[node] ?? []) {
        if (mask[neighbour] !== 1) {
          mask[neighbour] = 1;
          next.push(neighbour);
        }
      }
    }
    if (next.length === 0) {
      break;
    }
    frontier = next;
  }
}

function edgeDistance(edge: HitEdge, x: number, y: number): number {
  const first = distanceToSegment(x, y, edge.x1, edge.y1, edge.midX, edge.midY);
  const last = distanceToSegment(x, y, edge.midX, edge.midY, edge.x2, edge.y2);
  return Math.min(first, last);
}

/** Nearest edge within `radius`, only for edges incident to a marked node. */
export function edgeAt(
  index: SpatialIndex,
  x: number,
  y: number,
  mask: Uint8Array,
  radius = EDGE_HIT_RADIUS,
): number {
  let any = false;
  for (let node = 0; node < mask.length; node += 1) {
    if (mask[node] === 1) {
      any = true;
      break;
    }
  }
  if (!any) {
    return -1;
  }
  index.stamp += 1;
  const stamp = index.stamp;
  let best = -1;
  let bestDistance = radius;
  for (let node = 0; node < mask.length; node += 1) {
    if (mask[node] !== 1) {
      continue;
    }
    for (const edgeId of index.incident[node] ?? []) {
      if ((index.edgeStamp[edgeId] ?? 0) === stamp) {
        continue;
      }
      index.edgeStamp[edgeId] = stamp;
      const edge = index.edges[edgeId];
      if (edge === undefined) {
        continue;
      }
      const distance = edgeDistance(edge, x, y);
      if (distance <= bestDistance) {
        bestDistance = distance;
        best = edge.id;
      }
    }
  }
  return best;
}
