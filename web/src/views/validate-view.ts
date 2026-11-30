/**
 * Validation scene: coverage first, then findings with exact totals, filters,
 * pointer breadcrumbs, a constraint-versus-value inspector, and a jump into
 * the schema tree. A truncated run never hides its cap.
 */

import type { Finding, FindingClass, Severity } from "../api/types";
import { severityBadge, sourceBadge } from "../ui/badge.ts";
import { button } from "../ui/button.ts";
import { createTable } from "../ui/table.ts";
import { el } from "../util/dom.ts";
import {
  formatCount,
  formatLineColumn,
  formatValue,
  middlePointer,
  middleText,
} from "../util/fmt";
import type { AppState } from "../store/store";
import { VALIDATE_FIXTURES } from "../app/actions.ts";
import {
  emptyPanel,
  inspectorSection,
  type View,
  type ViewContext,
} from "./shared";

const SEVERITIES: readonly { value: "" | Severity; label: string }[] = [
  { value: "", label: "all severities" },
  { value: "error", label: "error" },
  { value: "warning", label: "warning" },
  { value: "info", label: "info" },
  { value: "unverifiable", label: "unverifiable" },
];

function skeletonRows(count: number): HTMLElement {
  const box = el("div", { class: "skeleton-stack", ariaHidden: true });
  for (let index = 0; index < count; index += 1) {
    box.append(el("div", { class: "skeleton-row" }));
  }
  return box;
}

