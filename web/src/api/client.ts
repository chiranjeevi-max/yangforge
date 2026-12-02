/**
 * One request path: relative /api fetch, ETag/304, abort passthrough, a single
 * error normaliser, and a bounded SSE reader that reconnects with the last
 * sequence id. Every server error keeps its envelope code and request id.
 */

import type {
  ApiErrorEnvelope,
  ClockResponse,
  CompileRequest,
  CompileResponse,
  DiffRequest,
  ErrorView,
  Finding,
  FindingClass,
  FindingsPage,
  GetDataType,
  GetResponse,
  HealthInfo,
  PlanResponse,
  SchemaNodeDetail,
  SchemaSearchPage,
  SchemaSummary,
  SchemaTreePage,
  SetResponse,
  StreamClose,
  StreamEvent,
  SubscribeRequest,
  SubscribeResponse,
  ValidateRequest,
  ValidateResponse,
} from "./types";

const UNVERIFIABLE_CLASSES: ReadonlySet<FindingClass> = new Set<FindingClass>([
  "pattern_unsupported",
  "xpath_unsupported",
  "deviation_unapplied",
  "node_not_enabled",
  "leafref_unverifiable",
]);

/** Maps the server's `info` + unverifiable class to the UI's unverifiable severity. */
export function normaliseFinding(finding: Finding): Finding {
  return finding.severity === "info" && UNVERIFIABLE_CLASSES.has(finding.class)
    ? { ...finding, severity: "unverifiable" }
    : finding;
}

export class ApiError extends Error {
  readonly code: string;
  readonly status: number;
  readonly details: Record<string, unknown>;
  readonly requestId: string;

  constructor(
    code: string,
    message: string,
    status: number,
    details: Record<string, unknown>,
    requestId: string,
  ) {
    super(message);
    this.name = "ApiError";
    this.code = code;
    this.status = status;
    this.details = details;
    this.requestId = requestId;
  }

  toView(): ErrorView {
    return {
      code: this.code,
      message: this.message,
      requestId: this.requestId,
      status: this.status,
      details: this.details,
    };
  }
}

export type JsonResult<T> =
  | { kind: "ok"; data: T; etag: string | null }
  | { kind: "not-modified"; etag: string | null };

