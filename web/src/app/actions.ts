/**
 * The one place that talks to the server. Views dispatch intent here; every
 * request has an abort handle, every response is normalised into the store,
 * and only the fixtures an operator chose are persisted.
 */

import type { ApiClient } from "../api/client";
import { ApiError } from "../api/client.ts";
import type {
  CompileResponse,
  ErrorView,
  FindingsPage,
  GetDataType,
  GetResponse,
  PlanEdge,
  SchemaNodeRow,
  SetOp,
  SetResponse,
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
  diffFixturePath,
  effectiveFeatures,
  requestBody,
  sourceLabel,
  type Action,
  type BlockedPlan,
  type DiffPair,
  type InlinePair,
  type SchemaFilter,
  type SchemaTreeData,
  type Store,
  type TelemetryDraft,
  type ValidateFilter,
  type ValidateSource,
} from "../store/store.ts";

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
export const FINDINGS_PAGE = 100;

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
  loadChildren(parent: string): void;
  setFeatureDraft(features: ReadonlySet<string> | null): void;
  recompile(): void;
  compileInline(name: string, source: string): Promise<CompileResponse | null>;
  setModulesOpen(open: boolean): void;
  openRoute(route: Route): void;
  focusPath(path: string): void;
  selectNode(path: string | null): void;
  toggleNode(path: string): void;
  setExpanded(paths: Iterable<string>): void;
  setSchemaFilter(filter: SchemaFilter): void;
  runValidate(source: ValidateSource, strict: boolean): void;
  setValidateFilter(filter: ValidateFilter): void;
  refreshFindings(): void;
  runDiff(pair: DiffPair, inline?: InlinePair | null): void;
  selectOp(id: string | null): void;
  startTelemetry(): void;
  stopTelemetry(): void;
  advanceClock(ms: number): void;
  setTelemetryDraft(draft: Partial<TelemetryDraft>): void;
  selectEvent(seq: number | null): void;
  gnmiGet(path: string, type: GetDataType): Promise<GetResponse>;
  gnmiSet(op: SetOp, path: string, value: unknown): Promise<SetResponse>;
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
  offset?: number;
} {
  const query: { severity?: string; class?: string; table?: string; offset?: number } = {};
  if (filter.offset > 0) {
    query.offset = filter.offset;
  }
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
  const childLoads = new Map<string, AbortSignal>();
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
      const unloaded = new Set<string>();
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
          // Past the crawl cap a branch keeps its count and loads on expand.
          truncated = true;
          for (const parent of queue) {
            unloaded.add(parent);
          }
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
        unloaded,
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

  const runValidate = async (source: ValidateSource, strict: boolean): Promise<void> => {
    validateAbort?.abort();
    findingsAbort?.abort();
    const controller = new AbortController();
    validateAbort = controller;
    if (source.kind === "fixture") {
      dispatch({ type: "validate/fixture", fixture: source.fixture });
    }
    dispatch({ type: "validate/loading" });
    const filter = { ...store.getState().validateFilter, offset: 0 };
    dispatch({ type: "validate/filter", filter });
    const label = sourceLabel(source);
    status(`validating ${label}`);
    try {
      const response: ValidateResponse = await api.validate(
        {
          snapshot:
            source.kind === "fixture"
              ? { path: diffFixturePath(source.fixture) }
              : { inline: source.text },
          strict,
        },
        controller.signal,
      );
      const page: FindingsPage = await api.getFindings(
        response.run_id,
        { ...filterQuery(filter), limit: FINDINGS_PAGE },
        controller.signal,
      );
      if (controller.signal.aborted) {
        return;
      }
      dispatch({
        type: "validate/ready",
        data: { response, source, page, findings: page.findings },
      });
      const first = page.findings.find((finding) => finding.severity === "error") ?? page.findings[0];
      dispatch({ type: "selection/finding", id: first?.id ?? null });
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
        { ...filterQuery(state.validateFilter), limit: FINDINGS_PAGE },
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

  const afterCompile = async (result: CompileResponse, label: string): Promise<void> => {
    schemaEtag = null;
    dispatch({ type: "features/draft", draft: null });
    dispatch({ type: "selection/node", path: null });
    dispatch({ type: "node/idle" });
    await refreshSchema();
    await refreshHealth();
    await loadTree();
    const errors = result.diagnostics.filter((item) => item.severity === "error").length;
    note(
      `compiled ${label} \u00b7 schema ${String(result.schema_id)} \u00b7 ${String(result.counts.nodes)} nodes${errors > 0 ? ` \u00b7 ${plural(errors, "diagnostic", "diagnostics")}` : ""}`,
      errors > 0 ? "error" : "ok",
    );
    status(`schema ${String(result.schema_id)} \u00b7 ${label}`);
  };

  const recompile = async (): Promise<void> => {
    const features = [...effectiveFeatures(store.getState())].sort();
    dispatch({ type: "compile/busy", busy: true });
    status(`recompiling with ${plural(features.length, "feature", "features")}`);
    try {
      // An empty module list recompiles the current units with new features.
      const result = await api.compile({ modules: [], features });
      await afterCompile(result, plural(features.length, "feature", "features"));
    } catch (error) {
      const view = errorView(error);
      note(`recompile failed: ${view.message}`, "error");
      status(`recompile failed \u00b7 ${view.code}`);
    } finally {
      dispatch({ type: "compile/busy", busy: false });
    }
  };

  const compileInline = async (name: string, source: string): Promise<CompileResponse | null> => {
    // The paste replaces the module set, so only its own features still
    // resolve. The compiler requires the file stem to name the module.
    const module = name.replace(/\.yang$/, "").split("@")[0] ?? "";
    const declared = declaredFeatures(source);
    const features = [...effectiveFeatures(store.getState())]
      .filter((feature) => feature.startsWith(`${module}:`) && declared.has(feature.slice(module.length + 1)))
      .sort();
    dispatch({ type: "compile/busy", busy: true });
    status(`compiling ${name}`);
    try {
      const result = await api.compile({ modules: [{ name, source }], features });
      await afterCompile(result, name);
      return result;
    } catch (error) {
      const view = errorView(error);
      note(`compile failed: ${view.message}`, "error");
      status(`compile failed \u00b7 ${view.code}`);
      throw error;
    } finally {
      dispatch({ type: "compile/busy", busy: false });
    }
  };

  const loadChildren = async (parent: string): Promise<void> => {
    const state = store.getState();
    if (
      state.tree.status !== "ready" ||
      !state.tree.data.unloaded.has(parent) ||
      treeAbort === null ||
      childLoads.get(parent) === treeAbort.signal
    ) {
      return;
    }
    // Tied to the tree's controller, so a reload cancels the branch load.
    const signal = treeAbort.signal;
    const schemaId = state.tree.data.schemaId;
    childLoads.set(parent, signal);
    try {
      let offset = 0;
      for (;;) {
        const page = await api.getTree({ parent, offset, limit: 500 }, signal);
        if (signal.aborted || page.schema_id !== schemaId) {
          return;
        }
        const done = !page.truncated || page.nodes.length === 0;
        dispatch({ type: "tree/children", schemaId, parent, rows: page.nodes, done });
        if (done) {
          break;
        }
        offset += page.nodes.length;
      }
      status(`loaded children of ${parent}`);
    } catch (error) {
      if (isAborted(error)) {
        return;
      }
      note(`could not load ${parent}: ${errorView(error).message}`, "error");
    } finally {
      if (childLoads.get(parent) === signal) {
        childLoads.delete(parent);
      }
    }
  };

  const runDiff = async (pair: DiffPair, inline: InlinePair | null): Promise<void> => {
    diffAbort?.abort();
    const controller = new AbortController();
    diffAbort = controller;
    if (inline === null) {
      dispatch({ type: "diff/pair", pair });
      writeStored(STORAGE_KEYS.diffPair, pair);
    }
    dispatch({ type: "diff/loading" });
    status(inline === null ? `diffing ${pair.before} \u2192 ${pair.after}` : "diffing pasted snapshots");
    try {
      const plan = await api.createDiff(requestBody(pair, inline), controller.signal);
      if (controller.signal.aborted) {
        return;
      }
      dispatch({
        type: "diff/ready",
        data: { pair, inline: inline !== null, plan, blocked: null },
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
            data: { pair, inline: inline !== null, plan: null, blocked },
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
    writeStored(STORAGE_KEYS.gnmiPaths, draft.paths);
    status(`subscribing ${plural(draft.paths.length, "path", "paths")}`);
    try {
      const request: SubscribeRequest = {
        subscription: draft.paths.map((item) => ({
          path: item.path,
          mode: item.mode,
          ...(item.mode === "SAMPLE" ? { sample_interval: item.intervalMs } : {}),
          ...(draft.heartbeatMs === null ? {} : { heartbeat_interval: draft.heartbeatMs }),
          ...(draft.suppressRedundant ? { suppress_redundant: true } : {}),
          ...(draft.updatesOnly ? { updates_only: true } : {}),
        })),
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
      status(`${subscription.subscription} \u00b7 ${plural(draft.paths.length, "path", "paths")}`);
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
    if (route.view === "modules") {
      dispatch({ type: "modules/open", open: true });
      return;
    }
    dispatch({ type: "view/set", view: route.view });
    if (route.target !== null && route.target.length > 0) {
      if (route.view === "schema") {
        applyFocus(route.target);
      } else if (route.view === "validate") {
        dispatch({ type: "selection/finding", id: route.target });
      } else if (route.view === "diff") {
        dispatch({ type: "selection/op", id: route.target });
      } else if (route.view === "gnmi") {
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

    loadChildren(parent) {
      void loadChildren(parent);
    },

    setFeatureDraft(features) {
      dispatch({ type: "features/draft", draft: features });
    },

    recompile() {
      void recompile();
    },

    compileInline(name, source) {
      return compileInline(name, source);
    },

    setModulesOpen(open) {
      dispatch({ type: "modules/open", open });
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

    runValidate(source, strict) {
      if (source.kind === "fixture") {
        writeStored(STORAGE_KEYS.validateFixture, source.fixture);
      }
      void runValidate(source, strict);
    },

    setValidateFilter(filter) {
      dispatch({ type: "validate/filter", filter });
      void refreshFindings();
    },

    refreshFindings() {
      void refreshFindings();
    },

    runDiff(pair, inline = null) {
      void runDiff(pair, inline);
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

    async gnmiGet(path, type) {
      status(`Get ${type} ${path}`);
      try {
        return await api.get([path], type);
      } catch (error) {
        note(`Get failed: ${errorView(error).message}`, "error");
        throw error;
      }
    },

    async gnmiSet(op, path, value) {
      status(`Set ${op} ${path}`);
      const body =
        op === "delete" ? { delete: [path] } : { [op]: [{ path, value }] };
      try {
        const result = await api.set(body);
        note(
          result.noop ? "Set applied: no change" : `Set applied: ${plural(result.changes.length, "change", "changes")}`,
          "ok",
        );
        return result;
      } catch (error) {
        note(`Set refused: ${errorView(error).message}`, "error");
        throw error;
      }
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

/** Feature names a YANG source declares with a `feature` statement, ignoring comments and quoted strings. */
export function declaredFeatures(source: string): Set<string> {
  const code = source.replace(/\/\*[\s\S]*?\*\/|\/\/[^\n]*|"(?:[^"\\]|\\.)*"|'[^']*'/g, " ");
  return new Set(Array.from(code.matchAll(/(?<![\w-])feature\s+([A-Za-z_][\w.-]*)\s*[;{]/g), (match) => match[1] ?? ""));
}