export function createValidateView(context: ViewContext): View {
  const { store, actions, revealInspector } = context;
  const root = el("section", { class: "view validate-view" });
  const inspector = el("div", { class: "inspector-scene" });

  // ---- toolbar ----------------------------------------------------------
  const header = el("div", { class: "view-toolbar" });
  const titleGroup = el("div", { class: "view-title-group" });
  titleGroup.append(el("h1", { class: "view-title", text: "validate" }));
  const subtitle = el("span", { class: "view-sub", text: "config_db findings" });
  titleGroup.append(subtitle);
  header.append(titleGroup);

  const tools = el("div", { class: "toolbar-controls" });
  const fixtureSelect = el("select", { class: "select", ariaLabel: "config_db fixture" });
  for (const fixture of VALIDATE_FIXTURES) {
    const option = el("option", { text: `config_db/${fixture}` });
    option.value = fixture;
    fixtureSelect.append(option);
  }
  const fixtureControl = el("label", { class: "control" });
  fixtureControl.append(el("span", { class: "control-label", text: "snapshot" }));
  fixtureControl.append(fixtureSelect);
  const strictButton = button("strict", () => {
    strictWanted = !strictWanted;
    strictButton.setAttribute("aria-pressed", String(strictWanted));
    actions.runValidate(fixtureSelect.value, strictWanted);
  }, { variant: "default", ariaPressed: false, className: "strict-toggle", title: "promote unknown_field and unmapped_table to errors" });
  const runButton = button("run validation", () => {
    actions.runValidate(fixtureSelect.value, strictWanted);
  }, { variant: "primary", iconName: "play" });
  const reloadButton = button("reload findings", () => {
    actions.refreshFindings();
  }, { variant: "ghost" });
  tools.append(fixtureControl, strictButton, runButton, reloadButton);
  header.append(tools);

  // ---- coverage ---------------------------------------------------------
  const coverage = el("div", { class: "coverage-strip", attrs: { "aria-label": "validation coverage" } });
  const summaryStrip = el("div", { class: "summary-strip" });
  const filtersBar = el("div", { class: "filter-bar" });
  const severitySelect = el("select", { class: "select", ariaLabel: "filter findings by severity" });
  for (const severity of SEVERITIES) {
    const option = el("option", { text: severity.label });
    option.value = severity.value;
    severitySelect.append(option);
  }
  const classSelect = el("select", { class: "select", ariaLabel: "filter findings by class" });
  const tableSelect = el("select", { class: "select", ariaLabel: "filter findings by table" });
  const severityControl = el("label", { class: "control" });
  severityControl.append(el("span", { class: "control-label", text: "severity" }));
  severityControl.append(severitySelect);
  const classControl = el("label", { class: "control" });
  classControl.append(el("span", { class: "control-label", text: "class" }));
  classControl.append(classSelect);
  const tableControl = el("label", { class: "control" });
  tableControl.append(el("span", { class: "control-label", text: "table" }));
  tableControl.append(tableSelect);
  const clearFilters = button("clear", () => {
    actions.setValidateFilter({ severity: null, class: null, table: null });
  }, { variant: "ghost", className: "btn-small" });
  filtersBar.append(severityControl, classControl, tableControl, clearFilters);

  // ---- table ------------------------------------------------------------
  const body = el("div", { class: "validate-body" });
  const table = createTable({
    label: "validation findings",
    empty: "no findings match these filters",
    className: "findings-table-scroll",
    columns: [
      { label: "sev", width: "64px" },
      { label: "class", width: "140px" },
      { label: "pointer", width: "34%", sticky: true },
      { label: "subject", width: "22%" },
      { label: "source", width: "68px" },
      { label: "line", width: "64px", align: "right" },
    ],
  });
  const tableFoot = el("div", { class: "table-foot" });
  body.append(table.element, tableFoot);
  const notice = el("div", { class: "notice", hidden: true });
  root.append(header, coverage, filtersBar, notice, body);

  // ---- state ------------------------------------------------------------
  let active = false;
  let strictWanted = false;
  let selectedFixture = store.getState().validateFixture;
  let lastResponseKey = "";
  let lastClassSignature = "";
  let lastTableSignature = "";
  let autoRan = false;

  function updateCoverage(state: AppState): void {
    if (state.validate.status === "loading" || state.validate.status === "idle") {
      summaryStrip.replaceChildren();
      const loading = el("div", { class: "coverage-loading" });
      loading.append(el("span", { class: "loading-copy", text: "POST /api/config/validate · projecting config_db rows into the canonical tree" }));
      loading.append(skeletonRows(3));
      coverage.replaceChildren(loading);
      return;
    }
    if (state.validate.status === "error") {
      summaryStrip.replaceChildren();
      coverage.replaceChildren(
        emptyPanel(
          "validation failed",
          `${state.validate.error.code}: ${state.validate.error.message}. the fixture may be absent or outside the allowlist.`,
          [
            button("load clean fixture", () => {
              selectedFixture = "clean.json";
              fixtureSelect.value = "clean.json";
              actions.runValidate("clean.json", false);
            }, { variant: "primary" }),
            button("retry this snapshot", () => {
              actions.runValidate(selectedFixture, strictWanted);
            }),
          ],
        ),
      );
      notice.hidden = true;
      return;
    }
    const response = state.validate.data.response;
    const page = state.validate.data.page;
    const summary = page.summary;
    summaryStrip.replaceChildren();
    const items: Array<[string, string, string]> = [
      ["error", String(summary.error), "critical"],
      ["warning", String(summary.warning), "major"],
      ["info", String(summary.info), "info"],
      ["unverifiable", String(summary.unverifiable), "minor"],
    ];
    for (const [label, value, tone] of items) {
      const item = el("span", { class: `summary-cell tone-${tone}` });
      item.append(el("span", { class: "summary-value mono", text: value }));
      item.append(el("span", { class: "summary-label", text: label }));
      summaryStrip.append(item);
    }
    summaryStrip.append(el("span", { class: "summary-rule" }));
    const cov = response.coverage;
    const mapped = el("span", { class: "summary-cell summary-coverage" });
    mapped.append(el("span", { class: "summary-value mono", text: `${String(cov.tables_mapped)}/${String(cov.tables_total)}` }));
    mapped.append(el("span", { class: "summary-label", text: cov.tables_total === 1 ? "table mapped" : "tables mapped" }));
    summaryStrip.append(mapped);
    const rows = el("span", { class: "summary-cell summary-coverage" });
    rows.append(el("span", { class: "summary-value mono", text: `${formatCount(cov.rows_validated)}/${formatCount(cov.rows)}` }));
    rows.append(el("span", { class: "summary-label", text: "rows validated" }));
    summaryStrip.append(rows);
    if (cov.rows_skipped > 0) {
      const skipped = el("span", { class: "summary-cell summary-coverage" });
      skipped.append(el("span", { class: "summary-value mono", text: formatCount(cov.rows_skipped) }));
      skipped.append(el("span", { class: "summary-label", text: cov.rows_skipped === 1 ? "row skipped" : "rows skipped" }));
      summaryStrip.append(skipped);
    }
    if (cov.fields_unmapped > 0) {
      const fields = el("span", { class: "summary-cell summary-coverage" });
      fields.append(el("span", { class: "summary-value mono", text: formatCount(cov.fields_unmapped) }));
      fields.append(el("span", { class: "summary-label", text: cov.fields_unmapped === 1 ? "field unmapped" : "fields unmapped" }));
      summaryStrip.append(fields);
    }
    const unmappedTables = new Set<string>();
    for (const finding of response.findings) {
      if (finding.class === "unmapped_table" && finding.table !== null && finding.table.length > 0) {
        unmappedTables.add(finding.table);
      }
    }
    if (unmappedTables.size > 0) {
      const names = el("span", { class: "coverage-note mono", text: `unmapped: ${[...unmappedTables].join(", ")}` });
      summaryStrip.append(names);
    }
    if (page.total_exact) {
      summaryStrip.append(el("span", { class: "coverage-note", text: `${formatCount(page.total)} matching` }));
    } else {
      summaryStrip.append(
        el("span", {
          class: "coverage-note",
          text: `${formatCount(page.total)} retained \u00b7 table filters cannot be exact past the cap`,
        }),
      );
    }
    coverage.replaceChildren(summaryStrip);

    notice.hidden = !(response.truncated || page.truncated);
    if (response.truncated) {
      notice.textContent = `run truncated at ${formatCount(response.findings_total)} findings; class counts and the total stay exact`;
    } else if (page.truncated) {
      notice.textContent = `page truncated: ${formatCount(page.returned)} of ${formatCount(page.total)} matching findings are in the DOM`;
    }
    subtitle.textContent = `${response.run_id} \u00b7 config_db/${state.validate.data.fixture} \u00b7 ${response.strict ? "strict" : "normal"} \u00b7 ${formatCount(response.findings_total)} findings`;
    strictWanted = response.strict;
    strictButton.setAttribute("aria-pressed", String(strictWanted));
    if (fixtureSelect.value !== state.validate.data.fixture) {
      fixtureSelect.value = state.validate.data.fixture;
    }
    selectedFixture = state.validate.data.fixture;
    const responseKey = `${response.run_id}:${String(page.total)}:${page.offset}:${String(response.strict)}`;
    if (responseKey !== lastResponseKey) {
      lastResponseKey = responseKey;
      const classNames = Object.keys(response.by_class).sort((left, right) => left.localeCompare(right));
      const classSignature = classNames.join("|");
      if (classSignature !== lastClassSignature) {
        lastClassSignature = classSignature;
        classSelect.replaceChildren();
        const all = el("option", { text: "all classes" });
        all.value = "";
        classSelect.append(all);
        for (const name of classNames) {
          const option = el("option", { text: `${name} (${String(response.by_class[name] ?? 0)})` });
          option.value = name;
          classSelect.append(option);
        }
      }
      const tableNames = new Set<string>();
      for (const finding of state.validate.data.findings) {
        if (finding.table !== null && finding.table.length > 0) {
          tableNames.add(finding.table);
        }
      }
      const tableSignature = [...tableNames].sort((left, right) => left.localeCompare(right)).join("|");
      if (tableSignature !== lastTableSignature) {
        lastTableSignature = tableSignature;
        const current = state.validateFilter.table ?? "";
        tableSelect.replaceChildren();
        const all = el("option", { text: "all tables" });
        all.value = "";
        tableSelect.append(all);
        for (const name of [...tableNames].sort((left, right) => left.localeCompare(right))) {
          const option = el("option", { text: name });
          option.value = name;
          tableSelect.append(option);
        }
        tableSelect.value = current;
      }
    }
    const filter = state.validateFilter;
    if (severitySelect.value !== (filter.severity ?? "")) {
      severitySelect.value = filter.severity ?? "";
    }
    if (classSelect.value !== (filter.class ?? "")) {
      classSelect.value = filter.class ?? "";
    }
    if (tableSelect.value !== (filter.table ?? "")) {
      tableSelect.value = filter.table ?? "";
    }
  }

  function renderRows(state: AppState): void {
    if (state.validate.status !== "ready") {
      table.setEmpty(
        state.validate.status === "loading"
          ? "validating the snapshot\u2026"
          : "no validation run yet",
      );
      tableFoot.replaceChildren();
      return;
    }
    const findings = state.validate.data.findings;
    const selected = state.selection.findingId;
    const rows: HTMLElement[] = [];
    for (const finding of findings) {
      rows.push(findingRow(finding, finding.id === selected));
    }
    table.setRows(rows);
    if (findings.length === 0) {
      table.setEmpty(
        state.validate.data.response.findings_total === 0
          ? "clean run: no findings. the coverage strip names what was not checked."
          : "no findings match these filters",
      );
    }
    const page = state.validate.data.page;
    tableFoot.replaceChildren();
    tableFoot.append(
      el("span", {
        class: "table-foot-cell mono",
        text: `${formatCount(findings.length)} shown \u00b7 ${formatCount(page.total)} matching${page.total_exact ? "" : " (retained)"}`,
      }),
    );
    tableFoot.append(
      el("span", {
        class: "table-foot-cell",
        text: `${formatCount(page.findings_total)} findings \u00b7 ${formatCount(page.cap)} retained cap`,
      }),
    );
  }

  function findingRow(finding: Finding, selected: boolean): HTMLElement {
    const row = el("tr", {
      class: `finding-row sev-${finding.severity}`,
      tabIndex: 0,
      ariaSelected: selected,
      dataset: { finding: finding.id },
    });
    const severity = el("td");
    severity.append(severityBadge(finding.severity));
    const classCell = el("td", { class: "mono class-cell", text: finding.class });
    const pointer = el("td", { class: "mono pointer-cell", title: finding.pointer });
    pointer.append(el("span", { class: "cell-clip", text: middlePointer(finding.pointer, 46) }));
    const subjectText = finding.table === null
      ? finding.pointer
      : finding.key !== null && finding.key.length > 0
        ? `${finding.table} \u00b7 ${finding.key}${finding.field !== null && finding.field.length > 0 ? ` \u00b7 ${finding.field}` : ""}`
        : finding.table;
    const subject = el("td", { class: "subject-cell", title: subjectText });
    subject.append(el("span", { class: "cell-clip", text: subjectText }));
    const source = el("td");
    source.append(sourceBadge(finding.source));
    const line = el("td", { class: "mono", text: formatLineColumn(finding.line, finding.column) });
    row.append(severity, classCell, pointer, subject, source, line);
    row.addEventListener("click", () => {
      const hadFocus = document.activeElement === row;
      actions.selectNode(null);
      store.dispatch({ type: "selection/finding", id: finding.id });
      store.dispatch({ type: "status/text", text: `finding ${finding.id} \u00b7 ${finding.class}` });
      if (hadFocus) {
        const next = table.tbody.querySelector<HTMLElement>(`[data-finding="${finding.id}"]`);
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

  function renderInspector(state: AppState): void {
    if (state.validate.status !== "ready") {
      inspector.replaceChildren(
        emptyPanel(
          "no finding selected",
          "run listconfig_db validation to populate findings. the faults fixture exercises every diagnostic class.",
        ),
      );
      return;
    }
    const id = state.selection.findingId;
    const finding = state.validate.data.findings.find((item) => item.id === id) ?? null;
    if (finding === null) {
      inspector.replaceChildren(
        emptyPanel(
          "no finding selected",
          "select a row to read its RFC 6901 pointer, source excerpt, and the value that failed.",
        ),
      );
      return;
    }
    const head = el("div", { class: "inspector-head" });
    head.append(el("span", { class: "rail-label", text: "finding" }));
    head.append(severityBadge(finding.severity));
    const findingId = el("span", { class: "inspector-id mono", title: finding.id });
    findingId.append(
      el("span", { text: middleText(finding.id, 22), ariaHidden: true }),
      el("span", { class: "sr-only", text: finding.id }),
    );
    head.append(findingId);
    const body = el("div", { class: "inspector-scroll" });
    const pointerBox = el("div", { class: "inspector-path" });
    pointerBox.append(
      el("div", {
        class: "mono inspector-path-text",
        text: finding.pointer,
        title: finding.pointer,
      }),
    );
    const jump = button("open in schema", () => {
      if (finding.schema_path !== null && finding.schema_path.length > 0) {
        window.location.hash = `#/schema/${encodeURIComponent(finding.schema_path)}`;
      }
    }, { variant: "ghost", className: "btn-small", disabled: finding.schema_path === null });
    pointerBox.append(jump);
    body.append(pointerBox);
    body.append(
      inspectorSection("subject", [
        ["class", finding.class],
        ["table", finding.table === null || finding.table.length === 0 ? "\u2014" : finding.table],
        ["key", finding.key === null || finding.key.length === 0 ? "\u2014" : finding.key],
        ["field", finding.field === null || finding.field.length === 0 ? "\u2014" : finding.field],
        ["module", finding.module ?? "\u2014"],
        ["source", finding.source],
        ["statement", formatLineColumn(finding.line, finding.column)],
        ["schema path", finding.schema_path === null || finding.schema_path.length === 0 ? "\u2014" : finding.schema_path],
      ]),
    );

    const compare = el("div", { class: "compare" });
    const expected = el("div", { class: "compare-panel" });
    expected.append(el("div", { class: "compare-label", text: "expected" }));
    expected.append(el("div", { class: "compare-copy", text: finding.message }));
    const actual = el("div", { class: "compare-panel compare-actual" });
    actual.append(el("div", { class: "compare-label", text: "actual" }));
    actual.append(el("pre", { class: "compare-value mono", text: formatValue(finding.value) }));
    compare.append(expected, actual);
    body.append(compare);

    body.append(
      inspectorSection("source excerpt", [
        ["excerpt", finding.excerpt === null || finding.excerpt.length === 0 ? "\u2014" : finding.excerpt],
        ["value", formatValue(finding.value)],
      ]),
    );
    const actionsRow = el("div", { class: "inspector-actions" });
    actionsRow.append(
      button("copy pointer", () => {
        void navigator.clipboard.writeText(finding.pointer).then(() => {
          actions.announceStatus("RFC 6901 pointer copied");
        }).catch(() => {
          actions.announceStatus("clipboard refused", true);
        });
      }, { variant: "ghost", className: "btn-small" }),
      button("clear selection", () => {
        store.dispatch({ type: "selection/finding", id: null });
      }, { variant: "ghost", className: "btn-small" }),
    );
    body.append(actionsRow);
    inspector.replaceChildren(head, body);
  }

  function renderAll(state: AppState): void {
    updateCoverage(state);
    renderRows(state);
    renderInspector(state);
  }

  store.subscribe((state) => {
    if (!active) {
      return;
    }
    renderAll(state);
    if (
      state.validate.status === "ready" &&
      state.selection.findingId === null &&
      state.validate.data.findings.length > 0
    ) {
      const first = state.validate.data.findings.find((finding) => finding.severity === "error") ??
        state.validate.data.findings[0];
      if (first !== undefined) {
        store.dispatch({ type: "selection/finding", id: first.id });
      }
    }
  });

  fixtureSelect.addEventListener("change", () => {
    selectedFixture = fixtureSelect.value;
    actions.runValidate(selectedFixture, strictWanted);
  });
  severitySelect.addEventListener("change", () => {
    const value = severitySelect.value;
    actions.setValidateFilter({
      ...store.getState().validateFilter,
      severity: value.length === 0 ? null : (value as Severity),
    });
  });
  classSelect.addEventListener("change", () => {
    const value = classSelect.value;
    actions.setValidateFilter({
      ...store.getState().validateFilter,
      class: value.length === 0 ? null : (value as FindingClass),
    });
  });
  tableSelect.addEventListener("change", () => {
    const value = tableSelect.value;
    actions.setValidateFilter({
      ...store.getState().validateFilter,
      table: value.length === 0 ? null : value,
    });
  });

  return {
    id: "validate",
    element: root,
    inspector,
    activate() {
      active = true;
      const state = store.getState();
      if (state.validate.status === "idle" && !autoRan) {
        autoRan = true;
        actions.runValidate(selectedFixture, strictWanted);
      }
      fixtureSelect.value = selectedFixture;
      renderAll(state);
    },
    deactivate() {
      active = false;
    },
  };
}
