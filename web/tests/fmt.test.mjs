import test from "node:test";
import assert from "node:assert/strict";
import {
  formatCidr,
  formatCount,
  formatInterval,
  formatMac,
  formatMtu,
  formatPointerSegment,
  formatTimestamp,
  formatValue,
  formatVlanId,
  middlePathText,
  middlePointer,
  shortId,
} from "../src/util/fmt.ts";

test("shortId keeps twelve lowercase hex digits and drops the sha256 prefix", () => {
  assert.equal(shortId("sha256:68F080850D8304D8"), "68f080850d83");
  assert.equal(shortId("V-12"), "V-12");
});

test("formatCount groups with thin spaces and keeps the sign", () => {
  assert.equal(formatCount(1234567), "1\u2009234\u2009567");
  assert.equal(formatCount(-42), "-42");
  assert.equal(formatCount(Number.NaN), "0");
});

test("timestamps are UTC from the simulated nanosecond clock", () => {
  assert.equal(formatTimestamp(1767225600000000000), "2026-01-01 00:00:00.000Z");
  assert.equal(formatTimestamp(1767225603123000000), "2026-01-01 00:00:03.123Z");
});

test("middle path text keeps the module root and the discriminating tail", () => {
  const text = middlePathText("/port:sonic-port/PORT/PORT_LIST/adv_interface_types", 28);
  assert.ok(text.startsWith("\u2026/"));
  assert.ok(text.endsWith("adv_interface_types"));
  assert.ok(text.length <= 28);
  assert.equal(middlePathText("/a/b", 28), "/a/b");
});

test("pointer truncation keeps the value and owning key segments", () => {
  const pointer = "/ACL_RULE/DATAACL|RULE_BAD/SRC_IP";
  assert.equal(middlePointer(pointer, 60), pointer);
  const cut = middlePointer(pointer, 18);
  assert.ok(cut.startsWith("\u2026/"));
  assert.ok(cut.endsWith("SRC_IP"));
});

test("pointers escape tilde before slash", () => {
  assert.equal(formatPointerSegment("a~b/c"), "a~0b~1c");
});

test("wire values keep canonical width and reject mixed MAC separators", () => {
  assert.equal(formatMac("aa-bb-cc-dd-ee-ff"), "AA:BB:CC:DD:EE:FF");
  assert.equal(formatMac("aa:bb-cc:dd:ee:ff"), "aa:bb-cc:dd:ee:ff");
  assert.equal(formatCidr("10.0.0.0/8"), "10.0.0.0/8");
  assert.equal(formatVlanId("0100"), "0100");
  assert.equal(formatVlanId("100"), "100");
  assert.equal(formatMtu("9100"), "9100 B");
  assert.equal(formatMtu("auto"), "auto");
});

test("intervals and values render terse technical text", () => {
  assert.equal(formatInterval(1000), "1s");
  assert.equal(formatInterval(250), "250ms");
  assert.equal(formatInterval(0), "\u2014");
  assert.equal(formatValue({ a: 1, b: [true] }), '{"a":1,"b":[true]}');
  assert.equal(formatValue(null), "null");
});
