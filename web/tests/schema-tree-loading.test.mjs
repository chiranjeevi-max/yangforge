import test from "node:test";
import assert from "node:assert/strict";
import { createActions, declaredFeatures } from "../src/app/actions.ts";
import { createStore } from "../src/store/store.ts";
import { intervals } from "../src/views/schema-view.ts";

function row(path, children = 0) {
  return {
    path,
    gnmi_path: path,
    name: path.split("/").at(-1),
    module: "m",
    kind: children > 0 ? "container" : "leaf",
    config: true,
    type: null,
    keys: [],
    mandatory: false,
    children,
    line: 1,
    column: 1,
  };
}

function page(schemaId, parent, nodes, truncated = false) {
  return { schema_id: schemaId, parent, offset: 0, limit: 500, total: nodes.length, truncated, nodes, transport: "sse-sim" };
}

function deferred() {
  let resolve;
  let reject;
  const promise = new Promise((ok, fail) => {
    resolve = ok;
    reject = fail;
  });
  return { promise, resolve, reject };
}

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

// Past the 6,000-node crawl cap every root stays unloaded until expanded.
const ROOTS = Array.from({ length: 6_001 }, (_, index) => row(`/m:r${String(index)}`, 2));
const BRANCH = "/m:r0";

function harness(roots = ROOTS) {
  const store = createStore();
  const calls = [];
  const api = {
    schemaId: 1,
    getTree(query, signal) {
      if (query.parent === "/") {
        const { offset = 0, limit } = query;
        const nodes = roots.slice(offset, offset + limit);
        return Promise.resolve({
          ...page(api.schemaId, "/", nodes, offset + limit < roots.length),
          offset,
          total: roots.length,
        });
      }
      const pending = deferred();
      calls.push({ query, signal, ...pending });
      return pending.promise;
    },
    compile: async (body) => {
      api.compiled = body;
      return { schema_id: 2, counts: { nodes: 0 }, diagnostics: [] };
    },
    getSchema: async () => ({ kind: "not-modified" }),
    getHealth: async () => ({}),
  };
  const actions = createActions({
    store,
    api,
    foley: { error() {}, confirm() {} },
    toast: { show() {}, clear() {} },
    announce() {},
  });
  return { store, api, actions, calls };
}

async function readyTree(h) {
  h.actions.loadTree();
  for (let i = 0; i < 20 && h.store.getState().tree.status !== "ready"; i += 1) {
    await tick();
  }
  assert.equal(h.store.getState().tree.status, "ready");
}

const tree = (h) => h.store.getState().tree.data;

test("a branch stays unloaded until its last page arrives", async () => {
  const h = harness();
  await readyTree(h);
  h.actions.loadChildren(BRANCH);
  await tick();
  h.calls[0].resolve(page(1, BRANCH, [row(`${BRANCH}/a`)], true));
  await tick();
  assert.deepEqual(tree(h).children.get(BRANCH), [`${BRANCH}/a`]);
  assert.ok(tree(h).unloaded.has(BRANCH));

  h.calls[1].reject(new Error("offline"));
  await tick();
  assert.ok(tree(h).unloaded.has(BRANCH), "a failed second page leaves the branch retryable");

  h.actions.loadChildren(BRANCH);
  await tick();
  h.calls[2].resolve(page(1, BRANCH, [row(`${BRANCH}/a`), row(`${BRANCH}/b`)]));
  await tick();
  assert.deepEqual(tree(h).children.get(BRANCH), [`${BRANCH}/a`, `${BRANCH}/b`]);
  assert.ok(!tree(h).unloaded.has(BRANCH));
});

test("a second request for a branch already loading is not sent", async () => {
  const h = harness();
  await readyTree(h);
  h.actions.loadChildren(BRANCH);
  h.actions.loadChildren(BRANCH);
  await tick();
  assert.equal(h.calls.length, 1);
});

test("a tree reload aborts branch loads and drops rows from the previous schema", async () => {
  const h = harness();
  await readyTree(h);
  h.actions.loadChildren(BRANCH);
  await tick();
  const stale = h.calls[0];
  h.api.schemaId = 2;
  await readyTree(h);
  assert.ok(stale.signal.aborted);
  stale.resolve(page(1, BRANCH, [row(`${BRANCH}/old`)]));
  await tick();
  assert.equal(tree(h).schemaId, 2);
  assert.equal(tree(h).children.get(BRANCH), undefined);

  h.store.dispatch({ type: "tree/children", schemaId: 1, parent: BRANCH, rows: [row(`${BRANCH}/old`)], done: true });
  assert.equal(tree(h).children.get(BRANCH), undefined);
  assert.ok(tree(h).unloaded.has(BRANCH));
});

