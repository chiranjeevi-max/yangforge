/**
 * Diff scene: two snapshot pickers, an ordered plan grouped by phase, the
 * dependency reason on every row, a field-level inspector, and an explicit
 * replay-convergence badge. A blocked plan shows its class, members, and edges
 * instead of pretending an order exists.
 */

import type { PlanDelta, PlanOperation } from "../api/types";
import { badge } from "../ui/badge.ts";
import { button } from "../ui/button.ts";
import { createTable } from "../ui/table.ts";
import { icon } from "../ui/icon.ts";
import { el } from "../util/dom.ts";
import {
  formatCount,
  formatValue,
  middleText,
} from "../util/fmt";
import type { AppState, BlockedPlan, DiffPair } from "../store/store";
import { DIFF_FIXTURES } from "../app/actions.ts";
import {
  emptyPanel,
  inspectorSection,
  type View,
  type ViewContext,
} from "./shared";

const ORDERED_PAIR: DiffPair = { before: "vlan-broken.json", after: "clean.json" };

const PHASE_LABEL: Record<number, string> = {
  0: "detach",
  1: "create",
  2: "update",
  3: "delete",
};

function phaseName(phase: number): string {
  return PHASE_LABEL[phase] ?? `phase ${String(phase)}`;
}

function opGlyph(op: PlanOperation): string {
  if (op.op === "create") {
    return "+";
  }
  if (op.op === "delete") {
    return "\u2212";
  }
  return "~";
}

function valueText(value: unknown): string {
  return value === null || value === undefined ? "\u2205" : formatValue(value);
}

