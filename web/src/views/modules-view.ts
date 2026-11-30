/**
 * Modules scene: every vendored module, its provenance, revision, prefix, node
 * count, and compile status. The inspector is the long form: namespace, feature
 * set, excluded paths, deviations, and diagnostics with exact spans.
 */

import type { SchemaDiagnostic, SchemaModule } from "../api/types";
import { badge } from "../ui/badge.ts";
import { button } from "../ui/button.ts";
import { createTable } from "../ui/table.ts";
import { el } from "../util/dom.ts";
import { formatCount, formatLineColumn, middleText } from "../util/fmt.ts";
import type { AppState } from "../store/store";
import {
  emptyPanel,
  inspectorSection,
  type View,
  type ViewContext,
} from "./shared";

interface Provenance {
  vendor: string;
  source: string;
  license: string;
}

function provenance(name: string): Provenance {
  if (name.startsWith("sonic-")) {
    return { vendor: "SONiC", source: "sonic-buildimage", license: "Apache-2.0" };
  }
  if (name.startsWith("openconfig-")) {
    return { vendor: "OpenConfig", source: "openconfig/public", license: "Apache-2.0" };
  }
  if (name.startsWith("ietf-")) {
    return { vendor: "IETF", source: "YANG module registry", license: "IETF Trust" };
  }
  if (name.startsWith("iana-")) {
    return { vendor: "IANA", source: "ifType registry", license: "Public domain" };
  }
  return { vendor: "vendored", source: "fixtures/yang", license: "recorded in PROVENANCE.md" };
}

interface ModuleFacts {
  module: SchemaModule;
  provenance: Provenance;
  nodes: number;
  features: readonly string[];
  enabled: readonly string[];
  excluded: number;
  deviations: number;
  unverifiable: number;
  diagnostics: readonly SchemaDiagnostic[];
  status: "compiled" | "diagnostic" | "unavailable";
}

function moduleFacts(state: AppState, module: SchemaModule): ModuleFacts {
  const summary = state.schema.status === "ready" ? state.schema.data : null;
  const diagnostics = summary === null
    ? []
    : summary.diagnostics.filter((diagnostic) => diagnostic.module === module.name);
  const features = summary === null
    ? []
    : summary.features.filter((feature) => feature.startsWith(`${module.name}:`));
  const enabled = summary === null
    ? []
    : summary.enabled_features.filter((feature) => feature.startsWith(`${module.name}:`));
  const prefix = `/${module.prefix}:`;
  const excluded = summary === null
    ? 0
    : summary.excluded.filter((item) => item.path.startsWith(prefix)).length;
  const deviations = summary === null
    ? 0
    : summary.deviations.filter((item) => item.module === module.name).length;
  const unverifiable = summary === null
    ? 0
    : summary.unverifiable.filter((item) => item.path.startsWith(prefix)).length;
  let nodes = 0;
  if (state.tree.status === "ready") {
    for (const node of state.tree.data.nodes.values()) {
      if (node.module === module.name) {
        nodes += 1;
      }
    }
  }
  const status = summary === null
    ? "unavailable"
    : diagnostics.some((diagnostic) => diagnostic.severity === "error")
      ? "diagnostic"
      : "compiled";
  return {
    module,
    provenance: provenance(module.name),
    nodes,
    features,
    enabled,
    excluded,
    deviations,
    unverifiable,
    diagnostics,
    status,
  };
}

