import test from "node:test";
import assert from "node:assert/strict";
import { laneOf } from "../src/canvas/stream-rail.ts";

const PORT = "sonic-port:/sonic-port/PORT";
const MTU = "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu";

test("an exact subscription owns its event path", () => {
  assert.equal(laneOf([PORT, MTU], MTU), 1);
});

test("a container subscription draws the leaf events beneath it", () => {
  assert.equal(laneOf([PORT], MTU), 0);
  assert.equal(laneOf(["sonic-port:/sonic-port/PORT/PORT_LIST"], MTU), 0);
});

test("the longest covering container wins", () => {
  assert.equal(laneOf([PORT, `${PORT}/PORT_LIST[name=Ethernet0]`], MTU), 1);
});

test("a shared name prefix without a separator does not match", () => {
  assert.equal(laneOf(["sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mt"], MTU), -1);
  assert.equal(laneOf(["sonic-port:/sonic-port/POR"], MTU), -1);
  assert.equal(laneOf([], MTU), -1);
});
