/**
 * Schema workspace: a pyang-style virtualized tree on the left, and a stage
 * that shows the node spec, the deterministic canvas graph, or both. The
 * header owns the path autocomplete (display or gNMI paths), the module and
 * kind filters, and the [Spec | Split | Graph] mode.
 */

import type { NodeKind, SchemaConstraint, SchemaNodeDetail, SchemaPathKey } from "../api/types";
import { onThemeChange } from "../app/theme.ts";
import { createCameraController, type CameraController } from "../canvas/camera.ts";
import { createCanvasHost, type CanvasHost } from "../canvas/dpr.ts";
import { buildSpatialIndex, createHoverMask, edgeAt, markNeighbourhood, nodeAt } from "../canvas/hit.ts";
import { readCanvasPalette, type CanvasPalette } from "../canvas/palette.ts";
import {
  ancestorChain,
  buildSchemaLayout,
  drawSchemaTree,
  emptyStats,
  type DrawStats,
  type LayoutNode,
  type TreeLayout,
} from "../canvas/schema-tree.ts";
import { measureText } from "../canvas/text.ts";
import type { AppState, SchemaTreeData } from "../store/store";
import { DEFAULT_SUBSCRIPTION } from "../store/store.ts";
import { segmented } from "../ui/button.ts";
import { type DialogHandle, openDialog } from "../ui/dialog.ts";
import { icon } from "../ui/icon.ts";
import { announce } from "../ui/live-region.ts";
import { el, focusWithoutScroll, isTextEntry, on } from "../util/dom.ts";
import { formatCount, plural } from "../util/fmt.ts";
import {
  buildCompletionIndex,
  encodeKeyValue,
  completePath,
  type CompletionIndex,
  type PathCandidate,
} from "../util/path-complete.ts";
import { readStored, STORAGE_KEYS, writeStored } from "../util/storage.ts";
import { rowWindow } from "../util/virtual.ts";
import {
  copyButton,
  createSplit,
  emptyPanel,
  sectionLabel,
  workspace,
  wsHead,
  type View,
  type ViewContext,
} from "./shared.ts";

type Mode = "spec" | "split" | "graph";

const DEFAULT_PATH = "/port:sonic-port/PORT/PORT_LIST/mtu";
const ROW = 28;
const OVERSCAN = 8;
const OPTION_LIMIT = 12;
const MODES: readonly { value: Mode; label: string }[] = [
  { value: "spec", label: "Spec" },
  { value: "split", label: "Split" },
  { value: "graph", label: "Graph" },
];
const KINDS: readonly NodeKind[] = [
  "container",
  "list",
  "leaf",
  "leaf-list",
  "choice",
  "case",
  "anydata",
  "anyxml",
];

function isMode(value: unknown): value is Mode {
  return value === "spec" || value === "split" || value === "graph";
}

/** `[key=value]` predicates removed, so a keyed gNMI path matches its schema row. */
function stripKeys(path: string): string {
  return path.replace(/\[[^\]]*\]/g, "");
}

interface PathIndex {
  tree: SchemaTreeData;
  complete: CompletionIndex;
  byBareGnmi: ReadonlyMap<string, string>;
}

// 64-bit bounds arrive past Number.MAX_SAFE_INTEGER and would print rounded;
// YANG spells those bounds `min` and `max`.
function bound(value: number): string {
  if (Number.isSafeInteger(value)) {
    return String(value);
  }
  return value > 0 ? "max" : "min";
}

// decimal64 endpoints arrive scaled by 10^fraction-digits; ±2^63 are the
// type's own bounds. Past 2^53 the JSON number may already be rounded.
function decimalBound(value: number, digits: number): string {
  if (Math.abs(value) >= 2 ** 63) {
    return value > 0 ? "max" : "min";
  }
  const scaled = BigInt(value);
  const text = (scaled < 0n ? -scaled : scaled).toString().padStart(digits + 1, "0");
  const fraction = text.slice(-digits).replace(/0+$/, "") || "0";
  return `${scaled < 0n ? "-" : ""}${text.slice(0, -digits)}.${fraction}`;
}

export function intervals(list: readonly { min: number; max: number }[], fractionDigits = 0): string {
  const format = (value: number): string =>
    fractionDigits > 0 ? decimalBound(value, fractionDigits) : bound(value);
  return list.map((item) => `${format(item.min)}..${format(item.max)}`).join(", ");
}

/** The server reports an unrestricted `0..max` length for every type. */
function restrictsLength(list: readonly { min: number; max: number }[]): boolean {
  return list.some((item) => item.min > 0 || Number.isSafeInteger(item.max));
}

