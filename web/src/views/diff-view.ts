/**
 * Diff workspace: a phase-grouped execution plan on the left, the selected
 * operation's field diff and dependency chain on the stage. A blocked plan
 * shows its class, members and refusing edges instead of pretending an order
 * exists.
 */

import { exportHref } from "../api/client.ts";
import type { PlanEdge, PlanOperation, PlanResponse } from "../api/types";
import { DIFF_FIXTURES } from "../app/actions.ts";
import type { AppState, BlockedPlan, DiffData, DiffPair, InlinePair } from "../store/store";
import { icon } from "../ui/icon.ts";
import { announce } from "../ui/live-region.ts";
import { el } from "../util/dom.ts";
import { formatCount, plural } from "../util/fmt";
import {
  copyButton,
  createSplit,
  emptyPanel,
  menu,
  menuItem,
  menuLabel,
  menuLink,
  openPasteDialog,
  sectionLabel,
  workspace,
  wsHead,
  type View,
  type ViewContext,
} from "./shared";

const PHASES = ["detach", "create", "update", "delete"] as const;

function phaseName(phase: number): string {
  return PHASES[phase] ?? `phase ${String(phase)}`;
}

const GLYPH: Readonly<Record<PlanOperation["op"], string>> = {
  create: "+",
  update: "~",
  delete: "−",
};

function fixtureLabel(fixture: string): string {
  return fixture.startsWith("diff/") ? fixture.slice(5) : fixture;
}

function valueText(field: string, value: unknown): string {
  return `"${field}": ${JSON.stringify(value) ?? String(value)}`;
}

function present(value: unknown): boolean {
  return value !== null && value !== undefined;
}

/** Edge adjacency of one plan: `from` must run before `to`. */
interface Graph {
  plan: PlanResponse;
  ordinal: Map<string, number>;
  byId: Map<string, PlanOperation>;
  upstream: Map<string, PlanEdge[]>;
  downstream: Map<string, PlanEdge[]>;
  trimmedFor: Map<string, PlanEdge[]>;
}

function push(map: Map<string, PlanEdge[]>, key: string, edge: PlanEdge): void {
  const list = map.get(key);
  if (list === undefined) {
    map.set(key, [edge]);
  } else {
    list.push(edge);
  }
}

function buildGraph(plan: PlanResponse): Graph {
  const graph: Graph = {
    plan,
    ordinal: new Map(),
    byId: new Map(),
    upstream: new Map(),
    downstream: new Map(),
    trimmedFor: new Map(),
  };
  plan.ops.forEach((operation, index) => {
    graph.ordinal.set(operation.id, index + 1);
    graph.byId.set(operation.id, operation);
  });
  for (const edge of plan.edges) {
    push(graph.upstream, edge.to, edge);
    push(graph.downstream, edge.from, edge);
  }
  for (const edge of plan.trimmed) {
    push(graph.trimmedFor, edge.to, edge);
  }
  return graph;
}

