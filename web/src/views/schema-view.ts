/**
 * Schema scene: a deterministic canvas tree, a virtualized DOM mirror for the
 * keyboard, a module/kind filter, a path bar, and the node inspector.
 */

import type { NodeKind, SchemaNodeDetail } from "../api/types";
import { buildSpatialIndex, createHoverMask, edgeAt, markNeighbourhood, nodeAt } from "../canvas/hit.ts";
import type { CameraController } from "../canvas/camera";
import { createCameraController } from "../canvas/camera.ts";
import { createCanvasHost, type CanvasHost } from "../canvas/dpr.ts";
import {
  emptyStats,
  buildSchemaLayout,
  drawSchemaTree,
  type DrawStats,
  type LayoutNode,
  type TreeLayout,
} from "../canvas/schema-tree";
import { measureText } from "../canvas/text.ts";
import { badge, configBadge, kindBadge } from "../ui/badge.ts";
import { button, iconButton } from "../ui/button.ts";
import { icon } from "../ui/icon.ts";
import { attachTooltip } from "../ui/tooltip.ts";
import { el, focusWithoutScroll, isTextEntry, on } from "../util/dom.ts";
import {
  formatCount,
  formatLineColumn,
  plural,
} from "../util/fmt";
import type { AppState } from "../store/store";
import {
  emptyPanel,
  inspectorSection,
  type View,
  type ViewContext,
} from "./shared";

const DEFAULT_PATH = "/port:sonic-port/PORT/PORT_LIST/mtu";
const RECOVERY_MODULE = "yang/corpus/valid/minimal.yang";
const MIRROR_ROW = 22;
const MIRROR_OVERSCAN = 8;
const KIND_OPTIONS: readonly { value: NodeKind | ""; label: string }[] = [
  { value: "", label: "all kinds" },
  { value: "container", label: "container" },
  { value: "list", label: "list" },
  { value: "leaf", label: "leaf" },
  { value: "leaf-list", label: "leaf-list" },
  { value: "choice", label: "choice" },
  { value: "case", label: "case" },
  { value: "anydata", label: "anydata" },
  { value: "anyxml", label: "anyxml" },
];

function skeletonRows(count: number): HTMLElement {
  const box = el("div", { class: "skeleton-stack", ariaHidden: true });
  for (let index = 0; index < count; index += 1) {
    box.append(el("div", { class: "skeleton-row" }));
  }
  return box;
}

