/**
 * One immutable state tree, one reducer, no framework. Only the workspace,
 * the mute flag, the operator's fixtures, and the subscription draft are
 * persisted; every other slice is rebuilt from the server after a schema or
 * datastore change.
 */

import type {
  DiffRequest,
  ErrorView,
  Finding,
  FindingClass,
  FindingsPage,
  HealthInfo,
  NodeKind,
  PlanEdge,
  PlanOperation,
  PlanResponse,
  SchemaModule,
  SchemaNodeDetail,
  SchemaNodeRow,
  SchemaSummary,
  Severity,
  StreamClose,
  StreamEvent,
  SubscribeMode,
  SubscribeResponse,
  SummaryCounts,
  ValidateResponse,
  WorkspaceId,
} from "../api/types";
import type { StreamStatus } from "../api/client";

export interface LoadReady<T> {
  status: "ready";
  data: T;
}

export interface LoadFailure {
  status: "error";
  error: ErrorView;
}

export type LoadState<T> =
  | { status: "idle" }
  | { status: "loading" }
  | LoadReady<T>
  | LoadFailure;

export interface SchemaTreeData {
  schemaId: number;
  nodes: ReadonlyMap<string, SchemaNodeRow>;
  children: ReadonlyMap<string, readonly string[]>;
  roots: readonly string[];
  truncated: boolean;
  /** Branches whose children are known to exist but were not crawled. */
  unloaded: ReadonlySet<string>;
}

export interface Selection {
  nodePath: string | null;
  findingId: string | null;
  opId: string | null;
  eventSeq: number | null;
}

export interface SchemaFilter {
  module: string | null;
  kind: NodeKind | null;
}

export interface ValidateFilter {
  severity: Severity | null;
  class: FindingClass | null;
  table: string | null;
  offset: number;
}

/** What a validation run read: a disk fixture or an operator's own JSON. */
export type ValidateSource =
  | { kind: "fixture"; fixture: string }
  | { kind: "inline"; name: string; text: string };

export interface ValidateData {
  response: ValidateResponse;
  source: ValidateSource;
  page: FindingsPage;
  findings: Finding[];
}

export interface RunRecord {
  runId: string;
  label: string;
  strict: boolean;
  summary: SummaryCounts;
}

export interface DiffPair {
  before: string;
  after: string;
}

export interface InlinePair {
  before: string;
  after: string;
}

export interface BlockedPlan {
  class: string;
  message: string;
  members: string[];
  edges: PlanEdge[];
}

export interface DiffData {
  pair: DiffPair;
  inline: boolean;
  plan: PlanResponse | null;
  blocked: BlockedPlan | null;
}

export interface TelemetrySession {
  subscription: SubscribeResponse;
  streamStatus: StreamStatus;
  events: readonly StreamEvent[];
  clockNs: number;
  clockTick: number;
  manual: boolean;
  dropped: number;
  close: StreamClose | null;
  startedAt: number;
}

export interface SubscriptionPath {
  path: string;
  mode: SubscribeMode;
  intervalMs: number;
}

export interface TelemetryDraft {
  paths: readonly SubscriptionPath[];
  heartbeatMs: number | null;
  suppressRedundant: boolean;
  updatesOnly: boolean;
}

export const MAX_SUBSCRIPTION_PATHS = 256;
export const EVENT_RING = 1024;

export interface AppState {
  view: WorkspaceId;
  modulesOpen: boolean;
  muted: boolean;
  health: LoadState<HealthInfo>;
  schema: LoadState<SchemaSummary>;
  tree: LoadState<SchemaTreeData>;
  treeExpanded: ReadonlySet<string>;
  node: LoadState<SchemaNodeDetail>;
  selection: Selection;
  schemaFilter: SchemaFilter;
  /** Pending enabled features; null while the sheet has no unsaved edits. */
  featureDraft: ReadonlySet<string> | null;
  compiling: boolean;
  validate: LoadState<ValidateData>;
  validateFilter: ValidateFilter;
  validateRuns: readonly RunRecord[];
  validateFixture: string;
  diff: LoadState<DiffData>;
  diffPair: DiffPair;
  telemetry: LoadState<TelemetrySession>;
  telemetryDraft: TelemetryDraft;
  lastAction: string;
  epoch: number;
}

