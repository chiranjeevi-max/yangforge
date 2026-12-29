/**
 * Modules & Features sheet: the compiled module set, each module's
 * `if-feature` toggles (a pending draft until Recompile), compile
 * diagnostics with exact spans, and deviations the compiler could not apply.
 * The shell owns the drawer chrome (scrim, Escape, focus trap, inert).
 */

import type { SchemaModule, SchemaSummary } from "../api/types";
import type { AppState } from "../store/store";
import { effectiveFeatures, pendingFeatureCount } from "../store/store.ts";
import { icon } from "../ui/icon.ts";
import { announce } from "../ui/live-region.ts";
import { el } from "../util/dom.ts";
import { formatCount, formatLineColumn, plural } from "../util/fmt.ts";
import { emptyPanel, openPasteDialog, sectionLabel, severityGlyph, type ViewContext } from "./shared";

export interface ModulesSheet {
  element: HTMLElement;
  activate(): void;
  deactivate(): void;
  initialFocus(): HTMLElement;
}

export function createModulesSheet(ctx: ViewContext, onClose: () => void): ModulesSheet {
  const { store, actions } = ctx;
  const root = el("div", { class: "modules-sheet" });

  // ---- header ---------------------------------------------------------------
  const head = el("header", { class: "ms-head" });
  const titles = el("div", { class: "ms-titles" });
  titles.append(el("h2", { class: "ms-title", id: "modules-sheet-title", text: "Modules & Features" }));
  const summary = el("p", { class: "ms-summary mono", text: "—" });
  titles.append(summary);

  const paste = el("button", { class: "btn btn-outline", type: "button", text: "+ Paste / Upload .yang" });
  const recompile = el("button", { class: "btn", type: "button", text: "Recompile" });
  const reset = el("button", { class: "btn", type: "button", text: "Reset pending" });
  const close = el("button", { class: "btn btn-icon", type: "button", ariaLabel: "Close Modules & Features" });
  close.append(icon("close"));
  const tools = el("div", { class: "ms-tools" });
  tools.append(paste, recompile, reset, close);
  const error = el("p", { class: "dialog-error", role: "alert", hidden: true });
  head.append(titles, tools, error);

  const body = el("div", { class: "ms-body" });
  root.append(head, body);

  // Feature checkboxes by qualified name, so draft edits update in place
  // without rebuilding the list (and losing focus).
  const checks = new Map<string, HTMLInputElement>();
  let active = false;
  let lastSchema: AppState["schema"] | null = null;
  let lastTree: AppState["tree"] | null = null;

  const filterInSchema = (module: string): HTMLButtonElement => {
    const button = el("button", {
      class: "btn btn-link ms-filter",
      type: "button",
      text: "Filter in Schema →",
      // Starts with the visible text so speech input can target it.
      ariaLabel: `Filter in Schema: ${module}`,
    });
    button.addEventListener("click", () => {
      const current = store.getState().schemaFilter;
      actions.setSchemaFilter({ ...current, module });
      onClose();
      ctx.navigate({ view: "schema", target: null });
    });
    return button;
  };

  const nodeCounts = (state: AppState): { counts: Map<string, number>; partial: boolean } => {
    const counts = new Map<string, number>();
    if (state.tree.status !== "ready") {
      return { counts, partial: true };
    }
    for (const node of state.tree.data.nodes.values()) {
      if (node.module !== null) {
        counts.set(node.module, (counts.get(node.module) ?? 0) + 1);
      }
    }
    return { counts, partial: state.tree.data.truncated || state.tree.data.unloaded.size > 0 };
  };

  function moduleItem(
    data: SchemaSummary,
    module: SchemaModule,
    nodes: number | undefined,
    partial: boolean,
  ): HTMLElement {
    const item = el("li", { class: "ms-module", dataset: { module: module.name } });
    const top = el("div", { class: "ms-module-top" });
    const name = el("span", { class: "ms-module-name mono trunc", text: module.name, title: module.name });
    top.append(name, filterInSchema(module.name));
    const meta = el("div", { class: "ms-module-meta" });
    meta.append(el("span", { class: "mono", text: module.revision ?? "no revision" }));
    meta.append(el("span", { class: "mono trunc", text: `${module.prefix} · ${module.namespace}`, title: module.namespace }));
    if (nodes !== undefined) {
      meta.append(el("span", { class: "mono", text: `${formatCount(nodes)}${partial ? "+" : ""} nodes` }));
    }
    item.append(top, meta);

    const features = data.features.filter((feature) => feature.startsWith(`${module.name}:`));
    if (features.length > 0) {
      const group = el("fieldset", { class: "ms-features" });
      group.append(el("legend", { class: "sr-only", text: `${module.name} features` }));
      for (const feature of features) {
        const label = el("label", { class: "ms-feature" });
        const box = el("input", { class: "check", attrs: { type: "checkbox" } });
        box.addEventListener("change", () => {
          const next = new Set(effectiveFeatures(store.getState()));
          if (box.checked) {
            next.add(feature);
          } else {
            next.delete(feature);
          }
          actions.setFeatureDraft(next);
        });
        checks.set(feature, box);
        label.append(box, el("span", { class: "mono trunc", text: feature.slice(module.name.length + 1), title: feature }));
        label.append(el("span", { class: "ms-pending muted", text: "pending" }));
        group.append(label);
      }
      item.append(group);
    }
    return item;
  }

  function renderBody(state: AppState): void {
    checks.clear();
    if (state.schema.status !== "ready") {
      summary.textContent = "—";
      const message = state.schema.status === "error"
        ? `${state.schema.error.code}: ${state.schema.error.message}`
        : state.schema.status === "loading" ? "loading GET /api/schema…" : "no schema loaded";
      const retry = el("button", { class: "btn btn-outline", type: "button", text: "Reload schema" });
      retry.addEventListener("click", () => {
        actions.refreshSchema();
      });
      body.replaceChildren(emptyPanel("No module summary", message, state.schema.status === "error" ? [retry] : []));
      return;
    }
    const data = state.schema.data;
    // The compiler indexes deviations but never applies them; `applied` only
    // records whether the target resolved.
    const unapplied = data.deviations;
    summary.textContent = [
      plural(data.module_count, "module", "modules"),
      `${formatCount(data.node_count)} nodes`,
      `${formatCount(data.excluded.length)} excluded`,
      `${formatCount(unapplied.length)} unapplied ${unapplied.length === 1 ? "deviation" : "deviations"}`,
    ].join(" · ");

    const sections: HTMLElement[] = [];
    const { counts, partial } = nodeCounts(state);

    const modules = el("section", { class: "ms-section", ariaLabel: "Modules" });
    modules.append(sectionLabel("Modules"));
    const list = el("ul", { class: "ms-list" });
    for (const module of data.modules) {
      list.append(moduleItem(data, module, counts.get(module.name), partial));
    }
    modules.append(list);
    sections.push(modules);

    const diagnostics = el("section", { class: "ms-section", ariaLabel: "Diagnostics" });
    diagnostics.append(sectionLabel("Diagnostics"));
    if (data.diagnostics.length === 0) {
      diagnostics.append(el("p", { class: "ms-empty muted", text: "No compile diagnostics." }));
    } else {
      const diag = el("ul", { class: "ms-list" });
      for (const item of data.diagnostics) {
        const severity = item.severity === "error" ? "error" : item.severity === "warning" ? "warning" : "info";
        const row = el("li", { class: "ms-diag" });
        row.append(severityGlyph(severity));
        row.append(el("span", { class: "ms-diag-text" }, [
          el("span", { class: "mono", text: `${item.module ?? "—"} ${formatLineColumn(item.line, item.column)}` }),
          el("span", { class: `ms-diag-sev tone-${severity === "warning" ? "warn" : severity}`, text: `${severity} ${item.code}` }),
          el("span", { class: "ms-diag-msg", text: item.message }),
        ]));
        diag.append(row);
      }
      diagnostics.append(diag);
    }
    sections.push(diagnostics);

    if (unapplied.length > 0) {
      const devs = el("section", { class: "ms-section", ariaLabel: "Unapplied deviations" });
      devs.append(sectionLabel("Unapplied deviations"));
      const devList = el("ul", { class: "ms-list" });
      for (const item of unapplied) {
        const row = el("li", { class: "ms-deviation unverifiable-rule" });
        const line = el("div", { class: "ms-module-top" });
        line.append(el("span", { class: "ms-dev-target" }, [
          severityGlyph("unverifiable"),
          el("span", { class: "mono trunc", text: item.target, title: item.target }),
        ]));
        if (item.module !== null) {
          line.append(filterInSchema(item.module));
        }
        row.append(line);
        row.append(el("div", {
          class: "ms-module-meta tone-unverifiable",
          text: `unverifiable · ${item.applied ? "not applied" : "target missing"} · ${item.module ?? "unknown module"} ${formatLineColumn(item.line, item.column)}`,
        }));
        devList.append(row);
      }
      devs.append(devList);
      sections.push(devs);
    }
    body.replaceChildren(...sections);
  }

  function syncDraft(state: AppState): void {
    const enabled = effectiveFeatures(state);
    const compiled = new Set(state.schema.status === "ready" ? state.schema.data.enabled_features : []);
    for (const [feature, box] of checks) {
      box.checked = enabled.has(feature);
      box.disabled = state.compiling;
      const label = box.parentElement;
      if (label !== null) {
        label.toggleAttribute("data-pending", enabled.has(feature) !== compiled.has(feature));
      }
    }
    const pending = pendingFeatureCount(state);
    recompile.textContent = state.compiling ? "Recompiling…" : `Recompile (${String(pending)})`;
    recompile.classList.toggle("btn-primary", pending > 0);
    recompile.disabled = pending === 0 || state.compiling;
    recompile.setAttribute("aria-busy", String(state.compiling));
    reset.disabled = state.featureDraft === null || state.compiling;
    paste.disabled = state.compiling;
    const message = state.featureError ?? "";
    error.hidden = state.compiling || message === "";
    if (error.textContent !== message) {
      error.textContent = message;
    }
    root.setAttribute("aria-busy", String(state.compiling));
  }

  function render(state: AppState): void {
    if (state.schema !== lastSchema || state.tree !== lastTree) {
      lastSchema = state.schema;
      lastTree = state.tree;
      renderBody(state);
    }
    syncDraft(state);
  }

  recompile.addEventListener("click", () => {
    actions.recompile();
  });
  reset.addEventListener("click", () => {
    actions.setFeatureDraft(null);
    announce("pending feature edits discarded");
  });
  close.addEventListener("click", onClose);
  paste.addEventListener("click", () => {
    const pending = pendingFeatureCount(store.getState());
    const discard = el("input", { class: "check", attrs: { type: "checkbox" } });
    openPasteDialog({
      title: "Compile a .yang module",
      note: `This module replaces the current schema. Only its selected features carry over. Imports from the previous set are unavailable, and this sheet cannot restore that set.${
        pending > 0 ? ` ${plural(pending, "pending feature edit", "pending feature edits")} will be discarded.` : ""
      }`,
      fields: [{ label: "YANG source", placeholder: "module example { … }" }],
      submitLabel: "Compile",
      accept: ".yang",
      nameField: { label: "File name (<module>[@revision].yang)", initial: "" },
      extraField: el("label", { class: "discard-paths" }, [
        discard,
        "Discard stored configuration and state paths missing from this module",
      ]),
      async onSubmit(values, name) {
        const source = values[0] ?? "";
        if (name.length === 0) {
          throw new Error("a file name is required");
        }
        // The server indexes units by filename, `<module>[@<revision>].yang`.
        await actions.compileInline(name.endsWith(".yang") ? name : `${name}.yang`, source, discard.checked);
      },
    });
  });

  store.subscribe((state) => {
    if (active) {
      render(state);
    }
  });

  return {
    element: root,
    activate() {
      active = true;
      render(store.getState());
    },
    deactivate() {
      active = false;
    },
    initialFocus() {
      return close;
    },
  };
}
