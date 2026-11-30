/**
 * The one place that talks to the server. Views dispatch intent here; every
 * request has an abort handle, every response is normalised into the store,
 * and only the fixtures an operator chose are persisted.
 */

import type { ApiClient } from "../api/client";
import { ApiError } from "../api/client.ts";
import type {
  ErrorView,
  FindingsPage,
  PlanEdge,
  SchemaNodeRow,
  StreamClose,
  StreamEvent,
  SubscribeRequest,
  ValidateResponse,
} from "../api/types";
import type { Foley } from "../audio/foley";
import type { ToastHost } from "../ui/toast";
import { plural } from "../util/fmt.ts";
import { STORAGE_KEYS, writeStored } from "../util/storage.ts";
import type { Route } from "./router";
import {
  defaultExpanded,
  requestBody,
  type Action,
  type BlockedPlan,
  type DiffPair,
  type SchemaFilter,
  type SchemaTreeData,
  type Store,
  type TelemetryDraft,
  type ValidateFilter,
} from "../store/store";

export const VALIDATE_FIXTURES: readonly string[] = [
  "faults.json",
  "clean.json",
  "vlan-broken.json",
  "acl-orphan.json",
  "mac-fault.json",
  "large-12k.json",
];

export const DIFF_FIXTURES: readonly string[] = [
  "clean.json",
  "faults.json",
  "vlan-broken.json",
  "acl-orphan.json",
  "mac-fault.json",
  "large-12k.json",
  "diff/create-target-before.json",
  "diff/create-target-after.json",
  "diff/blocked-delete-before.json",
  "diff/blocked-delete-after.json",
  "diff/detach-before.json",
  "diff/detach-after.json",
  "diff/delete-ref-before.json",
  "diff/delete-ref-after.json",
];

const MAX_TREE_NODES = 6_000;
const CRAWL_CONCURRENCY = 6;

export interface ActionDeps {
  store: Store;
  api: ApiClient;
  foley: Foley;
  toast: ToastHost;
  announce(message: string, assertive?: boolean): void;
}

export interface AppActions {
  boot(): void;
  refreshSchema(): void;
  refreshHealth(): void;
  loadTree(): void;
  loadModule(path: string): void;
  openRoute(route: Route): void;
  focusPath(path: string): void;
  selectNode(path: string | null): void;
  toggleNode(path: string): void;
  setExpanded(paths: Iterable<string>): void;
  setSchemaFilter(filter: SchemaFilter): void;
  runValidate(fixture: string, strict: boolean): void;
  setValidateFilter(filter: ValidateFilter): void;
  refreshFindings(): void;
  runDiff(pair: DiffPair): void;
  selectOp(id: string | null): void;
  startTelemetry(): void;
  stopTelemetry(): void;
  advanceClock(ms: number): void;
  setTelemetryDraft(draft: Partial<TelemetryDraft>): void;
  selectEvent(seq: number | null): void;
  toggleMute(): void;
  announceStatus(text: string, assertive?: boolean): void;
}

export function errorView(error: unknown): ErrorView {
  if (error instanceof ApiError) {
    return error.toView();
  }
  if (error instanceof DOMException && error.name === "AbortError") {
    return {
      code: "ABORTED",
      message: "the request was superseded by a newer one",
      requestId: "",
      status: 0,
      details: {},
    };
  }
  const message = error instanceof Error ? error.message : String(error);
  return {
    code: "INTERNAL",
    message,
    requestId: "",
    status: 0,
    details: {},
  };
}

function isAborted(error: unknown): boolean {
  return error instanceof DOMException && error.name === "AbortError";
}

function stringArray(value: unknown): string[] {
  if (!Array.isArray(value)) {
    return [];
  }
  const out: string[] = [];
  for (const item of value) {
    if (typeof item === "string") {
      out.push(item);
    }
  }
  return out;
}

function edgeArray(value: unknown): PlanEdge[] {
  if (!Array.isArray(value)) {
    return [];
  }
  const out: PlanEdge[] = [];
  for (const item of value) {
    if (typeof item !== "object" || item === null) {
      continue;
    }
    const record = item as Record<string, unknown>;
    const from = record["from"];
    const to = record["to"];
    const reason = record["reason"];
    if (typeof from === "string" && typeof to === "string") {
      out.push({ from, to, reason: typeof reason === "string" ? reason : "" });
    }
  }
  return out;
}

