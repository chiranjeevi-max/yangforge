/**
 * Pure gNMI path completion over the compiled schema the workbench already
 * crawled. Child names come from `gnmi_path`; keys come from the schema row;
 * key values come from paths seen in the telemetry fixtures and a small set of
 * datastore keys. Ranking is exact prefix, case-insensitive prefix, then
 * subsequence, capped at 50 and sliced by the caller.
 */

import type { NodeKind, SchemaNodeRow } from "../api/types";

export interface PathCandidate {
  path: string;
  label: string;
  detail: string;
  kind: NodeKind | "origin" | "key" | "value";
  config: boolean;
}

export interface CompletionIndex {
  nodes: SchemaNodeRow[];
  byGnmi: ReadonlyMap<string, SchemaNodeRow>;
  children: ReadonlyMap<string, readonly SchemaNodeRow[]>;
  origins: string[];
  keyValues: ReadonlyMap<string, readonly string[]>;
}

const SEED_VALUES: Record<string, readonly string[]> = {
  name: ["Ethernet0", "Ethernet4", "Ethernet8", "PortChannel100", "Vlan100"],
  vrf_name: ["default"],
  neighbor: ["10.0.0.1", "10.0.0.2", "192.0.2.1"],
  port: ["Ethernet0", "Ethernet4", "PortChannel100"],
  aclname: ["DATAACL"],
  vlan_name: ["Vlan100"],
  VLAN_NAME: ["Vlan100"],
  VLAN_ID: ["100"],
};

/** Keep the same literal key bytes as the gNMI path renderer. */
export function encodeKeyValue(value: string): string {
  return encodeURIComponent(value)
    .replace(/[!'()*]/g, (c) => `%${c.charCodeAt(0).toString(16).toUpperCase()}`)
    .replaceAll("%3A", ":")
    .replaceAll("%3D", "=");
}

function parseBracketValues(path: string, into: Map<string, Set<string>>): void {
  for (const match of path.matchAll(/\[([^\]=]+)=([^\]]+)\]/g)) {
    const key = match[1];
    const value = match[2];
    if (key === undefined || value === undefined) {
      continue;
    }
    let bucket = into.get(key);
    if (bucket === undefined) {
      bucket = new Set<string>();
      into.set(key, bucket);
    }
    bucket.add(value);
  }
}

function parentOf(path: string): string {
  const slash = path.lastIndexOf("/");
  return slash < 0 ? "" : path.slice(0, slash);
}

function terminal(path: string): string {
  const slash = path.lastIndexOf("/");
  return slash < 0 ? path : path.slice(slash + 1);
}

export function buildCompletionIndex(nodes: Iterable<SchemaNodeRow>): CompletionIndex {
  const list: SchemaNodeRow[] = [];
  const byGnmi = new Map<string, SchemaNodeRow>();
  const children = new Map<string, SchemaNodeRow[]>();
  const origins: string[] = [];
  const originSeen = new Set<string>();
  const valueSets = new Map<string, Set<string>>();
  for (const [key, values] of Object.entries(SEED_VALUES)) {
    valueSets.set(key, new Set(values));
  }
  for (const node of nodes) {
    if (!node.gnmi_path) {
      continue;
    }
    list.push(node);
    byGnmi.set(node.gnmi_path, node);
    const parent = parentOf(node.gnmi_path);
    let bucket = children.get(parent);
    if (bucket === undefined) {
      bucket = [];
      children.set(parent, bucket);
    }
    bucket.push(node);
    const colon = node.gnmi_path.indexOf(":");
    if (colon > 0) {
      const origin = node.gnmi_path.slice(0, colon);
      if (!originSeen.has(origin)) {
        originSeen.add(origin);
        origins.push(origin);
      }
    }
    parseBracketValues(node.gnmi_path, valueSets);
    parseBracketValues(node.path, valueSets);
  }
  const keyValues = new Map<string, readonly string[]>();
  for (const [key, values] of valueSets) {
    keyValues.set(key, [...values].sort((left, right) => left.localeCompare(right)));
  }
  origins.sort((left, right) => left.localeCompare(right));
  return { nodes: list, byGnmi, children, origins, keyValues };
}

function subsequence(needle: string, haystack: string): boolean {
  let index = 0;
  for (const character of needle) {
    const found = haystack.indexOf(character, index);
    if (found < 0) {
      return false;
    }
    index = found + 1;
  }
  return true;
}

function rank(needle: string, label: string): number {
  if (needle.length === 0) {
    return 0;
  }
  const lowerNeedle = needle.toLowerCase();
  const lowerLabel = label.toLowerCase();
  if (label.startsWith(needle)) {
    return 0;
  }
  if (lowerLabel.startsWith(lowerNeedle)) {
    return 1;
  }
  if (lowerLabel.includes(lowerNeedle)) {
    return 2;
  }
  if (subsequence(lowerNeedle, lowerLabel)) {
    return 3;
  }
  return -1;
}