interface SendOptions {
  method: "GET" | "POST" | "DELETE";
  signal?: AbortSignal;
  ifNoneMatch?: string;
  jsonBody?: unknown;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function asEnvelope(value: unknown): ApiErrorEnvelope | null {
  if (!isRecord(value)) {
    return null;
  }
  const error = value["error"];
  if (!isRecord(error)) {
    return null;
  }
  const code = error["code"];
  const message = error["message"];
  const requestId = error["request_id"];
  if (typeof code !== "string" || typeof message !== "string" || typeof requestId !== "string") {
    return null;
  }
  return {
    error: {
      code,
      message,
      details: error["details"],
      request_id: requestId,
    },
  };
}

function detailsOf(value: unknown): Record<string, unknown> {
  return isRecord(value) ? value : {};
}

function abortRequested(error: unknown, signal?: AbortSignal): boolean {
  if (signal?.aborted === true) {
    return true;
  }
  return error instanceof DOMException && error.name === "AbortError";
}

/** The single error-normalising path. Exported for the unit tests. */
export function errorFromResponse(
  status: number,
  statusText: string,
  payload: unknown,
): ApiError {
  const envelope = asEnvelope(payload);
  if (envelope !== null) {
    return new ApiError(
      envelope.error.code,
      envelope.error.message,
      status,
      detailsOf(envelope.error.details),
      envelope.error.request_id,
    );
  }
  const suffix = statusText.length > 0 ? ` ${statusText}` : "";
  return new ApiError(
    "INTERNAL",
    `the server answered ${String(status)}${suffix}`.trim(),
    status,
    {},
    "",
  );
}

async function send(path: string, options: SendOptions): Promise<Response> {
  const headers: Record<string, string> = { Accept: "application/json" };
  if (options.ifNoneMatch !== undefined) {
    headers["If-None-Match"] = options.ifNoneMatch;
  }
  const init: RequestInit = {
    method: options.method,
    headers,
    cache: "no-store",
  };
  if (options.signal !== undefined) {
    init.signal = options.signal;
  }
  if (options.jsonBody !== undefined) {
    headers["Content-Type"] = "application/json";
    init.body = JSON.stringify(options.jsonBody);
  }
  try {
    return await fetch(path, init);
  } catch (error) {
    if (abortRequested(error, options.signal)) {
      throw error;
    }
    throw new ApiError(
      "NETWORK",
      "the server did not answer; is yangforge serve running on 127.0.0.1:4400?",
      0,
      {},
      "",
    );
  }
}

async function request<T>(path: string, options: SendOptions): Promise<JsonResult<T>> {
  const response = await send(path, options);
  const etag = response.headers.get("etag");
  if (response.status === 304) {
    return { kind: "not-modified", etag };
  }
  const payload: unknown = await response.json().catch(() => null);
  if (!response.ok) {
    throw errorFromResponse(response.status, response.statusText, payload);
  }
  if (payload === null) {
    throw new ApiError(
      "INTERNAL",
      "the server answered without a JSON body",
      response.status,
      {},
      "",
    );
  }
  return { kind: "ok", data: payload as T, etag };
}

async function requestData<T>(path: string, options: SendOptions): Promise<T> {
  const result = await request<T>(path, options);
  if (result.kind === "not-modified") {
    throw new ApiError("INTERNAL", "the server answered 304 to a read", 304, {}, "");
  }
  return result.data;
}

function queryString(params: Record<string, string | number | undefined>): string {
  const search = new URLSearchParams();
  for (const [key, value] of Object.entries(params)) {
    if (value === undefined) {
      continue;
    }
    if (typeof value === "string" && value.length === 0) {
      continue;
    }
    search.set(key, String(value));
  }
  const text = search.toString();
  return text.length > 0 ? `?${text}` : "";
}

export interface TreeQuery {
  parent?: string;
  module?: string;
  offset?: number;
  limit?: number;
}

export interface FindingsQuery {
  class?: string;
  severity?: string;
  table?: string;
  offset?: number;
  limit?: number;
}

export type ExportView = "findings" | "plan";
export type ExportFormat = "json" | "markdown";

/**
 * `GET /api/export` answers an attachment, so the workbench links to it
 * instead of fetching: the browser owns the download and its filename.
 */
export function exportHref(view: ExportView, format: ExportFormat): string {
  return `/api/export${queryString({ view, format })}`;
}

export interface ApiClient {
  getHealth(signal?: AbortSignal): Promise<HealthInfo>;
  getSchema(options?: { signal?: AbortSignal; etag?: string | null }): Promise<JsonResult<SchemaSummary>>;
  compile(body: CompileRequest, signal?: AbortSignal): Promise<CompileResponse>;
  getTree(query: TreeQuery, signal?: AbortSignal): Promise<SchemaTreePage>;
  getNode(path: string, signal?: AbortSignal): Promise<SchemaNodeDetail>;
  search(q: string, limit?: number, signal?: AbortSignal): Promise<SchemaSearchPage>;
  validate(body: ValidateRequest, signal?: AbortSignal): Promise<ValidateResponse>;
  getFindings(run: string, query: FindingsQuery, signal?: AbortSignal): Promise<FindingsPage>;
  createDiff(body: DiffRequest, signal?: AbortSignal): Promise<PlanResponse>;
  getDiff(id: string, query?: { offset?: number; limit?: number }, signal?: AbortSignal): Promise<PlanResponse>;
  subscribe(body: SubscribeRequest, signal?: AbortSignal): Promise<SubscribeResponse>;
  cancelSubscription(id: string, signal?: AbortSignal): Promise<void>;
  advanceClock(advanceMs: number, signal?: AbortSignal): Promise<ClockResponse>;
  get(paths: string[], type?: GetDataType, signal?: AbortSignal): Promise<GetResponse>;
  set(
    body: { update?: Array<{ path: string; value: unknown }>; replace?: Array<{ path: string; value: unknown }>; delete?: string[] },
    signal?: AbortSignal,
  ): Promise<SetResponse>;
  openStream(id: string, callbacks: StreamCallbacks): StreamHandle;
}

export function createApiClient(): ApiClient {
  return {
    getHealth(signal) {
      return requestData<HealthInfo>("/api/health", {
        method: "GET",
        ...(signal === undefined ? {} : { signal }),
      });
    },

    compile(body, signal) {
      return requestData<CompileResponse>("/api/schema/compile", {
        method: "POST",
        jsonBody: body,
        ...(signal === undefined ? {} : { signal }),
      });
    },

    getSchema(options = {}) {
      const sendOptions: SendOptions = { method: "GET" };
      if (options.signal !== undefined) {
        sendOptions.signal = options.signal;
      }
      if (options.etag !== undefined && options.etag !== null) {
        sendOptions.ifNoneMatch = options.etag;
      }
      return request<SchemaSummary>("/api/schema", sendOptions);
    },

    getTree(query, signal) {
      const path = `/api/schema/tree${queryString({
        parent: query.parent,
        module: query.module,
        offset: query.offset,
        limit: query.limit ?? 500,
      })}`;
      return requestData<SchemaTreePage>(path, {
        method: "GET",
        ...(signal === undefined ? {} : { signal }),
      });
    },

    getNode(path, signal) {
      return requestData<SchemaNodeDetail>(
        `/api/schema/node${queryString({ path })}`,
        { method: "GET", ...(signal === undefined ? {} : { signal }) },
      );
    },

    search(q, limit = 20, signal) {
      return requestData<SchemaSearchPage>(
        `/api/schema/search${queryString({ q, limit })}`,
        { method: "GET", ...(signal === undefined ? {} : { signal }) },
      );
    },

    validate(body, signal) {
      return requestData<ValidateResponse>("/api/config/validate", {
        method: "POST",
        jsonBody: body,
        ...(signal === undefined ? {} : { signal }),
      });
    },

    async getFindings(run, query, signal) {
      // The server stores an unverifiable finding as severity `info` with an
      // unverifiable class, so it is fetched as `info` and narrowed here.
      const wantUnverifiable = query.severity === "unverifiable";
      const page = await requestData<FindingsPage>(
        `/api/config/runs/${encodeURIComponent(run)}/findings${queryString({
          class: query.class,
          severity: wantUnverifiable ? "info" : query.severity,
          table: query.table,
          offset: query.offset,
          limit: query.limit ?? 200,
        })}`,
        { method: "GET", ...(signal === undefined ? {} : { signal }) },
      );
      const findings = page.findings.map(normaliseFinding);
      if (!wantUnverifiable) {
        return { ...page, findings };
      }
      // Paging offsets still count plain `info` findings, so pages are exact
      // only while those stay rare; a server-side unverifiable filter removes the gap.
      const kept = findings.filter((finding) => finding.severity === "unverifiable");
      return {
        ...page,
        findings: kept,
        returned: kept.length,
        retained_matching: kept.length,
        total: query.class === undefined && query.table === undefined ? page.summary.unverifiable : kept.length,
      };
    },

    createDiff(body, signal) {
      return requestData<PlanResponse>("/api/diff", {
        method: "POST",
        jsonBody: body,
        ...(signal === undefined ? {} : { signal }),
      });
    },

    getDiff(id, query = {}, signal) {
      return requestData<PlanResponse>(
        `/api/diff/${encodeURIComponent(id)}${queryString({
          offset: query.offset,
          limit: query.limit ?? 500,
        })}`,
        { method: "GET", ...(signal === undefined ? {} : { signal }) },
      );
    },

    subscribe(body, signal) {
      return requestData<SubscribeResponse>("/api/gnmi/subscribe", {
        method: "POST",
        jsonBody: body,
        ...(signal === undefined ? {} : { signal }),
      });
    },

    async cancelSubscription(id, signal) {
      const response = await send(`/api/gnmi/subscribe/${encodeURIComponent(id)}`, {
        method: "DELETE",
        ...(signal === undefined ? {} : { signal }),
      });
      if (!response.ok && response.status !== 404) {
        const payload: unknown = await response.json().catch(() => null);
        throw errorFromResponse(response.status, response.statusText, payload);
      }
    },

    advanceClock(advanceMs, signal) {
      return requestData<ClockResponse>("/api/gnmi/clock", {
        method: "POST",
        jsonBody: { advance_ms: advanceMs },
        ...(signal === undefined ? {} : { signal }),
      });
    },

    get(paths, type = "ALL", signal) {
      return requestData<GetResponse>("/api/gnmi/get", {
        method: "POST",
        jsonBody: { path: paths, type, encoding: "JSON" },
        ...(signal === undefined ? {} : { signal }),
      });
    },

    set(body, signal) {
      return requestData<SetResponse>("/api/gnmi/set", {
        method: "POST",
        jsonBody: body,
        ...(signal === undefined ? {} : { signal }),
      });
    },

    openStream(id, callbacks) {
      return openEventStream(id, callbacks);
    },
  };
}

// ---------------------------------------------------------------------------
// SSE

export interface RawSseFrame {
  id: string | null;
  event: string | null;
  data: string;
}

/** Parses one `\n\n`-delimited block. Exported for the unit tests. */
export function parseSseBlock(block: string): RawSseFrame | null {
  let id: string | null = null;
  let event: string | null = null;
  const data: string[] = [];
  for (const line of block.split("\n")) {
    if (line.length === 0 || line.startsWith(":")) {
      continue;
    }
    const colon = line.indexOf(":");
    const field = colon < 0 ? line : line.slice(0, colon);
    let value = colon < 0 ? "" : line.slice(colon + 1);
    if (value.startsWith(" ")) {
      value = value.slice(1);
    }
    if (field === "id") {
      id = value;
    } else if (field === "event") {
      event = value;
    } else if (field === "data") {
      data.push(value);
    }
  }
  if (data.length === 0 && event === null) {
    return null;
  }
  return { id, event, data: data.join("\n") };
}

const CLOSE_CODES: ReadonlySet<string> = new Set([
  "stream_gap",
  "stream_overflow",
  "stream_rate_limit",
  "stream_event_limit",
  "stream_consumed",
  "subscription_too_large",
]);

export type StreamStatus = "connecting" | "open" | "reconnecting" | "closed";

export interface StreamCallbacks {
  onEvent(event: StreamEvent): void;
  onClose(close: StreamClose): void;
  onStatus(status: StreamStatus): void;
  onOverflow(dropped: number): void;
}

export interface StreamHandle {
  close(): void;
}

const QUEUE_CAP = 512;
const FLUSH_BATCH = 64;

function closeFromPayload(code: string, raw: string): StreamClose {
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw) as unknown;
  } catch {
    parsed = null;
  }
  if (isRecord(parsed)) {
    return {
      code: typeof parsed["code"] === "string" ? parsed["code"] : code,
      message:
        typeof parsed["message"] === "string" ? parsed["message"] : "the stream closed",
      detail: detailsOf(parsed["detail"]),
    };
  }
  return { code, message: "the stream closed", detail: {} };
}

