import test from "node:test";
import assert from "node:assert/strict";
import { ancestorChain, buildSchemaLayout, drawSchemaTree, emptyStats } from "../src/canvas/schema-tree.ts";

const palette = {
  bg: "bg", band: "band", line: "line", structure: "structure", node: "node", nodeHover: "nodeHover",
  ink: "ink", ink2: "ink2", ink3: "ink3", edgeActive: "edgeActive", selected: "selected",
  sync: "sync", update: "update", delete: "delete",
};

function row(path, name, kind, children = 0, type = null) {
  return {
    path,
    gnmi_path: path.replace(/^\/([^:]+):/, "$1:"),
    name,
    module: path.slice(1).split(":")[0] ?? null,
    kind,
    config: true,
    type,
    keys: kind === "list" ? ["name"] : [],
    mandatory: false,
    children,
    line: 1,
    column: 1,
  };
}

function tree() {
  const nodes = new Map();
  const children = new Map();
  const root = row("/port:sonic-port", "sonic-port", "container", 1);
  const port = row("/port:sonic-port/PORT", "PORT", "container", 1);
  const list = row("/port:sonic-port/PORT/PORT_LIST", "PORT_LIST", "list", 2);
  const name = row("/port:sonic-port/PORT/PORT_LIST/name", "name", "leaf", 0, "string");
  const mtu = row("/port:sonic-port/PORT/PORT_LIST/mtu", "mtu", "leaf", 0, "uint16");
  for (const item of [root, port, list, name, mtu]) {
    nodes.set(item.path, item);
  }
  children.set("/", [root.path]);
  children.set(root.path, [port.path]);
  children.set(port.path, [list.path]);
  children.set(list.path, [name.path, mtu.path]);
  return { schemaId: 1, nodes, children, roots: [root.path], unloaded: new Set(), truncated: false };
}

const measure = (text) => text.length * 6;

test("expanded layout follows x = 60 + depth*200 and leaf rows at 26px", () => {
  const data = tree();
  const layout = buildSchemaLayout(
    data,
    new Set([
      "/port:sonic-port",
      "/port:sonic-port/PORT",
      "/port:sonic-port/PORT/PORT_LIST",
    ]),
    { module: null, kind: null },
    measure,
  );
  assert.equal(layout.visible, 5);
  const byPath = layout.byPath;
  assert.equal(layout.nodes[byPath.get("/port:sonic-port")].x, 60);
  assert.equal(layout.nodes[byPath.get("/port:sonic-port/PORT")].x, 260);
  assert.equal(layout.nodes[byPath.get("/port:sonic-port/PORT/PORT_LIST")].x, 460);
  assert.equal(layout.nodes[byPath.get("/port:sonic-port/PORT/PORT_LIST/name")].y, 40);
  assert.equal(layout.nodes[byPath.get("/port:sonic-port/PORT/PORT_LIST/mtu")].y, 66);
  assert.equal(layout.nodes[byPath.get("/port:sonic-port/PORT/PORT_LIST")].y, 53);
  assert.equal(layout.nodes[byPath.get("/port:sonic-port")].y, 53);
});

test("a collapsed node hides its descendants but keeps its child count", () => {
  const data = tree();
  const layout = buildSchemaLayout(
    data,
    new Set(["/port:sonic-port", "/port:sonic-port/PORT"]),
    { module: null, kind: null },
    measure,
  );
  assert.equal(layout.visible, 3);
  const list = layout.nodes[layout.byPath.get("/port:sonic-port/PORT/PORT_LIST")];
  assert.equal(list.expanded, false);
  assert.equal(list.hasChildren, true);
  assert.equal(list.labelType, "[name]");
  assert.equal(list.expanded, false);
});

test("module and kind filters keep ancestors of matching leaves", () => {
  const data = tree();
  const layout = buildSchemaLayout(
    data,
    new Set([
      "/port:sonic-port",
      "/port:sonic-port/PORT",
      "/port:sonic-port/PORT/PORT_LIST",
    ]),
    { module: null, kind: "leaf" },
    measure,
  );
  assert.equal(layout.visible, 5);
  const other = buildSchemaLayout(
    data,
    new Set([
      "/port:sonic-port",
      "/port:sonic-port/PORT",
      "/port:sonic-port/PORT/PORT_LIST",
    ]),
    { module: "sonic-vlan", kind: null },
    measure,
  );
  assert.equal(other.visible, 0);
});

