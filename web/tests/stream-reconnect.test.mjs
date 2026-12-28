import assert from "node:assert/strict";
import test from "node:test";
import { setImmediate } from "node:timers/promises";
import { openEventStream } from "../src/api/client.ts";

function mockScheduler(context) {
  const frames = new Map();
  const timers = new Map();
  let nextId = 0;
  const register = (queue) => (callback) => {
    nextId += 1;
    queue.set(nextId, callback);
    return nextId;
  };
  const runNext = (queue) => {
    const entry = queue.entries().next().value;
    assert.ok(entry, "expected a scheduled callback");
    const [id, callback] = entry;
    queue.delete(id);
    callback();
  };
  globalThis.window = {
    requestAnimationFrame: register(frames),
    cancelAnimationFrame: (id) => frames.delete(id),
    setTimeout: register(timers),
    clearTimeout: (id) => timers.delete(id),
  };
  context.after(() => { delete globalThis.window; });
  return { frames, timers, runNext };
}

const encoder = new TextEncoder();
const updateFrame = (seq) =>
  `id: ${seq}\nevent: update\ndata: ${JSON.stringify({ seq, op: "update", path: "/value" })}\n\n`;

test("a reconnect resumes after events already queued for the next frame", async (context) => {
  const { frames, timers, runNext } = mockScheduler(context);
  const frame = (seq) => encoder.encode(updateFrame(seq));

  let firstConnection;
  let reconnectCursor;
  context.mock.method(globalThis, "fetch", async (_url, request) => {
    if (firstConnection === undefined) {
      return new Response(new ReadableStream({
        start(controller) {
          firstConnection = controller;
          controller.enqueue(frame(1));
        },
      }));
    }
    reconnectCursor = request.headers["Last-Event-ID"];
    return new Response(new ReadableStream({
      start(controller) {
        for (let seq = Number(reconnectCursor ?? 0) + 1; seq <= 4; seq += 1) {
          controller.enqueue(frame(seq));
        }
      },
    }));
  });

  const delivered = [];
  const stream = openEventStream("sample", {
    onEvents: (events) => delivered.push(...events.map((event) => event.seq)),
    onClose() {},
    onStatus() {},
    onOverflow() {},
  });
  try {
    await setImmediate();
    runNext(frames);
    assert.ok(firstConnection);
    firstConnection.enqueue(frame(2));
    firstConnection.enqueue(frame(3));
    firstConnection.close();
    await setImmediate();

    runNext(timers);
    await setImmediate();
    runNext(frames);

    assert.deepEqual(delivered, [1, 2, 3, 4]);
    assert.equal(reconnectCursor, "3");
  } finally {
    stream.close();
  }
});

for (const code of [
  "stream_event_limit",
  "stream_expired",
  "cancelled",
  "incompatible_value_shape",
  "subscription_too_large",
]) {
  test(`${code} delivers pending updates without reconnecting`, async (context) => {
    const { frames, timers } = mockScheduler(context);
    const terminal = `event: ${code}\ndata: ${JSON.stringify({ code, message: "done" })}\n\n`;
    context.mock.method(globalThis, "fetch", async () =>
      new Response(encoder.encode(updateFrame(1) + updateFrame(2) + terminal)),
    );

    const delivered = [];
    const stream = openEventStream("sample", {
      onEvents: (events) => delivered.push(...events.map((event) => event.seq)),
      onClose: (close) => delivered.push(close.code),
      onStatus: (status) => { if (status === "closed") delivered.push(status); },
      onOverflow() {},
    });
    try {
      await setImmediate();
      assert.deepEqual(delivered, [1, 2, "closed", code]);
      assert.equal(frames.size, 0);
      assert.equal(timers.size, 0);
    } finally {
      stream.close();
    }
  });
}
