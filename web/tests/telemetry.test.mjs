import assert from "node:assert/strict";
import test from "node:test";
import { setImmediate } from "node:timers/promises";
import { createActions } from "../src/app/actions.ts";
import { createStore } from "../src/store/store.ts";

function harness() {
  const store = createStore();
  const pending = [];
  const cancelled = [];
  const opened = new Map();
  const api = {
    subscribe() {
      const request = Promise.withResolvers();
      pending.push(request);
      return request.promise;
    },
    getHealth: async () => ({ clock: { manual: true, tick: 0, now_ns: 0 } }),
    async cancelSubscription(id) { cancelled.push(id); },
    openStream(id, callbacks) {
      opened.set(id, callbacks);
      return { close() { callbacks.onStatus("closed"); } };
    },
  };
  const actions = createActions({
    store, api, foley: { error() {}, confirm() {} }, toast: { show() {} }, announce() {},
  });
  return { actions, api, pending, opened, cancelled, telemetry: () => store.getState().telemetry };
}

test("Stop releases a subscription that completes after cancellation", async () => {
  const { actions, pending, opened, cancelled, telemetry } = harness();
  actions.startTelemetry();
  actions.stopTelemetry();
  pending[0].resolve({ subscription: "A", paths: [] });
  await setImmediate();
  assert.equal(telemetry().status, "idle");
  assert.deepEqual(cancelled, ["A"]);
  assert.equal(opened.size, 0);
});

test("Stop releases a known id even while health is pending", async () => {
  const { actions, api, pending, opened, cancelled, telemetry } = harness();
  const health = Promise.withResolvers();
  api.getHealth = () => health.promise;
  actions.startTelemetry();
  pending[0].resolve({ subscription: "A", paths: [] });
  await setImmediate();
  actions.stopTelemetry();
  assert.deepEqual(cancelled, ["A"]);
  health.resolve(null);
  await setImmediate();
  assert.equal(telemetry().status, "idle");
  assert.equal(opened.size, 0);
  assert.deepEqual(cancelled, ["A"]);
});

test("a replacement session ignores late failures, events and close callbacks", async () => {
  const { actions, pending, opened, cancelled, telemetry } = harness();
  actions.startTelemetry();
  pending[0].resolve({ subscription: "A", paths: [] });
  await setImmediate();
  actions.startTelemetry();
  actions.startTelemetry();
  pending[2].resolve({ subscription: "C", paths: [] });
  await setImmediate();
  opened.get("C").onStatus("open");
  opened.get("A").onEvents([{ seq: 1 }]);
  opened.get("A").onOverflow(5);
  opened.get("A").onClose({ code: "cancelled" });
  pending[1].reject(new Error("stale request"));
  await setImmediate();
  assert.deepEqual(cancelled, ["A"]);
  const session = telemetry().data;
  assert.equal(session.subscription.subscription, "C");
  assert.equal(session.streamStatus, "open");
  assert.equal(session.dropped, 0);
  assert.deepEqual(session.events, []);
});