export function blockedFromError(error: ApiError): BlockedPlan | null {
  if (error.code !== "PLAN_BLOCKED") {
    return null;
  }
  const details = error.details;
  const className = typeof details["class"] === "string" ? details["class"] : "plan_blocked";
  const detailMessage = typeof details["message"] === "string" ? details["message"] : null;
  const at = typeof details["at"] === "string" ? details["at"] : null;
  const target = typeof details["target"] === "string" ? details["target"] : null;
  const referrers = stringArray(details["referrers"]);
  let message = detailMessage ?? error.message;
  if (at !== null) {
    message = `${message} at \`${at}\``;
  } else if (target !== null) {
    message = `${message}: target \`${target}\`${referrers.length > 0 ? ` still referenced by ${referrers.join(", ")}` : ""}`;
  }
  return {
    class: className,
    message,
    members: stringArray(details["members"]),
    edges: edgeArray(details["edges"]),
  };
}

export function filterQuery(filter: ValidateFilter): {
  severity?: string;
  class?: string;
  table?: string;
} {
  const query: { severity?: string; class?: string; table?: string } = {};
  if (filter.severity !== null) {
    query.severity = filter.severity;
  }
  if (filter.class !== null) {
    query.class = filter.class;
  }
  if (filter.table !== null) {
    query.table = filter.table;
  }
  return query;
}

function ancestorsOf(path: string): string[] {
  const out: string[] = [];
  let cursor = path;
  for (;;) {
    const slash = cursor.lastIndexOf("/");
    if (slash <= 0) {
      break;
    }
    cursor = cursor.slice(0, slash);
    out.push(cursor);
  }
  return out;
}