export type Action =
  | { type: "view/set"; view: WorkspaceId }
  | { type: "modules/open"; open: boolean }
  | { type: "mute/set"; muted: boolean }
  | { type: "health/loading" }
  | { type: "health/ready"; data: HealthInfo }
  | { type: "health/error"; error: ErrorView }
  | { type: "schema/loading" }
  | { type: "schema/ready"; data: SchemaSummary }
  | { type: "schema/error"; error: ErrorView }
  | { type: "features/draft"; draft: ReadonlySet<string> | null }
  | { type: "compile/busy"; busy: boolean }
  | { type: "tree/loading" }
  | { type: "tree/ready"; data: SchemaTreeData; expanded: ReadonlySet<string> }
  | { type: "tree/error"; error: ErrorView }
  | {
      type: "tree/children";
      schemaId: number;
      parent: string;
      rows: readonly SchemaNodeRow[];
      /** The last page: only then is the parent fully loaded. */
      done: boolean;
    }
  | { type: "tree/expanded"; expanded: ReadonlySet<string> }
  | { type: "tree/toggle"; path: string }
  | { type: "schema/filter"; filter: SchemaFilter }
  | { type: "node/loading" }
  | { type: "node/ready"; data: SchemaNodeDetail }
  | { type: "node/error"; error: ErrorView }
  | { type: "node/idle" }
  | { type: "selection/node"; path: string | null }
  | { type: "selection/finding"; id: string | null }
  | { type: "selection/op"; id: string | null }
  | { type: "selection/event"; seq: number | null }
  | { type: "validate/loading" }
  | { type: "validate/ready"; data: ValidateData }
  | { type: "validate/error"; error: ErrorView }
  | { type: "validate/page"; page: FindingsPage; findings: Finding[] }
  | { type: "validate/filter"; filter: ValidateFilter }
  | { type: "validate/fixture"; fixture: string }
  | { type: "diff/loading" }
  | { type: "diff/ready"; data: DiffData }
  | { type: "diff/blocked"; data: DiffData }
  | { type: "diff/error"; error: ErrorView }
  | { type: "diff/pair"; pair: DiffPair }
  | { type: "telemetry/loading" }
  | { type: "telemetry/ready"; session: TelemetrySession }
  | { type: "telemetry/error"; error: ErrorView }
  | { type: "telemetry/status"; status: StreamStatus }
  | { type: "telemetry/events"; events: readonly StreamEvent[] }
  | { type: "telemetry/event"; event: StreamEvent }
  | { type: "telemetry/close"; close: StreamClose }
  | { type: "telemetry/overflow"; dropped: number }
  | { type: "telemetry/clock"; nowNs: number; manual: boolean; tick: number }
  | { type: "telemetry/reset" }
  | { type: "telemetry/draft"; draft: Partial<TelemetryDraft> }
  | { type: "status/text"; text: string };

const EMPTY_SELECTION: Selection = {
  nodePath: null,
  findingId: null,
  opId: null,
  eventSeq: null,
};

const DEFAULT_MODULES = ["/port:sonic-port"];

export const DEFAULT_SUBSCRIPTION: SubscriptionPath = {
  path: "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu",
  mode: "SAMPLE",
  intervalMs: 1000,
};

export interface StoreSeed {
  view?: WorkspaceId;
  muted?: boolean;
  validateFixture?: string;
  diffPair?: DiffPair;
  telemetryPaths?: readonly SubscriptionPath[];
}

