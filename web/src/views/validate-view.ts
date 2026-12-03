/**
 * Validate workspace: a findings queue (36%) beside the evidence stage (64%).
 * The queue pages through the server's exact totals; the stage shows one
 * finding's pointer, value-versus-constraint readout, and its JSON source.
 * Unverifiable findings keep their own `?` + dashed violet rule everywhere.
 */

import { exportHref } from "../api/client";
import type { Finding, FindingClass, Severity } from "../api/types";
import { FINDINGS_PAGE, VALIDATE_FIXTURES } from "../app/actions.ts";
import type { AppState, ValidateData, ValidateSource } from "../store/store";
import { icon } from "../ui/icon.ts";
import { el } from "../util/dom.ts";
import { formatCount, formatValue } from "../util/fmt";
import {
  codeBlock,
  copyButton,
  createSplit,
  emptyPanel,
  hiddenUnverifiableNotice,
  menu,
  menuItem,
  menuLabel,
  menuLink,
  menuSep,
  openPasteDialog,
  severityGlyph,
  switchControl,
  vsep,
  workspace,
  wsHead,
  type CodeLine,
  type View,
  type ViewContext,
} from "./shared";

const COUNTED: readonly { severity: Severity; one: string; many: string }[] = [
  { severity: "error", one: "error", many: "errors" },
  { severity: "warning", one: "warning", many: "warnings" },
  { severity: "unverifiable", one: "unverifiable", many: "unverifiable" },
];

const TONE: Readonly<Record<Severity, string>> = {
  error: "tone-error",
  warning: "tone-warn",
  info: "muted",
  unverifiable: "tone-unverifiable",
};

function present(text: string | null): text is string {
  return text !== null && text.length > 0;
}

