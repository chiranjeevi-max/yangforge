import test from "node:test";
import assert from "node:assert/strict";
import { buildCompletionIndex, completePath, encodeKeyValue } from "../src/util/path-complete.ts";

function row(gnmiPath, name, kind, keys = [], type = null) {
  return {
    path: `/${gnmiPath.replace(/^[^:]+:/, "").replace(/^\//, "")}`,
    gnmi_path: gnmiPath,
    name,
    module: gnmiPath.split(":")[0],
    kind,
    config: true,
    type,
    keys,
    mandatory: false,
    children: 0,
    line: 1,
    column: 1,
  };
}

const rows = [
  row("sonic-port:/sonic-port", "sonic-port", "container"),
  row("sonic-port:/sonic-port/PORT", "PORT", "container"),
  row("sonic-port:/sonic-port/PORT/PORT_LIST", "PORT_LIST", "list", ["name"]),
  row("sonic-port:/sonic-port/PORT/PORT_LIST/name", "name", "leaf", [], "string"),
  row("sonic-port:/sonic-port/PORT/PORT_LIST/mtu", "mtu", "leaf", [], "uint16"),
  row("sonic-vlan:/sonic-vlan", "sonic-vlan", "container"),
  row("sonic-vlan:/sonic-vlan/VLAN", "VLAN", "container"),
  row("sonic-vlan:/sonic-vlan/VLAN/VLAN_LIST", "VLAN_LIST", "list", ["VLAN_NAME"]),
];

const index = buildCompletionIndex(rows);

test("an empty input lists origins", () => {
  const all = completePath(index, "");
  assert.deepEqual(all.map((candidate) => candidate.label), ["sonic-port:", "sonic-vlan:"]);
});

test("a partial origin ranks by prefix", () => {
  assert.equal(completePath(index, "sonic-v")[0].path, "sonic-vlan:");
});

test("a trailing slash lists children and a typed segment filters them", () => {
  const children = completePath(index, "sonic-port:/sonic-port/PORT/");
  assert.deepEqual(children.map((candidate) => candidate.label), ["PORT_LIST"]);
  const filtered = completePath(index, "sonic-port:/sonic-port/PORT/PORT_L");
  assert.equal(filtered[0].path, "sonic-port:/sonic-port/PORT/PORT_LIST");
});

test("a list row names the key the path step requires", () => {
  const children = completePath(index, "sonic-port:/sonic-port/PORT/");
  assert.equal(children[0]?.detail, "list \u00b7 [name]");
  const vlans = completePath(index, "sonic-vlan:/sonic-vlan/VLAN/");
  assert.equal(vlans[0]?.detail, "list \u00b7 [VLAN_NAME]");
});

test("an open bracket lists key names with an opening value", () => {
  const keys = completePath(index, "sonic-port:/sonic-port/PORT/PORT_LIST[");
  assert.equal(keys.length, 1);
  assert.equal(keys[0].path, "sonic-port:/sonic-port/PORT/PORT_LIST[name=");
  assert.equal(keys[0].kind, "key");
});

test("key values come from the seeded datastore keys", () => {
  const values = completePath(index, "sonic-port:/sonic-port/PORT/PORT_LIST[name=");
  const labels = values.map((candidate) => candidate.label);
  assert.ok(labels.includes("Ethernet0"));
  assert.ok(labels.includes("PortChannel100"));
  assert.equal(values[0].kind, "value");
  assert.ok(values[0].path.endsWith("]"));
});

test("subsequence ranking still finds a leaf", () => {
  const hits = completePath(index, "sonic-port:/sonic-port/PORT/PORT_LIST/mt");
  assert.equal(hits[0].label, "mtu");
});

test("list keys preserve literal colons and escape delimiters and UTF-8", () => {
  assert.equal(encodeKeyValue("a:b=c/[%]*é"), "a:b=c%2F%5B%25%5D%2A%C3%A9");
});