export function initialise(seed: StoreSeed = {}): AppState {
  return {
    view: seed.view ?? "validate",
    modulesOpen: false,
    muted: seed.muted ?? true,
    health: { status: "idle" },
    schema: { status: "idle" },
    tree: { status: "idle" },
    treeExpanded: new Set<string>(),
    node: { status: "idle" },
    selection: EMPTY_SELECTION,
    schemaFilter: { module: null, kind: null },
    featureDraft: null,
    compiling: false,
    validate: { status: "idle" },
    validateFilter: { severity: null, class: null, table: null, offset: 0 },
    validateRuns: [],
    validateFixture: seed.validateFixture ?? "faults.json",
    diff: { status: "idle" },
    diffPair: seed.diffPair ?? { before: "vlan-broken.json", after: "clean.json" },
    telemetry: { status: "idle" },
    telemetryDraft: {
      paths: seed.telemetryPaths ?? [DEFAULT_SUBSCRIPTION],
      heartbeatMs: null,
      suppressRedundant: false,
      updatesOnly: false,
    },
    lastAction: "boot",
    epoch: 0,
  };
}

export function defaultExpanded(paths: Iterable<SchemaNodeRow>): ReadonlySet<string> {
  const expanded = new Set<string>();
  for (const node of paths) {
    if (node.children === 0 || node.kind === "choice") {
      continue;
    }
    const depth = node.path.split("/").length - 1;
    if (depth > 3) {
      continue;
    }
    const inDefaultModule = DEFAULT_MODULES.some(
      (root) => node.path === root || node.path.startsWith(`${root}/`),
    );
    if (inDefaultModule) {
      expanded.add(node.path);
    }
  }
  return expanded;
}

function failed(error: ErrorView): LoadFailure {
  return { status: "error", error };
}

function pushEvents(session: TelemetrySession, incoming: readonly StreamEvent[]): TelemetrySession {
  if (incoming.length === 0) {
    return session;
  }
  const merged = [...session.events, ...incoming];
  const events = merged.length > EVENT_RING ? merged.slice(merged.length - EVENT_RING) : merged;
  return { ...session, events };
}

function withSession(
  state: AppState,
  update: (session: TelemetrySession) => TelemetrySession,
): AppState {
  if (state.telemetry.status !== "ready") {
    return state;
  }
  return { ...state, telemetry: { status: "ready", data: update(state.telemetry.data) } };
}

function mergeChildren(
  tree: SchemaTreeData,
  parent: string,
  rows: readonly SchemaNodeRow[],
  done: boolean,
): SchemaTreeData {
  const nodes = new Map(tree.nodes);
  const children = new Map(tree.children);
  const unloaded = new Set(tree.unloaded);
  const known = new Set(children.get(parent) ?? []);
  const paths = [...known];
  for (const row of rows) {
    nodes.set(row.path, row);
    if (!known.has(row.path)) {
      paths.push(row.path);
      known.add(row.path);
    }
    if (row.children > 0 && !children.has(row.path)) {
      unloaded.add(row.path);
    }
  }
  children.set(parent, paths);
  if (done) {
    unloaded.delete(parent);
  }
  return { ...tree, nodes, children, unloaded };
}

