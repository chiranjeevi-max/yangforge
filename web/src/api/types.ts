/**
 * Wire types for the routes in `crates/yangforge-server/src/routes`. Every
 * union here is the literal set the server emits; a field the workbench does
 * not read is deliberately absent rather than typed as `unknown`.
 */

/** The four workspaces behind the top-bar tabs. */
export type WorkspaceId = "validate" | "schema" | "diff" | "gnmi";

/** Every hash route: a workspace, or the Modules sheet over one. */
export type ViewId = WorkspaceId | "modules";

export type Severity = "error" | "warning" | "info" | "unverifiable";

export type FindingClass =
  | "broken_leafref"
  | "unreferenced_binding"
  | "ref_ambiguous"
  | "range_violation"
  | "pattern_mismatch"
  | "invalid_cidr"
  | "invalid_mac"
  | "invalid_type"
  | "missing_key"
  | "duplicate_key"
  | "missing_mandatory"
  | "value_conflict"
  | "unknown_field"
  | "unmapped_table"
  | "noncanonical_value"
  | "pattern_unsupported"
  | "xpath_unsupported"
  | "deviation_unapplied"
  | "node_not_enabled"
  | "leafref_unverifiable"
  | "key_shape"
  | "duplicate_json_key";

export type NodeKind =
  | "container"
  | "list"
  | "leaf"
  | "leaf-list"
  | "choice"
  | "case"
  | "anydata"
  | "anyxml"
  | "rpc"
  | "action"
  | "input"
  | "output"
  | "notification";

export type SourceKind = "yang" | "binding";

export interface ApiErrorEnvelope {
  error: {
    code: string;
    message: string;
    details: unknown;
    request_id: string;
  };
}

export interface ErrorView {
  code: string;
  message: string;
  requestId: string;
  status: number;
  details: Record<string, unknown>;
}

export interface HealthInfo {
  status: string;
  version: string;
  uptime_s: number;
  schema_id: number;
  schema_digest: string;
  datastore: { config: number; state: number };
  clock: { now_ns: number; tick: number; manual: boolean };
  transport: string;
}

export interface ModuleProvenance {
  vendor: string;
  source: string;
  license: string;
  file: string;
}

export interface SchemaModule {
  name: string;
  namespace: string;
  prefix: string;
  revision: string | null;
  provenance: ModuleProvenance | null;
}

export interface SchemaDiagnostic {
  code: string;
  severity: string;
  message: string;
  module: string | null;
  line: number;
  column: number;
}

export interface SchemaExcluded {
  path: string;
  expression: string;
  line: number;
  column: number;
}

export interface SchemaDeviation {
  module: string | null;
  target: string;
  applied: boolean;
  line: number;
  column: number;
}

export interface SchemaUnverifiable {
  node: string;
  path: string;
  reason: string;
  line: number;
  column: number;
}

export interface SchemaSummary {
  schema_id: number;
  digest: string;
  etag: string;
  modules: SchemaModule[];
  module_count: number;
  node_count: number;
  type_count: number;
  key_count: number;
  features: string[];
  enabled_features: string[];
  excluded: SchemaExcluded[];
  deviations: SchemaDeviation[];
  unverifiable: SchemaUnverifiable[];
  diagnostics: SchemaDiagnostic[];
  transport: string;
}

export interface SchemaNodeRow {
  path: string;
  gnmi_path: string;
  name: string;
  module: string | null;
  kind: NodeKind;
  config: boolean;
  type: string | null;
  keys: string[];
  mandatory: boolean;
  children: number;
  line: number;
  column: number;
}

export interface SchemaTreePage {
  schema_id: number;
  parent: string;
  offset: number;
  limit: number;
  total: number;
  truncated: boolean;
  nodes: SchemaNodeRow[];
  transport: string;
}

export interface SchemaSearchItem {
  path: string;
  gnmi_path: string;
  name: string;
  module: string | null;
  kind: NodeKind;
  type: string | null;
  config: boolean;
}

export interface CompileModule {
  name?: string;
  source?: string;
  path?: string;
}

export interface CompileRequest {
  modules: CompileModule[];
  features: string[];
}

export interface CompileResponse {
  schema_id: number;
  generation: number;
  etag: string;
  digest: string;
  modules: SchemaModule[];
  counts: { nodes: number; types: number; modules: number };
  diagnostics: SchemaDiagnostic[];
  transport: string;
}

export interface SchemaSearchPage {
  query: string;
  total: number;
  items: SchemaSearchItem[];
  transport: string;
}

export interface TypeInterval {
  min: number;
  max: number;
}

export interface TypePattern {
  expression: string;
  invert: boolean;
  supported: boolean;
}

export interface TypeEnum {
  name: string;
  value: number;
}

export interface TypeBit {
  name: string;
  position: number;
}

export interface TypeInfo {
  name: string;
  base: string;
  fraction_digits: number;
  ranges: TypeInterval[];
  lengths: TypeInterval[];
  patterns: TypePattern[];
  enums: TypeEnum[];
  bits: TypeBit[];
  leafref: string | null;
  require_instance: boolean;
  union_members: string[];
  unsupported: string[];
}

export interface SchemaConstraint {
  kind: "must" | "when";
  expression: string;
  support: { supported: boolean; reason?: string; offset?: number };
  line: number;
  column: number;
}

