/** The contract every view scene shares with the shell. */

import type { ApiClient } from "../api/client";
import type { ViewId } from "../api/types";
import type { AppActions } from "../app/actions";
import type { Foley } from "../audio/foley";
import type { Store } from "../store/store";
import { el } from "../util/dom.ts";
import { icon, type IconName } from "../ui/icon.ts";

export interface ViewContext {
  store: Store;
  api: ApiClient;
  actions: AppActions;
  foley: Foley;
  /**
   * Brings the details surface into view. A no-op when the inspector is
   * already a fixed column; below 1024 it opens the bottom sheet.
   */
  revealInspector: () => void;
}

export interface View {
  id: ViewId;
  element: HTMLElement;
  inspector: HTMLElement;
  activate(): void;
  deactivate(): void;
}

export function viewHeader(
  title: string,
  subtitle: string,
  controls: readonly HTMLElement[],
): HTMLElement {
  const header = el("div", { class: "view-toolbar" });
  const group = el("div", { class: "view-title-group" });
  group.append(el("h1", { class: "view-title", text: title }));
  group.append(el("span", { class: "view-sub", text: subtitle }));
  header.append(group);
  const right = el("div", { class: "toolbar-controls" });
  for (const control of controls) {
    right.append(control);
  }
  header.append(right);
  return header;
}

export interface ControlOptions {
  label: string;
  control: HTMLElement;
}

export function control(options: ControlOptions): HTMLElement {
  const wrap = el("label", { class: "control" });
  wrap.append(el("span", { class: "control-label", text: options.label }));
  wrap.append(options.control);
  return wrap;
}

export function selectControl<T extends string>(
  label: string,
  values: readonly { value: T; label: string }[],
  current: T,
): { element: HTMLElement; select: HTMLSelectElement } {
  const select = el("select", { class: "select" });
  for (const value of values) {
    const option = el("option", { text: value.label });
    option.value = value.value;
    if (value.value === current) {
      option.selected = true;
    }
    select.append(option);
  }
  return { element: control({ label, control: select }), select };
}

export function emptyPanel(
  title: string,
  message: string,
  recovery: readonly HTMLElement[] = [],
): HTMLElement {
  const panel = el("div", { class: "empty-panel" });
  panel.append(el("div", { class: "empty-title", text: title }));
  panel.append(el("p", { class: "empty-copy", text: message }));
  if (recovery.length > 0) {
    const row = el("div", { class: "empty-actions" });
    for (const action of recovery) {
      row.append(action);
    }
    panel.append(row);
  }
  return panel;
}

export function stateIcon(name: IconName, tone: string): HTMLElement {
  const box = el("span", { class: `state-icon state-${tone}` });
  box.append(icon(name, 16));
  return box;
}

export function inspectorSection(
  title: string,
  rows: readonly (readonly [string, Node | string])[],
): HTMLElement {
  const section = el("section", { class: "inspector-section" });
  section.append(el("div", { class: "inspector-label", text: title }));
  const grid = el("div", { class: "kv" });
  for (const [key, value] of rows) {
    const keyCell = el("div", { class: "kv-key", text: key });
    const valueCell = el("div", { class: "kv-value" });
    if (typeof value === "string") {
      valueCell.textContent = value;
    } else {
      valueCell.append(value);
    }
    grid.append(keyCell, valueCell);
  }
  section.append(grid);
  return section;
}