export function reduce(state: AppState, action: Action): AppState {
  switch (action.type) {
    case "view/set":
      return state.view === action.view
        ? state
        : { ...state, view: action.view, epoch: state.epoch + 1 };
    case "modules/open":
      return state.modulesOpen === action.open ? state : { ...state, modulesOpen: action.open };
    case "mute/set":
      return state.muted === action.muted ? state : { ...state, muted: action.muted };
    case "health/loading":
      return { ...state, health: { status: "loading" } };
    case "health/ready":
      return { ...state, health: { status: "ready", data: action.data } };
    case "health/error":
      return { ...state, health: failed(action.error) };
    case "schema/loading":
      return { ...state, schema: { status: "loading" } };
    case "schema/ready":
      return { ...state, schema: { status: "ready", data: action.data } };
    case "schema/error":
      return { ...state, schema: failed(action.error) };
    case "features/draft":
      return { ...state, featureDraft: action.draft };
    case "compile/busy":
      return state.compiling === action.busy ? state : { ...state, compiling: action.busy };
    case "tree/loading":
      return { ...state, tree: { status: "loading" } };
    case "tree/ready":
      return {
        ...state,
        tree: { status: "ready", data: action.data },
        treeExpanded: action.expanded,
      };
    case "tree/error":
      return { ...state, tree: failed(action.error) };
    case "tree/children":
      // A page from an earlier schema generation must not merge into this tree.
      return state.tree.status === "ready" && state.tree.data.schemaId === action.schemaId
        ? {
            ...state,
            tree: {
              status: "ready",
              data: mergeChildren(state.tree.data, action.parent, action.rows, action.done),
            },
          }
        : state;
    case "tree/expanded":
      return { ...state, treeExpanded: action.expanded };
    case "tree/toggle": {
      const next = new Set(state.treeExpanded);
      if (next.has(action.path)) {
        next.delete(action.path);
      } else {
        next.add(action.path);
      }
      return { ...state, treeExpanded: next };
    }
    case "schema/filter":
      return { ...state, schemaFilter: action.filter };
    case "node/loading":
      return { ...state, node: { status: "loading" } };
    case "node/ready":
      return { ...state, node: { status: "ready", data: action.data } };
    case "node/error":
      return { ...state, node: failed(action.error) };
    case "node/idle":
      return { ...state, node: { status: "idle" } };
    case "selection/node":
      return state.selection.nodePath === action.path
        ? state
        : {
            ...state,
            selection: { ...state.selection, nodePath: action.path },
            node: { status: "idle" },
          };
    case "selection/finding":
      return state.selection.findingId === action.id
        ? state
        : { ...state, selection: { ...state.selection, findingId: action.id } };
    case "selection/op":
      return state.selection.opId === action.id
        ? state
        : { ...state, selection: { ...state.selection, opId: action.id } };
    case "selection/event":
      return state.selection.eventSeq === action.seq
        ? state
        : { ...state, selection: { ...state.selection, eventSeq: action.seq } };
    case "validate/loading":
      return { ...state, validate: { status: "loading" } };
    case "validate/ready": {
      const { response, source } = action.data;
      const record: RunRecord = {
        runId: response.run_id,
        label: sourceLabel(source),
        strict: response.strict,
        summary: response.summary,
      };
      const runs = [record, ...state.validateRuns.filter((run) => run.runId !== record.runId)];
      return {
        ...state,
        validate: { status: "ready", data: action.data },
        validateRuns: runs.slice(0, 16),
        validateFixture: source.kind === "fixture" ? source.fixture : state.validateFixture,
      };
    }
    case "validate/error":
      return { ...state, validate: failed(action.error) };
    case "validate/page": {
      if (state.validate.status !== "ready") {
        return state;
      }
      return {
        ...state,
        validate: {
          status: "ready",
          data: { ...state.validate.data, page: action.page, findings: action.findings },
        },
      };
    }
    case "validate/filter":
      return { ...state, validateFilter: action.filter };
    case "validate/fixture":
      return { ...state, validateFixture: action.fixture };
    case "diff/loading":
      return { ...state, diff: { status: "loading" } };
    case "diff/ready":
    case "diff/blocked":
      return { ...state, diff: { status: "ready", data: action.data } };
    case "diff/error":
      return { ...state, diff: failed(action.error) };
    case "diff/pair":
      return { ...state, diffPair: action.pair };
    case "telemetry/loading":
      return { ...state, telemetry: { status: "loading" } };
    case "telemetry/ready":
      return { ...state, telemetry: { status: "ready", data: action.session } };
    case "telemetry/error":
      return { ...state, telemetry: failed(action.error) };
    case "telemetry/status":
      return withSession(state, (session) => ({ ...session, streamStatus: action.status }));
    case "telemetry/event":
      return withSession(state, (session) => pushEvents(session, [action.event]));
    case "telemetry/events":
      return withSession(state, (session) => pushEvents(session, action.events));
    case "telemetry/close":
      return withSession(state, (session) => ({
        ...session,
        close: action.close,
        streamStatus: "closed",
      }));
    case "telemetry/overflow":
      return withSession(state, (session) => ({ ...session, dropped: action.dropped }));
    case "telemetry/clock":
      return withSession(state, (session) => ({
        ...session,
        clockNs: action.nowNs,
        clockTick: action.tick,
        manual: action.manual,
      }));
    case "telemetry/reset":
      return {
        ...state,
        telemetry: { status: "idle" },
        selection: { ...state.selection, eventSeq: null },
      };
    case "telemetry/draft": {
      const draft = { ...state.telemetryDraft, ...action.draft };
      if (draft.paths.length > MAX_SUBSCRIPTION_PATHS) {
        draft.paths = draft.paths.slice(0, MAX_SUBSCRIPTION_PATHS);
      }
      return { ...state, telemetryDraft: draft };
    }
    case "status/text":
      return state.lastAction === action.text ? state : { ...state, lastAction: action.text };
  }
}

