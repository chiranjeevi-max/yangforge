import type { ApiClient } from "../api/client";
import type { SchemaNodeRow, SchemaTreePage } from "../api/types";
import type { SchemaTreeData } from "../store/store";

const PAGE_SIZE = 500;
const MAX_TREE_NODES = 6_000;
const CRAWL_CONCURRENCY = 6;

interface Branch {
  parent: string;
  schemaId?: number;
  offset?: number;
}

export async function readTreePages(
  api: ApiClient,
  signal: AbortSignal,
  { parent, schemaId, offset = 0 }: Branch,
  receive: (page: SchemaTreePage) => void,
): Promise<number> {
  // The root has no expandable row. Beyond the initial crawl, page it on demand.
  const rootLimit = offset === 0 ? MAX_TREE_NODES : offset + PAGE_SIZE;
  const end = parent === "/" ? rootLimit : Infinity;
  for (;;) {
    signal.throwIfAborted();
    const page = await api.getTree({ parent, offset, limit: Math.min(PAGE_SIZE, end - offset) }, signal);
    signal.throwIfAborted();
    schemaId ??= page.schema_id;
    if (page.schema_id !== schemaId) {
      throw new Error("The schema changed while loading the tree. Reload the tree to continue.");
    }
    if (page.truncated && page.nodes.length === 0) {
      throw new Error("The server returned an empty page before the end of the tree.");
    }
    receive(page);
    offset += page.nodes.length;
    if (!page.truncated || offset >= end) {
      return schemaId;
    }
  }
}

export async function crawlTree(api: ApiClient, signal: AbortSignal): Promise<SchemaTreeData> {
  const nodes = new Map<string, SchemaNodeRow>();
  const children = new Map<string, string[]>();
  const unloaded = new Set<string>();
  const queue: SchemaNodeRow[] = [];

  const add = (parent: string, rows: SchemaNodeRow[]): void => {
    const paths = children.get(parent) ?? [];
    for (const row of rows) {
      nodes.set(row.path, row);
      paths.push(row.path);
      if (row.children > 0) {
        queue.push(row);
      }
    }
    children.set(parent, paths);
  };

  const schemaId = await readTreePages(api, signal, { parent: "/" }, (page) => {
    add("/", page.nodes);
    if (page.truncated && nodes.size >= MAX_TREE_NODES) {
      unloaded.add("/");
    }
  });

  // Reserve whole branches in tree order before issuing concurrent requests.
  let remaining = MAX_TREE_NODES - nodes.size;
  let cursor = 0;
  while (cursor < queue.length) {
    const batch: string[] = [];
    for (const row of queue.slice(cursor, cursor + CRAWL_CONCURRENCY)) {
      cursor++;
      if (row.children > remaining) {
        unloaded.add(row.path);
        continue;
      }
      remaining -= row.children;
      batch.push(row.path);
    }
    const branches = await Promise.all(batch.map(async (parent) => {
      const rows: SchemaNodeRow[] = [];
      await readTreePages(api, signal, { parent, schemaId }, (page) => rows.push(...page.nodes));
      return { parent, rows };
    }));
    for (const { parent, rows } of branches) {
      add(parent, rows);
    }
  }

  return { schemaId, nodes, children, roots: children.get("/") ?? [], truncated: unloaded.size > 0, unloaded };
}