test("a pasted module compiles with only its own enabled features", async () => {
  const h = harness();
  h.store.dispatch({ type: "features/draft", draft: new Set(["other:fast", "example:local", "example:gone"]) });
  await h.actions.compileInline(
    "example@2024-01-01.yang",
    "module example {\n  // feature gone;\n  feature local { description \"x\"; }\n  leaf a { if-feature gone; type string; }\n}",
    false,
  );
  assert.deepEqual(h.api.compiled.features, ["example:local"]);
  assert.equal(h.api.compiled.discard_unresolved, false);
});

test("declared features ignore comments and if-feature references", () => {
  const source = [
    "/* feature a; */ feature b; feature c {\n} if-feature d; // feature e;",
    'namespace "urn:x//y"; description "feature f; \\" feature g;"; feature h;',
    "reference 'feature i;'; feature j;",
  ].join("\n");
  assert.deepEqual([...declaredFeatures(source)].sort(), ["b", "c", "h", "j"]);
});

test("decimal64 ranges print in decimal, not as scaled integers", () => {
  assert.equal(intervals([{ min: 5, max: 15 }], 1), "0.5..1.5");
  assert.equal(intervals([{ min: -1250, max: 300 }], 2), "-12.5..3.0");
  assert.equal(intervals([{ min: 5e17, max: 5e17 }], 18), "0.5..0.5");
  assert.equal(intervals([{ min: -(2 ** 63), max: 2 ** 63 }], 2), "min..max");
  assert.equal(intervals([{ min: 0, max: 255 }]), "0..255");
});

test("the crawl includes every page of roots", async () => {
  const roots = Array.from({ length: 501 }, (_, index) => row(`/m:n${index}`));
  const h = harness(roots);
  await readyTree(h);
  assert.deepEqual(tree(h).roots, roots.map((node) => node.path));
  assert.equal(tree(h).truncated, false);
});

test("a generation change during the initial crawl cannot publish a mixed tree", async () => {
  const h = harness();
  h.api.getTree = async ({ parent }) => parent === "/"
    ? page(1, "/", [row(BRANCH, 1)])
    : page(2, parent, [row(`${BRANCH}/new`)]);
  h.actions.loadTree();
  await tick();
  assert.equal(h.store.getState().tree.status, "error");
});

test("roots beyond the crawl cap load on demand without repeating earlier pages", async () => {
  const h = harness();
  await readyTree(h);
  assert.equal(tree(h).nodes.size, 6_000);
  assert.ok(tree(h).unloaded.has("/"));
  h.actions.loadChildren("/");
  await tick();
  assert.deepEqual(tree(h).roots, ROOTS.map((node) => node.path));
  assert.ok(!tree(h).unloaded.has("/"));
  assert.ok(tree(h).unloaded.has(ROOTS.at(-1).path));
});

test("the crawl defers a branch that would exceed the remaining budget", async () => {
  const h = harness([row(BRANCH, 6_000)]);
  await readyTree(h);
  assert.ok(tree(h).unloaded.has(BRANCH));
  assert.equal(tree(h).truncated, true);
});

test("an empty intermediate page leaves a branch retryable", async () => {
  const h = harness();
  await readyTree(h);
  h.actions.loadChildren(BRANCH);
  h.calls[0].resolve(page(1, BRANCH, [], true));
  await tick();
  assert.ok(tree(h).unloaded.has(BRANCH));
  assert.equal(h.calls.length, 1);
});

test("later root pages keep their space when earlier roots have children", async () => {
  const roots = Array.from({ length: 501 }, (_, index) => row(`/m:r${index}`, index === 0 ? 5_500 : 0));
  const h = harness(roots);
  await readyTree(h);
  assert.equal(tree(h).roots.length, 501);
  assert.ok(tree(h).unloaded.has(BRANCH));
});

test("a generation change on More roots cancels old branches and allows a fresh crawl", async () => {
  const h = harness();
  await readyTree(h);
  h.actions.loadChildren(BRANCH);
  const pending = h.calls[0];
  h.actions.setSchemaFilter({ module: "old", kind: "leaf" });
  h.store.dispatch({ type: "selection/node", path: BRANCH });
  h.api.getSchema = async () => ({
    kind: "ok", etag: "new", data: { schema_id: 2, modules: [{ name: "m" }] },
  });
  h.api.schemaId = 2;
  h.actions.loadChildren("/");
  await tick();
  assert.equal(h.store.getState().tree.status, "error");
  assert.ok(pending.signal.aborted);
  const state = h.store.getState();
  assert.equal(state.tree.error.code, "SCHEMA_CHANGED");
  assert.equal(state.selection.nodePath, null);
  assert.deepEqual(state.schemaFilter, { module: null, kind: "leaf" });
  await readyTree(h);
  pending.resolve(page(1, BRANCH, [row(`${BRANCH}/old`)]));
  await tick();
  assert.equal(tree(h).schemaId, 2);
  assert.ok(!tree(h).children.has(BRANCH));
});