export function createDiffView(context: ViewContext): View {
  const { store, actions, revealInspector } = context;
  const root = el("section", { class: "view diff-view" });
  const inspector = el("div", { class: "inspector-scene" });

  // ---- toolbar ----------------------------------------------------------
  const header = el("div", { class: "view-toolbar" });
  const titleGroup = el("div", { class: "view-title-group" });
  titleGroup.append(el("h1", { class: "view-title", text: "diff" }));
  const subtitle = el("span", { class: "view-sub", text: "ordered change plan" });
  titleGroup.append(subtitle);
  header.append(titleGroup);
  const tools = el("div", { class: "toolbar-controls" });

  const beforeSelect = el("select", { class: "select", ariaLabel: "before snapshot" });
  const afterSelect = el("select", { class: "select", ariaLabel: "after snapshot" });
  for (const fixture of DIFF_FIXTURES) {
    const label = fixture.startsWith("diff/") ? fixture : `config_db/${fixture}`;
    const first = el("option", { text: label });
    first.value = fixture;
    beforeSelect.append(first);
    const second = el("option", { text: label });
    second.value = fixture;
    afterSelect.append(second);
  }
  const beforeControl = el("label", { class: "control" });
  beforeControl.append(el("span", { class: "control-label", text: "before" }));
  beforeControl.append(beforeSelect);
  const arrow = el("span", { class: "diff-arrow", ariaHidden: true });
  arrow.append(icon("arrow-right"));
  const afterControl = el("label", { class: "control" });
  afterControl.append(el("span", { class: "control-label", text: "after" }));
  afterControl.append(afterSelect);
  const runButton = button("diff snapshots", () => {
    actions.runDiff({ before: beforeSelect.value, after: afterSelect.value });
  }, { variant: "primary", iconName: "play" });
  const swapButton = button("swap", () => {
    const pair = { before: afterSelect.value, after: beforeSelect.value };
    beforeSelect.value = pair.before;
    afterSelect.value = pair.after;
    actions.runDiff(pair);
  }, { variant: "ghost" });
  tools.append(beforeControl, arrow, afterControl, runButton, swapButton);
  header.append(tools);

  const statusBar = el("div", { class: "diff-status" });
  const convergence = el("div", { class: "convergence" });
  const counts = el("div", { class: "diff-counts" });
  statusBar.append(convergence, counts);
  const notice = el("div", { class: "notice", hidden: true });

  const body = el("div", { class: "diff-body" });
  const table = createTable({
    label: "ordered change plan",
    empty: "no operations in this plan",
    className: "plan-table-scroll",
    columns: [
      { label: "#", width: "42px", align: "right" },
      { label: "op", width: "44px" },
      { label: "phase", width: "76px" },
      { label: "table", width: "132px" },
      { label: "key", width: "25%", sticky: true },
      { label: "reason", width: "38%" },
    ],
  });
  const tableFoot = el("div", { class: "table-foot" });
  body.append(table.element, tableFoot);
  root.append(header, statusBar, notice, body);

  let active = false;
  let autoRan = false;
  let lastPlanKey = "";

  // ---- status -----------------------------------------------------------
  function renderStatus(state: AppState): void {
    convergence.replaceChildren();
    counts.replaceChildren();
    if (state.diff.status === "loading" || state.diff.status === "idle") {
      convergence.append(badge("computing", "info"));
      subtitle.textContent = "ordered change plan";
      notice.hidden = true;
      return;
    }
    if (state.diff.status === "error") {
      convergence.append(badge("diff failed", "critical"));
      subtitle.textContent = state.diff.error.code;
      notice.hidden = false;
      notice.textContent = state.diff.error.message;
      return;
    }
    const data = state.diff.data;
    root.dataset["pair"] = `${data.pair.before}|${data.pair.after}`;
    if (data.blocked !== null) {
      convergence.append(badge("blocked", "critical"));
      convergence.append(badge(data.blocked.class, "critical"));
      subtitle.textContent = `${data.blocked.class} \u00b7 plan not applicable`;
      notice.hidden = true;
      return;
    }
    const plan = data.plan;
    if (plan === null) {
      convergence.append(badge("no plan", "info"));
      return;
    }
    const ok = plan.applicable && plan.status === "ok";
    convergence.append(
      badge(
        ok ? "replay converges" : "replay diverges",
        ok ? "ok" : "critical",
        ok
          ? "the plan was applied to a clone of before and compared with after"
          : "applying the plan does not reproduce after",
      ),
    );
    convergence.append(
      badge(`${String(plan.counts.ops)} ops`, "neutral"),
    );
    if (plan.counts.edges > 0) {
      convergence.append(badge(`${String(plan.counts.edges)} dependencies`, "info"));
    }
    if (plan.counts.trimmed > 0) {
      convergence.append(badge(`${String(plan.counts.trimmed)} trimmed`, "neutral", "edges satisfied by a target that already exists"));
    }
    const all: Array<[string, number, string]> = [
      ["create", plan.counts.create, "ok"],
      ["update", plan.counts.update, "major"],
      ["delete", plan.counts.delete, "critical"],
    ];
    for (const [label, value, tone] of all) {
      if (value === 0 && label !== "create" && label !== "delete") {
        continue;
      }
      const cell = el("span", { class: "diff-count" });
      cell.append(el("span", { class: `diff-count-value tone-${tone} mono`, text: formatCount(value) }));
      cell.append(el("span", { class: "diff-count-label", text: label }));
      counts.append(cell);
    }
    subtitle.textContent = `${plan.plan_id} \u00b7 ${data.pair.before} \u2192 ${data.pair.after}`;
    notice.hidden = !plan.truncated;
    if (plan.truncated) {
      notice.textContent = `operations truncated at ${String(plan.ops.length)}; the plan header and counts are complete`;
    }
  }

  // ---- table ------------------------------------------------------------
  function renderRows(state: AppState): void {
    body.querySelector(".diff-body-panel")?.remove();
    if (state.diff.status !== "ready") {
      if (state.diff.status === "error") {
        table.element.hidden = true;
        tableFoot.hidden = true;
        const panel = emptyPanel(
          "diff failed",
          `${state.diff.error.code}: ${state.diff.error.message}. a plan larger than 10,000 operations is refused whole rather than truncated.`,
          [
            button("load a converging pair", () => {
              beforeSelect.value = ORDERED_PAIR.before;
              afterSelect.value = ORDERED_PAIR.after;
              actions.runDiff(ORDERED_PAIR);
            }, { variant: "primary" }),
            button("retry", () => {
              actions.runDiff({ before: beforeSelect.value, after: afterSelect.value });
            }),
          ],
        );
        panel.classList.add("diff-body-panel");
        body.append(panel);
      } else {
        table.element.hidden = false;
        tableFoot.hidden = false;
        table.setEmpty(
          state.diff.status === "loading"
            ? "diffing snapshots\u2026"
            : "no plan yet",
        );
        tableFoot.replaceChildren();
      }
      return;
    }
    const data = state.diff.data;
    if (data.blocked !== null) {
      table.setEmpty("the plan is blocked; no order can be applied");
      tableFoot.replaceChildren();
      renderBlocked(data.blocked);
      return;
    }
    body.classList.remove("is-blocked");
    body.querySelector(".blocked-panel")?.remove();
    table.element.hidden = false;
    tableFoot.hidden = false;
    const plan = data.plan;
    if (plan === null) {
      table.setEmpty("no plan");
      return;
    }
    const selected = state.selection.opId;
    const rows: HTMLElement[] = [];
    const phases = [...new Set(plan.ops.map((operation) => operation.phase))].sort(
      (left, right) => left - right,
    );
    let ordinal = 0;
    for (const phase of phases) {
      const phaseOps = plan.ops.filter((operation) => operation.phase === phase);
      const group = el("tr", { class: "phase-row" });
      const groupCell = el("td", { colSpan: 6 });
      const groupBox = el("div", { class: "phase-label" });
      groupBox.append(el("span", { class: "phase-name", text: phaseName(phase) }));
      groupBox.append(el("span", { class: "phase-count mono", text: `${String(phaseOps.length)} ops` }));
      groupCell.append(groupBox);
      group.append(groupCell);
      rows.push(group);
      for (const operation of phaseOps) {
        ordinal += 1;
        rows.push(operationRow(operation, ordinal, operation.id === selected));
      }
    }
    table.setRows(rows);
    tableFoot.replaceChildren(
      el("span", {
        class: "table-foot-cell mono",
        text: `${formatCount(plan.ops.length)} operations \u00b7 ${formatCount(plan.edges.length)} edges \u00b7 ${formatCount(plan.trimmed.length)} trimmed`,
      }),
      el("span", {
        class: "table-foot-cell",
        text: plan.applicable ? "applicable" : "not applicable",
      }),
    );
  }

  function operationRow(operation: PlanOperation, ordinal: number, selected: boolean): HTMLElement {
    const row = el("tr", {
      class: `plan-row op-${operation.op}`,
      tabIndex: 0,
      ariaSelected: selected,
      dataset: { op: operation.id },
    });
    const index = el("td", { class: "mono plan-index", text: String(ordinal) });
    const glyph = el("td", { class: `plan-glyph op-${operation.op} mono`, text: opGlyph(operation) });
    const phase = el("td", { class: "phase-cell" });
    phase.append(el("span", { class: "phase-dot", ariaHidden: true }));
    phase.append(el("span", { text: phaseName(operation.phase) }));
    const tableCell = el("td", { class: "mono", text: operation.table });
    const key = el("td", { class: "mono key-cell", title: operation.key });
    key.append(el("span", { class: "cell-clip", text: middleText(operation.key, 34) }));
    const reason = el("td", { class: "reason-cell" });
    if (operation.reason === null || operation.reason.length === 0) {
      reason.append(el("span", { class: "muted", text: "\u2014" }));
    } else {
      const dep = el("span", { class: "dep-reason" });
      dep.append(icon("arrow-right", 11));
      dep.append(el("span", { class: "cell-clip", text: operation.reason }));
      reason.append(dep);
    }
    row.append(index, glyph, phase, tableCell, key, reason);
    row.addEventListener("click", () => {
      const hadFocus = document.activeElement === row;
      actions.selectOp(operation.id);
      if (hadFocus) {
        const next = table.tbody.querySelector<HTMLElement>(`[data-op="${CSS.escape(operation.id)}"]`);
        next?.focus();
      }
      revealInspector();
    });
    row.addEventListener("keydown", (event) => {
      if (event.key === "Enter" || event.key === " ") {
        event.preventDefault();
        row.click();
      }
    });
    return row;
  }

  function renderBlocked(blocked: BlockedPlan): void {
    body.classList.add("is-blocked");
    table.element.hidden = true;
    tableFoot.hidden = true;
    body.querySelector(".blocked-panel")?.remove();
    body.querySelector(".diff-body-panel")?.remove();
    const panel = el("div", { class: "blocked-panel" });
    const head = el("div", { class: "blocked-head" });
    head.append(badge("plan blocked", "critical"));
    head.append(badge(blocked.class, "critical"));
    panel.append(head);
    panel.append(el("p", { class: "blocked-copy", text: blocked.message }));
    if (blocked.members.length > 0) {
      const section = el("div", { class: "blocked-section" });
      section.append(el("div", { class: "inspector-label", text: "cycle members" }));
      for (const member of blocked.members) {
        section.append(el("div", { class: "blocked-member mono", text: member }));
      }
      panel.append(section);
    }
    if (blocked.edges.length > 0) {
      const section = el("div", { class: "blocked-section" });
      section.append(el("div", { class: "inspector-label", text: "edges" }));
      for (const edge of blocked.edges) {
        const line = el("div", { class: "blocked-edge" });
        line.append(el("code", { text: `${edge.from} \u2192 ${edge.to}` }));
        if (edge.reason.length > 0) {
          line.append(el("span", { class: "muted", text: edge.reason }));
        }
        section.append(line);
      }
      panel.append(section);
    }
    const actionsRow = el("div", { class: "empty-actions" });
    actionsRow.append(
      button("load a converging pair", () => {
        beforeSelect.value = ORDERED_PAIR.before;
        afterSelect.value = ORDERED_PAIR.after;
        actions.runDiff(ORDERED_PAIR);
      }, { variant: "primary" }),
      button("dismiss", () => {
        body.classList.remove("is-blocked");
        panel.remove();
        table.element.hidden = false;
        tableFoot.hidden = false;
        table.setEmpty("the plan is blocked; load a converging pair to see an order");
      }, { variant: "ghost" }),
    );
    panel.append(actionsRow);
    body.append(panel);
  }

  // ---- inspector --------------------------------------------------------
  function renderInspector(state: AppState): void {
    if (state.diff.status !== "ready" || state.diff.data.plan === null) {
      inspector.replaceChildren(
        emptyPanel(
          "no operation selected",
          "diff a before and after snapshot. rows are ordered by dependency first, then phase, table rank, and key bytes.",
        ),
      );
      return;
    }
    const plan = state.diff.data.plan;
    const operation = plan.ops.find((item) => item.id === state.selection.opId) ?? null;
    if (operation === null) {
      inspector.replaceChildren(
        emptyPanel(
          "no operation selected",
          "select a plan row to see its field-level delta and the edges that placed it.",
        ),
      );
      return;
    }
    const head = el("div", { class: "inspector-head" });
    head.append(el("span", { class: "rail-label", text: "operation" }));
    head.append(badge(operation.op, operation.op === "delete" ? "critical" : operation.op === "update" ? "major" : "ok"));
    head.append(el("span", { class: "inspector-id mono", text: operation.id }));
    const bodyBox = el("div", { class: "inspector-scroll" });
    const pathBox = el("div", { class: "inspector-path" });
    pathBox.append(el("div", { class: "mono inspector-path-text", text: `${operation.table}/${operation.key}` }));
    pathBox.append(
      button("copy key", () => {
        void navigator.clipboard.writeText(operation.key).then(() => {
          actions.announceStatus("plan key copied");
        }).catch(() => {
          actions.announceStatus("clipboard refused", true);
        });
      }, { variant: "ghost", className: "btn-small" }),
    );
    bodyBox.append(pathBox);
    bodyBox.append(
      inspectorSection("operation", [
        ["ordinal", String(plan.ops.indexOf(operation) + 1)],
        ["phase", phaseName(operation.phase)],
        ["table rank", String(operation.rank)],
        ["reason", operation.reason ?? "\u2014"],
        ["before pointer", operation.before?.pointer ?? "\u2014"],
        ["after pointer", operation.after?.pointer ?? "\u2014"],
      ]),
    );

    const deltaSection = el("section", { class: "inspector-section" });
    deltaSection.append(el("div", { class: "inspector-label", text: "field delta" }));
    if (operation.delta.length === 0) {
      deltaSection.append(el("div", { class: "muted", text: operation.op === "delete" ? "whole row removed" : "whole row added" }));
    } else {
      for (const delta of operation.delta) {
        deltaSection.append(deltaRow(delta));
      }
    }
    bodyBox.append(deltaSection);

    const related = plan.edges.filter(
      (edge) => edge.from === operation.id || edge.to === operation.id,
    );
    if (related.length > 0) {
      const edges = el("section", { class: "inspector-section" });
      edges.append(el("div", { class: "inspector-label", text: "dependencies" }));
      for (const edge of related) {
        const line = el("div", { class: "dep-line" });
        const from = el("div", { class: "dep-line-endpoint" });
        from.append(el("span", { class: "dep-tag", text: "from" }));
        from.append(el("code", { text: edge.from }));
        const to = el("div", { class: "dep-line-endpoint" });
        to.append(el("span", { class: "dep-tag", text: "to" }));
        to.append(el("code", { text: edge.to }));
        line.append(from, to);
        if (edge.reason.length > 0) {
          line.append(el("span", { class: "dep-line-reason", text: edge.reason }));
        }
        edges.append(line);
      }
      bodyBox.append(edges);
    }

    inspector.replaceChildren(head, bodyBox);
  }

  function deltaRow(delta: PlanDelta): HTMLElement {
    const row = el("div", { class: "delta-row" });
    row.append(el("div", { class: "delta-field mono", text: delta.field }));
    const values = el("div", { class: "delta-values mono" });
    if (delta.before !== null && delta.before !== undefined) {
      const before = el("span", { class: "delta-before" });
      before.append(el("span", { class: "delta-sign", text: "\u2212" }));
      before.append(el("span", { class: "delta-text", text: valueText(delta.before) }));
      values.append(before);
    }
    if (delta.after !== null && delta.after !== undefined) {
      const after = el("span", { class: "delta-after" });
      after.append(el("span", { class: "delta-sign", text: "+" }));
      after.append(el("span", { class: "delta-text", text: valueText(delta.after) }));
      values.append(after);
    }
    row.append(values);
    return row;
  }

  // ---- subscription and controls ---------------------------------------
  store.subscribe((state) => {
    if (!active) {
      return;
    }
    renderStatus(state);
    renderRows(state);
    renderInspector(state);
    if (state.diff.status === "ready") {
      const pair = state.diff.data.pair;
      if (beforeSelect.value !== pair.before) {
        beforeSelect.value = pair.before;
      }
      if (afterSelect.value !== pair.after) {
        afterSelect.value = pair.after;
      }
      const plan = state.diff.data.plan;
      if (plan !== null) {
        const key = `${plan.plan_id}:${String(plan.ops.length)}`;
        if (key !== lastPlanKey) {
          lastPlanKey = key;
          const first = plan.ops[0];
          if (first !== undefined && state.selection.opId === null) {
            actions.selectOp(first.id);
          }
        }
      }
    }
  });

  beforeSelect.addEventListener("change", () => {
    actions.runDiff({ before: beforeSelect.value, after: afterSelect.value });
  });
  afterSelect.addEventListener("change", () => {
    actions.runDiff({ before: beforeSelect.value, after: afterSelect.value });
  });

  return {
    id: "diff",
    element: root,
    inspector,
    activate() {
      active = true;
      const state = store.getState();
      beforeSelect.value = state.diffPair.before;
      afterSelect.value = state.diffPair.after;
      if (state.diff.status === "idle" && !autoRan) {
        autoRan = true;
        actions.runDiff(state.diffPair);
      }
      renderStatus(state);
      renderRows(state);
      renderInspector(state);
    },
    deactivate() {
      active = false;
    },
  };
}