function isStreamEvent(value: unknown): value is StreamEvent {
  if (!isRecord(value)) {
    return false;
  }
  return (
    typeof value["seq"] === "number" &&
    typeof value["path"] === "string" &&
    (value["op"] === "sync" || value["op"] === "update" || value["op"] === "delete")
  );
}

/**
 * Fetch-based SSE reader. A reconnect sends the last seen sequence as
 * `Last-Event-ID`; the server replays from its ring. Events are queued to a
 * bounded buffer and delivered in rAF batches, so a 2,000-event/s subscription
 * cannot force 2,000 DOM renders in one frame. Dropping the oldest event is
 * visible through `onOverflow` and never silent.
 */
export function openEventStream(id: string, callbacks: StreamCallbacks): StreamHandle {
  let stopped = false;
  let attempt = 0;
  let lastSeq: number | null = null;
  let controller: AbortController | null = null;
  let reconnectTimer: number | null = null;
  let flushTimer: number | null = null;
  const queue: StreamEvent[] = [];
  let dropped = 0;

  const scheduleFlush = (): void => {
    if (flushTimer !== null || stopped) {
      return;
    }
    flushTimer = window.requestAnimationFrame(() => {
      flushTimer = null;
      let delivered = 0;
      while (queue.length > 0 && delivered < FLUSH_BATCH) {
        const event = queue.shift();
        if (event !== undefined) {
          callbacks.onEvent(event);
          delivered += 1;
        }
      }
      if (queue.length > 0) {
        scheduleFlush();
      }
    });
  };

  const enqueue = (event: StreamEvent): void => {
    lastSeq = event.seq;
    if (queue.length >= QUEUE_CAP) {
      queue.shift();
      dropped += 1;
      callbacks.onOverflow(dropped);
    }
    queue.push(event);
    scheduleFlush();
  };

  const finish = (close: StreamClose): void => {
    if (stopped) {
      return;
    }
    stopped = true;
    if (reconnectTimer !== null) {
      window.clearTimeout(reconnectTimer);
      reconnectTimer = null;
    }
    if (flushTimer !== null) {
      window.cancelAnimationFrame(flushTimer);
      flushTimer = null;
    }
    callbacks.onStatus("closed");
    callbacks.onClose(close);
  };

  const scheduleReconnect = (): void => {
    if (stopped) {
      return;
    }
    attempt += 1;
    if (attempt > 6) {
      finish({
        code: "stream_lost",
        message: "the event stream did not recover after six attempts",
        detail: { attempts: attempt },
      });
      return;
    }
    callbacks.onStatus("reconnecting");
    const delay = Math.min(4_000, 250 * 2 ** (attempt - 1));
    reconnectTimer = window.setTimeout(() => {
      reconnectTimer = null;
      void connect();
    }, delay);
  };

  const consume = async (response: Response): Promise<void> => {
    if (!response.ok) {
      const payload: unknown = await response.json().catch(() => null);
      throw errorFromResponse(response.status, response.statusText, payload);
    }
    const body = response.body;
    if (body === null) {
      throw new ApiError("INTERNAL", "the stream answered without a body", response.status, {}, "");
    }
    attempt = 0;
    callbacks.onStatus("open");
    const reader = body.getReader();
    const decoder = new TextDecoder();
    let buffer = "";
    for (;;) {
      const { value, done } = await reader.read();
      if (stopped) {
        await reader.cancel();
        return;
      }
      if (done) {
        return;
      }
      buffer += decoder.decode(value, { stream: true });
      let split = buffer.indexOf("\n\n");
      while (split >= 0) {
        const block = buffer.slice(0, split);
        buffer = buffer.slice(split + 2);
        const frame = parseSseBlock(block);
        if (frame !== null) {
          handleFrame(frame);
        }
        split = buffer.indexOf("\n\n");
      }
    }
  };

  const handleFrame = (frame: RawSseFrame): void => {
    const name = frame.event ?? "message";
    if (CLOSE_CODES.has(name)) {
      finish(closeFromPayload(name, frame.data));
      return;
    }
    if (name === "sync" || name === "update" || name === "delete") {
      let parsed: unknown;
      try {
        parsed = JSON.parse(frame.data) as unknown;
      } catch {
        return;
      }
      if (isStreamEvent(parsed)) {
        enqueue(parsed);
      }
    }
  };

  const connect = async (): Promise<void> => {
    if (stopped) {
      return;
    }
    callbacks.onStatus(attempt === 0 ? "connecting" : "reconnecting");
    controller = new AbortController();
    const headers: Record<string, string> = { Accept: "text/event-stream" };
    if (lastSeq !== null) {
      headers["Last-Event-ID"] = String(lastSeq);
    }
    try {
      const response = await fetch(`/api/gnmi/subscribe/${encodeURIComponent(id)}/events`, {
        method: "GET",
        headers,
        cache: "no-store",
        signal: controller.signal,
      });
      await consume(response);
      scheduleReconnect();
    } catch (error) {
      if (stopped || abortRequested(error, controller?.signal)) {
        return;
      }
      if (error instanceof ApiError && error.code === "BUSY") {
        finish({
          code: "stream_consumed",
          message: error.message,
          detail: error.details,
        });
        return;
      }
      scheduleReconnect();
    }
  };

  void connect();

  return {
    close() {
      if (stopped) {
        return;
      }
      stopped = true;
      if (reconnectTimer !== null) {
        window.clearTimeout(reconnectTimer);
        reconnectTimer = null;
      }
      if (flushTimer !== null) {
        window.cancelAnimationFrame(flushTimer);
        flushTimer = null;
      }
      controller?.abort();
      queue.length = 0;
      callbacks.onStatus("closed");
    },
  };
}