/** The constraint a message names in backticks, else the whole message. */
function constraintOf(finding: Finding): string {
  const match = /`([^`]+)`/.exec(finding.message);
  return match?.[1] ?? finding.message;
}

function subjectOf(finding: Finding): string {
  return [finding.table, finding.key, finding.field].filter(present).join(" · ");
}

function matchesText(finding: Finding, needle: string): boolean {
  if (needle.length === 0) {
    return true;
  }
  const hay = [finding.pointer, finding.class, finding.table, finding.key, finding.field, finding.message, finding.source]
    .filter(present)
    .join("\n")
    .toLowerCase();
  return hay.includes(needle);
}

function sourceLines(source: ValidateSource, finding: Finding): CodeLine[] {
  if (source.kind === "inline") {
    return source.text.split("\n").map((text, index) => ({ number: index + 1, text }));
  }
  // No endpoint serves fixture text: show the finding's own excerpt.
  if (!present(finding.excerpt)) {
    return [];
  }
  const start = finding.line ?? 1;
  return finding.excerpt.split("\n").map((text, index) => ({ number: start + index, text }));
}

export function createValidateView(ctx: ViewContext): View {
  const { store, actions } = ctx;
  const root = workspace("validate", "Validate");

  // ---- header -------------------------------------------------------------
  const fixtureSelect = el("select", { class: "select mono vl-fixture", ariaLabel: "Snapshot" });
  for (const fixture of VALIDATE_FIXTURES) {
    fixtureSelect.append(el("option", { value: fixture, text: `config_db/${fixture}` }));
  }
  const inlineName = el("span", { class: "vl-inline-name mono trunc", hidden: true });
  const pasteButton = el("button", { class: "btn", type: "button", text: "Paste / Drop JSON" });

  const countButtons = new Map<Severity, HTMLButtonElement>();
  const counts = el("div", { class: "vl-counts", role: "group", ariaLabel: "Severity filters" });
  for (const item of COUNTED) {
    const button = el("button", {
      class: `btn vl-count vl-count-${item.severity}`,
      type: "button",
      ariaPressed: false,
      dataset: { severity: item.severity },
    });
    button.append(severityGlyph(item.severity), el("span", { class: "vl-count-text", text: `0 ${item.many}` }));
    button.addEventListener("click", () => {
      const filter = store.getState().validateFilter;
      actions.setValidateFilter({
        ...filter,
        severity: filter.severity === item.severity ? null : item.severity,
        offset: 0,
      });
    });
    countButtons.set(item.severity, button);
    counts.append(button);
  }

  let strict = false;
  // The source of a run still loading or failed; a ready run carries its own.
  let submitted: ValidateSource | null = null;
  const run = (source: ValidateSource, runStrict: boolean): void => {
    submitted = source;
    actions.runValidate(source, runStrict);
  };
  const currentSource = (): ValidateSource => {
    const state = store.getState();
    if (state.validate.status === "ready") {
      return state.validate.data.source;
    }
    return submitted ?? { kind: "fixture", fixture: state.validateFixture };
  };
  const strictSwitch = switchControl("Strict", strict, (next) => {
    strict = next;
    if (store.getState().validate.status !== "idle") {
      run(currentSource(), strict);
    }
  });
  strictSwitch.element.title = "Promote unknown_field and unmapped_table to errors";

  const runFixture = (): void => {
    run({ kind: "fixture", fixture: fixtureSelect.value }, strict);
  };
  const validateButton = el("button", { class: "btn btn-primary vl-run", type: "button", text: "Validate" });
  validateButton.addEventListener("click", () => {
    run(currentSource(), strict);
  });

  const more = menu({
    label: icon("more"),
    ariaLabel: "Run history and export",
    className: "btn-icon",
    build(close) {
      const state = store.getState();
      const currentRun = state.validate.status === "ready" ? state.validate.data.response.run_id : null;
      const items: Node[] = [menuLabel("Run history")];
      if (state.validateRuns.length === 0) {
        items.push(el("div", { class: "menu-note", text: "No runs yet" }));
      }
      for (const entry of state.validateRuns) {
        const fixture = entry.label.startsWith("config_db/") ? entry.label.slice("config_db/".length) : null;
        const s = entry.summary;
        items.push(
          menuItem(
            entry.label,
            () => {
              close();
              if (fixture !== null) {
                strict = entry.strict;
                strictSwitch.set(strict);
                run({ kind: "fixture", fixture }, entry.strict);
              }
            },
            {
              checked: entry.runId === currentRun,
              disabled: fixture === null && entry.runId !== currentRun,
              hint: `${String(s.error)} ● ${String(s.warning)} ▲ ${String(s.unverifiable)} ?${entry.strict ? " · strict" : ""}`,
            },
          ),
        );
      }
      items.push(
        menuSep(),
        menuLabel("Export"),
        menuLink("Findings as JSON", exportHref("findings", "json")),
        menuLink("Findings as Markdown", exportHref("findings", "markdown")),
      );
      return items;
    },
  });

  root.append(
    wsHead(
      "Validation controls",
      [fixtureSelect, inlineName, pasteButton],
      [counts, vsep(), strictSwitch.element, validateButton, more.element],
    ),
  );

  // ---- split ----------------------------------------------------------------
  const split = createSplit({
    id: "validate",
    initial: 0.36,
    minPx: 300,
    maxPx: 640,
    primaryLabel: "Findings queue",
    stageLabel: "Finding evidence",
  });
  root.append(split.element);

  const searchInput = el("input", {
    placeholder: "Filter pointer, port, class...",
    ariaLabel: "Filter findings on this page by pointer, port, or class",
    attrs: { type: "search", spellcheck: "false" },
  });
  const search = el("label", { class: "search vl-search" });
  search.append(icon("search"), searchInput);
  const tableSelect = el("select", { class: "select vl-filter", ariaLabel: "Filter findings by table" });
  const classSelect = el("select", { class: "select vl-filter", ariaLabel: "Filter findings by class" });
  const filters = el("div", { class: "vl-filters" });
  const selects = el("div", { class: "vl-selects" });
  selects.append(tableSelect, classSelect);
  filters.append(search, selects);

  const list = el("ul", { class: "vl-list scroll", role: "listbox", ariaLabel: "Validation findings" });

  const coverage = el("details", { class: "vl-coverage" });
  const coverageSummary = el("summary", { class: "vl-coverage-summary trunc" });
  const coverageBody = el("dl", { class: "vl-coverage-body" });
  coverage.append(coverageSummary, coverageBody);
  const notices = el("div", { class: "vl-notices" });
  const pageText = el("span", { class: "vl-page-text mono" });
  const prev = el("button", { class: "btn btn-icon", type: "button", ariaLabel: "Previous page", text: "‹" });
  const next = el("button", { class: "btn btn-icon", type: "button", ariaLabel: "Next page", text: "›" });
  const pager = el("div", { class: "vl-pager" });
  pager.append(pageText, prev, next);
  const foot = el("div", { class: "vl-foot" });
  const footRow = el("div", { class: "vl-foot-row" });
  footRow.append(coverage, pager);
  foot.append(footRow, notices);

  split.primary.append(filters, list, foot);
  const stage = el("div", { class: "vl-stage" });
  split.stage.append(stage);

  // ---- rendering ------------------------------------------------------------
  let active = false;
  let autoRan = false;
  let lastRun = "";
  let lastClassKey = "";
  let lastTableKey = "";
  let lastValidate: AppState["validate"] | null = null;
  let lastFilter: AppState["validateFilter"] | null = null;
  let lastSelected: string | null | undefined;
  let lastFixture = "";
  let lastStageKey = "";
  let textFilter = "";

  const visible = (data: ValidateData): Finding[] =>
    data.findings.filter((finding) => matchesText(finding, textFilter));

  function fillSelect(select: HTMLSelectElement, allLabel: string, options: readonly [string, string][]): void {
    select.replaceChildren(el("option", { value: "", text: allLabel }));
    for (const [value, text] of options) {
      select.append(el("option", { value, text }));
    }
  }

  function renderHead(state: AppState): void {
    if (fixtureSelect.value !== state.validateFixture) {
      fixtureSelect.value = state.validateFixture;
    }
    const ready = state.validate.status === "ready" ? state.validate.data : null;
    const source = ready?.source ?? null;
    inlineName.hidden = source?.kind !== "inline";
    inlineName.textContent = source?.kind === "inline" ? source.name : "";
    const summary = ready?.page.summary ?? null;
    for (const item of COUNTED) {
      const button = countButtons.get(item.severity);
      if (button === undefined) {
        continue;
      }
      const n = summary?.[item.severity] ?? 0;
      const text = button.querySelector(".vl-count-text");
      if (text !== null) {
        text.textContent = `${formatCount(n)} ${n === 1 ? item.one : item.many}`;
      }
      button.disabled = summary === null;
      button.setAttribute("aria-pressed", String(state.validateFilter.severity === item.severity));
    }
    validateButton.disabled = state.validate.status === "loading";
    if (ready !== null && ready.response.run_id !== lastRun) {
      lastRun = ready.response.run_id;
      strict = ready.response.strict;
      strictSwitch.set(strict);
    }
  }

  function renderFilters(state: AppState): void {
    if (state.validate.status !== "ready") {
      return;
    }
    const response = state.validate.data.response;
    const classes = Object.keys(response.by_class).sort((a, b) => a.localeCompare(b));
    const classKey = classes.map((name) => `${name}:${String(response.by_class[name] ?? 0)}`).join("|");
    if (classKey !== lastClassKey) {
      lastClassKey = classKey;
      fillSelect(classSelect, "All classes", classes.map((name) => [name, `${name} (${String(response.by_class[name] ?? 0)})`]));
    }
    const tables = [...new Set(response.findings.map((finding) => finding.table).filter(present))].sort((a, b) =>
      a.localeCompare(b),
    );
    const tableKey = tables.join("|");
    if (tableKey !== lastTableKey) {
      lastTableKey = tableKey;
      fillSelect(tableSelect, "All tables", tables.map((name) => [name, name]));
    }
    classSelect.value = state.validateFilter.class ?? "";
    tableSelect.value = state.validateFilter.table ?? "";
  }

  function findingRow(finding: Finding, selected: boolean): HTMLElement {
    const unverifiable = finding.severity === "unverifiable";
    const row = el("li", {
      class: `row-select finding-row vl-row sev-${finding.severity}${unverifiable ? " is-unverifiable" : ""}`,
      role: "option",
      id: `vl-opt-${finding.id}`,
      tabIndex: selected ? 0 : -1,
      ariaSelected: selected,
      dataset: { finding: finding.id },
    });
    const line1 = el("div", { class: "vl-row-1" });
    line1.append(
      severityGlyph(finding.severity),
      el("span", { class: "vl-row-pointer mono trunc", text: finding.pointer, title: finding.pointer }),
      el("span", { class: "vl-row-line mono", text: finding.line === null ? "" : `L${String(finding.line)}` }),
    );
    row.append(
      line1,
      el("div", {
        class: "vl-row-2 trunc",
        text: `${finding.class} · ${finding.source} — ${finding.message}`,
      }),
      el("span", { class: "sr-only", text: `${finding.severity}` }),
    );
    return row;
  }

  function hiddenUnverifiable(state: AppState, data: ValidateData): number {
    const filter = state.validateFilter;
    const total = data.page.summary.unverifiable;
    const onPage = data.findings.some((finding) => finding.severity === "unverifiable");
    let hidden = 0;
    if (filter.severity !== null && filter.severity !== "unverifiable") {
      hidden = total;
    } else if (filter.class !== null && !onPage) {
      hidden = total;
    }
    if (hidden === 0) {
      hidden = data.findings.filter((f) => f.severity === "unverifiable" && !matchesText(f, textFilter)).length;
    }
    return hidden;
  }

  function renderQueue(state: AppState): void {
    const hadFocus = list.contains(document.activeElement);
    notices.replaceChildren();
    if (state.validate.status !== "ready") {
      const text =
        state.validate.status === "loading"
          ? "Validating…"
          : state.validate.status === "error"
            ? "No findings: the run failed."
            : "No validation run yet.";
      list.replaceChildren(el("li", { class: "vl-list-empty", role: "presentation", text }));
      list.setAttribute("aria-busy", String(state.validate.status === "loading"));
      coverageSummary.textContent = "Coverage appears after a run";
      coverageBody.replaceChildren();
      pageText.textContent = "";
      prev.disabled = true;
      next.disabled = true;
      return;
    }
    list.setAttribute("aria-busy", "false");
    const data = state.validate.data;
    const selected = state.selection.findingId;
    const rows = visible(data);
    list.replaceChildren(...rows.map((finding) => findingRow(finding, finding.id === selected)));
    if (rows.length === 0) {
      list.append(
        el("li", {
          class: "vl-list-empty",
          role: "presentation",
          text:
            data.response.findings_total === 0
              ? "Clean run: no findings. The coverage summary names what was not checked."
              : "No findings match these filters.",
        }),
      );
    } else if (!rows.some((finding) => finding.id === selected)) {
      list.firstElementChild?.setAttribute("tabindex", "0");
    }
    if (hadFocus) {
      list.querySelector<HTMLElement>('[tabindex="0"]')?.focus({ preventScroll: true });
    }
    list.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" });

    const cov = data.response.coverage;
    const unmapped = Math.max(0, cov.tables_total - cov.tables_mapped);
    coverageSummary.textContent = `${String(cov.tables_mapped)}/${String(cov.tables_total)} tables mapped · ${formatCount(cov.rows_validated)}/${formatCount(cov.rows)} rows · ${String(unmapped)} unmapped`;
    const names = [
      ...new Set(
        data.response.findings
          .filter((finding) => finding.class === "unmapped_table")
          .map((finding) => finding.table)
          .filter(present),
      ),
    ];
    const facts: [string, string][] = [
      ["Tables mapped", `${String(cov.tables_mapped)} of ${String(cov.tables_total)}`],
      ["Rows validated", `${formatCount(cov.rows_validated)} of ${formatCount(cov.rows)}`],
      ["Rows skipped", formatCount(cov.rows_skipped)],
      ["Fields unmapped", formatCount(cov.fields_unmapped)],
    ];
    if (names.length > 0) {
      facts.push(["Unmapped tables", names.join(", ")]);
    }
    coverageBody.replaceChildren();
    for (const [term, value] of facts) {
      coverageBody.append(el("dt", { text: term }), el("dd", { class: "mono", text: value }));
    }

    const hidden = hiddenUnverifiableNotice(hiddenUnverifiable(state, data));
    if (hidden !== null) {
      notices.append(hidden);
    }
    if (data.response.truncated) {
      notices.append(
        el("span", {
          class: "vl-note",
          text: `Run truncated at ${formatCount(data.page.cap)} retained findings; totals stay exact.`,
        }),
      );
    } else if (!data.page.total_exact) {
      notices.append(el("span", { class: "vl-note", text: "Table filter counts only retained findings." }));
    }
    notices.hidden = notices.childElementCount === 0;

    const offset = state.validateFilter.offset;
    const page = data.page;
    pageText.textContent =
      page.total === 0
        ? "0 of 0"
        : `${formatCount(offset + 1)}–${formatCount(offset + page.returned)} of ${formatCount(page.total)}`;
    prev.disabled = offset <= 0;
    next.disabled = offset + FINDINGS_PAGE >= page.total;
  }

  function readout(label: string, value: string, extra = ""): HTMLElement {
    const cell = el("div", { class: `vl-readout-cell ${extra}` });
    cell.append(el("div", { class: "label", text: label }), el("div", { class: "vl-readout-value mono", text: value, title: value }));
    return cell;
  }

  function renderStage(state: AppState): void {
    const v = state.validate;
    if (v.status === "idle") {
      const cta = el("button", { class: "btn btn-primary", type: "button", text: "Validate" });
      cta.addEventListener("click", runFixture);
      stage.replaceChildren(
        emptyPanel(
          "No validation run yet",
          `Validate config_db/${fixtureSelect.value} against the compiled schema, or paste your own snapshot.`,
          [cta],
        ),
      );
      return;
    }
    if (v.status === "loading") {
      const panel = emptyPanel("Validating…", "Projecting config_db rows into the canonical tree.");
      panel.setAttribute("aria-busy", "true");
      stage.replaceChildren(panel);
      return;
    }
    if (v.status === "error") {
      const retry = el("button", { class: "btn btn-primary", type: "button", text: "Retry" });
      retry.addEventListener("click", () => {
        run(currentSource(), strict);
      });
      const clean = el("button", { class: "btn", type: "button", text: "Validate clean.json" });
      clean.addEventListener("click", () => {
        run({ kind: "fixture", fixture: "clean.json" }, false);
      });
      const message = `${v.error.code}: ${v.error.message}${v.error.requestId.length > 0 ? ` (request ${v.error.requestId})` : ""}`;
      const panel = emptyPanel("Validation failed", message, [retry, clean]);
      panel.setAttribute("role", "alert");
      stage.replaceChildren(panel);
      return;
    }
    const data = v.data;
    const finding = data.findings.find((item) => item.id === state.selection.findingId) ?? null;
    if (finding === null) {
      stage.replaceChildren(
        emptyPanel(
          data.findings.length === 0 ? "Nothing to inspect" : "No finding selected",
          data.findings.length === 0
            ? "This page has no findings. Clear a filter or open the coverage summary."
            : "Select a finding to read its pointer, value, constraint, and source.",
        ),
      );
      return;
    }
    const unverifiable = finding.severity === "unverifiable";
    const diag = el("div", { class: `vl-diag${unverifiable ? " unverifiable-rule" : ""}` });

    const meta = el("div", { class: "vl-meta" });
    const metaText = el("div", { class: "vl-meta-text" });
    const where = [finding.module, finding.line === null ? null : String(finding.line)].filter(present).join(":");
    metaText.append(
      severityGlyph(finding.severity),
      el("span", { class: `vl-sev ${TONE[finding.severity]}`, text: finding.severity }),
      el("span", { class: "muted", text: "·", ariaHidden: true }),
      el("span", { class: "mono", text: finding.class }),
      el("span", { class: "muted", text: "·", ariaHidden: true }),
      el("span", { class: "mono muted", text: finding.source }),
    );
    if (where.length > 0) {
      metaText.append(el("span", { class: "muted", text: "·", ariaHidden: true }), el("span", { class: "mono muted trunc", text: where }));
    }
    const metaActions = el("div", { class: "vl-meta-actions" });
    const openSchema = el("button", { class: "btn btn-link", type: "button", text: "Open in Schema →" });
    openSchema.disabled = !present(finding.schema_path);
    openSchema.addEventListener("click", () => {
      if (present(finding.schema_path)) {
        ctx.navigate({ view: "schema", target: finding.schema_path });
      }
    });
    metaActions.append(copyButton("Copy pointer", () => finding.pointer), openSchema);
    meta.append(metaText, metaActions);

    const heading = el("h2", { class: "vl-pointer mono", text: finding.pointer });

    const grid = el("div", { class: "vl-readout" });
    grid.append(
      readout("Actual value", finding.value === null || finding.value === undefined ? "—" : formatValue(finding.value)),
      readout("Allowed constraint", constraintOf(finding)),
      readout("Schema node", present(finding.schema_path) ? finding.schema_path : "—"),
    );

    const subject = subjectOf(finding);
    const message = el("p", { class: "vl-message", text: subject.length > 0 ? `${subject}: ${finding.message}` : finding.message });
    diag.append(meta, heading, grid, message);
    if (unverifiable) {
      diag.append(
        el("p", {
          class: "vl-reason tone-unverifiable",
          text: `? Unverifiable — not a pass and not an error. The validator could not check this constraint: ${finding.message}`,
        }),
      );
    }

    const src = el("div", { class: "vl-source" });
    const bar = el("div", { class: "vl-source-bar" });
    const label = data.source.kind === "fixture" ? `config_db/${data.source.fixture}` : data.source.name;
    bar.append(
      el("span", { class: "mono trunc", text: data.source.kind === "inline" ? label : `${label} · excerpt` }),
      el("span", {
        class: "mono muted",
        text: finding.line === null ? "No source line" : `Line ${String(finding.line)}${finding.column === null ? "" : `, Col ${String(finding.column)}`}`,
      }),
    );
    const lines = sourceLines(data.source, finding);
    // The source scrolls on its own, so it must be reachable from the keyboard.
    const code = el("div", {
      class: `vl-code${unverifiable ? " is-unverifiable" : ""}`,
      role: "region",
      tabIndex: 0,
      ariaLabel: `Source of ${finding.pointer}`,
    });
    if (lines.length === 0) {
      code.append(el("p", { class: "vl-code-empty muted", text: "This finding has no source excerpt (for example, a table outside the binding manifest)." }));
    } else {
      code.append(
        codeBlock(
          lines,
          finding.line,
          `${finding.class}: expected ${constraintOf(finding)}`,
          finding.severity === "error" ? "hit" : "warn",
        ),
      );
    }
    src.append(bar, code);
    stage.replaceChildren(diag, src);
    if (finding.line !== null) {
      code.querySelector(`[data-line="${String(finding.line)}"]`)?.scrollIntoView({ block: "center" });
    }
  }

  function render(state: AppState): void {
    const changed =
      state.validate !== lastValidate ||
      state.validateFilter !== lastFilter ||
      state.selection.findingId !== lastSelected ||
      state.validateFixture !== lastFixture;
    if (!changed) {
      return;
    }
    lastValidate = state.validate;
    lastFilter = state.validateFilter;
    lastSelected = state.selection.findingId;
    lastFixture = state.validateFixture;
    renderHead(state);
    renderFilters(state);
    renderQueue(state);
    const stageKey =
      state.validate.status === "ready"
        ? `${state.validate.data.response.run_id}:${state.selection.findingId ?? ""}:${String(state.validate.data.findings.length)}`
        : `${state.validate.status}:${state.validateFixture}`;
    if (stageKey !== lastStageKey || state.validate.status !== "ready") {
      lastStageKey = stageKey;
      renderStage(state);
    }
  }

  // ---- events -----------------------------------------------------------------
  const select = (id: string): void => {
    store.dispatch({ type: "selection/finding", id });
    document.getElementById(`vl-opt-${id}`)?.focus({ preventScroll: true });
  };

  list.addEventListener("click", (event) => {
    const row = (event.target as Element).closest<HTMLElement>("[data-finding]");
    const id = row?.dataset["finding"];
    if (id !== undefined) {
      select(id);
    }
  });
  list.addEventListener("keydown", (event) => {
    const rows = [...list.querySelectorAll<HTMLElement>("[data-finding]")];
    if (rows.length === 0) {
      return;
    }
    const at = rows.findIndex((row) => row === document.activeElement);
    let target: number;
    switch (event.key) {
      case "ArrowDown":
        target = Math.min(rows.length - 1, at + 1);
        break;
      case "ArrowUp":
        target = Math.max(0, at - 1);
        break;
      case "Home":
        target = 0;
        break;
      case "End":
        target = rows.length - 1;
        break;
      default:
        return;
    }
    event.preventDefault();
    const id = rows[target]?.dataset["finding"];
    if (id !== undefined) {
      select(id);
    }
  });

  fixtureSelect.addEventListener("change", runFixture);
  pasteButton.addEventListener("click", () => {
    openPasteFor();
  });
  searchInput.addEventListener("input", () => {
    textFilter = searchInput.value.trim().toLowerCase();
    lastValidate = null;
    render(store.getState());
  });
  classSelect.addEventListener("change", () => {
    const value = classSelect.value;
    actions.setValidateFilter({
      ...store.getState().validateFilter,
      class: value.length === 0 ? null : (value as FindingClass),
      offset: 0,
    });
  });
  tableSelect.addEventListener("change", () => {
    const value = tableSelect.value;
    actions.setValidateFilter({
      ...store.getState().validateFilter,
      table: value.length === 0 ? null : value,
      offset: 0,
    });
  });
  const page = (delta: number): void => {
    const filter = store.getState().validateFilter;
    actions.setValidateFilter({ ...filter, offset: Math.max(0, filter.offset + delta) });
  };
  prev.addEventListener("click", () => {
    page(-FINDINGS_PAGE);
  });
  next.addEventListener("click", () => {
    page(FINDINGS_PAGE);
  });

  function openPasteFor(): void {
    openPasteDialog({
      title: "Validate a pasted snapshot",
      note: "Paste config_db JSON, drop a .json file, or upload one. It is validated in memory and never written to disk.",
      fields: [{ label: "config_db JSON", placeholder: '{ "PORT": { "Ethernet0": { "mtu": "9100" } } }' }],
      submitLabel: "Validate",
      accept: ".json,application/json",
      nameField: { label: "Name", initial: "pasted.json" },
      onSubmit(values, name) {
        const text = values[0] ?? "";
        JSON.parse(text);
        run({ kind: "inline", name: name.length > 0 ? name : "pasted.json", text }, strict);
      },
    });
  }

  store.subscribe((state) => {
    if (state.validate.status === "ready") {
      submitted = null;
    }
    if (active) {
      render(state);
    }
  });

  return {
    id: "validate",
    element: root,
    activate() {
      active = true;
      const state = store.getState();
      // The first visit runs the remembered fixture so the queue is never blank.
      if (state.validate.status === "idle" && !autoRan) {
        autoRan = true;
        run({ kind: "fixture", fixture: state.validateFixture }, strict);
      }
      lastValidate = null;
      render(store.getState());
    },
    deactivate() {
      active = false;
    },
  };
}