export function createSchemaView(context: ViewContext): View {
  const { store, actions, revealInspector } = context;
  const root = el("section", { class: "view schema-view" });
  const inspector = el("div", { class: "inspector-scene" });

  // ---- toolbar ----------------------------------------------------------
  const header = el("div", { class: "view-toolbar" });
  const titleGroup = el("div", { class: "view-title-group" });
  titleGroup.append(el("h1", { class: "view-title", text: "schema" }));
  const subtitle = el("span", { class: "view-sub", text: "compiled schema" });
  titleGroup.append(subtitle);
  header.append(titleGroup);

  const tools = el("div", { class: "toolbar-controls" });
  const moduleSelect = el("select", { class: "select", ariaLabel: "filter by module" });
  const kindSelect = el("select", { class: "select", ariaLabel: "filter by node kind" });
  for (const option of KIND_OPTIONS) {
    const item = el("option", { text: option.label });
    item.value = option.value;
    kindSelect.append(item);
  }
  const moduleControl = el("label", { class: "control" });
  moduleControl.append(el("span", { class: "control-label", text: "module" }));
  moduleControl.append(moduleSelect);
  const kindControl = el("label", { class: "control" });
  kindControl.append(el("span", { class: "control-label", text: "kind" }));
  kindControl.append(kindSelect);
  const fitButton = button("fit", () => {
    camera.fit(40);
    actions.announceStatus("fitted schema tree");
  }, { className: "btn-small canvas-control", iconName: "fit" });
  const oneButton = button("1:1", () => {
    centreSelection(1);
  }, { className: "btn-small canvas-control" });
  const expandButton = button("expand", () => {
    const state = store.getState();
    if (state.tree.status !== "ready") {
      return;
    }
    const expanded = new Set<string>();
    for (const node of state.tree.data.nodes.values()) {
      if (node.children > 0 && node.kind !== "choice") {
        expanded.add(node.path);
      }
    }
    actions.setExpanded(expanded);
    actions.announceStatus("expanded every container");
  }, { className: "btn-small tree-bulk-control" });
  const collapseButton = button("collapse", () => {
    actions.setExpanded(new Set<string>());
    actions.announceStatus("collapsed to module roots");
  }, { className: "btn-small tree-bulk-control" });
  const cappedBadge = badge("crawl capped", "major");
  cappedBadge.classList.add("capped-badge");
  cappedBadge.title = "the tree crawl stopped at its 6,000-node bound";
  cappedBadge.hidden = true;
  const outlineButton = iconButton("list", "toggle outline", () => {
    const open = !outline.classList.contains("is-open");
    outline.classList.toggle("is-open", open);
    outlineButton.setAttribute("aria-pressed", String(open));
  }, { className: "btn-small outline-toggle" });
  outlineButton.setAttribute("aria-pressed", "false");
  outlineButton.setAttribute("aria-controls", "schema-outline");
  tools.append(
    moduleControl,
    kindControl,
    fitButton,
    oneButton,
    expandButton,
    collapseButton,
    cappedBadge,
    outlineButton,
  );
  header.append(tools);

  // ---- path bar ---------------------------------------------------------
  const pathBar = el("div", { class: "path-bar" });
  pathBar.append(el("span", { class: "path-bar-label", text: "path" }));
  const pathInput = el("input", {
    class: "input path-input",
    ariaLabel: "schema path",
    placeholder: "/port:sonic-port/PORT/PORT_LIST/mtu",
    attrs: { type: "text", spellcheck: "false", autocomplete: "off", list: "schema-path-list" },
  });
  const pathList = el("datalist", { id: "schema-path-list" });
  const goButton = button("go", () => {
    goToPath();
  }, { variant: "ghost" });
  const pathHint = el("span", { class: "path-bar-hint", text: "enter selects a display path" });
  pathBar.append(pathInput, goButton, pathHint, pathList);

  // ---- canvas -----------------------------------------------------------
  const split = el("div", { class: "schema-split" });
  const canvasWrap = el("div", { class: "schema-canvas-wrap" });
  const host: CanvasHost = createCanvasHost({
    className: "schema-canvas",
    label: "schema tree canvas",
    keys: "arrows pan, plus and minus zoom, 0 fit, 1 one to one, enter expand",
  });
  canvasWrap.append(host.root);

  const hud = el("div", { class: "canvas-hud" });
  const hudZoom = el("span", { class: "hud-item mono", text: "1.00\u00d7" });
  const hudLod = el("span", { class: "hud-item", text: "labels" });
  const hudDrawn = el("span", { class: "hud-item mono", text: "0/0" });
  const hudFrame = el("span", { class: "hud-item mono", text: "\u2014" });
  hud.append(hudZoom, hudLod, hudDrawn, hudFrame);
  const hudHint = el("div", { class: "canvas-hint", text: "drag to pan \u00b7 wheel to zoom \u00b7 0 fits" });
  const selectionChip = el("div", { class: "canvas-selection mono", hidden: true });
  canvasWrap.append(hud, hudHint, selectionChip);

  /*
   * The required states live over the whole split, not inside the canvas wrap:
   * below 600 the wrap is hidden and the outline is the only surface, so an
   * overlay nested in the wrap would be hidden with it.
   */
  const overlay = el("div", { class: "canvas-overlay", hidden: true });

  // ---- outline ----------------------------------------------------------
  const outline = el("aside", {
    class: "schema-outline",
    id: "schema-outline",
    attrs: { "aria-label": "schema outline" },
  });
  const outlineHead = el("div", { class: "outline-head" });
  outlineHead.append(el("span", { class: "rail-label", text: "outline" }));
  const outlineCount = el("span", { class: "outline-count mono", text: "0" });
  const outlineClose = iconButton("close", "close outline", () => {
    outline.classList.remove("is-open");
    outlineButton.setAttribute("aria-pressed", "false");
  outlineButton.setAttribute("aria-controls", "schema-outline");
    focusWithoutScroll(outlineButton);
  }, { className: "outline-close" });
  outlineHead.append(outlineCount, outlineClose);
  const mirror = el("div", {
    class: "tree-mirror",
    role: "tree",
    ariaLabel: "schema tree outline",
    attrs: { "aria-multiselectable": "false" },
  });
  const mirrorInner = el("div", { class: "tree-mirror-inner" });
  mirror.append(mirrorInner);
  outline.append(outlineHead, mirror);
  split.append(canvasWrap, outline, overlay);
  root.append(header, pathBar, split);

  // ---- state ------------------------------------------------------------
  let active = false;
  let layout: TreeLayout | null = null;
  let spatial = buildSpatialIndex([], []);
  let hoverMask = createHoverMask(spatial);
  let hoveredPath: string | null = null;
  let hoveredId = -1;
  let lastTree: unknown = null;
  let lastExpanded: unknown = null;
  let lastFilter: unknown = null;
  let activeIndex = 0;
  let renderedStart = -1;
  let renderedEnd = -1;
  let mirrorScrollHandle: number | null = null;
  let hudTimer: number | null = null;
  let defaultTried = false;
  let centredFor: string | null = null;
  let lastDetail: SchemaNodeDetail | null = null;
  let lastSelection: string | null = null;
  let lastErrorRevealed: string | null = null;
  let moduleSignature = "";
  let pathSignature = "";
  const stats: DrawStats = emptyStats();

  const measure = (text: string, font: string): number => measureText(host.ctx, text, font);

  const camera: CameraController = createCameraController({
    host: host.root,
    getSize: () => ({ width: host.size().width, height: host.size().height }),
    onChange: () => {
      host.root.dataset["camera"] =
        `${camera.camera.x.toFixed(1)},${camera.camera.y.toFixed(1)},${camera.camera.scale.toFixed(3)}`;
      host.requestDraw();
      updateHud();
    },
    onScale: (scale) => {
      hudZoom.textContent = `${scale.toFixed(2)}\u00d7`;
      host.root.dataset["zoom"] = scale.toFixed(3);
      host.requestDraw();
      updateHud();
    },
  });

  const selectedPath = (): string | null => store.getState().selection.nodePath;

  function updateHud(): void {
    if (!active) {
      return;
    }
    hudZoom.textContent = `${camera.camera.scale.toFixed(2)}\u00d7`;
    const lod =
      camera.camera.scale < 0.3
        ? "depth bands"
        : camera.camera.scale < 0.6
          ? "marks"
          : camera.camera.scale < 1
            ? "boxes"
            : stats.sampled
              ? `labels ${String(stats.drawn)}/${String(stats.visible)}`
              : "labels";
    hudLod.textContent = stats.sampled
      ? `sampled ${String(stats.drawn)} of ${String(stats.visible)}`
      : lod;
    hudDrawn.textContent = `${String(stats.drawn)}/${String(stats.visible)}`;
    host.root.dataset["drawn"] = String(stats.drawn);
    host.root.dataset["visible"] = String(stats.visible);
    host.root.dataset["inView"] = String(stats.inView);
    host.root.dataset["strideDropped"] = String(stats.strideDropped);
    hudFrame.textContent = `${host.lastFrameMs().toFixed(2)} ms`;
    if (layout !== null && layout.visible > 0) {
      const state = store.getState();
      const count = state.schema.status === "ready"
        ? `${plural(state.schema.data.module_count, "module", "modules")} \u00b7 ${plural(state.schema.data.node_count, "node", "nodes")}`
        : "compiled schema";
      subtitle.textContent = `${count} \u00b7 ${formatCount(layout.visible)} visible`;
    }
  }

  function buildLayout(): void {
    const state = store.getState();
    if (state.tree.status !== "ready") {
      layout = null;
      return;
    }
    const firstLayout = layout === null;
    layout = buildSchemaLayout(
      state.tree.data,
      state.treeExpanded,
      state.schemaFilter,
      measure,
    );
    spatial = buildSpatialIndex(layout.hitNodes, layout.edges);
    hoverMask = createHoverMask(spatial);
    camera.setBounds(layout.bounds);
    renderedStart = -1;
    renderedEnd = -1;
    if (outlineCount !== null) {
      outlineCount.textContent = `${formatCount(layout.visible)} / ${formatCount(layout.totalIncluded)}`;
    }
    const selected = selectedPath();
    const selectedId = selected === null ? undefined : layout.byPath.get(selected);
    if (selectedId !== undefined) {
      activeIndex = selectedId;
    } else if (activeIndex >= layout.nodes.length) {
      activeIndex = Math.max(0, layout.nodes.length - 1);
    }
    if (firstLayout) {
      camera.setView(16, 12, 1);
    }
    host.requestDraw();
    renderMirror(true);
    updateSelectionChip(selected);
    if (selected !== null) {
      ensureCentred(selected);
    }
  }

  function updateSelectionChip(path: string | null): void {
    if (path === null) {
      selectionChip.hidden = true;
      selectionChip.textContent = "";
      return;
    }
    selectionChip.hidden = false;
    selectionChip.textContent = path;
    selectionChip.title = path;
  }

  function ensureCentred(path: string): void {
    if (layout === null || path === centredFor) {
      return;
    }
    const id = layout.byPath.get(path);
    if (id === undefined) {
      return;
    }
    const node = layout.nodes[id];
    if (node === undefined) {
      return;
    }
    const screen = camera.worldToScreen(node.x, node.y);
    const width = host.size().width;
    const height = host.size().height;
    if (
      screen.x < 64 ||
      screen.x > width - 64 ||
      screen.y < 80 ||
      screen.y > height - 72 ||
      camera.camera.scale < 0.55
    ) {
      camera.centreOn(node.x, node.y, Math.max(1, camera.camera.scale));
      centredFor = path;
    }
  }

  function centreSelection(scale: number): void {
    const path = selectedPath();
    if (layout === null || path === null) {
      camera.setView(24, 24, scale);
      actions.announceStatus("camera at one to one");
      return;
    }
    const id = layout.byPath.get(path);
    const node = id === undefined ? undefined : layout.nodes[id];
    if (node === undefined) {
      camera.setView(24, 24, scale);
      return;
    }
    camera.centreOn(node.x, node.y, scale);
    centredFor = path;
    actions.announceStatus(`centred ${path}`);
  }

  function goToPath(): void {
    const value = pathInput.value.trim();
    if (value.length === 0) {
      actions.selectNode(null);
      return;
    }
    const state = store.getState();
    if (state.tree.status === "ready" && state.tree.data.nodes.has(value)) {
      actions.focusPath(value);
      ensureCentred(value);
      revealInspector();
    } else {
      actions.selectNode(value);
      revealInspector();
    }
  }

  // ---- canvas interaction ----------------------------------------------
  host.onDraw((frame) => {
    if (!active || layout === null) {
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
      selectedPath(),
      hoveredPath,
      stats,
    );
  });

  on(host.root, "mousemove", (event) => {
    if (layout === null || camera.camera.scale < 0.3) {
      return;
    }
    const rect = host.root.getBoundingClientRect();
    const world = camera.screenToWorld(event.clientX - rect.left, event.clientY - rect.top);
    const id = nodeAt(spatial, world.x, world.y);
    let next: string | null = null;
    let nextId = -1;
    if (id >= 0) {
      nextId = id;
      const node = layout.nodes[id];
      next = node?.path ?? null;
    } else if (hoveredId >= 0) {
      markNeighbourhood(spatial, hoveredId, 2, hoverMask);
      const edge = edgeAt(spatial, world.x, world.y, hoverMask);
      if (edge >= 0) {
        const target = layout.edges[edge];
        const child = target === undefined ? undefined : layout.nodes[target.to];
        next = child?.path ?? null;
        nextId = child?.id ?? -1;
      }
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
    const rect = host.root.getBoundingClientRect();
    const world = camera.screenToWorld(event.clientX - rect.left, event.clientY - rect.top);
    const id = nodeAt(spatial, world.x, world.y);
    if (id < 0) {
      return;
    }
    const node = layout.nodes[id];
    if (node === undefined) {
      return;
    }
    const localX = world.x - (node.x - node.w / 2);
    if (node.hasChildren && localX > node.w - 24) {
      actions.toggleNode(node.path);
    } else {
      actions.selectNode(node.path);
      revealInspector();
    }
  });

  on(host.root, "dblclick", (event) => {
    event.preventDefault();
    if (layout === null || camera.camera.scale < 0.3) {
      camera.fit(40);
      return;
    }
    const rect = host.root.getBoundingClientRect();
    const world = camera.screenToWorld(event.clientX - rect.left, event.clientY - rect.top);
    const id = nodeAt(spatial, world.x, world.y);
    if (id < 0) {
      camera.fit(40);
      return;
    }
    const node = layout.nodes[id];
    if (node !== undefined) {
      actions.toggleNode(node.path);
      actions.selectNode(node.path);
    }
  });

  on(host.root, "keydown", (event) => {
    if (isTextEntry(event.target)) {
      return;
    }
    const step = event.shiftKey ? 120 : 40;
    switch (event.key) {
      case "ArrowLeft":
        event.preventDefault();
        camera.panBy(step, 0);
        break;
      case "ArrowRight":
        event.preventDefault();
        camera.panBy(-step, 0);
        break;
      case "ArrowUp":
        event.preventDefault();
        camera.panBy(0, step);
        break;
      case "ArrowDown":
        event.preventDefault();
        camera.panBy(0, -step);
        break;
      case "+":
      case "=": {
        event.preventDefault();
        const size = host.size();
        camera.zoomAt(size.width / 2, size.height / 2, 1.2);
        break;
      }
      case "-":
      case "_": {
        event.preventDefault();
        const size = host.size();
        camera.zoomAt(size.width / 2, size.height / 2, 1 / 1.2);
        break;
      }
      case "0":
        event.preventDefault();
        camera.fit(40);
        break;
      case "1":
        event.preventDefault();
        centreSelection(1);
        break;
      case "Enter":
      case " ": {
        event.preventDefault();
        const path = selectedPath();
        if (path !== null) {
          actions.toggleNode(path);
        }
        break;
      }
      case "Escape":
        event.preventDefault();
        actions.selectNode(null);
        break;
      case "Home":
        event.preventDefault();
        centreSelection(camera.camera.scale);
        break;
      default:
        break;
    }
  });

  // ---- virtualized DOM mirror ------------------------------------------
  function focusRow(index: number): void {
    const id = String(index);
    const row = mirrorInner.querySelector<HTMLElement>(`[data-index="${id}"]`);
    if (row !== null) {
      focusWithoutScroll(row);
    }
  }

  function renderMirror(force: boolean): void {
    if (!active || layout === null) {
      return;
    }
    const total = layout.nodes.length;
    mirrorInner.style.height = `${String(total * MIRROR_ROW)}px`;
    if (total === 0) {
      mirrorInner.replaceChildren();
      renderedStart = -1;
      renderedEnd = -1;
      return;
    }
    const viewHeight = Math.max(120, mirror.clientHeight);
    const scrollTop = mirror.scrollTop;
    const start = Math.max(0, Math.floor(scrollTop / MIRROR_ROW) - MIRROR_OVERSCAN);
    const end = Math.min(
      total,
      Math.ceil((scrollTop + viewHeight) / MIRROR_ROW) + MIRROR_OVERSCAN,
    );
    if (!force && start === renderedStart && end === renderedEnd) {
      updateMirrorSelection();
      return;
    }
    renderedStart = start;
    renderedEnd = end;
    const focused = document.activeElement;
    const focusedIndex =
      focused instanceof HTMLElement && mirror.contains(focused)
        ? focused.dataset["index"] ?? null
        : null;
    const fragment = document.createDocumentFragment();
    for (let index = start; index < end; index += 1) {
      const node = layout.nodes[index];
      if (node === undefined) {
        continue;
      }
      fragment.append(mirrorRow(node, index));
    }
    mirrorInner.replaceChildren(fragment);
    // A scroll-driven slice can replace the row that has focus; restore it so
    // the roving tabindex never falls back to the document body.
    if (focusedIndex !== null) {
      const row = mirrorInner.querySelector<HTMLElement>(
        `[data-index="${CSS.escape(focusedIndex)}"]`,
      );
      if (row !== null) {
        focusWithoutScroll(row);
      }
    }
  }

  function updateMirrorSelection(): void {
    const path = selectedPath();
    for (const row of mirrorInner.querySelectorAll<HTMLElement>("[data-path]")) {
      row.setAttribute("aria-selected", String(row.dataset["path"] === path));
    }
  }

  function mirrorRow(node: LayoutNode, index: number): HTMLElement {
    const row = el("div", {
      class: "tree-row",
      role: "treeitem",
      tabIndex: index === activeIndex ? 0 : -1,
      ariaLevel: node.depth + 1,
      ariaSelected: node.path === selectedPath(),
      dataset: { index: String(index), path: node.path },
    });
    row.style.paddingLeft = `${String(6 + node.depth * 12)}px`;
    row.style.transform = `translateY(${String(index * MIRROR_ROW)}px)`;
    if (node.hasChildren) {
      row.setAttribute("aria-expanded", String(node.expanded));
    }
    const expander = el("button", {
      class: "tree-expander",
      type: "button",
      tabIndex: -1,
      ariaLabel: `${node.expanded ? "collapse" : "expand"} ${node.name}`,
      hidden: !node.hasChildren,
    });
    expander.append(icon(node.expanded ? "chevron-down" : "chevron-right", 12));
    expander.addEventListener("click", (event) => {
      event.stopPropagation();
      actions.toggleNode(node.path);
    });
    row.append(expander);
    row.append(el("span", { class: `tree-kind kind-${node.kind}`, ariaHidden: true }));
    row.append(el("span", { class: "tree-row-name", text: node.name }));
    const meta = node.type ?? (node.hasChildren ? plural(node.childCount, "child", "children") : node.kind);
    row.append(el("span", { class: "tree-row-meta", text: meta }));
    row.addEventListener("click", () => {
      activeIndex = index;
      actions.selectNode(node.path);
      renderMirror(true);
      focusRow(index);
      revealInspector();
    });
    return row;
  }

  on(mirror, "keydown", (event) => {
    if (layout === null) {
      return;
    }
    const total = layout.nodes.length;
    if (total === 0) {
      return;
    }
    const node = layout.nodes[activeIndex];
    if (node === undefined) {
      return;
    }
    switch (event.key) {
      case "ArrowDown":
        event.preventDefault();
        activeIndex = Math.min(total - 1, activeIndex + 1);
        scrollActiveIntoView();
        break;
      case "ArrowUp":
        event.preventDefault();
        activeIndex = Math.max(0, activeIndex - 1);
        scrollActiveIntoView();
        break;
      case "Home":
        event.preventDefault();
        activeIndex = 0;
        scrollActiveIntoView();
        break;
      case "End":
        event.preventDefault();
        activeIndex = total - 1;
        scrollActiveIntoView();
        break;
      case "ArrowRight":
        event.preventDefault();
        if (node.hasChildren && !node.expanded) {
          actions.toggleNode(node.path);
        } else if (activeIndex + 1 < total) {
          activeIndex += 1;
          scrollActiveIntoView();
        }
        break;
      case "ArrowLeft":
        event.preventDefault();
        if (node.expanded) {
          actions.toggleNode(node.path);
        } else if (node.parentId >= 0) {
          activeIndex = node.parentId;
          scrollActiveIntoView();
        }
        break;
      case "Enter":
      case " ":
        event.preventDefault();
        actions.selectNode(node.path);
        revealInspector();
        break;
      case "*": {
        event.preventDefault();
        const state = store.getState();
        if (state.tree.status === "ready") {
          const expanded = new Set<string>();
          for (const item of state.tree.data.nodes.values()) {
            if (item.children > 0) {
              expanded.add(item.path);
            }
          }
          actions.setExpanded(expanded);
        }
        break;
      }
      default:
        break;
    }
  });

  function scrollActiveIntoView(): void {
    scrollMirrorToRow(activeIndex);
    renderMirror(true);
    focusRow(activeIndex);
  }

  function scrollMirrorToRow(index: number): void {
    const top = index * MIRROR_ROW;
    const bottom = top + MIRROR_ROW;
    if (top < mirror.scrollTop) {
      mirror.scrollTop = top;
    } else if (bottom > mirror.scrollTop + mirror.clientHeight) {
      mirror.scrollTop = bottom - mirror.clientHeight;
    }
  }

  on(mirror, "scroll", () => {
    if (mirrorScrollHandle !== null) {
      return;
    }
    mirrorScrollHandle = window.requestAnimationFrame(() => {
      mirrorScrollHandle = null;
      renderMirror(false);
    });
  });

  // ---- inspector --------------------------------------------------------
  function renderInspector(state: AppState): void {
    const path = state.selection.nodePath;
    if (path === null) {
      lastDetail = null;
      lastSelection = null;
      lastErrorRevealed = null;
      inspector.replaceChildren(
        emptyPanel("no node selected", "move through the outline with the arrow keys, or click a box. every leaf opens its type and constraints here."),
      );
      return;
    }
    if (state.node.status === "loading" || state.node.status === "idle") {
      if (lastSelection === path && lastDetail !== null) {
        renderDetail(lastDetail);
        return;
      }
      lastSelection = path;
      inspector.replaceChildren(
        el("div", { class: "inspector-head" }, [
          el("span", { class: "rail-label", text: "node" }),
          badge("loading", "info"),
        ]),
        skeletonRows(8),
      );
      return;
    }
    if (state.node.status === "error") {
      lastSelection = path;
      if (lastErrorRevealed !== path) {
        lastErrorRevealed = path;
        revealInspector();
      }
      inspector.replaceChildren(
        el("div", { class: "inspector-head" }, [
          el("span", { class: "rail-label", text: "node" }),
          badge("error", "critical"),
        ]),
        emptyPanel(
          "path did not resolve",
          `${state.node.error.code}: ${state.node.error.message}`,
          [
            button("load minimal.yang", () => {
              actions.loadModule(RECOVERY_MODULE);
            }, { variant: "primary" }),
            button("retry node", () => {
              actions.selectNode(path);
            }),
            button("clear selection", () => {
              actions.selectNode(null);
            }, { variant: "ghost" }),
          ],
        ),
      );
      return;
    }
    lastSelection = path;
    lastErrorRevealed = null;
    lastDetail = state.node.data;
    renderDetail(state.node.data);
  }

  function renderDetail(detail: SchemaNodeDetail): void {
    const head = el("div", { class: "inspector-head" });
    head.append(el("span", { class: "rail-label", text: "node" }));
    head.append(kindBadge(detail.kind));
    const close = iconButton("close", "clear node selection", () => {
      actions.selectNode(null);
    }, { className: "inspector-close" });
    head.append(close);

    const pathBox = el("div", { class: "inspector-path" });
    const pathText = el("div", { class: "mono inspector-path-text", text: detail.path, title: detail.path });
    pathBox.append(pathText);
    const copy = button("copy path", () => {
      void navigator.clipboard.writeText(detail.path).then(() => {
        copy.textContent = "copied";
        actions.announceStatus("schema path copied");
        window.setTimeout(() => {
          copy.textContent = "copy path";
        }, 1_500);
      }).catch(() => {
        actions.announceStatus("clipboard refused", true);
      });
    }, { variant: "ghost", className: "btn-small" });
    pathBox.append(copy);

    const meta = el("div", { class: "inspector-badges" });
    meta.append(configBadge(detail.config));
    if (detail.mandatory) {
      meta.append(badge("mandatory", "critical"));
    }
    if (detail.key) {
      meta.append(badge("key", "accent"));
    }
    if (detail.presence) {
      meta.append(badge("presence", "neutral"));
    }
    if (detail.unverifiable !== null) {
      meta.append(badge("unverifiable", "minor"));
    }

    const sections: HTMLElement[] = [];
    sections.push(
      inspectorSection("identity", [
        ["display", detail.path],
        ["gNMI", detail.gnmi_path],
        ["module", detail.module ?? "\u2014"],
        ["namespace", detail.namespace ?? "\u2014"],
        ["revision", detail.revision ?? "\u2014"],
      ]),
    );
    const source = `${detail.module ?? "unknown module"}:${String(detail.line)}:${String(detail.column)}`;
    const shape = detail.type === null
      ? `${detail.kind} \u00b7 ${String(detail.children)} children`
      : `${detail.type.name} \u00b7 base ${detail.type.base}`;
    sections.push(
      inspectorSection("node", [
        ["shape", shape],
        ["keys", detail.keys.length === 0 ? "\u2014" : detail.keys.join(", ")],
        ["children", String(detail.children)],
        ["state", detail.config ? "config true" : "config false"],
        ["source", source],
      ]),
    );

    if (detail.type !== null) {
      const type = detail.type;
      const rows: Array<readonly [string, Node | string]> = [];
      if (type.ranges.length > 0) {
        rows.push(["range", type.ranges.map((interval) => `${String(interval.min)}..${String(interval.max)}`).join(", ")]);
      }
      if (type.lengths.length > 0 && (type.base === "string" || type.base === "binary")) {
        rows.push(["length", type.lengths.map((interval) => `${String(interval.min)}..${String(interval.max)}`).join(", ")]);
      }
      if (type.fraction_digits > 0) {
        rows.push(["fraction", String(type.fraction_digits)]);
      }
      if (type.enums.length > 0) {
        rows.push(["enums", type.enums.map((item) => item.name).join(", ")]);
      }
      if (type.bits.length > 0) {
        rows.push(["bits", type.bits.map((item) => `${item.name}:${String(item.position)}`).join(", ")]);
      }
      if (type.union_members.length > 0) {
        rows.push(["union", type.union_members.join(" | ")]);
      }
      if (type.leafref !== null) {
        rows.push(["leafref", type.leafref]);
        rows.push(["require-instance", type.require_instance ? "true" : "false"]);
      }
      if (type.unsupported.length > 0) {
        rows.push(["unsupported", type.unsupported.join("; ")]);
      }
      if (rows.length > 0) {
        sections.push(inspectorSection("type", rows));
      }
      if (type.patterns.length > 0) {
        const patternSection = el("section", { class: "inspector-section" });
        patternSection.append(el("div", { class: "inspector-label", text: "patterns" }));
        for (const pattern of type.patterns) {
          const item = el("div", { class: "constraint" });
          const top = el("div", { class: "constraint-head" });
          top.append(badge(pattern.invert ? "invert-match" : "match", pattern.supported ? "ok" : "minor"));
          item.append(top);
          item.append(el("code", { class: "constraint-code", text: pattern.expression }));
          patternSection.append(item);
        }
        sections.push(patternSection);
      }
    }

    if (detail.constraints.length > 0) {
      const constraints = el("section", { class: "inspector-section" });
      constraints.append(el("div", { class: "inspector-label", text: "constraints" }));
      for (const constraint of detail.constraints) {
        const item = el("div", { class: "constraint" });
        const top = el("div", { class: "constraint-head" });
        top.append(badge(constraint.kind, "neutral"));
        if (constraint.support.supported) {
          top.append(badge("supported", "ok"));
        } else {
          top.append(badge("unverifiable", "minor", constraint.support.reason ?? "outside the subset"));
        }
        item.append(top);
        item.append(el("code", { class: "constraint-code", text: constraint.expression }));
        if (constraint.support.reason !== undefined) {
          item.append(el("div", { class: "constraint-reason", text: constraint.support.reason }));
        }
        constraints.append(item);
      }
      sections.push(constraints);
    }

    if (detail.defaults !== null && detail.defaults.length > 0) {
      sections.push(inspectorSection("defaults", [["values", detail.defaults.join(", ")]]));
    }

    if (detail.unverifiable !== null) {
      sections.push(
        inspectorSection("unverifiable", [
          ["reason", detail.unverifiable.reason],
          ["statement", formatLineColumn(detail.unverifiable.line, detail.unverifiable.column)],
        ]),
      );
    }

    const body = el("div", { class: "inspector-scroll" });
    body.append(pathBox, meta, ...sections);
    inspector.replaceChildren(head, body);
  }

  // ---- overlay and toolbar sync ----------------------------------------
  function showOverlay(content: HTMLElement): void {
    overlay.hidden = false;
    overlay.replaceChildren(content);
    // The outline sits under the scrim; keep its rows out of the tab order
    // until the recovery action resolves the state.
    outline.toggleAttribute("inert", true);
  }

  function renderOverlay(state: AppState): void {
    if (state.tree.status === "loading" || state.tree.status === "idle") {
      showOverlay(
        el("div", { class: "loading-panel" }, [
          el("div", { class: "loading-title", text: "crawling compiled schema" }),
          el("div", { class: "loading-copy", text: "GET /api/schema/tree, one page per parent, bounded to 6,000 nodes" }),
          skeletonRows(7),
        ]),
      );
      host.root.classList.add("is-loading");
      return;
    }
    host.root.classList.remove("is-loading");
    if (state.tree.status === "error") {
      showOverlay(
        emptyPanel(
          "schema tree failed",
          `${state.tree.error.code}: ${state.tree.error.message}. the API is reachable, but the tree crawl stopped.`,
          [
            button("retry crawl", () => {
              actions.loadTree();
            }, { variant: "primary" }),
            button("load minimal.yang", () => {
              actions.loadModule(RECOVERY_MODULE);
            }),
            iconButton("refresh", "reload schema summary", () => {
              actions.refreshSchema();
            }),
          ],
        ),
      );
      return;
    }
    if (layout !== null && layout.visible === 0) {
      showOverlay(
        emptyPanel(
          "no nodes match this filter",
          "clear the module or kind filter. a compiled schema with zero data nodes is not a valid fixture.",
          [
            button("clear filters", () => {
              actions.setSchemaFilter({ module: null, kind: null });
            }),
          ],
        ),
      );
      return;
    }
    overlay.hidden = true;
    overlay.replaceChildren();
    outline.removeAttribute("inert");
  }

  function renderToolbar(state: AppState): void {
    if (state.schema.status === "ready") {
      const signature = `${String(state.schema.data.schema_id)}:${state.schema.data.etag}`;
      if (signature !== moduleSignature) {
        moduleSignature = signature;
        const current = state.schemaFilter.module ?? "";
        moduleSelect.replaceChildren();
        const all = el("option", { text: "all modules" });
        all.value = "";
        moduleSelect.append(all);
        for (const module of state.schema.data.modules) {
          const option = el("option", { text: module.name });
          option.value = module.name;
          moduleSelect.append(option);
        }
        moduleSelect.value = current;
        subtitle.textContent = `${plural(state.schema.data.module_count, "module", "modules")} \u00b7 ${plural(state.schema.data.node_count, "node", "nodes")} \u00b7 ${plural(state.schema.data.type_count, "type", "types")}`;
      }
      if (moduleSelect.value !== (state.schemaFilter.module ?? "")) {
        moduleSelect.value = state.schemaFilter.module ?? "";
      }
    }
    if (state.tree.status === "ready") {
      cappedBadge.hidden = !state.tree.data.truncated;
      const signature = `${String(state.tree.data.schemaId)}:${String(state.tree.data.nodes.size)}`;
      if (signature !== pathSignature) {
        pathSignature = signature;
        pathList.replaceChildren();
        let count = 0;
        for (const node of state.tree.data.nodes.values()) {
          if (count >= 500) {
            break;
          }
          const option = el("option");
          option.value = node.path;
          pathList.append(option);
          count += 1;
        }
      }
    }
    if (kindSelect.value !== (state.schemaFilter.kind ?? "")) {
      kindSelect.value = state.schemaFilter.kind ?? "";
    }
    if (state.selection.nodePath !== null && pathInput.value !== state.selection.nodePath) {
      pathInput.value = state.selection.nodePath;
    }
  }

  function ensureDefaultSelection(state: AppState): void {
    if (!active || defaultTried || state.tree.status !== "ready") {
      return;
    }
    defaultTried = true;
    if (state.selection.nodePath !== null) {
      ensureCentred(state.selection.nodePath);
      return;
    }
    const preferred = state.tree.data.nodes.has(DEFAULT_PATH)
      ? DEFAULT_PATH
      : state.tree.data.nodes.values().next().value?.path;
    if (preferred !== undefined) {
      actions.selectNode(preferred);
    }
  }

  store.subscribe((state) => {
    if (!active) {
      return;
    }
    const tree = state.tree.status === "ready" ? state.tree.data : null;
    if (
      tree !== lastTree ||
      state.treeExpanded !== lastExpanded ||
      state.schemaFilter !== lastFilter
    ) {
      lastTree = tree;
      lastExpanded = state.treeExpanded;
      lastFilter = state.schemaFilter;
      buildLayout();
    }
    renderToolbar(state);
    renderOverlay(state);
    ensureDefaultSelection(state);
    if (
      layout !== null &&
      state.selection.nodePath !== null &&
      state.selection.nodePath !== lastSelection
    ) {
      const id = layout.byPath.get(state.selection.nodePath);
      if (id !== undefined) {
        activeIndex = id;
        updateSelectionChip(state.selection.nodePath);
        scrollMirrorToRow(id);
        ensureCentred(state.selection.nodePath);
        renderMirror(true);
        if (mirror.contains(document.activeElement)) {
          focusRow(id);
        }
      }
    }
    renderInspector(state);
    updateMirrorSelection();
    if (state.selection.nodePath === null) {
      updateSelectionChip(null);
    }
    host.requestDraw();
  });

  moduleSelect.addEventListener("change", () => {
    const state = store.getState();
    actions.setSchemaFilter({
      module: moduleSelect.value.length === 0 ? null : moduleSelect.value,
      kind: state.schemaFilter.kind,
    });
  });
  kindSelect.addEventListener("change", () => {
    const state = store.getState();
    const value = kindSelect.value;
    actions.setSchemaFilter({
      module: state.schemaFilter.module,
      kind: value.length === 0 ? null : (value as NodeKind),
    });
  });
  pathInput.addEventListener("keydown", (event) => {
    if (event.key === "Enter") {
      event.preventDefault();
      goToPath();
    } else if (event.key === "Escape") {
      event.preventDefault();
      pathInput.value = selectedPath() ?? "";
      pathInput.blur();
    }
  });
  attachTooltip(pathHint, "a display path, not a gNMI path; the inspector shows both");

  host.onResize(() => {
    renderedStart = -1;
    renderedEnd = -1;
    renderMirror(true);
  });

  hudTimer = null;

  return {
    id: "schema",
    element: root,
    inspector,
    activate() {
      active = true;
      defaultTried = false;
      host.refresh();
      const state = store.getState();
      renderToolbar(state);
      renderOverlay(state);
      if (state.tree.status === "ready") {
        buildLayout();
      }
      renderInspector(state);
      renderMirror(true);
      if (hudTimer === null) {
        hudTimer = window.setInterval(() => {
          updateHud();
        }, 1_000);
      }
      updateHud();
      ensureDefaultSelection(state);
    },
    deactivate() {
      active = false;
      if (hudTimer !== null) {
        window.clearInterval(hudTimer);
        hudTimer = null;
      }
      host.requestDraw();
    },
  };
}