export function createSchemaView(ctx: ViewContext): View {
  const { store, actions } = ctx;
  const root = workspace("schema", "Schema");
  root.classList.add("schema-view");

  // ---- header: path combobox ------------------------------------------------
  const combo = el("div", { class: "schema-combo" });
  const search = el("label", { class: "search schema-search" });
  search.append(icon("search", 14));
  const pathInput = el("input", {
    class: "mono path-input",
    id: "schema-path-input",
    ariaLabel: "Jump to YANG display or gNMI path",
    placeholder: "Jump to YANG display or gNMI path…",
    role: "combobox",
    ariaExpanded: false,
    ariaControls: "schema-path-options",
    attrs: { type: "text", spellcheck: "false", autocomplete: "off", "aria-autocomplete": "list" },
  });
  search.append(pathInput);
  const pop = el("div", { class: "path-pop", hidden: true });
  const listbox = el("ul", {
    class: "path-options",
    id: "schema-path-options",
    role: "listbox",
    ariaLabel: "Path suggestions",
  });
  const popFoot = el("div", { class: "path-pop-foot", ariaHidden: true });
  for (const [key, text] of [["↑↓", "move"], ["Tab", "complete"], ["Enter", "go"], ["Esc", "close"]] as const) {
    const hint = el("span");
    hint.append(el("kbd", { class: "kbd", text: key }), ` ${text}`);
    popFoot.append(hint);
  }
  pop.append(listbox, popFoot);
  combo.append(search, pop);

  // ---- header: filters and mode --------------------------------------------
  const moduleSelect = el("select", { class: "select", ariaLabel: "Module" });
  const kindSelect = el("select", { class: "select", ariaLabel: "Kind" });
  const allKinds = el("option", { text: "All kinds", value: "" });
  kindSelect.append(allKinds);
  for (const kind of KINDS) {
    kindSelect.append(el("option", { text: kind, value: kind }));
  }
  let mode: Mode = readStored(STORAGE_KEYS.schemaMode, "spec", isMode);
  const modeControl = segmented(MODES, mode, setMode, "Schema view mode");
  modeControl.classList.add("schema-mode");

  root.append(wsHead("Schema search and view controls", [combo], [moduleSelect, kindSelect, modeControl]));

  // ---- body -----------------------------------------------------------------
  const split = createSplit({
    id: "schema",
    initial: 0.32,
    minPx: 260,
    maxPx: 520,
    primaryLabel: "YANG module tree",
    stageLabel: "YANG node specification",
  });
  root.append(split.element);

  const subhead = el("div", { class: "subhead" });
  const treeCount = el("span", { class: "label trunc tree-count", text: "Schema" });
  const bulk = el("div", { class: "tree-bulk" });
  const expandAll = el("button", { class: "btn btn-icon", type: "button", ariaLabel: "Expand all nodes", title: "Expand all" });
  expandAll.append(icon("unfold", 14));
  const collapseAll = el("button", { class: "btn btn-icon", type: "button", ariaLabel: "Collapse all nodes", title: "Collapse all" });
  collapseAll.append(icon("fold", 14));
  const moreRoots = el("button", { class: "btn btn-link", type: "button", text: "More roots" });
  moreRoots.addEventListener("click", () => actions.loadChildren("/"));
  moreRoots.hidden = true;
  bulk.append(moreRoots, expandAll, collapseAll);
  subhead.append(treeCount, bulk);

  const mirror = el("div", {
    class: "tree-mirror scroll",
    role: "tree",
    ariaLabel: "Schema tree",
    attrs: { "aria-multiselectable": "false" },
  });
  const mirrorInner = el("div", { class: "tree-mirror-inner" });
  mirror.append(mirrorInner);
  const treeState = el("div", { class: "tree-state", hidden: true });
  split.primary.append(subhead, treeState, mirror);

  const stage = el("div", { class: "schema-stage", dataset: { mode } });
  const specScroll = el("div", { class: "schema-spec scroll", role: "region", ariaLabel: "Node specification" });
  const spec = el("div", { class: "spec" });
  specScroll.append(spec);

  const canvasWrap = el("div", { class: "schema-canvas-wrap" });
  const host: CanvasHost = createCanvasHost({
    className: "schema-canvas",
    label: "Schema tree graph",
    keys: "arrows pan, plus and minus zoom, 0 fit, 1 one to one, enter expand",
  });
  const hud = el("div", { class: "canvas-hud mono", ariaHidden: true });
  const fitButton = el("button", { class: "btn btn-icon canvas-fit", type: "button", ariaLabel: "Fit graph", title: "Fit (0)" });
  fitButton.append(icon("fit", 14));
  canvasWrap.append(host.root, hud, fitButton);
  stage.append(specScroll, canvasWrap);
  split.stage.append(stage);

  // ---- state ------------------------------------------------------------------
  let active = false;
  let layout: TreeLayout | null = null;
  let spatial = buildSpatialIndex([], []);
  let hoverMask = createHoverMask(spatial);
  let hoveredPath: string | null = null;
  let hoveredId = -1;
  let chain: Uint8Array | null = null;
  let chainFor: string | null = null;
  let palette: CanvasPalette = readCanvasPalette();
  let lastTree: unknown = null;
  let lastExpanded: unknown = null;
  let lastFilter: unknown = null;
  let lastSelection: string | null = null;
  let lastNode: unknown = null;
  let lastSpecPath: string | null | undefined;
  let lastDetail: SchemaNodeDetail | null = null;
  let activeIndex = 0;
  let renderedStart = -1;
  let renderedEnd = -1;
  let scrollFrame: number | null = null;
  let defaultTried = false;
  let centredFor: string | null = null;
  let moduleSignature = "";
  let pathIndex: PathIndex | null = null;
  let options: PathCandidate[] = [];
  let optionIndex = -1;
  const stats: DrawStats = emptyStats();

  const graphShown = (): boolean => active && mode !== "spec";
  const selectedPath = (): string | null => store.getState().selection.nodePath;
  const unloaded = (): ReadonlySet<string> => {
    const state = store.getState();
    return state.tree.status === "ready" ? state.tree.data.unloaded : new Set<string>();
  };

  const camera: CameraController = createCameraController({
    host: host.root,
    getSize: () => host.size(),
    onChange: () => {
      host.requestDraw();
    },
    onScale: (scale) => {
      host.root.dataset["zoom"] = scale.toFixed(3);
      host.requestDraw();
    },
  });

  // ---- mode -------------------------------------------------------------------
  function setMode(next: Mode): void {
    mode = next;
    writeStored(STORAGE_KEYS.schemaMode, next);
    stage.dataset["mode"] = next;
    centredFor = null;
    if (graphShown()) {
      host.refresh();
      const path = selectedPath();
      if (path !== null) {
        ensureCentred(path);
      }
      host.requestDraw();
    }
    announce(`${next} mode`);
  }

  // ---- layout and canvas --------------------------------------------------------
  function refreshChain(): void {
    const path = selectedPath();
    chainFor = path;
    if (layout === null) {
      chain = null;
      return;
    }
    chain = ancestorChain(layout, path === null ? undefined : layout.byPath.get(path), chain);
  }

  function buildLayout(state: AppState): void {
    if (state.tree.status !== "ready") {
      layout = null;
      moreRoots.hidden = true;
      treeCount.textContent = "Schema";
      treeCount.title = "";
      return;
    }
    const first = layout === null;
    // Keep the roving tab stop on the row that had it (an expand or collapse
    // from the keyboard must not jump focus back to the selected node).
    const activePath = layout?.nodes[activeIndex]?.path;
    layout = buildSchemaLayout(state.tree.data, state.treeExpanded, state.schemaFilter, (text, font) =>
      measureText(host.ctx, text, font),
    );
    spatial = buildSpatialIndex(layout.hitNodes, layout.edges);
    hoverMask = createHoverMask(spatial);
    camera.setBounds(layout.bounds);
    refreshChain();
    const selected = selectedPath();
    const kept = activePath === undefined ? undefined : layout.byPath.get(activePath);
    const id = kept ?? (selected === null ? undefined : layout.byPath.get(selected));
    if (id !== undefined) {
      activeIndex = id;
    } else if (activeIndex >= layout.nodes.length) {
      activeIndex = Math.max(0, layout.nodes.length - 1);
    }
    if (first) {
      camera.setView(16, 12, 1);
    }
    const scope = state.schemaFilter.module ?? "All modules";
    moreRoots.hidden = !state.tree.data.unloaded.has("/");
    const capped = state.tree.data.truncated && moreRoots.hidden;
    treeCount.textContent = `${scope} · ${plural(layout.totalIncluded, "node", "nodes")}${capped ? " · crawl capped" : ""}`;
    treeCount.title = state.tree.data.truncated
      ? "The initial tree is limited to 6,000 nodes. Expand a branch to load its children."
      : "";
    renderedStart = -1;
    renderMirror(true);
    host.requestDraw();
  }

  function ensureCentred(path: string): void {
    if (layout === null || path === centredFor || !graphShown()) {
      return;
    }
    const size = host.size();
    const node = layout.nodes[layout.byPath.get(path) ?? -1];
    if (node === undefined || size.width === 0) {
      return;
    }
    const screen = camera.worldToScreen(node.x, node.y);
    if (
      screen.x < 64 ||
      screen.x > size.width - 64 ||
      screen.y < 48 ||
      screen.y > size.height - 48 ||
      camera.camera.scale < 0.55
    ) {
      camera.centreOn(node.x, node.y, Math.max(1, camera.camera.scale));
    }
    centredFor = path;
  }

  function updateHud(): void {
    hud.textContent = `${camera.camera.scale.toFixed(2)}× · ${stats.lod} · ${String(stats.drawn)}/${String(stats.visible)}`;
    host.root.dataset["drawn"] = String(stats.drawn);
    host.root.dataset["visible"] = String(stats.visible);
  }

  host.onDraw((frame) => {
    if (!graphShown() || layout === null) {
      return;
    }
    if (camera.settle(performance.now())) {
      host.requestDraw();
    }
    drawSchemaTree(
      frame.ctx,
      frame.width,
      frame.height,
      layout,
      camera.camera,
      palette,
      selectedPath(),
      hoveredPath,
      chain,
      stats,
    );
    updateHud();
  });

  onThemeChange(() => {
    palette = readCanvasPalette();
    host.requestDraw();
  });

  const worldAt = (event: MouseEvent): { x: number; y: number } => {
    const rect = host.root.getBoundingClientRect();
    return camera.screenToWorld(event.clientX - rect.left, event.clientY - rect.top);
  };

  on(host.root, "mousemove", (event) => {
    if (layout === null || camera.camera.scale < 0.3) {
      return;
    }
    const world = worldAt(event);
    const id = nodeAt(spatial, world.x, world.y);
    let next: string | null = null;
    let nextId = -1;
    if (id >= 0) {
      nextId = id;
      next = layout.nodes[id]?.path ?? null;
    } else if (hoveredId >= 0) {
      markNeighbourhood(spatial, hoveredId, 2, hoverMask);
      const edge = edgeAt(spatial, world.x, world.y, hoverMask);
      const target = edge >= 0 ? layout.edges[edge] : undefined;
      const child = target === undefined ? undefined : layout.nodes[target.to];
      next = child?.path ?? null;
      nextId = child?.id ?? -1;
    }
    if (next !== hoveredPath) {
      hoveredPath = next;
      hoveredId = nextId;
      host.requestDraw();
    }
  });
  on(host.root, "mouseleave", () => {
    if (hoveredPath !== null) {
      hoveredPath = null;
      hoveredId = -1;
      host.requestDraw();
    }
  });
  on(host.root, "click", (event) => {
    if (layout === null || camera.wasDragged() || camera.camera.scale < 0.3) {
      return;
    }
    const world = worldAt(event);
    const node = layout.nodes[nodeAt(spatial, world.x, world.y)];
    if (node === undefined) {
      return;
    }
    if (expandable(node) && world.x - (node.x - node.w / 2) > node.w - 24) {
      setOpen(node, !store.getState().treeExpanded.has(node.path));
    } else {
      actions.selectNode(node.path);
    }
  });
  on(host.root, "dblclick", (event) => {
    event.preventDefault();
    if (layout === null || camera.camera.scale < 0.3) {
      camera.fit(40);
      return;
    }
    const world = worldAt(event);
    const node = layout.nodes[nodeAt(spatial, world.x, world.y)];
    if (node === undefined) {
      camera.fit(40);
      return;
    }
    setOpen(node, !store.getState().treeExpanded.has(node.path));
    actions.selectNode(node.path);
  });
  on(host.root, "keydown", (event) => {
    if (isTextEntry(event.target)) {
      return;
    }
    const step = event.shiftKey ? 120 : 40;
    const size = host.size();
    switch (event.key) {
      case "ArrowLeft":
        camera.panBy(step, 0);
        break;
      case "ArrowRight":
        camera.panBy(-step, 0);
        break;
      case "ArrowUp":
        camera.panBy(0, step);
        break;
      case "ArrowDown":
        camera.panBy(0, -step);
        break;
      case "+":
      case "=":
        camera.zoomAt(size.width / 2, size.height / 2, 1.2);
        break;
      case "-":
      case "_":
        camera.zoomAt(size.width / 2, size.height / 2, 1 / 1.2);
        break;
      case "0":
        camera.fit(40);
        break;
      case "1": {
        const node = layout?.nodes[layout.byPath.get(selectedPath() ?? "") ?? -1];
        if (node === undefined) {
          camera.setView(24, 24, 1);
        } else {
          camera.centreOn(node.x, node.y, 1);
        }
        break;
      }
      case "Enter":
      case " ": {
        const node = layout?.nodes[layout.byPath.get(selectedPath() ?? "") ?? -1];
        if (node !== undefined) {
          setOpen(node, !store.getState().treeExpanded.has(node.path));
        }
        break;
      }
      default:
        return;
    }
    event.preventDefault();
  });
  fitButton.addEventListener("click", () => {
    camera.fit(40);
    announce("fitted schema graph");
  });

  // ---- tree -------------------------------------------------------------------
  const expandable = (node: LayoutNode): boolean => node.hasChildren || unloaded().has(node.path);

  function setOpen(node: LayoutNode, open: boolean): void {
    if (open && unloaded().has(node.path)) {
      actions.loadChildren(node.path);
    }
    if (open !== store.getState().treeExpanded.has(node.path)) {
      actions.toggleNode(node.path);
    }
  }

  function isKeyLeaf(node: LayoutNode): boolean {
    const parent = layout?.nodes[node.parentId];
    return parent !== undefined && parent.kind === "list" && parent.keys.includes(node.name);
  }

  function rowFor(
    node: LayoutNode,
    index: number,
    tabStop: number,
    expandedSet: ReadonlySet<string>,
    selected: string | null,
  ): HTMLElement {
    const canOpen = expandable(node);
    const row = el("div", {
      class: "tree-row row-select",
      role: "treeitem",
      tabIndex: index === tabStop ? 0 : -1,
      ariaLevel: node.depth + 1,
      ariaSelected: node.path === selected,
      dataset: { index: String(index), path: node.path, kind: node.kind },
    });
    row.style.transform = `translateY(${String(index * ROW)}px)`;
    row.style.setProperty("--depth", String(node.depth));
    const open = canOpen && expandedSet.has(node.path);
    if (canOpen) {
      row.setAttribute("aria-expanded", String(open));
    }
    const twisty = el("span", { class: "tree-twisty", ariaHidden: true });
    if (canOpen) {
      twisty.append(icon(open ? "chevron-down" : "chevron-right", 12));
      twisty.addEventListener("click", (event) => {
        event.stopPropagation();
        activeIndex = index;
        setOpen(node, !open);
      });
    }
    const name = el("span", { class: "tree-name trunc", text: node.name });
    row.append(twisty, name);
    if (!node.config) {
      row.append(el("span", { class: "tree-flag", text: "ro", title: "config false" }));
    }
    if (isKeyLeaf(node)) {
      row.append(el("span", { class: "tree-flag tree-flag-key", text: "key" }));
    }
    if (node.kind === "list" || node.kind === "leaf-list") {
      row.append(el("span", { class: "tree-flag", text: "*", title: node.kind }));
    }
    const type =
      node.type ??
      (node.kind === "list" && node.keys.length > 0 ? `list [${node.keys.join(" ")}]` : node.kind);
    row.append(el("span", { class: "tree-type mono trunc", text: type }));
    row.addEventListener("click", () => {
      activeIndex = index;
      actions.selectNode(node.path);
      renderMirror(true);
      focusRow(index);
    });
    return row;
  }

  function focusRow(index: number): void {
    const row = mirrorInner.querySelector<HTMLElement>(`[data-index="${String(index)}"]`);
    if (row !== null) {
      focusWithoutScroll(row);
    }
  }

  function renderMirror(force: boolean): void {
    if (!active || layout === null) {
      return;
    }
    const total = layout.nodes.length;
    mirrorInner.style.height = `${String(total * ROW)}px`;
    const view = Math.max(ROW * 4, mirror.clientHeight);
    const { start, end } = rowWindow(mirror.scrollTop, view, ROW, total, OVERSCAN);
    if (!force && start === renderedStart && end === renderedEnd) {
      return;
    }
    renderedStart = start;
    renderedEnd = end;
    const focused = document.activeElement;
    const hadFocus = focused instanceof HTMLElement && mirror.contains(focused);
    const state = store.getState();
    // The roving tab stop must stay on a mounted row, or Tab skips the tree.
    const tabStop = activeIndex >= start && activeIndex < end ? activeIndex : start;
    const fragment = document.createDocumentFragment();
    for (let index = start; index < end; index += 1) {
      const node = layout.nodes[index];
      if (node !== undefined) {
        fragment.append(rowFor(node, index, tabStop, state.treeExpanded, state.selection.nodePath));
      }
    }
    mirrorInner.replaceChildren(fragment);
    if (hadFocus) {
      focusRow(tabStop);
    }
  }

  function scrollToRow(index: number): void {
    const top = index * ROW;
    if (top < mirror.scrollTop) {
      mirror.scrollTop = top;
    } else if (top + ROW > mirror.scrollTop + mirror.clientHeight) {
      mirror.scrollTop = top + ROW - mirror.clientHeight;
    }
  }

  function moveTo(index: number): void {
    activeIndex = index;
    scrollToRow(index);
    renderMirror(true);
    focusRow(index);
  }

  on(mirror, "focusin", (event) => {
    const index = event.target instanceof HTMLElement ? event.target.dataset["index"] : undefined;
    if (index !== undefined) {
      activeIndex = Number(index);
    }
  });

  on(mirror, "keydown", (event) => {
    if (layout === null || layout.nodes.length === 0) {
      return;
    }
    const total = layout.nodes.length;
    const node = layout.nodes[activeIndex];
    if (node === undefined) {
      return;
    }
    const open = store.getState().treeExpanded.has(node.path) && expandable(node);
    switch (event.key) {
      case "ArrowDown":
        moveTo(Math.min(total - 1, activeIndex + 1));
        break;
      case "ArrowUp":
        moveTo(Math.max(0, activeIndex - 1));
        break;
      case "Home":
        moveTo(0);
        break;
      case "End":
        moveTo(total - 1);
        break;
      case "ArrowRight":
        if (expandable(node) && !open) {
          setOpen(node, true);
        } else if (unloaded().has(node.path)) {
          // An open branch that is still unloaded had its load fail; retry it.
          actions.loadChildren(node.path);
        } else if (node.hasChildren && activeIndex + 1 < total) {
          moveTo(activeIndex + 1);
        }
        break;
      case "ArrowLeft":
        if (open) {
          setOpen(node, false);
        } else if (node.parentId >= 0) {
          moveTo(node.parentId);
        }
        break;
      case "Enter":
      case " ":
        actions.selectNode(node.path);
        break;
      default:
        return;
    }
    event.preventDefault();
  });

  on(mirror, "scroll", () => {
    if (scrollFrame !== null) {
      return;
    }
    scrollFrame = window.requestAnimationFrame(() => {
      scrollFrame = null;
      renderMirror(false);
    });
  });

  expandAll.addEventListener("click", () => {
    const state = store.getState();
    if (state.tree.status !== "ready") {
      return;
    }
    const expanded: string[] = [];
    for (const node of state.tree.data.nodes.values()) {
      if (node.children > 0 && node.kind !== "choice" && !state.tree.data.unloaded.has(node.path)) {
        expanded.push(node.path);
      }
    }
    actions.setExpanded(expanded);
    announce("expanded every loaded branch");
  });
  collapseAll.addEventListener("click", () => {
    actions.setExpanded([]);
    mirror.scrollTop = 0;
    announce("collapsed to module roots");
  });

  // ---- path combobox -----------------------------------------------------------------
  function indexFor(state: AppState): PathIndex | null {
    if (state.tree.status !== "ready") {
      return null;
    }
    if (pathIndex === null || pathIndex.tree !== state.tree.data) {
      const byBareGnmi = new Map<string, string>();
      const complete = buildCompletionIndex(state.tree.data.nodes.values());
      for (const row of complete.nodes) {
        byBareGnmi.set(stripKeys(row.gnmi_path), row.path);
      }
      pathIndex = {
        tree: state.tree.data,
        complete,
        byBareGnmi,
      };
    }
    return pathIndex;
  }

  /** A display path, gNMI path (keyed or not), or null when nothing local matches. */
  function resolvePath(value: string): string | null {
    const index = indexFor(store.getState());
    if (index === null) {
      return null;
    }
    if (index.tree.nodes.has(value)) {
      return value;
    }
    return index.complete.byGnmi.get(value)?.path ?? index.byBareGnmi.get(stripKeys(value)) ?? null;
  }

  function candidatesFor(value: string): PathCandidate[] {
    const index = indexFor(store.getState());
    if (index === null) {
      return [];
    }
    if (!value.startsWith("/")) {
      return completePath(index.complete, value, OPTION_LIMIT);
    }
    const needle = value.toLowerCase();
    const prefix: PathCandidate[] = [];
    const inner: PathCandidate[] = [];
    for (const row of index.tree.nodes.values()) {
      const lower = row.path.toLowerCase();
      const bucket = lower.startsWith(needle) ? prefix : lower.includes(needle) ? inner : null;
      if (bucket === null || bucket.length >= OPTION_LIMIT) {
        continue;
      }
      bucket.push({
        path: row.path,
        label: row.path,
        detail: row.type === null ? row.kind : `${row.kind} · ${row.type}`,
        kind: row.kind,
        config: row.config,
      });
      if (prefix.length >= OPTION_LIMIT) {
        break;
      }
    }
    return [...prefix, ...inner].slice(0, OPTION_LIMIT);
  }

  function closeOptions(): void {
    pop.hidden = true;
    pathInput.setAttribute("aria-expanded", "false");
    pathInput.removeAttribute("aria-activedescendant");
    optionIndex = -1;
  }

  function renderOptions(): void {
    options = candidatesFor(pathInput.value.trim());
    if (options.length === 0 || document.activeElement !== pathInput) {
      closeOptions();
      return;
    }
    optionIndex = Math.min(optionIndex, options.length - 1);
    listbox.replaceChildren(
      ...options.map((option, index) => {
        const item = el("li", {
          class: "path-option",
          id: `schema-path-option-${String(index)}`,
          role: "option",
          ariaSelected: index === optionIndex,
        });
        item.append(
          el("span", { class: "mono trunc path-option-label", text: option.label }),
          el("span", { class: "path-option-detail trunc", text: option.detail }),
        );
        item.addEventListener("pointerdown", (event) => {
          event.preventDefault();
          pick(option);
        });
        return item;
      }),
    );
    pop.hidden = false;
    pathInput.setAttribute("aria-expanded", "true");
    if (optionIndex >= 0) {
      pathInput.setAttribute("aria-activedescendant", `schema-path-option-${String(optionIndex)}`);
      listbox.children[optionIndex]?.scrollIntoView({ block: "nearest" });
    } else {
      pathInput.removeAttribute("aria-activedescendant");
    }
  }

  function pick(option: PathCandidate): void {
    pathInput.value = option.path;
    optionIndex = -1;
    if (resolvePath(option.path) !== null) {
      go();
    } else {
      renderOptions();
    }
  }

  function go(): void {
    const value = pathInput.value.trim();
    closeOptions();
    if (value.length === 0) {
      return;
    }
    const path = resolvePath(value) ?? value;
    pathInput.value = path;
    // An unknown path still goes to the server, which answers with the error
    // the stage renders inline (Clear path / Retry).
    actions.focusPath(path);
  }

  pathInput.addEventListener("input", () => {
    optionIndex = -1;
    pathInput.removeAttribute("aria-invalid");
    renderOptions();
  });
  pathInput.addEventListener("focus", () => {
    renderOptions();
  });
  pathInput.addEventListener("blur", () => {
    closeOptions();
  });
  pathInput.addEventListener("keydown", (event) => {
    const open = !pop.hidden && options.length > 0;
    switch (event.key) {
      case "ArrowDown":
      case "ArrowUp":
        event.preventDefault();
        if (!open) {
          renderOptions();
          return;
        }
        optionIndex =
          event.key === "ArrowDown"
            ? (optionIndex + 1) % options.length
            : (optionIndex <= 0 ? options.length : optionIndex) - 1;
        renderOptions();
        return;
      case "Enter": {
        event.preventDefault();
        const option = open && optionIndex >= 0 ? options[optionIndex] : undefined;
        if (option === undefined) {
          go();
        } else {
          pick(option);
        }
        return;
      }
      case "Tab": {
        const option = open ? options[Math.max(0, optionIndex)] : undefined;
        if (option !== undefined && option.path !== pathInput.value) {
          event.preventDefault();
          pathInput.value = option.path;
          optionIndex = -1;
          renderOptions();
        }
        return;
      }
      case "Escape":
        event.preventDefault();
        if (open) {
          closeOptions();
        } else {
          pathInput.value = selectedPath() ?? "";
        }
        return;
      default:
        return;
    }
  });

  // ---- filters ------------------------------------------------------------------------
  moduleSelect.addEventListener("change", () => {
    actions.setSchemaFilter({
      module: moduleSelect.value.length === 0 ? null : moduleSelect.value,
      kind: store.getState().schemaFilter.kind,
    });
  });
  kindSelect.addEventListener("change", () => {
    const value = KINDS.find((kind) => kind === kindSelect.value) ?? null;
    actions.setSchemaFilter({ module: store.getState().schemaFilter.module, kind: value });
  });

  function renderHeader(state: AppState): void {
    if (state.schema.status === "ready") {
      const signature = `${String(state.schema.data.schema_id)}:${state.schema.data.etag}`;
      if (signature !== moduleSignature) {
        moduleSignature = signature;
        moduleSelect.replaceChildren(el("option", { text: "All modules", value: "" }));
        for (const module of state.schema.data.modules) {
          moduleSelect.append(el("option", { text: module.name, value: module.name }));
        }
      }
    }
    moduleSelect.value = state.schemaFilter.module ?? "";
    kindSelect.value = state.schemaFilter.kind ?? "";
    const path = state.selection.nodePath;
    if (document.activeElement !== pathInput) {
      pathInput.value = path ?? "";
    }
  }

  // ---- tree states ----------------------------------------------------------------------
  function renderTreeState(state: AppState): void {
    let content: HTMLElement | null = null;
    if (state.tree.status === "loading" || state.tree.status === "idle") {
      content = el("p", { class: "tree-note", text: "Crawling the compiled schema…" });
      mirror.setAttribute("aria-busy", "true");
    } else {
      mirror.removeAttribute("aria-busy");
      if (state.tree.status === "error") {
        const retry = el("button", { class: "btn", type: "button", text: "Retry" });
        retry.addEventListener("click", () => {
          defaultTried = false;
          actions.loadTree();
        });
        const { code, message } = state.tree.error;
        content = code === "SCHEMA_CHANGED"
          ? emptyPanel("Schema changed", message, [retry])
          : emptyPanel("Schema tree failed", `${code}: ${message}`, [retry]);
      } else if (layout !== null && layout.visible === 0) {
        const clear = el("button", { class: "btn", type: "button", text: "Clear filters" });
        clear.addEventListener("click", () => {
          actions.setSchemaFilter({ module: null, kind: null });
        });
        content = emptyPanel("No nodes match", "Nothing in the compiled schema matches this module and kind.", [clear]);
      }
    }
    treeState.hidden = content === null;
    mirror.hidden = content !== null;
    treeState.replaceChildren(...(content === null ? [] : [content]));
  }

  // ---- spec -------------------------------------------------------------------------------
  function fact(label: string, value: string, mono = true): HTMLElement {
    const item = el("div", { class: "spec-fact" });
    item.append(
      el("dt", { class: "spec-fact-label", text: label }),
      el("dd", { class: mono ? "spec-fact-value mono" : "spec-fact-value", text: value }),
    );
    return item;
  }

  function section(title: string, ...children: Node[]): HTMLElement {
    const box = el("section", { class: "spec-section" });
    box.append(sectionLabel(title, "h3"), ...children);
    return box;
  }

  function constraintItem(kind: string, expression: string, reason: string | null): HTMLElement {
    const item = el("li", { class: reason === null ? "spec-constraint" : "spec-constraint unverifiable-rule" });
    const head = el("div", { class: "spec-constraint-head" });
    if (reason === null) {
      head.append(el("span", { text: kind }));
    } else {
      head.append(el("span", { class: "tone-unverifiable mono", text: "? unverifiable" }), el("span", { text: `· ${kind}` }));
    }
    item.append(head);
    if (expression.length > 0) {
      item.append(el("code", { class: "spec-code mono", text: expression }));
    }
    if (reason !== null) {
      item.append(el("p", { class: "spec-reason", text: reason }));
    }
    return item;
  }

  function watchInGnmi(path: string): void {
    const draft = store.getState().telemetryDraft;
    const first = draft.paths[0] ?? DEFAULT_SUBSCRIPTION;
    actions.setTelemetryDraft({ paths: [{ ...first, path }, ...draft.paths.slice(1)] });
    ctx.navigate({ view: "gnmi", target: null });
  }

  // Older node responses omit key metadata. The tree still lists keys in schema order.
  function ancestorKeys(steps: string[]): SchemaPathKey[] {
    const rows = indexFor(store.getState())?.complete.byGnmi;
    const keys: SchemaPathKey[] = [];
    for (let index = 1; index < steps.length - 1; index += 1) {
      const parent = rows?.get(steps.slice(0, index + 1).join("/"));
      for (const name of parent?.keys ?? []) {
        keys.push({ step: index - 1, name });
      }
    }
    return keys;
  }

  let watchDialog: DialogHandle | null = null;

  function watchNode(detail: SchemaNodeDetail): void {
    const steps = detail.gnmi_path.split("/");
    const keys = detail.required_keys ?? ancestorKeys(steps);
    if (keys.length === 0) {
      watchInGnmi(detail.gnmi_path);
      return;
    }

    const form = el("form", { class: "watch-keys" });
    form.append(el("p", { class: "dialog-note mono", text: detail.gnmi_path }));
    const fields = keys.map(({ step, name, allow_empty }) => {
      const input = el("input", { class: "input mono", attrs: { spellcheck: "false" } });
      input.required = allow_empty === false;
      const index = step + 1; // The origin precedes the first slash.
      form.append(el("label", { class: "field" }, [`${steps[index]} / ${name}`, input]));
      return { index, name, input };
    });
    const cancel = el("button", { class: "btn", type: "button", text: "Cancel" });
    const submit = el("button", { class: "btn btn-primary", type: "submit", text: "Watch in gNMI" });
    form.append(el("div", { class: "dialog-actions" }, [cancel, submit]));
    const dialog = openDialog({
      title: "List keys",
      content: form,
      initialFocus: fields[0]?.input ?? cancel,
      onClose() {
        watchDialog = null;
      },
    });
    watchDialog = dialog;
    cancel.addEventListener("click", () => dialog.close());
    form.addEventListener("submit", (event) => {
      event.preventDefault();
      for (const { index, name, input } of fields) {
        steps[index] += `[${name}=${encodeKeyValue(input.value)}]`;
      }
      dialog.close();
      watchInGnmi(steps.join("/"));
    });
  }

  function renderDetail(detail: SchemaNodeDetail): void {
    const crumbRow = el("div", { class: "spec-crumbs" });
    const crumbs = el("nav", { class: "spec-crumb mono", ariaLabel: "Ancestors" });
    const segments = detail.path.split("/").filter((segment) => segment.length > 0);
    let prefix = "";
    segments.slice(0, -1).forEach((segment, index) => {
      prefix += `/${segment}`;
      const target = prefix;
      if (index > 0) {
        crumbs.append(el("span", { class: "spec-crumb-sep", ariaHidden: true, text: "›" }));
      }
      const link = el("button", {
        class: "btn-link spec-crumb-link",
        type: "button",
        text: segment.includes(":") ? segment.slice(segment.indexOf(":") + 1) : segment,
      });
      link.addEventListener("click", () => {
        actions.selectNode(target);
      });
      crumbs.append(link);
    });
    crumbRow.append(crumbs);
    if (detail.gnmi_path) {
      const watch = el("button", { class: "btn btn-link spec-watch", type: "button", text: "Watch in gNMI →" });
      watch.addEventListener("click", () => watchNode(detail));
      crumbRow.append(watch);
    }

    const hero = el("div", { class: "spec-hero" });
    hero.append(el("h2", { class: "spec-name mono", text: detail.name }));
    const meta = [
      detail.kind,
      detail.type?.name ?? null,
      detail.config ? "config true" : "config false",
      detail.mandatory ? "mandatory" : null,
      detail.key ? "key" : null,
      detail.presence ? "presence" : null,
    ].filter((item): item is string => item !== null);
    hero.append(el("span", { class: "spec-meta mono", text: meta.join(" · ") }));
    const module = el("p", { class: "spec-module" });
    module.append(
      "Module ",
      el("span", { class: "mono", text: detail.module ?? "—" }),
      detail.revision === null ? "" : ` · revision ${detail.revision}`,
      detail.namespace === null ? "" : ` · ${detail.namespace}`,
    );

    const paths = el("dl", { class: "spec-paths" });
    for (const [label, value] of [["Display", detail.path], ["gNMI", detail.gnmi_path]] as const) {
      if (!value) {
        continue;
      }
      const row = el("div", { class: "spec-path" });
      // A <dl> row may only hold dt/dd, so the copy action lives in the dd.
      const dd = el("dd", { class: "spec-path-value" });
      dd.append(el("span", { class: "mono trunc", text: value, title: value }), copyButton("Copy", () => value));
      row.append(el("dt", { class: "spec-fact-label", text: label }), dd);
      paths.append(row);
    }

    const grid = el("dl", { class: "spec-grid" });
    const type = detail.type;
    if (type !== null) {
      grid.append(fact("Base type", type.base));
      if (type.name !== type.base) grid.append(fact("Type", type.name));
      if (type.ranges.length > 0) grid.append(fact("Range", intervals(type.ranges, type.fraction_digits)));
      if (restrictsLength(type.lengths)) grid.append(fact("Length", intervals(type.lengths)));
      if (type.fraction_digits > 0) grid.append(fact("Fraction digits", String(type.fraction_digits)));
      if (type.enums.length > 0) grid.append(fact("Enum", type.enums.map((item) => item.name).join(", ")));
      if (type.bits.length > 0) grid.append(fact("Bits", type.bits.map((item) => `${item.name}:${String(item.position)}`).join(", ")));
      if (type.union_members.length > 0) grid.append(fact("Union", type.union_members.join(" | ")));
      if (type.leafref !== null) {
        grid.append(fact("Leafref", type.leafref), fact("Require instance", String(type.require_instance)));
      }
      for (const pattern of type.patterns.filter((item) => item.supported)) {
        grid.append(fact(pattern.invert ? "Pattern (invert)" : "Pattern", pattern.expression));
      }
    }
    if (detail.keys.length > 0) grid.append(fact("Keys", detail.keys.join(" ")));
    if (detail.defaults !== null && detail.defaults.length > 0) grid.append(fact("Default", detail.defaults.join(", ")));
    if (detail.children > 0) grid.append(fact("Children", formatCount(detail.children)));
    grid.append(fact("Defined in", `${detail.module ?? "unknown"}.yang:${String(detail.line)}:${String(detail.column)}`));

    const constraints = el("ul", { class: "spec-constraints" });
    detail.constraints.forEach((constraint: SchemaConstraint) => {
      constraints.append(
        constraintItem(
          `${constraint.kind} (XPath)`,
          constraint.expression,
          constraint.support.supported ? null : constraint.support.reason ?? "outside the locally modelled subset",
        ),
      );
    });
    for (const pattern of type?.patterns.filter((item) => !item.supported) ?? []) {
      constraints.append(constraintItem("pattern", pattern.expression, "regex outside the locally modelled pattern subset"));
    }
    for (const note of type?.unsupported ?? []) {
      constraints.append(constraintItem("type restriction", "", note));
    }
    if (detail.unverifiable !== null) {
      constraints.append(
        constraintItem(
          `statement at ${String(detail.unverifiable.line)}:${String(detail.unverifiable.column)}`,
          "",
          detail.unverifiable.reason,
        ),
      );
    }
    const constraintBody: Node =
      constraints.children.length === 0
        ? el("p", { class: "spec-empty", text: "No must or when constraints." })
        : constraints;

    spec.replaceChildren(
      crumbRow,
      hero,
      module,
      section("Paths", paths),
      section("Type & Restrictions", grid),
      section("Constraints", constraintBody),
    );
  }

  function renderSpec(state: AppState): void {
    const path = state.selection.nodePath;
    if (path === null) {
      lastDetail = null;
      spec.replaceChildren(emptyPanel("No node selected", "Pick a node in the tree, or type a display or gNMI path above."));
      return;
    }
    if (state.node.status === "ready") {
      lastDetail = state.node.data;
      pathInput.removeAttribute("aria-invalid");
      renderDetail(state.node.data);
      return;
    }
    if (state.node.status === "error") {
      lastDetail = null;
      if (pathInput.value.trim() === path) {
        pathInput.setAttribute("aria-invalid", "true");
      }
      const clear = el("button", { class: "btn", type: "button", text: "Clear path" });
      clear.addEventListener("click", () => {
        pathInput.value = "";
        pathInput.removeAttribute("aria-invalid");
        actions.selectNode(null);
        ctx.navigate({ view: "schema", target: null });
        pathInput.focus();
      });
      const retry = el("button", { class: "btn", type: "button", text: "Retry" });
      retry.addEventListener("click", () => {
        actions.focusPath(path);
      });
      const panel = emptyPanel(
        "Path did not resolve",
        `${path} — ${state.node.error.code}: ${state.node.error.message}`,
        [clear, retry],
      );
      panel.classList.add("schema-error");
      panel.setAttribute("role", "alert");
      spec.replaceChildren(panel);
      return;
    }
    // Loading: keep the previous spec in place rather than flashing a blank.
    if (lastDetail === null || lastDetail.path !== path) {
      spec.replaceChildren(el("p", { class: "spec-loading", ariaBusy: true, text: `Loading ${path}…` }));
    }
  }

  // ---- store --------------------------------------------------------------------------------
  function ensureDefaultSelection(state: AppState): void {
    if (defaultTried || state.tree.status !== "ready") {
      return;
    }
    defaultTried = true;
    if (state.selection.nodePath !== null) {
      return;
    }
    const preferred = state.tree.data.nodes.has(DEFAULT_PATH) ? DEFAULT_PATH : state.tree.data.roots[0];
    if (preferred !== undefined) {
      actions.selectNode(preferred);
    }
  }

  function render(state: AppState): void {
    const tree = state.tree.status === "ready" ? state.tree.data : null;
    if (tree !== lastTree || state.treeExpanded !== lastExpanded || state.schemaFilter !== lastFilter) {
      lastTree = tree;
      lastExpanded = state.treeExpanded;
      lastFilter = state.schemaFilter;
      buildLayout(state);
    }
    renderHeader(state);
    renderTreeState(state);
    const path = state.selection.nodePath;
    if (path !== lastSelection) {
      lastSelection = path;
      const id = path === null || layout === null ? undefined : layout.byPath.get(path);
      if (id !== undefined) {
        activeIndex = id;
        scrollToRow(id);
        ensureCentred(path ?? "");
      }
      renderMirror(true);
    }
    if (chainFor !== path) {
      refreshChain();
    }
    if (state.node !== lastNode || path !== lastSpecPath) {
      lastNode = state.node;
      lastSpecPath = path;
      renderSpec(state);
    }
    ensureDefaultSelection(state);
    host.requestDraw();
  }

  store.subscribe((state) => {
    if (active) {
      render(state);
    }
  });

  host.onResize(() => {
    renderMirror(true);
  });

  return {
    id: "schema",
    element: root,
    activate() {
      active = true;
      defaultTried = false;
      lastNode = null;
      lastSpecPath = undefined;
      palette = readCanvasPalette();
      host.refresh();
      render(store.getState());
      renderMirror(true);
    },
    deactivate() {
      active = false;
      watchDialog?.close();
      closeOptions();
    },
  };
}