export interface SchemaNodeDetail {
  schema_id: number;
  path: string;
  gnmi_path: string;
  identity: string;
  name: string;
  kind: NodeKind;
  module: string | null;
  namespace: string | null;
  revision: string | null;
  config: boolean;
  mandatory: boolean;
  presence: boolean;
  key: boolean;
  keys: string[];
  type: TypeInfo | null;
  defaults: string[] | null;
  constraints: SchemaConstraint[];
  unverifiable: { reason: string; line: number; column: number } | null;
  children: number;
  line: number;
  column: number;
  transport: string;
}

export interface Finding {
  id: string;
  class: FindingClass;
  severity: Severity;
  pointer: string;
  table: string | null;
  key: string | null;
  field: string | null;
  value: unknown;
  schema_path: string | null;
  module: string | null;
  line: number | null;
  column: number | null;
  excerpt: string | null;
  message: string;
  source: SourceKind;
}

export interface Coverage {
  tables_total: number;
  tables_mapped: number;
  rows: number;
  rows_validated: number;
  rows_skipped: number;
  fields_unmapped: number;
}

export interface SummaryCounts {
  error: number;
  warning: number;
  info: number;
  unverifiable: number;
}

export interface FindingsPage {
  run_id: string;
  strict: boolean;
  findings_total: number;
  summary: SummaryCounts;
  cap: number;
  truncated: boolean;
  coverage: Coverage;
  total: number;
  total_exact: boolean;
  retained_matching: number;
  unverifiable_hidden: number;
  by_class: Record<string, number>;
  offset: number;
  limit: number;
  returned: number;
  findings: Finding[];
  transport: string;
}

export interface ValidateResponse {
  run_id: string;
  summary: SummaryCounts;
  findings_total: number;
  truncated: boolean;
  strict: boolean;
  coverage: Coverage;
  by_class: Record<string, number>;
  findings: Finding[];
  findings_page: { offset: number; limit: number; returned: number; total: number };
  schema_id: number;
  transport: string;
}

export interface PlanDelta {
  field: string;
  before: unknown;
  after: unknown;
}

export interface PlanRowRef {
  pointer: string;
  key_text: string;
}

export type PlanOpKind = "create" | "update" | "delete";

export interface PlanOperation {
  id: string;
  op: PlanOpKind;
  phase: number;
  table: string;
  key: string;
  rank: number;
  reason: string | null;
  delta: PlanDelta[];
  before: PlanRowRef | null;
  after: PlanRowRef | null;
}

export interface PlanEdge {
  from: string;
  to: string;
  reason: string;
}

export interface PlanCounts {
  create: number;
  update: number;
  delete: number;
  edges: number;
  trimmed: number;
  ops: number;
}

export interface PlanResponse {
  plan_id: string;
  status: string;
  applicable: boolean;
  counts: PlanCounts;
  ops: PlanOperation[];
  edges: PlanEdge[];
  trimmed: PlanEdge[];
  findings: unknown[];
  offset: number;
  limit: number;
  truncated: boolean;
  transport: string;
}

export type SubscribeMode = "ON_CHANGE" | "SAMPLE" | "TARGET_DEFINED";

export interface SubscribePath {
  path: string;
  mode: SubscribeMode;
  sample_interval_ms: number | null;
  heartbeat_interval_ms: number | null;
  kind: string | null;
}

export interface SubscribeResponse {
  subscription: string;
  schema_id: number;
  encoding: string;
  paths: SubscribePath[];
  first_seq: number;
  history_start_seq: number;
  expiry_tick: number;
  transport: string;
  transport_note: string;
}

export type StreamOp = "sync" | "update" | "delete";

export interface StreamEvent {
  seq: number;
  subscription: string;
  path: string;
  op: StreamOp;
  value: unknown;
  previous: unknown;
  ts_ns: number;
  mode: string;
  reason: string;
}

export interface StreamClose {
  code: string;
  message: string;
  detail: Record<string, unknown>;
}

export interface ClockResponse {
  advanced_ms: number;
  now_ns: number;
  tick: number;
  manual: boolean;
  transport: string;
}

export interface SetChange {
  op: string;
  path: string;
  previous: unknown;
  value: unknown;
}

export type GetDataType = "ALL" | "CONFIG" | "STATE";

export type SetOp = "update" | "replace" | "delete";

export interface SetResponse {
  applied: boolean;
  noop: boolean;
  changes: SetChange[];
  unverifiable: number;
  timestamp_ns: number;
  schema_id: number;
  transport: string;
}

export interface GetUpdate {
  path: string;
  value: unknown;
  defaulted: boolean;
}

export interface GetNotification {
  path: string;
  timestamp_ns: number;
  update: GetUpdate[];
}

export interface GetResponse {
  notification: GetNotification[];
  schema_id: number;
  type: string;
  encoding: string;
  transport: string;
}

export interface DiffSnapshotRef {
  path: string;
  inline?: string;
}

export interface SubscribeRequest {
  prefix?: string;
  subscription: Array<{
    path: string;
    mode: SubscribeMode;
    sample_interval?: number;
    heartbeat_interval?: number;
    suppress_redundant?: boolean;
    updates_only?: boolean;
  }>;
  encoding: "JSON" | "JSON_IETF";
}

export interface ValidateRequest {
  snapshot: { path: string } | { inline: string };
  strict: boolean;
}

export interface DiffRequest {
  before: DiffSnapshotRef | { inline: string };
  after: DiffSnapshotRef | { inline: string };
}