export function createDiffView(ctx: ViewContext): View {
  const { store, actions } = ctx;
  const root = workspace("diff", "Diff");
  root.classList.add("diff-view");

  // ---- header -------------------------------------------------------------
  const makeSelect = (label: string): HTMLSelectElement => {
    const select = el("select", { class: "select mono diff-pick", ariaLabel: label });
    for (const fixture of DIFF_FIXTURES) {
      select.append(el("option", { value: fixture, text: fixtureLabel(fixture), title: fixture }));
    }
    return select;
  };
  const beforeSelect = makeSelect("before snapshot");
  const afterSelect = makeSelect("after snapshot");
  const swapButton = el("button", {
    class: "btn btn-icon diff-swap",
    type: "button",
    text: "⇄",
    ariaLabel: "swap before and after",
    title: "Swap before and after",
  });
  const pasteButton = el("button", { class: "btn", type: "button", text: "Paste / Drop" });

  const verdict = el("span", { class: "diff-verdict convergence", attrs: { "aria-live": "polite" } });
  const summary = menu({
    label: "",
    ariaLabel: "plan summary and trimmed edges",
    className: "diff-summary",
    build: (close) => buildSummary(close),
  });
  summary.element.hidden = true;
  const planButton = el("button", { class: "btn btn-primary", type: "button", text: "Plan" });
  const more = menu({
    label: icon("more"),
    ariaLabel: "export plan",
    className: "btn-icon",
    build: () => {
      const state = store.getState();
      if (state.diff.status !== "ready" || state.diff.data.plan === null) {
        return [el("p", { class: "menu-note", text: "Plan a pair first to export it." })];
      }
      const planId = state.diff.data.plan.plan_id;
      return [
        menuLabel("Export plan"),
        menuLink("Export Plan · JSON", exportHref("plan", "json", planId)),
        menuLink("Export Plan · Markdown", exportHref("plan", "markdown", planId)),
      ];
    },
  });

  root.append(
    wsHead(
      "Diff controls",
      [beforeSelect, swapButton, afterSelect, pasteButton],
      [verdict, summary.element, planButton, more.element],
    ),
  );

  // ---- body ---------------------------------------------------------------
  const split = createSplit({
    id: "diff",
    initial: 0.46,
    minPx: 320,
    maxPx: 720,
    primaryLabel: "Execution plan operations",
    stageLabel: "Operation inspector",
  });
  const list = el("div", {
    class: "scroll diff-list",
    role: "listbox",
    tabIndex: -1,
    ariaLabel: "Plan operations in execution order",
  });
  const foot = el("div", { class: "pane-foot diff-foot" });
  const tally = el("span", { class: "mono diff-tally" });
  foot.append(tally, el("span", { class: "diff-legend", text: "↑ upstream · ↓ downstream" }));
  split.primary.append(list, foot);
  const stage = el("div", { class: "scroll diff-stage" });
  split.stage.append(stage);
  root.append(split.element);

  // ---- local state --------------------------------------------------------
  let lastInline: InlinePair | null = null;
  // Pasted input of a plan still loading or failed; null when it used the fixture pair.
  let pendingInline: InlinePair | null = null;
  let renderedDiff: AppState["diff"] | null = null;
  let renderedOp: string | null | undefined;
  let renderedPair: DiffPair | null = null;
  let graph: Graph | null = null;
  const rows = new Map<string, HTMLElement>();
  let marked: string[] = [];

  const currentPair = (): DiffPair => ({ before: beforeSelect.value, after: afterSelect.value });
  const submit = (inline: InlinePair | null): void => {
    pendingInline = inline;
    if (inline !== null) {
      lastInline = inline;
    }
    actions.runDiff(inline === null ? currentPair() : store.getState().diffPair, inline);
  };
  const plan = (): void => {
    submit(null);
  };
  /** The pasted pair behind the displayed or failed plan, if it was pasted. */
  const activeInline = (): InlinePair | null => {
    const diff = store.getState().diff;
    if (diff.status === "ready") {
      return diff.data.inline ? lastInline : null;
    }
    return pendingInline;
  };

  // ---- header renderers ---------------------------------------------------
  function buildSummary(close: () => void): Node[] {
    if (graph === null) {
      return [];
    }
    const trimmed = graph.plan.trimmed;
    const out: Node[] = [menuLabel("Trimmed · satisfied_by_existing")];
    if (trimmed.length === 0) {
      out.push(el("p", { class: "menu-note", text: "No edges were trimmed." }));
    }
    for (const edge of trimmed) {
      const target = graph.ordinal.get(edge.to);
      const label = `${edge.from} → ${target === undefined ? edge.to : `#${String(target)}`}`;
      out.push(
        menuItem(label, () => {
          close();
          if (target !== undefined) {
            select(edge.to, true);
          }
        }, { hint: edge.reason, disabled: target === undefined }),
      );
    }
    return out;
  }

  function renderHeader(state: AppState): void {
    if (renderedPair !== state.diffPair) {
      renderedPair = state.diffPair;
      pendingInline = null;
      beforeSelect.value = state.diffPair.before;
      afterSelect.value = state.diffPair.after;
    }
    const diff = state.diff;
    verdict.className = "diff-verdict convergence";
    verdict.title = "";
    summary.element.hidden = true;
    planButton.disabled = diff.status === "loading";
    if (diff.status === "loading") {
      verdict.classList.add("is-muted");
      verdict.textContent = "Planning…";
      return;
    }
    if (diff.status !== "ready") {
      verdict.textContent = "";
      return;
    }
    root.dataset["pair"] = `${diff.data.pair.before}|${diff.data.pair.after}`;
    const data = diff.data;
    if (data.blocked !== null || data.plan === null) {
      verdict.classList.add("is-critical");
      verdict.textContent = "✕ Blocked";
      return;
    }
    const ok = data.plan.applicable && data.plan.status === "ok";
    verdict.classList.add(ok ? "is-ok" : "is-critical");
    verdict.textContent = ok ? "✓ Replay converges" : "✕ Replay diverges";
    verdict.title = ok
      ? "The plan was replayed on a clone of before and matches after"
      : "Replaying the plan does not reproduce after";
    const counts = data.plan.counts;
    summary.button.textContent = `${formatCount(counts.ops)} ops · ${formatCount(counts.edges)} deps · ${formatCount(counts.trimmed)} trimmed ▾`;
    summary.button.setAttribute(
      "aria-label",
      `${formatCount(counts.ops)} ops · ${formatCount(counts.edges)} deps · ${formatCount(counts.trimmed)} trimmed, plan summary and trimmed edges`,
    );
    summary.element.hidden = false;
  }

  // ---- list ---------------------------------------------------------------
  function opRow(operation: PlanOperation, ordinal: number): HTMLElement {
    const row = el("div", {
      class: `row-select diff-op plan-row op-${operation.op}`,
      role: "option",
      id: `diff-op-${String(ordinal)}`,
      tabIndex: -1,
      ariaSelected: false,
      dataset: { op: operation.id },
    });
    // The name comes from the content (visible text plus an sr-only op), so
    // it always contains the text on screen.
    row.append(
      el("span", { class: "diff-mark", ariaHidden: true }),
      el("span", { class: "diff-num", text: `#${String(ordinal)}` }),
      el("span", { class: `diff-glyph op-${operation.op}`, text: GLYPH[operation.op], ariaHidden: true }),
      el("span", { class: "sr-only", text: ` ${operation.op} ` }),
      el("span", { class: "diff-table trunc", text: operation.table }),
      el("span", { class: "sr-only", text: " " }),
      el("span", { class: "diff-key trunc", text: operation.key, title: operation.key }),
    );
    return row;
  }

  function renderList(state: AppState): void {
    rows.clear();
    marked = [];
    renderedOp = undefined;
    list.removeAttribute("aria-busy");
    const diff = state.diff;
    if (diff.status === "loading") {
      list.setAttribute("aria-busy", "true");
      list.replaceChildren(el("p", { class: "diff-list-note", text: "Planning…" }));
      tally.textContent = "";
      return;
    }
    if (diff.status !== "ready" || graph === null) {
      list.replaceChildren(
        el("p", {
          class: "diff-list-note",
          text:
            diff.status === "ready"
              ? "No order: the plan is blocked."
              : diff.status === "error"
                ? "No plan."
                : "Pick a before and after snapshot, then Plan.",
        }),
      );
      tally.textContent = "";
      return;
    }
    const groups: Node[] = [];
    for (let phase = 0; phase < PHASES.length; phase += 1) {
      const ops = graph.plan.ops.filter((operation) => operation.phase === phase);
      if (ops.length > 0) {
        groups.push(phaseGroup(phase, ops));
      }
    }
    const other = graph.plan.ops.filter((operation) => operation.phase < 0 || operation.phase >= PHASES.length);
    if (other.length > 0) {
      groups.push(phaseGroup(-1, other));
    }
    if (groups.length === 0) {
      groups.push(el("p", { class: "diff-list-note", text: "Before and after are identical: nothing to apply." }));
    }
    if (graph.plan.truncated) {
      groups.push(
        el("p", {
          class: "diff-list-note",
          text: `Showing the first ${formatCount(graph.plan.ops.length)} of ${formatCount(graph.plan.counts.ops)} operations; counts are complete.`,
        }),
      );
    }
    list.replaceChildren(...groups);
    const counts = graph.plan.counts;
    tally.textContent = `+${String(counts.create)} create · ~${String(counts.update)} update · −${String(counts.delete)} delete`;
  }

  function phaseGroup(phase: number, ops: readonly PlanOperation[]): HTMLElement {
    const name = phase < 0 ? "OTHER" : phaseName(phase).toUpperCase();
    const headId = `diff-phase-${String(phase)}`;
    const group = el("div", { class: "diff-group", role: "group", attrs: { "aria-labelledby": headId } });
    group.append(
      el("div", {
        class: "label diff-group-head phase-name",
        id: headId,
        text: `${name} (${String(ops.length)})`,
      }),
    );
    for (const operation of ops) {
      const ordinal = graph?.ordinal.get(operation.id) ?? 0;
      const row = opRow(operation, ordinal);
      rows.set(operation.id, row);
      group.append(row);
    }
    return group;
  }

  function markSelection(opId: string | null): void {
    for (const id of marked) {
      const row = rows.get(id);
      if (row !== undefined) {
        row.setAttribute("aria-selected", "false");
        row.tabIndex = -1;
        row.removeAttribute("data-rel");
        const mark = row.querySelector(".diff-mark");
        if (mark !== null) {
          mark.textContent = "";
        }
      }
    }
    marked = [];
    const selected = opId === null ? undefined : rows.get(opId);
    const fallback = selected ?? list.querySelector<HTMLElement>(".diff-op") ?? undefined;
    if (fallback !== undefined) {
      fallback.tabIndex = 0;
      marked.push(fallback.dataset["op"] ?? "");
    }
    if (selected === undefined || opId === null || graph === null) {
      return;
    }
    selected.setAttribute("aria-selected", "true");
    const relate = (edges: readonly PlanEdge[] | undefined, pick: "from" | "to", glyph: string): void => {
      for (const edge of edges ?? []) {
        const row = rows.get(edge[pick]);
        if (row === undefined || row === selected) {
          continue;
        }
        row.dataset["rel"] = glyph === "↑" ? "up" : "down";
        const mark = row.querySelector(".diff-mark");
        if (mark !== null) {
          mark.textContent = glyph;
        }
        marked.push(edge[pick]);
      }
    };
    relate(graph.upstream.get(opId), "from", "↑");
    relate(graph.downstream.get(opId), "to", "↓");
  }

  function select(id: string, focus: boolean): void {
    actions.selectOp(id);
    const row = rows.get(id);
    if (row !== undefined) {
      row.scrollIntoView({ block: "nearest" });
      if (focus) {
        row.focus({ preventScroll: true });
      }
    }
  }

  list.addEventListener("click", (event) => {
    const row = (event.target as Element).closest<HTMLElement>(".diff-op");
    const id = row?.dataset["op"];
    if (id !== undefined) {
      select(id, true);
    }
  });
  list.addEventListener("keydown", (event) => {
    const all = [...rows.values()];
    if (all.length === 0) {
      return;
    }
    const current = store.getState().selection.opId;
    const at = all.findIndex((row) => row.dataset["op"] === current);
    let next: number;
    if (event.key === "ArrowDown") {
      next = Math.min(all.length - 1, at + 1);
    } else if (event.key === "ArrowUp") {
      next = Math.max(0, at - 1);
    } else if (event.key === "Home") {
      next = 0;
    } else if (event.key === "End") {
      next = all.length - 1;
    } else {
      return;
    }
    event.preventDefault();
    const id = all[next]?.dataset["op"];
    if (id !== undefined) {
      select(id, true);
    }
  });

  // ---- stage --------------------------------------------------------------
  function planCta(label = "Plan"): HTMLButtonElement {
    const button = el("button", { class: "btn btn-primary", type: "button", text: label });
    button.addEventListener("click", plan);
    return button;
  }

  function retryCta(): HTMLButtonElement {
    const button = el("button", { class: "btn btn-primary", type: "button", text: "Retry" });
    button.addEventListener("click", () => {
      submit(activeInline());
    });
    return button;
  }

  function renderStage(state: AppState): void {
    const diff = state.diff;
    if (diff.status === "idle") {
      stage.replaceChildren(
        emptyPanel(
          "No plan yet",
          "Pick a before and after snapshot (or paste your own), then Plan. Operations are ordered by dependency first, then phase, table rank and key.",
          [planCta()],
        ),
      );
      return;
    }
    if (diff.status === "loading") {
      stage.replaceChildren(el("p", { class: "diff-stage-note", text: "Planning…" }));
      return;
    }
    if (diff.status === "error") {
      stage.replaceChildren(
        emptyPanel(
          "Plan failed",
          `${diff.error.code}: ${diff.error.message}. A plan larger than 10,000 operations is refused whole rather than truncated.`,
          [retryCta()],
        ),
      );
      return;
    }
    if (diff.data.blocked !== null || graph === null) {
      stage.replaceChildren(blockedPanel(diff.data, diff.data.blocked));
      return;
    }
    const operation = state.selection.opId === null ? undefined : graph.byId.get(state.selection.opId);
    if (operation === undefined) {
      stage.replaceChildren(
        emptyPanel(
          graph.plan.ops.length === 0 ? "Nothing to apply" : "No operation selected",
          graph.plan.ops.length === 0
            ? "Before and after hold the same rows."
            : "Select an operation to see its field diff and the edges that placed it.",
        ),
      );
      return;
    }
    stage.replaceChildren(...operationDetail(graph, operation));
  }

  function opRef(g: Graph, id: string): string {
    const target = g.byId.get(id);
    const ordinal = g.ordinal.get(id);
    if (target === undefined || ordinal === undefined) {
      return id;
    }
    return `#${String(ordinal)}  ${GLYPH[target.op]} ${target.table} / ${target.key}`;
  }

  function edgeRows(g: Graph, edges: readonly PlanEdge[], pick: "from" | "to"): HTMLElement {
    const box = el("div", { class: "diff-deps" });
    for (const edge of edges) {
      const id = edge[pick];
      const known = g.byId.has(id);
      const row = el("button", {
        class: "diff-dep",
        type: "button",
        ...(known ? {} : { disabled: true }),
      });
      const text = el("span", { class: "diff-dep-text" });
      text.append(
        el("span", { class: "mono diff-dep-op trunc", text: opRef(g, id) }),
        el("span", { class: "diff-dep-reason", text: edge.reason }),
      );
      row.append(text, el("span", { class: "diff-dep-go", text: "→", ariaHidden: true }));
      if (known) {
        row.addEventListener("click", () => {
          select(id, true);
        });
      }
      box.append(row);
    }
    return box;
  }

  function operationDetail(g: Graph, operation: PlanOperation): Node[] {
    const ordinal = g.ordinal.get(operation.id) ?? 0;
    const num = `#${String(ordinal)}`;
    const head = el("div", { class: "diff-op-head" });
    const meta = el("div", { class: "diff-op-meta" });
    const kind = el("span", { class: "diff-op-kind" });
    kind.append(
      el("span", { class: `diff-glyph op-${operation.op}`, text: GLYPH[operation.op], ariaHidden: true }),
      el("span", { text: operation.op }),
    );
    meta.append(
      kind,
      el("span", {
        class: "muted",
        text: `${num} · ${phaseName(operation.phase)} · rank ${String(operation.rank)}`,
      }),
    );
    const metaRow = el("div", { class: "diff-op-metarow" });
    metaRow.append(meta, copyButton("Copy key", () => `${operation.table}|${operation.key}`));
    head.append(
      metaRow,
      el("h2", { class: "diff-op-title mono", text: `${operation.table} / ${operation.key}` }),
      el("p", {
        class: "diff-op-reason",
        text:
          operation.reason ??
          "No edge placed this operation; it is ordered by phase, table rank and key.",
      }),
    );

    const changes = el("section", { class: "diff-section" });
    changes.append(sectionLabel("Field changes"));
    const box = el("div", { class: "diff-fields mono", role: "group", ariaLabel: "field diff" });
    box.append(
      el("div", {
        class: "diff-fields-head trunc",
        text: operation.after?.pointer ?? operation.before?.pointer ?? `${operation.table}/${operation.key}`,
      }),
    );
    if (operation.delta.length === 0) {
      box.append(
        el("div", {
          class: "diff-line is-note",
          text: operation.op === "delete" ? "whole row removed" : "whole row added",
        }),
      );
    }
    for (const delta of operation.delta) {
      if (present(delta.before)) {
        box.append(diffLine("−", "is-del", valueText(delta.field, delta.before)));
      }
      if (present(delta.after)) {
        box.append(diffLine("+", "is-add", valueText(delta.field, delta.after)));
      }
    }
    changes.append(box);

    const up = g.upstream.get(operation.id) ?? [];
    const down = g.downstream.get(operation.id) ?? [];
    const deps = el("section", { class: "diff-section" });
    deps.append(sectionLabel(`Must run after (upstream · ${String(up.length)})`));
    deps.append(
      up.length > 0
        ? edgeRows(g, up, "from")
        : el("p", { class: "muted", text: `No upstream operations; ${num} only waits for its phase.` }),
    );
    deps.append(sectionLabel(`Required by (downstream · ${String(down.length)})`));
    deps.append(
      down.length > 0
        ? edgeRows(g, down, "to")
        : el("p", { class: "muted", text: `No downstream operations depend on ${num}.` }),
    );
    const trimmed = g.trimmedFor.get(operation.id) ?? [];
    if (trimmed.length > 0) {
      const details = el("details", { class: "diff-trimmed" });
      details.append(
        el("summary", {
          text: `${plural(trimmed.length, "trimmed edge", "trimmed edges")} (satisfied by existing rows in before)`,
        }),
      );
      for (const edge of trimmed) {
        const line = el("div", { class: "diff-trimmed-row" });
        line.append(
          el("span", { class: "mono trunc", text: edge.from }),
          el("span", { class: "muted", text: edge.reason }),
        );
        details.append(line);
      }
      deps.append(details);
    }
    return [head, changes, deps];
  }

  function diffLine(sign: string, tone: string, text: string): HTMLElement {
    const line = el("div", { class: `diff-line ${tone}` });
    line.append(el("span", { class: "diff-sign", text: sign, ariaHidden: true }), el("span", { class: "diff-text", text }));
    line.setAttribute("aria-label", `${sign === "+" ? "added" : "removed"} ${text}`);
    return line;
  }

  function blockedPanel(data: DiffData, blocked: BlockedPlan | null): HTMLElement {
    const panel = el("div", { class: "blocked-panel" });
    panel.append(
      el("div", { class: "diff-blocked-verdict", text: "✕ Blocked" }),
      el("h2", { class: "diff-op-title mono", text: blocked?.class ?? "plan_blocked" }),
      el("p", { class: "diff-op-reason", text: blocked?.message ?? "The server returned no plan." }),
    );
    if (blocked !== null && blocked.members.length > 0) {
      const section = el("section", { class: "diff-section" });
      section.append(sectionLabel(`Cycle members (${String(blocked.members.length)})`));
      const ul = el("ul", { class: "diff-blocked-list" });
      for (const member of blocked.members) {
        ul.append(el("li", { class: "mono trunc", text: member, title: member }));
      }
      section.append(ul);
      panel.append(section);
    }
    if (blocked !== null && blocked.edges.length > 0) {
      const section = el("section", { class: "diff-section" });
      section.append(sectionLabel(`Refusing edges (${String(blocked.edges.length)})`));
      const ul = el("ul", { class: "diff-blocked-list" });
      for (const edge of blocked.edges) {
        const li = el("li", { class: "diff-blocked-edge" });
        li.append(el("span", { class: "mono", text: `${edge.from} → ${edge.to}` }));
        if (edge.reason.length > 0) {
          li.append(el("span", { class: "muted", text: edge.reason }));
        }
        ul.append(li);
      }
      section.append(ul);
      panel.append(section);
    }
    const validate = el("button", { class: "btn btn-outline", type: "button", text: "Validate After Snapshot →" });
    validate.addEventListener("click", () => {
      if (data.inline && lastInline !== null) {
        actions.runValidate({ kind: "inline", name: "after (pasted)", text: lastInline.after }, false);
      } else {
        actions.runValidate({ kind: "fixture", fixture: data.pair.after }, false);
      }
      ctx.navigate({ view: "validate", target: null });
    });
    const row = el("div", { class: "empty-actions" });
    row.append(validate);
    panel.append(row);
    return panel;
  }

  // ---- render loop --------------------------------------------------------
  function render(state: AppState): void {
    renderHeader(state);
    const diffChanged = state.diff !== renderedDiff;
    if (diffChanged) {
      renderedDiff = state.diff;
      summary.close();
      more.close();
      graph =
        state.diff.status === "ready" && state.diff.data.plan !== null && state.diff.data.blocked === null
          ? buildGraph(state.diff.data.plan)
          : null;
      renderList(state);
      if (state.diff.status === "ready") {
        announce(verdict.textContent);
      }
    }
    if (diffChanged || state.selection.opId !== renderedOp) {
      renderedOp = state.selection.opId;
      markSelection(state.selection.opId);
      renderStage(state);
    }
  }

  // ---- controls -----------------------------------------------------------
  const onPick = (): void => {
    if (store.getState().diff.status !== "idle") {
      plan();
    }
  };
  beforeSelect.addEventListener("change", onPick);
  afterSelect.addEventListener("change", onPick);
  swapButton.addEventListener("click", () => {
    const inline = activeInline();
    if (inline !== null) {
      submit({ before: inline.after, after: inline.before });
      return;
    }
    const before = beforeSelect.value;
    beforeSelect.value = afterSelect.value;
    afterSelect.value = before;
    plan();
  });
  planButton.addEventListener("click", plan);
  pasteButton.addEventListener("click", () => {
    openPasteDialog({
      title: "Paste or drop snapshots",
      note: "Two CONFIG_DB JSON documents. They are planned in memory and never written to disk.",
      fields: [
        { label: "Before JSON", placeholder: "{ \"PORT\": { … } }", initial: lastInline?.before ?? "" },
        { label: "After JSON", placeholder: "{ \"PORT\": { … } }", initial: lastInline?.after ?? "" },
      ],
      submitLabel: "Plan",
      accept: ".json,application/json",
      onSubmit(values) {
        const [before = "", after = ""] = values;
        for (const [label, text] of [["before", before], ["after", after]] as const) {
          try {
            JSON.parse(text);
          } catch (error) {
            throw new Error(`${label} is not valid JSON: ${error instanceof Error ? error.message : String(error)}`);
          }
        }
        submit({ before, after });
      },
    });
  });

  let unsubscribe: (() => void) | null = null;
  return {
    id: "diff",
    element: root,
    activate() {
      unsubscribe ??= store.subscribe(render);
      renderedDiff = null;
      render(store.getState());
    },
    deactivate() {
      unsubscribe?.();
      unsubscribe = null;
    },
  };
}
