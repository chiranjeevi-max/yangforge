import test from "node:test";
import assert from "node:assert/strict";
import { parseHash } from "../src/app/router.ts";

test("parseHash rejects names inherited from Object.prototype", () => {
  for (const name of ["constructor", "toString", "__proto__", "hasOwnProperty"]) {
    assert.equal(parseHash(`#/${name}`), null, name);
  }
});

test("parseHash maps the retired telemetry route to gnmi", () => {
  assert.deepEqual(parseHash("#/telemetry"), { view: "gnmi", target: null });
});