test("depth bands count every visible node once", () => {
  const data = tree();
  const layout = buildSchemaLayout(
    data,
    new Set([
      "/port:sonic-port",
      "/port:sonic-port/PORT",
      "/port:sonic-port/PORT/PORT_LIST",
    ]),
    { module: null, kind: null },
    measure,
  );
  assert.deepEqual(layout.bands, [
    { depth: 0, count: 1 },
    { depth: 1, count: 1 },
    { depth: 2, count: 1 },
    { depth: 3, count: 2 },
  ]);
  assert.equal(layout.maxBandCount, 2);
});

test("the painter writes the reusable stats object without allocating a result", () => {
  const data = tree();
  const layout = buildSchemaLayout(
    data,
    new Set([
      "/port:sonic-port",
      "/port:sonic-port/PORT",
      "/port:sonic-port/PORT/PORT_LIST",
    ]),
    { module: null, kind: null },
    measure,
  );
  const calls = [];
  const ctx = new Proxy({}, {
    get(_target, property) {
      if (property === "measureText") {
        return () => ({ width: 10 });
      }
      return (...args) => {
        calls.push([property, ...args]);
      };
    },
    set() {
      return true;
    },
  });
  const stats = emptyStats();
  const camera = { x: 0, y: 0, scale: 1 };
  drawSchemaTree(ctx, 1200, 800, layout, camera, palette, "/port:sonic-port/PORT/PORT_LIST/mtu", null, null, stats);
  assert.equal(stats.lod, "labels");
  assert.equal(stats.drawn, 5);
  assert.equal(stats.visible, 5);
  assert.ok(stats.labels >= 1);
  assert.ok(calls.some(([name]) => name === "fillRect"));
});

test("schema connectors meet both node borders after panning and zooming", () => {
  const listPath = "/port:sonic-port/PORT/PORT_LIST";
  const layout = buildSchemaLayout(
    tree(),
    new Set(["/port:sonic-port", "/port:sonic-port/PORT", listPath]),
    { module: null, kind: null },
    measure,
  );
  const paths = [];
  const boxes = [];
  const ctx = {
    beginPath() {},
    moveTo(x, y) { paths.push([[x, y]]); },
    lineTo(x, y) { paths.at(-1).push([x, y]); },
    stroke() {},
    fillRect() {},
    strokeRect(x, y, width, height) { boxes.push({ x, y, width, height }); },
    fillText() {},
  };

  drawSchemaTree(ctx, 1200, 800, layout, { x: 37, y: 31, scale: 1.3 }, palette, null, null, null, emptyStats());

  const listId = layout.byPath.get(listPath);
  const mtuId = layout.byPath.get(listPath + "/mtu");
  const list = boxes[listId];
  const mtu = boxes[mtuId];
  const edge = paths[layout.edges.findIndex(({ from, to }) => from === listId && to === mtuId)];
  assert.deepEqual(edge[0], [list.x + list.width, list.y + list.height / 2]);
  assert.deepEqual(edge.at(-1), [mtu.x, mtu.y + mtu.height / 2]);
});

test("the selected node's ancestor connectors are stroked with edgeActive", () => {
  const listPath = "/port:sonic-port/PORT/PORT_LIST";
  const layout = buildSchemaLayout(
    tree(),
    new Set(["/port:sonic-port", "/port:sonic-port/PORT", listPath]),
    { module: null, kind: null },
    measure,
  );
  const selected = layout.byPath.get(listPath + "/mtu");
  const chain = ancestorChain(layout, selected, null);
  assert.equal(chain.reduce((sum, value) => sum + value, 0), 4);
  let style = "";
  let traced = 0;
  let active = 0;
  const ctx = {
    set strokeStyle(value) { style = value; },
    get strokeStyle() { return style; },
    beginPath() { traced = 0; },
    moveTo() { traced += 1; },
    lineTo() {},
    stroke() { if (style === "edgeActive") active += traced; },
    fillRect() {},
    strokeRect() {},
    fillText() {},
  };
  drawSchemaTree(ctx, 1200, 800, layout, { x: 0, y: 0, scale: 1 }, palette, listPath + "/mtu", null, chain, emptyStats());
  assert.equal(active, 3);
});

test("a kind filter keeps deferred branches reachable until their children are known", () => {
  const data = tree();
  const branch = "/port:sonic-port/PORT";
  const expanded = new Set(data.roots);
  const layout = (module, kind) => buildSchemaLayout(data, expanded, { module, kind }, measure);
  data.children.delete(branch);
  data.unloaded.add(branch);
  assert.ok(layout(null, "leaf").byPath.has(branch));
  assert.equal(layout("sonic-vlan", "leaf").visible, 0);
  data.unloaded.clear();
  assert.equal(layout(null, "leaf").visible, 0);
});