export function createModulesView(context: ViewContext): View {
  const { store, actions } = context;
  const root = el("section", { class: "view modules-view" });
  const inspector = el("div", { class: "inspector-scene" });

  const header = el("div", { class: "view-toolbar" });
  const titleGroup = el("div", { class: "view-title-group" });
  titleGroup.append(el("h1", { class: "view-title", text: "modules" }));
  const subtitle = el("span", { class: "view-sub", text: "vendored YANG provenance" });
  titleGroup.append(subtitle);
  header.append(titleGroup);
  const tools = el("div", { class: "toolbar-controls" });
  const search = el("input", {
    class: "input module-search",
    ariaLabel: "filter modules",
    placeholder: "filter modules",
    attrs: { type: "search", autocomplete: "off", spellcheck: "false" },
  });
  const statusSelect = el("select", { class: "select", ariaLabel: "filter by compile status" });
  for (const value of [
    { value: "", label: "all statuses" },
    { value: "compiled", label: "compiled" },
    { value: "diagnostic", label: "diagnostic" },
  ]) {
    const option = el("option", { text: value.label });
    option.value = value.value;
    statusSelect.append(option);
  }
  const refresh = button("reload schema", () => {
    actions.refreshSchema();
  }, { variant: "ghost", iconName: "refresh" });
  tools.append(search, statusSelect, refresh);
  header.append(tools);

  const stats = el("div", { class: "module-stats" });
  const note = el("div", {
    class: "module-note",
    text: "copies are pinned in fixtures/yang; PROVENANCE.md records the upstream repository, commit, license, and any moved yang-version line.",
  });
  const table = createTable({
    label: "vendored modules",
    empty: "no modules match this filter",
    className: "module-table-scroll",
    columns: [
      { label: "module", width: "28%" },
      { label: "revision", width: "104px" },
      { label: "prefix", width: "120px" },
      { label: "vendor", width: "108px" },
      { label: "nodes", width: "64px", align: "right" },
      { label: "features", width: "64px", align: "right" },
      { label: "status", width: "104px" },
    ],
  });
  const tableFoot = el("div", { class: "table-foot" });
  const body = el("div", { class: "modules-body" });
  body.append(table.element, tableFoot);
  root.append(header, stats, note, body);

  let active = false;
  let selected: string | null = null;
  let lastSchemaKey = "";
  let lastFilter = "";

  function facts(state: AppState): ModuleFacts[] {
    if (state.schema.status !== "ready") {
      return [];
    }
    return state.schema.data.modules.map((module) => moduleFacts(state, module));
  }

  function renderStats(state: AppState): void {
    stats.replaceChildren();
    if (state.schema.status !== "ready") {
      const message = state.schema.status === "loading"
        ? "GET /api/schema"
        : state.schema.status === "error"
          ? `${state.schema.error.code}: ${state.schema.error.message}`
          : "no schema summary";
      stats.append(el("span", { class: "module-stat-note", text: message }));
      return;
    }
    const summary = state.schema.data;
    const all = facts(state);
    const compiled = all.filter((item) => item.status === "compiled").length;
    const diagnostic = all.filter((item) => item.status === "diagnostic").length;
    const cells: Array<[string, string, string]> = [
      [formatCount(summary.module_count), "modules", "neutral"],
      [formatCount(summary.node_count), "nodes", "neutral"],
      [formatCount(summary.type_count), "types", "neutral"],
      [formatCount(summary.key_count), "keys", "neutral"],
      [`${String(compiled)}/${String(all.length)}`, "compiled", diagnostic > 0 ? "critical" : "ok"],
      [formatCount(summary.excluded.length), "excluded paths", "major"],
      [formatCount(summary.deviations.length), "deviations", summary.deviations.length > 0 ? "major" : "neutral"],
      [formatCount(summary.unverifiable.length), "unverifiable", summary.unverifiable.length > 0 ? "minor" : "neutral"],
    ];
    for (const [value, label, tone] of cells) {
      const cell = el("span", { class: `module-stat tone-${tone}` });
      cell.append(el("span", { class: "module-stat-value mono", text: value }));
      cell.append(el("span", { class: "module-stat-label", text: label }));
      stats.append(cell);
    }
    subtitle.textContent = `${formatCount(summary.module_count)} vendored modules \u00b7 digest ${summary.digest.slice(0, 12)} \u00b7 ${summary.transport}`;
  }

  function renderTable(state: AppState): void {
    if (state.schema.status === "error") {
      table.setRows([]);
      table.setEmpty(`${state.schema.error.code}: ${state.schema.error.message}`);
      tableFoot.replaceChildren();
      return;
    }
    if (state.schema.status !== "ready") {
      table.setRows([]);
      table.setEmpty(
        state.schema.status === "loading" ? "loading the module index\u2026" : "no schema loaded",
      );
      tableFoot.replaceChildren();
      return;
    }
    const query = search.value.trim().toLowerCase();
    const statusFilter = statusSelect.value;
    const all = facts(state);
    const rows: HTMLElement[] = [];
    for (const item of all) {
      if (
        query.length > 0 &&
        !item.module.name.toLowerCase().includes(query) &&
        !item.provenance.vendor.toLowerCase().includes(query)
      ) {
        continue;
      }
      if (statusFilter.length > 0 && item.status !== statusFilter) {
        continue;
      }
      rows.push(moduleRow(item, item.module.name === selected));
    }
    table.setRows(rows);
    if (rows.length === 0) {
      table.setEmpty("no modules match this filter");
    }
    tableFoot.replaceChildren(
      el("span", {
        class: "table-foot-cell mono",
        text: `${formatCount(rows.length)} of ${formatCount(all.length)} modules`,
      }),
      el("span", {
        class: "table-foot-cell",
        text: `${formatCount(all.reduce((sum, item) => sum + item.nodes, 0))} compiled nodes`,
      }),
    );
  }

  function moduleRow(item: ModuleFacts, selectedRow: boolean): HTMLElement {
    const row = el("tr", {
      class: `module-row status-${item.status}`,
      tabIndex: 0,
      ariaSelected: selectedRow,
      dataset: { module: item.module.name },
    });
    const name = el("td", { class: "mono module-name" });
    name.append(el("span", { class: "cell-clip", text: item.module.name }));
    const revision = el("td", { class: "mono", text: item.module.revision ?? "\u2014" });
    const prefix = el("td", { class: "mono", text: item.module.prefix });
    const vendor = el("td", { text: item.provenance.vendor });
    const nodes = el("td", { class: "mono num", text: formatCount(item.nodes) });
    const features = el("td", { class: "mono num", text: item.features.length === 0 ? "\u2014" : `${String(item.enabled.length)}/${String(item.features.length)}` });
    const status = el("td");
    status.append(
      badge(
        item.status,
        item.status === "compiled" ? "ok" : item.status === "diagnostic" ? "critical" : "neutral",
      ),
    );
    row.append(name, revision, prefix, vendor, nodes, features, status);
    row.addEventListener("click", () => {
      selected = item.module.name;
      renderTable(store.getState());
      renderInspector(store.getState());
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
    if (state.schema.status !== "ready") {
      inspector.replaceChildren(
        emptyPanel(
          "no module selected",
          "the module index comes from GET /api/schema. a failed summary can be retried without touching the compiled generation.",
          [button("retry summary", () => {
            actions.refreshSchema();
          })],
        ),
      );
      return;
    }
    const module = state.schema.data.modules.find((item) => item.name === selected);
    if (module === undefined) {
      inspector.replaceChildren(
        emptyPanel(
          "no module selected",
          "select a module row to read its namespace, feature set, excluded paths, and compile diagnostics.",
        ),
      );
      return;
    }
    const item = moduleFacts(state, module);
    const head = el("div", { class: "inspector-head" });
    head.append(el("span", { class: "rail-label", text: "module" }));
    head.append(
      badge(
        item.status,
        item.status === "compiled" ? "ok" : item.status === "diagnostic" ? "critical" : "neutral",
      ),
    );
    const body = el("div", { class: "inspector-scroll" });
    const pathBox = el("div", { class: "inspector-path" });
    pathBox.append(el("div", { class: "mono inspector-path-text", text: module.name }));
    pathBox.append(
      button("copy namespace", () => {
        void navigator.clipboard.writeText(module.namespace).then(() => {
          actions.announceStatus("module namespace copied");
        }).catch(() => {
          actions.announceStatus("clipboard refused", true);
        });
      }, { variant: "ghost", className: "btn-small" }),
    );
    body.append(pathBox);
    body.append(
      inspectorSection("module", [
        ["name", module.name],
        ["revision", module.revision ?? "\u2014"],
        ["prefix", module.prefix],
        ["namespace", module.namespace],
        ["vendor", item.provenance.vendor],
        ["source", item.provenance.source],
        ["license", item.provenance.license],
        ["nodes", formatCount(item.nodes)],
      ]),
    );
    body.append(
      inspectorSection("compile", [
        ["status", item.status],
        ["diagnostics", String(item.diagnostics.length)],
        ["excluded", String(item.excluded)],
        ["deviations", String(item.deviations)],
        ["unverifiable", String(item.unverifiable)],
      ]),
    );
    if (item.features.length > 0) {
      const featureSection = el("section", { class: "inspector-section" });
      featureSection.append(el("div", { class: "inspector-label", text: "features" }));
      for (const feature of item.features) {
        const enabled = item.enabled.includes(feature);
        const line = el("div", { class: "feature-line" });
        line.append(badge(enabled ? "on" : "off", enabled ? "ok" : "neutral"));
        line.append(el("code", { class: "feature-name", text: feature }));
        featureSection.append(line);
      }
      body.append(featureSection);
    }
    if (item.diagnostics.length > 0) {
      const section = el("section", { class: "inspector-section" });
      section.append(el("div", { class: "inspector-label", text: "diagnostics" }));
      for (const diagnostic of item.diagnostics) {
        const line = el("div", { class: "diagnostic-line" });
        line.append(
          el("div", { class: "diagnostic-head" }, [
            badge(diagnostic.code, diagnostic.severity === "error" ? "critical" : "major"),
            el("span", { class: "mono", text: formatLineColumn(diagnostic.line, diagnostic.column) }),
          ]),
        );
        line.append(el("div", { class: "diagnostic-message", text: diagnostic.message }));
        section.append(line);
      }
      body.append(section);
    }
    if (state.schema.status === "ready") {
      const summary = state.schema.data;
      const prefix = `/${module.prefix}:`;
      const excluded = summary.excluded.filter((entry) => entry.path.startsWith(prefix));
      if (excluded.length > 0) {
        const section = el("section", { class: "inspector-section" });
        section.append(el("div", { class: "inspector-label", text: "excluded by feature" }));
        for (const entry of excluded) {
          const line = el("div", { class: "excluded-line" });
          line.append(el("div", { class: "mono excluded-path", text: middleText(entry.path, 44), title: entry.path }));
          line.append(el("div", { class: "excluded-expr", text: `${entry.expression} \u00b7 line ${String(entry.line)}` }));
          section.append(line);
        }
        body.append(section);
      }
      const deviations = summary.deviations.filter((entry) => entry.module === module.name);
      if (deviations.length > 0) {
        const section = el("section", { class: "inspector-section" });
        section.append(el("div", { class: "inspector-label", text: "deviations" }));
        for (const entry of deviations) {
          section.append(el("div", { class: "deviated-line" }, [
            el("code", { text: entry.target }),
            badge(entry.applied ? "applied" : "not applied", entry.applied ? "ok" : "minor"),
          ]));
        }
        body.append(section);
      }
    }
    inspector.replaceChildren(head, body);
  }

  function renderAll(state: AppState): void {
    renderStats(state);
    if (state.schema.status === "ready") {
      const key = `${String(state.schema.data.schema_id)}:${state.schema.data.etag}:${state.tree.status === "ready" ? String(state.tree.data.nodes.size) : "0"}`;
      if (key !== lastSchemaKey) {
        lastSchemaKey = key;
        if (selected === null) {
          const first = state.schema.data.modules.find((module) => module.name === "sonic-port") ??
            state.schema.data.modules.find((module) => module.name.startsWith("sonic-")) ??
            state.schema.data.modules[0];
          selected = first?.name ?? null;
        }
        renderInspector(state);
      }
    }
    const filter = `${search.value}:${statusSelect.value}`;
    if (filter !== lastFilter) {
      lastFilter = filter;
    }
    renderTable(state);
    const selectedModule = selected;
    if (selectedModule === null) {
      renderInspector(state);
    }
  }

  store.subscribe((state) => {
    if (!active) {
      return;
    }
    renderAll(state);
  });

  search.addEventListener("input", () => {
    renderTable(store.getState());
  });
  statusSelect.addEventListener("change", () => {
    renderTable(store.getState());
  });

  return {
    id: "modules",
    element: root,
    inspector,
    activate() {
      active = true;
      renderAll(store.getState());
      renderInspector(store.getState());
    },
    deactivate() {
      active = false;
    },
  };
}