function toCandidate(node: SchemaNodeRow): PathCandidate {
  // A list cannot be walked as a path step without its key; name it here so
  // the row is actionable before the user types the opening bracket.
  const keyHint = node.kind === "list" && node.keys.length > 0
    ? ` \u00b7 [${node.keys.join(", ")}]`
    : "";
  const detail = node.type === null
    ? `${node.kind}${keyHint}`
    : `${node.kind} \u00b7 ${node.type}${keyHint}`;
  return {
    path: node.gnmi_path,
    label: node.name,
    detail,
    kind: node.kind,
    config: node.config,
  };
}

function keyCandidates(
  index: CompletionIndex,
  listPath: string,
  inside: string,
): PathCandidate[] {
  const row = index.byGnmi.get(listPath);
  if (row === undefined || row.keys.length === 0) {
    return [];
  }
  const equals = inside.indexOf("=");
  if (equals < 0) {
    const typed = inside;
    const out: PathCandidate[] = [];
    for (const key of row.keys) {
      const match = rank(typed, key);
      if (match < 0) {
        continue;
      }
      out.push({
        path: `${listPath}[${key}=`,
        label: key,
        detail: "key",
        kind: "key",
        config: row.config,
      });
    }
    return out;
  }
  const key = inside.slice(0, equals).trim();
  const typed = inside.slice(equals + 1);
  const values = index.keyValues.get(key) ?? [];
  const out: PathCandidate[] = [];
  for (const value of values) {
    if (typed.length > 0 && rank(typed, value) < 0) {
      continue;
    }
    out.push({
      path: `${listPath}[${key}=${value}]`,
      label: value,
      detail: `key value for ${key}`,
      kind: "value",
      config: row.config,
    });
  }
  return out;
}

export function completePath(
  index: CompletionIndex,
  rawInput: string,
  limit = 12,
): PathCandidate[] {
  let input = rawInput;
  if (!input.includes(":")) {
    const slash = input.indexOf("/");
    const head = slash < 0 ? input : input.slice(0, slash);
    if (slash > 0 && index.origins.includes(head)) {
      input = `${head}:${input.slice(slash)}`;
    }
  }
  if (input.length === 0) {
    return index.origins.slice(0, limit).map((origin) => ({
      path: `${origin}:`,
      label: `${origin}:`,
      detail: "origin",
      kind: "origin",
      config: true,
    }));
  }
  const openBracket = input.lastIndexOf("[");
  const closeBracket = input.lastIndexOf("]");
  if (openBracket > closeBracket) {
    const listPath = input.slice(0, openBracket);
    const inside = input.slice(openBracket + 1);
    return keyCandidates(index, listPath, inside).slice(0, limit);
  }

  const colon = input.indexOf(":");
  const origin = colon < 0 ? "" : input.slice(0, colon);
  const pathPart = colon < 0 ? input : input.slice(colon + 1);
  const fullPrefix = colon < 0 ? "" : `${origin}:`;

  if (colon < 0) {
    const hits: PathCandidate[] = [];
    for (const candidate of index.origins) {
      const match = rank(input, candidate);
      if (match < 0) {
        continue;
      }
      hits.push({
        path: `${candidate}:`,
        label: `${candidate}:`,
        detail: "origin",
        kind: "origin",
        config: true,
      });
    }
    return hits
      .sort((left, right) => rank(input, left.label) - rank(input, right.label))
      .slice(0, limit);
  }

  const slash = pathPart.lastIndexOf("/");
  const pending = slash < 0 ? pathPart : pathPart.slice(slash + 1);
  const parentPath = slash < 0 ? fullPrefix : `${fullPrefix}${pathPart.slice(0, slash)}`;
  // A trailing slash means "list children", not "match an empty segment".
  const target = pathPart.endsWith("/")
    ? `${fullPrefix}${pathPart.slice(0, -1)}`
    : parentPath;
  const bucket = index.children.get(target) ?? [];
  const hits: Array<{ candidate: PathCandidate; score: number }> = [];
  const seen = new Set<string>();
  for (const node of bucket) {
    const label = terminal(node.gnmi_path);
    if (seen.has(label)) {
      continue;
    }
    const score = rank(pending, label);
    if (score < 0) {
      continue;
    }
    seen.add(label);
    hits.push({ candidate: toCandidate(node), score });
  }
  hits.sort((left, right) => left.score - right.score);
  return hits.slice(0, limit).map((hit) => hit.candidate);
}
