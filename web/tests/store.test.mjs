import test from "node:test";
import assert from "node:assert/strict";
import { createStore, defaultExpanded, pendingFeatureCount, requestBody } from "../src/store/store.ts";

const summary = {
  schema_id: 1,
  digest: "68f080850d8304d8",
  etag: "\"68f080850d8304d8-499-592\"",
  modules: [],
  module_count: 0,
  node_count: 0,
  type_count: 0,
  key_count: 0,
  features: [],
  enabled_features: [],
  excluded: [],
  deviations: [],
  unverifiable: [],
  diagnostics: [],
  transport: "sse-sim",
};

const page = {
  run_id: "V-1",
  strict: false,
  findings_total: 3,
  summary: { error: 1, warning: 1, info: 0, unverifiable: 1 },
  cap: 20_000,
  truncated: false,
  coverage: {
    tables_total: 8,
    tables_mapped: 7,
    rows: 22,
    rows_validated: 19,
    rows_skipped: 2,
    fields_unmapped: 1,
  },
  total: 3,
  total_exact: true,
  retained_matching: 3,
  by_class: { invalid_cidr: 1 },
  offset: 0,
  limit: 200,
  returned: 3,
  findings: [],
  transport: "sse-sim",
};

test("the store starts idle and switches views immutably", () => {
  const store = createStore();
  const first = store.getState();
  assert.equal(first.view, "validate");
  assert.equal(first.schema.status, "idle");
  store.dispatch({ type: "view/set", view: "schema" });
  const next = store.getState();
  assert.equal(next.view, "schema");
  assert.notEqual(next, first);
  assert.equal(next.epoch, first.epoch + 1);
});

test("tree expansion is a new set and toggling round-trips", () => {
  const store = createStore();
  store.dispatch({ type: "tree/toggle", path: "/port:sonic-port" });
  assert.ok(store.getState().treeExpanded.has("/port:sonic-port"));
  store.dispatch({ type: "tree/toggle", path: "/port:sonic-port" });
  assert.ok(!store.getState().treeExpanded.has("/port:sonic-port"));
});

test("a validation page only lands after a ready run", () => {
  const store = createStore();
  store.dispatch({ type: "validate/page", page, findings: [] });
  assert.equal(store.getState().validate.status, "idle");
  store.dispatch({
    type: "validate/ready",
    data: {
      response: {
        run_id: "V-1",
        summary: page.summary,
        findings_total: 3,
        truncated: false,
        strict: false,
        coverage: page.coverage,
        by_class: page.by_class,
        findings: [],
        findings_page: { offset: 0, limit: 100, returned: 0, total: 3 },
        schema_id: 1,
        transport: "sse-sim",
      },
      source: { kind: "fixture", fixture: "faults.json" },
      page,
      findings: [],
    },
  });
  store.dispatch({ type: "validate/page", page, findings: [] });
  assert.equal(store.getState().validate.status, "ready");
  assert.deepEqual(store.getState().validateRuns.map((run) => run.label), ["config_db/faults.json"]);
});

test("interface audio starts muted and the Modules sheet starts closed", () => {
  const state = createStore().getState();
  assert.equal(state.muted, true);
  assert.equal(state.modulesOpen, false);
});

test("pending feature edits count both enabled and disabled toggles", () => {
  const store = createStore();
  store.dispatch({ type: "schema/ready", data: { ...summary, enabled_features: ["a", "b"] } });
  assert.equal(pendingFeatureCount(store.getState()), 0);
  store.dispatch({ type: "features/draft", draft: new Set(["b", "c"]) });
  assert.equal(pendingFeatureCount(store.getState()), 2);
  store.dispatch({ type: "features/draft", draft: null });
  assert.equal(pendingFeatureCount(store.getState()), 0);
});

test("telemetry events keep a 1024-event ring and merge batches", () => {
  const store = createStore();
  store.dispatch({ type: "telemetry/ready", session: {
    subscription: {
      subscription: "S-1",
      schema_id: 1,
      encoding: "JSON",
      paths: [],
      first_seq: 1,
      history_start_seq: 1,
      expiry_tick: 0,
      transport: "sse-sim",
      transport_note: "",
    },
    streamStatus: "open",
    events: [],
    clockNs: 0,
    clockTick: 0,
    manual: true,
    dropped: 0,
    close: null,
    startedAt: 0,
  } });
  const many = [];
  for (let seq = 1; seq <= 1100; seq += 1) {
    many.push({ seq, subscription: "S-1", path: "/a", op: "update", value: seq, previous: null, ts_ns: seq, mode: "SAMPLE", reason: "sample" });
  }
  store.dispatch({ type: "telemetry/events", events: many });
  const events = store.getState().telemetry.data.events;
  assert.equal(events.length, 1024);
  assert.equal(events[0].seq, 77);
  assert.equal(events[1023].seq, 1100);
});

test("default expansion only opens the default module roots down to depth three", () => {
  const rows = [
    { path: "/port:sonic-port", children: 1 },
    { path: "/port:sonic-port/PORT", children: 1 },
    { path: "/port:sonic-port/PORT/PORT_LIST", children: 4 },
    { path: "/port:sonic-port/PORT/PORT_LIST/name", children: 0 },
    { path: "/acl:sonic-acl", children: 1 },
  ].map((item) => ({
    path: item.path,
    gnmi_path: "",
    name: item.path.split("/").at(-1) ?? "",
    module: "sonic-port",
    kind: "container",
    config: true,
    type: null,
    keys: [],
    mandatory: false,
    children: item.children,
    line: 1,
    column: 1,
  }));
  const expanded = defaultExpanded(rows);
  assert.ok(expanded.has("/port:sonic-port"));
  assert.ok(expanded.has("/port:sonic-port/PORT"));
  assert.ok(expanded.has("/port:sonic-port/PORT/PORT_LIST"));
  assert.ok(!expanded.has("/port:sonic-port/PORT/PORT_LIST/name"));
  assert.ok(!expanded.has("/acl:sonic-acl"));
});

test("diff request bodies point at the fixture root, never the working directory", () => {
  assert.deepEqual(requestBody({ before: "vlan-broken.json", after: "clean.json" }), {
    before: { path: "config_db/vlan-broken.json" },
    after: { path: "config_db/clean.json" },
  });
  assert.deepEqual(
    requestBody({
      before: "diff/blocked-delete-before.json",
      after: "diff/blocked-delete-after.json",
    }),
    {
      before: { path: "diff/blocked-delete-before.json" },
      after: { path: "diff/blocked-delete-after.json" },
    },
  );
});

test("inline diff bodies carry the pasted documents instead of fixture paths", () => {
  const body = requestBody({ before: "clean.json", after: "clean.json" }, { before: "{\"A\":1}", after: "{\"A\":2}" });
  assert.deepEqual(body, { before: { inline: "{\"A\":1}" }, after: { inline: "{\"A\":2}" } });
});