export interface Store {
  getState(): AppState;
  dispatch(action: Action): void;
  subscribe(listener: (state: AppState) => void): () => void;
}

export function createStore(seed: StoreSeed = {}): Store {
  let state = initialise(seed);
  const listeners = new Set<(state: AppState) => void>();

  return {
    getState() {
      return state;
    },
    dispatch(action) {
      const next = reduce(state, action);
      if (next === state) {
        return;
      }
      state = next;
      for (const listener of listeners) {
        listener(state);
      }
    },
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}

export function sourceLabel(source: ValidateSource): string {
  return source.kind === "fixture" ? `config_db/${source.fixture}` : source.name;
}

export function schemaModules(state: AppState): readonly SchemaModule[] {
  return state.schema.status === "ready" ? state.schema.data.modules : [];
}

/** The features a recompile would enable: the draft, or what is compiled now. */
export function effectiveFeatures(state: AppState): ReadonlySet<string> {
  if (state.featureDraft !== null) {
    return state.featureDraft;
  }
  return new Set(state.schema.status === "ready" ? state.schema.data.enabled_features : []);
}

/** How many feature toggles differ from the compiled set. */
export function pendingFeatureCount(state: AppState): number {
  if (state.featureDraft === null || state.schema.status !== "ready") {
    return 0;
  }
  const compiled = new Set(state.schema.data.enabled_features);
  let count = 0;
  for (const feature of state.featureDraft) {
    if (!compiled.has(feature)) {
      count += 1;
    }
  }
  for (const feature of compiled) {
    if (!state.featureDraft.has(feature)) {
      count += 1;
    }
  }
  return count;
}

export function selectedFinding(state: AppState): Finding | null {
  if (state.validate.status !== "ready" || state.selection.findingId === null) {
    return null;
  }
  return (
    state.validate.data.findings.find((finding) => finding.id === state.selection.findingId) ??
    null
  );
}

export function selectedOperation(state: AppState): PlanOperation | null {
  if (state.diff.status !== "ready" || state.diff.data.plan === null) {
    return null;
  }
  return state.diff.data.plan.ops.find((operation) => operation.id === state.selection.opId) ?? null;
}

export function selectedEvent(state: AppState): StreamEvent | null {
  if (state.telemetry.status !== "ready" || state.selection.eventSeq === null) {
    return null;
  }
  return (
    state.telemetry.data.events.find((event) => event.seq === state.selection.eventSeq) ?? null
  );
}

/** Diff fixtures either live under `config_db/` or under `diff/`. */
export function diffFixturePath(fixture: string): string {
  return fixture.startsWith("diff/") ? fixture : `config_db/${fixture}`;
}

export function requestBody(pair: DiffPair, inline: InlinePair | null = null): DiffRequest {
  if (inline !== null) {
    return { before: { inline: inline.before }, after: { inline: inline.after } };
  }
  return {
    before: { path: diffFixturePath(pair.before) },
    after: { path: diffFixturePath(pair.after) },
  };
}
