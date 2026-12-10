import assert from "node:assert/strict";
import test from "node:test";
import { setImmediate } from "node:timers/promises";
import { openEventStream } from "../src/api/client.ts";

test("a reconnect resumes after events already queued for the next frame", async (context) => {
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

  const encoder = new TextEncoder();
  const frame = (seq) => encoder.encode(
    `id: ${seq}\nevent: update\ndata: ${JSON.stringify({ seq, op: "update", path: "/value" })}\n\n`,
  );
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