export function createActions(deps: ActionDeps): AppActions {
  const { store, api, foley, toast } = deps;

  let schemaEtag: string | null = null;
  let treeAbort: AbortController | null = null;
  let nodeAbort: AbortController | null = null;
  let validateAbort: AbortController | null = null;
  let findingsAbort: AbortController | null = null;
  let diffAbort: AbortController | null = null;
  let clockAbort: AbortController | null = null;

  let streamHandle: { close(): void } | null = null;
  let activeSubscription: string | null = null;
  let eventBuffer: StreamEvent[] = [];
  let flushHandle: number | null = null;
  let droppedAnnounced = 0;
  let pendingFocus: string | null = null;

  const dispatch = (action: Action): void => {
    store.dispatch(action);
  };

  const status = (text: string): void => {
    dispatch({ type: "status/text", text });
  };

  const note = (message: string, tone: "info" | "ok" | "error"): void => {
    deps.announce(message, tone === "error");
    toast.show(message, tone);
    if (tone === "error") {
      foley.error();
    } else if (tone === "ok") {
      foley.confirm();
    }
  };

  const applyFocus = (path: string): void => {
    const state = store.getState();
    if (state.tree.status !== "ready") {
      pendingFocus = path;
      return;
    }
    pendingFocus = null;
    const expanded = new Set(state.treeExpanded);
    for (const ancestor of ancestorsOf(path)) {
      const node = state.tree.data.nodes.get(ancestor);
      if (node !== undefined && node.children > 0) {
        expanded.add(ancestor);
      }
    }
    if (expanded.size !== state.treeExpanded.size) {
      dispatch({ type: "tree/expanded", expanded });
    }
    store.dispatch({ type: "selection/node", path });
    void loadNode(path);
  };

  const loadNode = async (path: string): Promise<void> => {
    nodeAbort?.abort();
    const controller = new AbortController();
    nodeAbort = controller;
    const state = store.getState();
    if (state.selection.nodePath === path) {
      dispatch({ type: "node/loading" });
    }
    try {
      const detail = await api.getNode(path, controller.signal);
      if (store.getState().selection.nodePath !== path) {
        return;
      }
      dispatch({ type: "node/ready", data: detail });
      status(`inspecting ${detail.path}`);
    } catch (error) {
      if (isAborted(error)) {
        return;
      }
      if (store.getState().selection.nodePath !== path) {
        return;
      }
      dispatch({ type: "node/error", error: errorView(error) });
      status("node lookup failed");
    }
  };

  const loadTree = async (): Promise<void> => {
    treeAbort?.abort();
    const controller = new AbortController();
    treeAbort = controller;
    dispatch({ type: "tree/loading" });
    try {
      const rootsPage = await api.getTree({ parent: "/", limit: 500 }, controller.signal);
      const nodes = new Map<string, SchemaNodeRow>();
      const children = new Map<string, readonly string[]>();
      const roots: string[] = [];
      const queue: string[] = [];
      const addNodes = (parent: string, rows: readonly SchemaNodeRow[]): void => {
        const existing = children.get(parent) ?? [];
        const paths: string[] = [...existing];
        for (const row of rows) {
          nodes.set(row.path, row);
          paths.push(row.path);
          if (row.children > 0) {
            queue.push(row.path);
          }
        }
        children.set(parent, paths);
      };
      addNodes("/", rootsPage.nodes);
      for (const row of rootsPage.nodes) {
        roots.push(row.path);
      }
      let truncated = false;
      const fetchAll = async (parent: string): Promise<void> => {
        let offset = 0;
        for (;;) {
          const page = await api.getTree(
            { parent, offset, limit: 500 },
            controller.signal,
          );
          addNodes(page.parent, page.nodes);
          if (!page.truncated) {
            return;
          }
          offset += page.nodes.length;
          if (page.nodes.length === 0) {
            truncated = true;
            return;
          }
        }
      };
      while (queue.length > 0) {
        if (nodes.size >= MAX_TREE_NODES) {
          truncated = true;
          break;
        }
        const batch = queue.splice(0, CRAWL_CONCURRENCY);
        await Promise.all(batch.map((parent) => fetchAll(parent)));
        status(`schema ${String(nodes.size)} nodes`);
      }
      if (controller.signal.aborted) {
        return;
      }
      const data: SchemaTreeData = {
        schemaId: rootsPage.schema_id,
        nodes,
        children,
        roots,
        truncated,
      };
      dispatch({
        type: "tree/ready",
        data,
        expanded: defaultExpanded(nodes.values()),
      });
      status(`schema tree ready \u00b7 ${String(nodes.size)} nodes`);
      if (pendingFocus !== null) {
        applyFocus(pendingFocus);
      }
    } catch (error) {
      if (isAborted(error)) {
        return;
      }
      dispatch({ type: "tree/error", error: errorView(error) });
      status("schema tree failed");
    }
  };

  const refreshSchema = async (): Promise<void> => {
    const state = store.getState();
    if (state.schema.status !== "ready") {
      dispatch({ type: "schema/loading" });
    }
    try {
      const result = await api.getSchema(
        schemaEtag === null ? {} : { etag: schemaEtag },
      );
      if (result.kind === "not-modified") {
        status("schema not modified \u00b7 304");
        return;
      }
      schemaEtag = result.etag;
      dispatch({ type: "schema/ready", data: result.data });
    } catch (error) {
      dispatch({ type: "schema/error", error: errorView(error) });
      note("schema summary failed to load", "error");
    }
  };

  const refreshHealth = async (): Promise<void> => {
    const state = store.getState();
    if (state.health.status !== "ready") {
      dispatch({ type: "health/loading" });
    }
    try {
      const health = await api.getHealth();
      dispatch({ type: "health/ready", data: health });
    } catch (error) {
      dispatch({ type: "health/error", error: errorView(error) });
    }
  };

  const runValidate = async (fixture: string, strict: boolean): Promise<void> => {
    validateAbort?.abort();
    findingsAbort?.abort();
    const controller = new AbortController();
    validateAbort = controller;
    dispatch({ type: "validate/fixture", fixture });
    dispatch({ type: "validate/loading" });
    const filter = store.getState().validateFilter;
    status(`validating config_db/${fixture}`);
    try {
      const response: ValidateResponse = await api.validate(
        {
          snapshot: { path: `config_db/${fixture}` },
          strict,
        },
        controller.signal,
      );
      const page: FindingsPage = await api.getFindings(
        response.run_id,
        { ...filterQuery(filter), limit: 200 },
        controller.signal,
      );
      if (controller.signal.aborted) {
        return;
      }
      dispatch({
        type: "validate/ready",
        data: { response, fixture, page, findings: page.findings },
      });
      const first = page.findings.find((finding) => finding.severity === "error") ?? page.findings[0];
      if (first !== undefined) {
        dispatch({ type: "selection/finding", id: first.id });
      }
      const summary = response.summary;
      note(
        `validation ${response.run_id}: ${String(summary.error)} error, ${String(summary.warning)} warning, ${String(summary.unverifiable)} unverifiable`,
        summary.error === 0 ? "ok" : "info",
      );
      status(`${response.run_id} \u00b7 ${String(response.findings_total)} findings`);
    } catch (error) {
      if (isAborted(error)) {
        return;
      }
      const view = errorView(error);
      dispatch({ type: "validate/error", error: view });
      status(`validation failed \u00b7 ${view.code}`);
      note(`validation failed: ${view.message}`, "error");
    }
  };

  const refreshFindings = async (): Promise<void> => {
    const state = store.getState();
    if (state.validate.status !== "ready") {
      return;
    }
    findingsAbort?.abort();
    const controller = new AbortController();
    findingsAbort = controller;
    const run = state.validate.data.response.run_id;
    try {
      const page = await api.getFindings(
        run,
        { ...filterQuery(state.validateFilter), limit: 200 },
        controller.signal,
      );
      if (controller.signal.aborted) {
        return;
      }
      dispatch({ type: "validate/page", page, findings: page.findings });
      const selected = store.getState().selection.findingId;
      if (
        selected !== null &&
        !page.findings.some((finding) => finding.id === selected)
      ) {
        dispatch({ type: "selection/finding", id: page.findings[0]?.id ?? null });
      }
      status(
        `${run} \u00b7 ${String(page.total)}${page.total_exact ? "" : " retained"} matching`,
      );
    } catch (error) {
      if (isAborted(error)) {
        return;
      }
      note(`finding filter failed: ${errorView(error).message}`, "error");
    }
  };

  const loadModule = async (path: string): Promise<void> => {
    status(`compiling ${path}`);
    try {
      const result = await api.compile({ modules: [{ path }], features: [] });
      schemaEtag = null;
      dispatch({ type: "selection/node", path: null });
      dispatch({ type: "node/idle" });
      await refreshSchema();
      await refreshHealth();
      await loadTree();
      note(
        `compiled ${path} \u00b7 schema ${String(result.schema_id)} \u00b7 ${String(result.counts.nodes)} nodes`,
        "ok",
      );
      status(`schema ${String(result.schema_id)} \u00b7 ${path}`);
    } catch (error) {
      const view = errorView(error);
      note(`compile failed: ${view.message}`, "error");
      status(`compile failed \u00b7 ${view.code}`);
    }
  };

  const runDiff = async (pair: DiffPair): Promise<void> => {
    diffAbort?.abort();
    const controller = new AbortController();
    diffAbort = controller;
    dispatch({ type: "diff/pair", pair });
    dispatch({ type: "diff/loading" });
    writeStored(STORAGE_KEYS.diffPair, pair);
    status(`diffing ${pair.before} \u2192 ${pair.after}`);
    try {
      const plan = await api.createDiff(requestBody(pair), controller.signal);
      if (controller.signal.aborted) {
        return;
      }
      dispatch({
        type: "diff/ready",
        data: { pair, plan, blocked: null },
      });
      const first = plan.ops[0];
      if (first !== undefined) {
        dispatch({ type: "selection/op", id: first.id });
      }
      note(
        `plan ${plan.plan_id}: ${String(plan.counts.ops)} operations, ${plan.applicable ? "converges" : "diverges"}`,
        plan.applicable ? "ok" : "error",
      );
      status(`${plan.plan_id} \u00b7 ${String(plan.counts.ops)} operations`);
    } catch (error) {
      if (isAborted(error)) {
        return;
      }
      if (error instanceof ApiError) {
        const blocked = blockedFromError(error);
        if (blocked !== null) {
          dispatch({
            type: "diff/blocked",
            data: {
              pair,
              plan: null,
              blocked,
            },
          });
          dispatch({ type: "selection/op", id: null });
          note(`plan blocked: ${blocked.class}`, "error");
          status(`plan blocked \u00b7 ${blocked.class}`);
          return;
        }
      }
      const view = errorView(error);
      dispatch({ type: "diff/error", error: view });
      note(`diff failed: ${view.message}`, "error");
      status(`diff failed \u00b7 ${view.code}`);
    }
  };

  const flushEvents = (): void => {
    flushHandle = null;
    if (eventBuffer.length === 0) {
      return;
    }
    const batch = eventBuffer;
    eventBuffer = [];
    dispatch({ type: "telemetry/events", events: batch });
    const latest = batch[batch.length - 1];
    if (latest !== undefined) {
      status(`stream seq ${String(latest.seq)} \u00b7 ${latest.path}`);
    }
  };

  const queueEvent = (event: StreamEvent): void => {
    eventBuffer.push(event);
    if (eventBuffer.length > 1024) {
      eventBuffer.splice(0, eventBuffer.length - 1024);
    }
    if (flushHandle === null) {
      flushHandle = window.requestAnimationFrame(flushEvents);
    }
  };

  const stopTelemetry = (notify: boolean): void => {
    streamHandle?.close();
    streamHandle = null;
    if (flushHandle !== null) {
      window.cancelAnimationFrame(flushHandle);
      flushHandle = null;
    }
    eventBuffer = [];
    const subscription = activeSubscription;
    activeSubscription = null;
    if (subscription !== null) {
      void api.cancelSubscription(subscription).catch(() => {
        // The server may already have closed the subscription; cancellation is
        // idempotent and a 404 changes nothing in the UI.
      });
    }
    if (notify) {
      dispatch({ type: "telemetry/reset" });
      note("telemetry stream stopped", "info");
      status("telemetry stopped");
    }
  };

  const startTelemetry = async (): Promise<void> => {
    const draft = store.getState().telemetryDraft;
    stopTelemetry(false);
    dispatch({ type: "telemetry/loading" });
    writeStored(STORAGE_KEYS.telemetryPath, draft.path);
    writeStored(STORAGE_KEYS.telemetryMode, draft.mode);
    status(`subscribing ${draft.path}`);
    try {
      const request: SubscribeRequest = {
        subscription: [
          draft.mode === "SAMPLE"
            ? {
                path: draft.path,
                mode: draft.mode,
                sample_interval: draft.intervalMs,
              }
            : { path: draft.path, mode: draft.mode },
        ],
        encoding: "JSON",
      };
      const [subscription, health] = await Promise.all([
        api.subscribe(request),
        api.getHealth().catch(() => null),
      ]);
      activeSubscription = subscription.subscription;
      const nowNs = health?.clock.now_ns ?? 0;
      dispatch({
        type: "telemetry/ready",
        session: {
          subscription,
          streamStatus: "connecting",
          events: [],
          clockNs: nowNs,
          clockTick: health?.clock.tick ?? 0,
          manual: health?.clock.manual ?? true,
          dropped: 0,
          close: null,
          startedAt: performance.now(),
        },
      });
      streamHandle = api.openStream(subscription.subscription, {
        onEvent: queueEvent,
        onStatus: (streamStatus) => {
          dispatch({ type: "telemetry/status", status: streamStatus });
          if (streamStatus === "open") {
            deps.announce(
              `telemetry ${subscription.subscription} open on ${plural(subscription.paths.length, "path", "paths")}`,
            );
          }
        },
        onClose: (close: StreamClose) => {
          dispatch({ type: "telemetry/close", close });
          note(`stream closed: ${close.code}`, "error");
        },
        onOverflow: (dropped) => {
          dispatch({ type: "telemetry/overflow", dropped });
          if (droppedAnnounced === 0) {
            droppedAnnounced = dropped;
            deps.announce(
              `event buffer full; dropped ${String(dropped)} oldest events`,
              true,
            );
          }
        },
      });
      droppedAnnounced = 0;
      note(
        `subscribed ${subscription.subscription} \u00b7 ${plural(subscription.paths.length, "path", "paths")}`,
        "ok",
      );
      status(`${subscription.subscription} \u00b7 ${draft.mode}`);
    } catch (error) {
      const view = errorView(error);
      dispatch({ type: "telemetry/error", error: view });
      status(`subscribe failed \u00b7 ${view.code}`);
      note(`subscribe failed: ${view.message}`, "error");
    }
  };

  const advanceClock = async (ms: number): Promise<void> => {
    clockAbort?.abort();
    const controller = new AbortController();
    clockAbort = controller;
    try {
      const clock = await api.advanceClock(ms, controller.signal);
      dispatch({
        type: "telemetry/clock",
        nowNs: clock.now_ns,
        manual: clock.manual,
        tick: clock.tick,
      });
      status(`clock +${String(ms)} ms \u00b7 tick ${String(clock.tick)}`);
    } catch (error) {
      if (isAborted(error)) {
        return;
      }
      const view = errorView(error);
      note(`clock advance failed: ${view.message}`, "error");
    }
  };

  const openRoute = (route: Route): void => {
    dispatch({ type: "view/set", view: route.view });
    if (route.target !== null && route.target.length > 0) {
      if (route.view === "schema") {
        applyFocus(route.target);
      } else if (route.view === "validate") {
        dispatch({ type: "selection/finding", id: route.target });
      } else if (route.view === "diff") {
        dispatch({ type: "selection/op", id: route.target });
      } else if (route.view === "telemetry") {
        const seq = Number(route.target);
        if (Number.isInteger(seq)) {
          dispatch({ type: "selection/event", seq });
        }
      }
    }
  };

  return {
    boot() {
      void refreshSchema();
      void refreshHealth();
      void loadTree();
    },

    refreshSchema() {
      void refreshSchema();
    },

    refreshHealth() {
      void refreshHealth();
    },

    loadTree() {
      void loadTree();
    },

    loadModule(path) {
      void loadModule(path);
    },

    openRoute,

    focusPath(path) {
      applyFocus(path);
    },

    selectNode(path) {
      if (path === null) {
        nodeAbort?.abort();
        dispatch({ type: "selection/node", path: null });
        dispatch({ type: "node/idle" });
        return;
      }
      store.dispatch({ type: "selection/node", path });
      void loadNode(path);
    },

    toggleNode(path) {
      dispatch({ type: "tree/toggle", path });
    },

    setExpanded(paths) {
      dispatch({ type: "tree/expanded", expanded: new Set(paths) });
    },

    setSchemaFilter(filter) {
      dispatch({ type: "schema/filter", filter });
    },

    runValidate(fixture, strict) {
      writeStored(STORAGE_KEYS.validateFixture, fixture);
      void runValidate(fixture, strict);
    },

    setValidateFilter(filter) {
      dispatch({ type: "validate/filter", filter });
      void refreshFindings();
    },

    refreshFindings() {
      void refreshFindings();
    },

    runDiff(pair) {
      void runDiff(pair);
    },

    selectOp(id) {
      dispatch({ type: "selection/op", id });
    },

    startTelemetry() {
      void startTelemetry();
    },

    stopTelemetry() {
      stopTelemetry(true);
    },

    advanceClock(ms) {
      void advanceClock(ms);
    },

    setTelemetryDraft(draft) {
      dispatch({ type: "telemetry/draft", draft });
    },

    selectEvent(seq) {
      dispatch({ type: "selection/event", seq });
    },

    toggleMute() {
      const muted = !store.getState().muted;
      dispatch({ type: "mute/set", muted });
      foley.setMuted(muted);
      deps.announce(muted ? "interface audio muted" : "interface audio on");
      if (!muted) {
        foley.click();
      }
      status(muted ? "audio muted" : "audio on");
    },

    announceStatus(text, assertive = false) {
      deps.announce(text, assertive);
      status(text);
    },
  };
}
