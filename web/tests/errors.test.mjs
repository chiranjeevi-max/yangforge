import test from "node:test";
import assert from "node:assert/strict";
import { errorFromResponse, ApiError, normaliseFinding, parseSseBlock } from "../src/api/client.ts";

test("an enveloped error keeps the server code, message, and request id", () => {
  const error = errorFromResponse(422, "Unprocessable Entity", {
    error: {
      code: "VALIDATION_FAILED",
      message: "prefix length must be 0..32",
      details: { class: "invalid_cidr", pointer: "/ACL_RULE/DATAACL|RULE_BAD/SRC_IP" },
      request_id: "r-0000000d",
    },
  });
  assert.ok(error instanceof ApiError);
  assert.equal(error.code, "VALIDATION_FAILED");
  assert.equal(error.status, 422);
  assert.equal(error.requestId, "r-0000000d");
  assert.equal(error.details["class"], "invalid_cidr");
  assert.equal(error.toView().code, "VALIDATION_FAILED");
});

test("a non-JSON body becomes INTERNAL with the status and no request id", () => {
  const error = errorFromResponse(502, "Bad Gateway", "<html>proxy</html>");
  assert.equal(error.code, "INTERNAL");
  assert.equal(error.status, 502);
  assert.equal(error.message, "the server answered 502 Bad Gateway");
  assert.deepEqual(error.details, {});
  assert.equal(error.requestId, "");
});

test("an incomplete error envelope is refused rather than half-read", () => {
  const error = errorFromResponse(500, "Internal Server Error", {
    error: { code: "INTERNAL", message: "boom" },
  });
  assert.equal(error.code, "INTERNAL");
  assert.equal(error.requestId, "");
});

test("SSE blocks carry id, event, and multi-line data", () => {
  const frame = parseSseBlock(
    "id: 42\nevent: update\ndata: {\"seq\":42,\ndata: \"path\":\"/a/b\"}",
  );
  assert.deepEqual(frame, {
    id: "42",
    event: "update",
    data: '{"seq":42,\n"path":"/a/b"}',
  });
});

test("SSE comments and heartbeat-only blocks are ignored", () => {
  assert.equal(parseSseBlock(": tick"), null);
  assert.equal(parseSseBlock(""), null);
  const frame = parseSseBlock("event: stream_gap\ndata: {\"code\":\"stream_gap\"}");
  assert.equal(frame?.event, "stream_gap");
  assert.equal(frame?.data, '{"code":"stream_gap"}');
});

test("an info finding of an unverifiable class reads as unverifiable; others keep their severity", () => {
  const base = { id: "F-1", pointer: "/PORT/Ethernet0/mtu" };
  assert.equal(normaliseFinding({ ...base, class: "xpath_unsupported", severity: "info" }).severity, "unverifiable");
  assert.equal(normaliseFinding({ ...base, class: "leafref_unverifiable", severity: "info" }).severity, "unverifiable");
  assert.equal(normaliseFinding({ ...base, class: "noncanonical_value", severity: "info" }).severity, "info");
  assert.equal(normaliseFinding({ ...base, class: "range_violation", severity: "error" }).severity, "error");
});
