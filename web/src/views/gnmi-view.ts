/**
 * gNMI workspace: a composer on the left (the active subscription plus
 * Subscribe / Get / Set) and the stream stage on the right (simulated clock,
 * canvas rail, virtualised event log, and the selected event's delta).
 */

import type { GetDataType, SetOp, StreamEvent, SubscribeMode } from "../api/types";
import { errorView } from "../app/actions.ts";
import { createStreamRail } from "../canvas/stream-rail.ts";
import {
  EVENT_RING,
  MAX_SUBSCRIPTION_PATHS,
  type AppState,
  type SubscriptionPath,
  type TelemetrySession,
} from "../store/store";
import { icon } from "../ui/icon.ts";
import { announce } from "../ui/live-region.ts";
import { el } from "../util/dom.ts";
import {
  formatClockTime,
  formatCount,
  formatInterval,
  formatTimestamp,
  formatValue,
  shortenGnmiPath,
} from "../util/fmt";
import { buildCompletionIndex, completePath, type CompletionIndex, type PathCandidate } from "../util/path-complete.ts";
import { createSplit, sectionLabel, statusDot, vsep, workspace, type View, type ViewContext } from "./shared";

const MODES: readonly SubscribeMode[] = ["SAMPLE", "ON_CHANGE", "TARGET_DEFINED"];
const ROW_H = 28;
const OVERSCAN = 8;
const SET_NOTICE =
  "Set checks types, keys, and mandatory leaves only — references: false, must/when: false. Run Validate for full verification.";
const NO_EVENTS: readonly StreamEvent[] = [];
const NO_LANES: readonly string[] = [];

/** `500ms`, `1s`, `1.5s`, `1m`, or bare milliseconds. */
export function parseInterval(text: string): number | null {
  const match = /^\s*(\d+(?:\.\d+)?)\s*(ms|s|m)?\s*$/i.exec(text);
  if (match === null) {
    return null;
  }
  const unit = (match[2] ?? "ms").toLowerCase();
  const ms = Math.round(Number(match[1]) * (unit === "m" ? 60_000 : unit === "s" ? 1_000 : 1));
  return ms > 0 ? ms : null;
}

/** JSON when it parses, otherwise the raw text as a string leaf value. */
function parseValue(text: string): unknown {
  try {
    return JSON.parse(text) as unknown;
  } catch {
    return text;
  }
}

const OP_GLYPH: Readonly<Record<StreamEvent["op"], string>> = { update: "~", delete: "−", sync: "□" };

function opMark(op: StreamEvent["op"]): HTMLElement {
  return el("span", { class: `gnmi-op op-${op}`, text: `${OP_GLYPH[op]} ${op}` });
}

interface Segmented<T extends string> {
  element: HTMLElement;
  value(): T;
  set(value: T): void;
}

function segmented<T extends string>(
  label: string,
  options: readonly T[],
  initial: T,
  onChange: (value: T) => void,
  labels: Partial<Record<T, string>> = {},
): Segmented<T> {
  let current = initial;
  const element = el("div", { class: "segmented", role: "group", ariaLabel: label });
  const buttons = options.map((option) => {
    const button = el("button", {
      class: "seg-item",
      type: "button",
      text: labels[option] ?? option,
      ariaPressed: option === initial,
      dataset: { value: option },
    });
    button.addEventListener("click", () => {
      set(option);
      onChange(option);
    });
    return button;
  });
  element.append(...buttons);
  function set(value: T): void {
    current = value;
    for (const button of buttons) {
      button.setAttribute("aria-pressed", String(button.dataset["value"] === value));
    }
  }
  return { element, value: () => current, set };
}

export function createGnmiView(ctx: ViewContext): View {
  const { store, actions } = ctx;
  const root = workspace("gnmi", "gNMI");
  const split = createSplit({
    id: "gnmi",
    initial: 0.32,
    minPx: 320,
    maxPx: 520,
    primaryLabel: "gNMI composer",
    stageLabel: "Clock, stream rail, and event log",
  });
  root.append(split.element);

  // ---- path completion (shared by every path input) ----------------------
  let completion: CompletionIndex | null = null;
  let completionKey = "";

  function ensureIndex(state: AppState): void {
    if (state.tree.status !== "ready") {
      return;
    }
    const key = `${String(state.tree.data.schemaId)}:${String(state.tree.data.nodes.size)}`;
    if (key !== completionKey) {
      completionKey = key;
      completion = buildCompletionIndex(state.tree.data.nodes.values());
    }
  }

  function pathCombo(id: string, label: string, placeholder: string): { element: HTMLElement; input: HTMLInputElement } {
    const element = el("div", { class: "combo" });
    const listId = `${id}-list`;
    const input = el("input", {
      class: "input combo-input",
      id,
      ariaLabel: label,
      placeholder,
      attrs: {
        type: "text",
        role: "combobox",
        spellcheck: "false",
        autocomplete: "off",
        "aria-autocomplete": "list",
        "aria-expanded": "false",
        "aria-controls": listId,
      },
    });
    const list = el("div", { class: "combo-list", id: listId, role: "listbox", hidden: true, ariaLabel: `${label} completions` });
    element.append(input, list);
    let candidates: PathCandidate[] = [];
    let highlight = 0;

    const close = (): void => {
      candidates = [];
      list.hidden = true;
      input.setAttribute("aria-expanded", "false");
      input.removeAttribute("aria-activedescendant");
    };
    const render = (): void => {
      list.replaceChildren();
      if (candidates.length === 0) {
        close();
        return;
      }
      highlight = Math.max(0, Math.min(highlight, candidates.length - 1));
      candidates.forEach((candidate, index) => {
        const option = el("div", {
          class: "combo-option",
          id: `${id}-opt-${String(index)}`,
          role: "option",
          ariaSelected: index === highlight,
        });
        option.append(
          el("span", { class: "combo-label mono trunc", text: candidate.label }),
          el("span", { class: "combo-detail trunc", text: candidate.detail }),
          el("span", { class: "combo-mark", text: candidate.config ? "config" : "state" }),
        );
        option.addEventListener("mousedown", (event) => {
          event.preventDefault();
          accept(index);
        });
        list.append(option);
      });
      list.hidden = false;
      input.setAttribute("aria-expanded", "true");
      input.setAttribute("aria-activedescendant", `${id}-opt-${String(highlight)}`);
    };
    const update = (): void => {
      candidates = completion === null ? [] : completePath(completion, input.value, 12);
      highlight = 0;
      render();
    };
    const accept = (index: number): void => {
      const candidate = candidates[index];
      if (candidate === undefined) {
        return;
      }
      input.value = candidate.path;
      close();
      input.focus();
    };
    input.addEventListener("input", update);
    input.addEventListener("focus", update);
    input.addEventListener("blur", () => {
      window.setTimeout(close, 120);
    });
    input.addEventListener("keydown", (event) => {
      const open = !list.hidden;
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        if (!open) {
          update();
          return;
        }
        highlight += event.key === "ArrowDown" ? 1 : -1;
        render();
      } else if ((event.key === "Enter" || event.key === "Tab") && open) {
        event.preventDefault();
        accept(highlight);
      } else if (event.key === "Escape" && open) {
        event.preventDefault();
        event.stopPropagation();
        close();
      }
    });
    return { element, input };
  }

  function field(label: string, control: HTMLElement, forId?: string): HTMLElement {
    const wrap = el("div", { class: "field" });
    wrap.append(el("label", { text: label, ...(forId === undefined ? {} : { attrs: { for: forId } }) }), control);
    return wrap;
  }

  // ---- composer: active subscription --------------------------------------
  const composer = el("div", { class: "gnmi-composer scroll" });
  split.primary.append(composer);

  const activeBlock = el("section", { class: "gnmi-block", ariaLabel: "Active subscription" });
  const activeLabel = sectionLabel("Active Subscription", "h2");
  const pathList = el("ul", { class: "gnmi-paths", ariaLabel: "Subscribed paths" });

  const advanced = el("details", { class: "gnmi-advanced" });
  advanced.append(el("summary", { text: "Advanced" }));
  const heartbeatInput = el("input", {
    class: "input",
    id: "gnmi-heartbeat",
    placeholder: "off",
    attrs: { type: "text", inputmode: "numeric", spellcheck: "false" },
  });
  const suppressCheck = el("input", { class: "check", id: "gnmi-suppress", attrs: { type: "checkbox" } });
  const updatesOnlyCheck = el("input", { class: "check", id: "gnmi-updates-only", attrs: { type: "checkbox" } });
  const checkRow = (input: HTMLInputElement, text: string): HTMLElement => {
    const row = el("label", { class: "gnmi-check", attrs: { for: input.id } });
    row.append(input, el("span", { class: "mono", text }));
    return row;
  };
  const advancedBody = el("div", { class: "gnmi-advanced-body" });
  advancedBody.append(
    field("heartbeat_interval (e.g. 10s; empty = off)", heartbeatInput, heartbeatInput.id),
    checkRow(suppressCheck, "suppress_redundant"),
    checkRow(updatesOnlyCheck, "updates_only"),
  );
  advanced.append(advancedBody);
  heartbeatInput.addEventListener("change", () => {
    const text = heartbeatInput.value.trim();
    const ms = text.length === 0 ? null : parseInterval(text);
    if (text.length > 0 && ms === null) {
      heartbeatInput.setAttribute("aria-invalid", "true");
      announce("heartbeat interval needs a duration such as 10s", true);
      return;
    }
    heartbeatInput.removeAttribute("aria-invalid");
    actions.setTelemetryDraft({ heartbeatMs: ms });
  });
  suppressCheck.addEventListener("change", () => {
    actions.setTelemetryDraft({ suppressRedundant: suppressCheck.checked });
  });
  updatesOnlyCheck.addEventListener("change", () => {
    actions.setTelemetryDraft({ updatesOnly: updatesOnlyCheck.checked });
  });

  const runRow = el("div", { class: "gnmi-run" });
  const runButton = el("button", { class: "btn btn-primary", type: "button", text: "Start" });
  const runStatus = el("span", { class: "gnmi-run-status mono", role: "status" });
  runRow.append(runButton, runStatus);
  const runError = el("p", { class: "gnmi-run-error", hidden: true, role: "alert" });
  activeBlock.append(activeLabel, pathList, advanced, runRow, runError);

  let live = false;
  runButton.addEventListener("click", () => {
    if (live) {
      stopAuto();
      actions.stopTelemetry();
    } else {
      actions.startTelemetry();
    }
  });

  function setPaths(paths: readonly SubscriptionPath[]): void {
    actions.setTelemetryDraft({ paths });
  }

  let renderedPaths: readonly SubscriptionPath[] | null = null;
  function renderPaths(paths: readonly SubscriptionPath[]): void {
    if (paths === renderedPaths) {
      return;
    }
    renderedPaths = paths;
    const focused = document.activeElement instanceof HTMLElement && pathList.contains(document.activeElement)
      ? { row: document.activeElement.dataset["row"], role: document.activeElement.dataset["role"] }
      : null;
    activeLabel.textContent = `Active Subscription (${String(paths.length)})`;
    pathList.replaceChildren();
    if (paths.length === 0) {
      pathList.append(el("li", { class: "gnmi-path-empty muted", text: "No paths. Add one under Subscribe." }));
    }
    paths.forEach((item, index) => {
      const row = el("li", { class: "gnmi-path-row" });
      const dataset = (role: string): Record<string, string> => ({ row: String(index), role });
      const name = el("span", { class: "gnmi-path-name mono trunc", text: shortenGnmiPath(item.path, 64), title: item.path });
      const mode = el("select", { class: "select", ariaLabel: `Mode for ${item.path}`, dataset: dataset("mode") });
      for (const option of MODES) {
        const node = el("option", { text: option, value: option });
        node.selected = option === item.mode;
        mode.append(node);
      }
      const interval = el("input", {
        class: "input gnmi-interval",
        ariaLabel: `Sample interval for ${item.path}`,
        value: formatInterval(item.intervalMs),
        disabled: item.mode !== "SAMPLE",
        dataset: dataset("interval"),
        attrs: { type: "text", spellcheck: "false" },
      });
      const remove = el("button", {
        class: "btn btn-icon",
        type: "button",
        ariaLabel: `Remove ${item.path}`,
        dataset: dataset("remove"),
      });
      remove.append(icon("close"));
      mode.addEventListener("change", () => {
        const next = MODES.find((value) => value === mode.value) ?? item.mode;
        setPaths(paths.map((p, i) => (i === index ? { ...p, mode: next } : p)));
      });
      interval.addEventListener("change", () => {
        const ms = parseInterval(interval.value);
        if (ms === null) {
          interval.setAttribute("aria-invalid", "true");
          announce("interval needs a duration such as 500ms or 1s", true);
          return;
        }
        setPaths(paths.map((p, i) => (i === index ? { ...p, intervalMs: ms } : p)));
      });
      remove.addEventListener("click", () => {
        setPaths(paths.filter((_, i) => i !== index));
        announce(`removed ${item.path}`);
      });
      row.append(name, mode, interval, remove);
      pathList.append(row);
    });
    if (focused !== null) {
      const target =
        pathList.querySelector<HTMLElement>(`[data-row="${focused.row ?? ""}"][data-role="${focused.role ?? ""}"]`) ??
        pathList.querySelector<HTMLElement>("[data-role='remove']");
      target?.focus();
    }
  }

  // ---- composer: Subscribe / Get / Set --------------------------------------
  const rpcBlock = el("section", { class: "gnmi-block gnmi-rpc", ariaLabel: "gNMI requests" });
  const subscribePanel = el("div", { class: "gnmi-panel", id: "gnmi-panel-subscribe" });
  const getPanel = el("div", { class: "gnmi-panel", id: "gnmi-panel-get", hidden: true });
  const setPanel = el("div", { class: "gnmi-panel", id: "gnmi-panel-set", hidden: true });
  type Rpc = "subscribe" | "get" | "set";
  const rpcSeg = segmented<Rpc>(
    "gNMI RPC",
    ["subscribe", "get", "set"],
    "subscribe",
    (rpc) => {
      subscribePanel.hidden = rpc !== "subscribe";
      getPanel.hidden = rpc !== "get";
      setPanel.hidden = rpc !== "set";
    },
    { subscribe: "Subscribe", get: "Get", set: "Set" },
  );
  rpcSeg.element.classList.add("gnmi-rpc-seg");
  rpcBlock.append(rpcSeg.element, subscribePanel, getPanel, setPanel);

  const subCombo = pathCombo("gnmi-path", "Subscription path", "sonic-port:/sonic-port/PORT/…");
  const subMode = el("select", { class: "select", id: "gnmi-sub-mode" });
  for (const option of MODES) {
    subMode.append(el("option", { text: option, value: option }));
  }
  const subInterval = el("input", {
    class: "input gnmi-interval",
    id: "gnmi-sub-interval",
    value: "1s",
    attrs: { type: "text", spellcheck: "false" },
  });
  const addButton = el("button", { class: "btn btn-outline", type: "button", text: "Add path" });
  subMode.addEventListener("change", () => {
    subInterval.disabled = subMode.value !== "SAMPLE";
  });
  const subRow = el("div", { class: "gnmi-inline" });
  subRow.append(field("Mode", subMode, subMode.id), field("Interval", subInterval, subInterval.id), addButton);
  subscribePanel.append(field("Path", subCombo.element, subCombo.input.id), subRow);
  const addPath = (): void => {
    const path = subCombo.input.value.trim();
    const paths = store.getState().telemetryDraft.paths;
    const mode = MODES.find((value) => value === subMode.value) ?? "SAMPLE";
    const intervalMs = parseInterval(subInterval.value);
    if (path.length === 0) {
      announce("enter a path to subscribe", true);
      subCombo.input.focus();
      return;
    }
    if (mode === "SAMPLE" && intervalMs === null) {
      subInterval.setAttribute("aria-invalid", "true");
      announce("interval needs a duration such as 500ms or 1s", true);
      return;
    }
    subInterval.removeAttribute("aria-invalid");
    if (paths.some((item) => item.path === path)) {
      announce(`${path} is already subscribed`, true);
      return;
    }
    if (paths.length >= MAX_SUBSCRIPTION_PATHS) {
      announce(`a subscription holds at most ${String(MAX_SUBSCRIPTION_PATHS)} paths`, true);
      return;
    }
    setPaths([...paths, { path, mode, intervalMs: intervalMs ?? 1_000 }]);
    subCombo.input.value = "";
    announce(`added ${path}`);
  };
  addButton.addEventListener("click", addPath);
  subCombo.input.addEventListener("keydown", (event) => {
    if (event.key === "Enter" && !event.defaultPrevented) {
      addPath();
    }
  });

  const getCombo = pathCombo("gnmi-get-path", "Get path", "sonic-port:/sonic-port/PORT");
  let getType: GetDataType = "ALL";
  const getSeg = segmented<GetDataType>("Get data type", ["ALL", "CONFIG", "STATE"], "ALL", (value) => {
    getType = value;
  });
  const getButton = el("button", { class: "btn btn-primary", type: "button", text: "Execute Get" });
  const getReadout = el("pre", {
    class: "gnmi-readout mono",
    tabIndex: 0,
    ariaLabel: "Get response",
    text: "No Get yet.",
  });
  const getRow = el("div", { class: "gnmi-inline" });
  getRow.append(getSeg.element, getButton);
  getPanel.append(field("Path", getCombo.element, getCombo.input.id), getRow, getReadout);
  getButton.addEventListener("click", () => {
    const path = getCombo.input.value.trim();
    if (path.length === 0) {
      announce("enter a path to Get", true);
      getCombo.input.focus();
      return;
    }
    getButton.disabled = true;
    getReadout.classList.remove("is-error");
    getReadout.textContent = "Getting…";
    actions.gnmiGet(path, getType).then(
      (response) => {
        getReadout.textContent = JSON.stringify(response, null, 2);
        const updates = response.notification.reduce((sum, item) => sum + item.update.length, 0);
        announce(`Get returned ${String(updates)} updates`);
      },
      (error: unknown) => {
        const view = errorView(error);
        getReadout.classList.add("is-error");
        getReadout.textContent = `${view.code}: ${view.message}`;
      },
    ).finally(() => {
      getButton.disabled = false;
    });
  });

  let setOp: SetOp = "update";
  const setCombo = pathCombo("gnmi-set-path", "Set path", "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu");
  const setValue = el("textarea", {
    class: "textarea gnmi-set-value",
    id: "gnmi-set-value",
    placeholder: "9216 or a JSON value",
    attrs: { spellcheck: "false", rows: "4" },
  });
  const setValueField = field("Value", setValue, setValue.id);
  const setSeg = segmented<SetOp>("Set operation", ["update", "replace", "delete"], "update", (value) => {
    setOp = value;
    setValueField.hidden = value === "delete";
  });
  const setButton = el("button", { class: "btn btn-primary", type: "button", text: "Apply Set" });
  const setNotice = el("p", { class: "gnmi-notice", text: SET_NOTICE });
  const setResult = el("div", { class: "gnmi-set-result", role: "status" });
  setPanel.append(setSeg.element, field("Path", setCombo.element, setCombo.input.id), setValueField, setButton, setNotice, setResult);
  setButton.addEventListener("click", () => {
    const path = setCombo.input.value.trim();
    if (path.length === 0) {
      announce("enter a path to Set", true);
      setCombo.input.focus();
      return;
    }
    if (setOp !== "delete" && setValue.value.trim().length === 0) {
      announce("enter a value to Set", true);
      setValue.focus();
      return;
    }
    setButton.disabled = true;
    setResult.replaceChildren(el("span", { class: "muted", text: "Applying…" }));
    actions.gnmiSet(setOp, path, setOp === "delete" ? null : parseValue(setValue.value)).then(
      (response) => {
        const head = el("div", { class: "gnmi-set-head" });
        head.append(
          statusDot(response.applied ? "ok" : "idle"),
          el("span", {
            text: response.noop
              ? "Applied · no change"
              : `Applied · ${String(response.changes.length)} ${response.changes.length === 1 ? "change" : "changes"}`,
          }),
          el("span", { class: "muted mono", text: formatTimestamp(response.timestamp_ns) }),
        );
        const rows: HTMLElement[] = [head];
        if (response.unverifiable > 0) {
          rows.push(
            el("div", {
              class: "gnmi-set-unverifiable",
              text: `? ${String(response.unverifiable)} unverifiable — not checked by Set`,
            }),
          );
        }
        for (const change of response.changes) {
          const row = el("div", { class: "gnmi-change mono" });
          row.append(
            el("span", { class: "gnmi-change-path trunc", text: `${change.op} ${change.path}`, title: change.path }),
            el("span", { class: "gnmi-prev", text: formatValue(change.previous) }),
            el("span", { class: "muted", text: "→" }),
            el("span", { class: "gnmi-val", text: formatValue(change.value) }),
          );
          rows.push(row);
        }
        setResult.replaceChildren(...rows);
      },
      (error: unknown) => {
        const view = errorView(error);
        setResult.replaceChildren(
          el("div", { class: "gnmi-set-error" }, [statusDot("error"), el("span", { text: `Refused · ${view.code}: ${view.message}` })]),
        );
      },
    ).finally(() => {
      setButton.disabled = false;
    });
  });

  composer.append(activeBlock, rpcBlock);

  // ---- stage: clock bar ----------------------------------------------------------
  const clockBar = el("div", { class: "gnmi-clock", role: "toolbar", ariaLabel: "Simulated clock" });
  const clockLeft = el("div", { class: "gnmi-clock-left" });
  const clockIcon = el("span", { class: "muted", ariaHidden: true });
  clockIcon.append(icon("clock"));
  const clockTime = el("span", { class: "gnmi-clock-time mono", text: "—" });
  const clockMeta = el("span", { class: "gnmi-clock-meta mono", text: "" });
  clockLeft.append(clockIcon, clockTime, clockMeta);
  const clockRight = el("div", { class: "gnmi-clock-right" });
  const stepButton = (label: string, ms: number): HTMLButtonElement => {
    const button = el("button", { class: "btn btn-mono", type: "button", text: label, title: `Advance the simulated clock ${label}` });
    button.addEventListener("click", () => {
      actions.advanceClock(ms);
    });
    return button;
  };
  const plus1 = stepButton("+1s", 1_000);
  const plus10 = stepButton("+10s", 10_000);
  const plus60 = stepButton("+1m", 60_000);
  const autoButton = el("button", { class: "btn", type: "button", text: "▶ Auto 1×", ariaPressed: false });
  clockRight.append(plus1, plus10, plus60, vsep(), autoButton);
  clockBar.append(clockLeft, clockRight);

  let autoTimer: number | null = null;
  function stopAuto(): void {
    if (autoTimer === null) {
      return;
    }
    window.clearInterval(autoTimer);
    autoTimer = null;
    autoButton.setAttribute("aria-pressed", "false");
    autoButton.textContent = "▶ Auto 1×";
    announce("simulated clock paused");
  }
  function startAuto(): void {
    if (autoTimer !== null) {
      return;
    }
    autoTimer = window.setInterval(() => {
      actions.advanceClock(1_000);
    }, 1_000);
    autoButton.setAttribute("aria-pressed", "true");
    autoButton.textContent = "❚❚ Auto 1×";
    announce("simulated clock advancing 1 s per second");
  }
  autoButton.addEventListener("click", () => {
    if (autoTimer === null) {
      startAuto();
    } else {
      stopAuto();
    }
  });

  // ---- stage: rail, log, delta -------------------------------------------------
  const rail = createStreamRail((seq) => {
    select(seq, true);
  });

  const closeNotice = el("div", { class: "gnmi-close", role: "alert", hidden: true });

  const logHead = el("div", { class: "subhead gnmi-loghead" });
  const logCount = el("span", { class: "gnmi-log-count", text: "Events · 0" });
  const logTools = el("div", { class: "gnmi-log-tools" });
  const filterInput = el("input", {
    class: "input gnmi-filter",
    placeholder: "Filter events…",
    ariaLabel: "Filter events",
    attrs: { type: "search", spellcheck: "false" },
  });
  const pauseButton = el("button", { class: "btn", type: "button", text: "Pause auto-scroll", ariaPressed: false });
  logTools.append(filterInput, pauseButton);
  logHead.append(logCount, logTools);

  const logColumns = el("div", { class: "gnmi-log-cols", ariaHidden: true });
  for (const name of ["Seq", "Time", "Op", "Path", "Value", "Previous", "Reason"]) {
    logColumns.append(el("span", { class: `label col-${name.toLowerCase()}`, text: name }));
  }
  const log = el("div", {
    class: "gnmi-log",
    role: "listbox",
    tabIndex: 0,
    ariaLabel: "Stream events, newest first",
  });
  // The listbox owns only options; the empty-state text sits over it, outside.
  const sizer = el("div", { class: "gnmi-log-sizer", role: "none" });
  const logEmpty = el("div", { class: "gnmi-log-empty muted" });
  log.append(sizer);
  const logWrap = el("div", { class: "gnmi-log-wrap" });
  logWrap.append(log, logEmpty);

  const delta = el("div", { class: "gnmi-delta", role: "region", ariaLabel: "Selected event delta" });

  split.stage.append(clockBar, rail.element, closeNotice, logHead, logColumns, logWrap, delta);

  // ---- log state ---------------------------------------------------------------
  let session: TelemetrySession | null = null;
  let sourceEvents: readonly StreamEvent[] = NO_EVENTS;
  let filterText = "";
  let filtered: StreamEvent[] = [];
  let paused = false;
  let selectedSeq: number | null = null;
  let renderHandle: number | null = null;
  let active = false;

  function rebuildFiltered(): void {
    const previousTop = filtered[0]?.seq ?? -1;
    const needle = filterText.toLowerCase();
    const next: StreamEvent[] = [];
    for (let i = sourceEvents.length - 1; i >= 0; i -= 1) {
      const event = sourceEvents[i];
      if (event === undefined) {
        continue;
      }
      if (
        needle.length === 0 ||
        event.path.toLowerCase().includes(needle) ||
        event.op.includes(needle) ||
        event.reason.toLowerCase().includes(needle) ||
        String(event.seq) === needle ||
        formatValue(event.value).toLowerCase().includes(needle)
      ) {
        next.push(event);
      }
    }
    let added = 0;
    while (added < next.length && (next[added]?.seq ?? -1) > previousTop) {
      added += 1;
    }
    filtered = next;
    sizer.style.height = `${String(filtered.length * ROW_H)}px`;
    if (previousTop >= 0 && added > 0) {
      if (paused) {
        log.scrollTop += added * ROW_H;
      } else {
        log.scrollTop = 0;
      }
    }
  }

  function queueRender(): void {
    if (renderHandle === null) {
      renderHandle = window.requestAnimationFrame(renderRows);
    }
  }

  function renderRows(): void {
    renderHandle = null;
    const first = Math.max(0, Math.floor(log.scrollTop / ROW_H) - OVERSCAN);
    const last = Math.min(filtered.length, Math.ceil((log.scrollTop + log.clientHeight) / ROW_H) + OVERSCAN);
    const rows: HTMLElement[] = [];
    let activeId = "";
    for (let i = first; i < last; i += 1) {
      const event = filtered[i];
      if (event === undefined) {
        continue;
      }
      const selected = event.seq === selectedSeq;
      const id = `gnmi-ev-${String(event.seq)}`;
      if (selected) {
        activeId = id;
      }
      const row = el("div", {
        class: `event-row row-select op-${event.op}`,
        id,
        role: "option",
        ariaSelected: selected,
        ariaSetsize: filtered.length,
        ariaPosinset: i + 1,
        dataset: { seq: String(event.seq) },
      });
      row.style.transform = `translateY(${String(i * ROW_H)}px)`;
      const showPrevious = event.op !== "sync" && event.previous !== null && event.previous !== undefined;
      row.append(
        el("span", { class: "col-seq", text: String(event.seq) }),
        el("span", { class: "col-time", text: formatClockTime(event.ts_ns) }),
        opMark(event.op),
        el("span", { class: "col-path trunc", text: shortenGnmiPath(event.path, 56), title: event.path }),
        el("span", { class: "col-value trunc", text: event.op === "delete" ? "—" : formatValue(event.value) }),
        el("span", {
          class: `col-previous trunc${showPrevious ? " gnmi-prev" : ""}`,
          text: showPrevious ? formatValue(event.previous) : "—",
        }),
        el("span", { class: "col-reason trunc", text: event.reason }),
      );
      rows.push(row);
    }
    sizer.replaceChildren(...rows);
    if (activeId.length > 0) {
      log.setAttribute("aria-activedescendant", activeId);
    } else {
      log.removeAttribute("aria-activedescendant");
    }
    if (filtered.length > 0) {
      logEmpty.hidden = true;
    } else {
      logEmpty.hidden = false;
      logEmpty.textContent =
        session === null
          ? "No subscription. Add a path and press Start."
          : sourceEvents.length === 0
            ? "Waiting for the first event · advance the simulated clock."
            : "No events match the filter.";
    }
  }

  function ensureVisible(seq: number): void {
    const index = filtered.findIndex((event) => event.seq === seq);
    if (index < 0) {
      return;
    }
    const top = index * ROW_H;
    if (top < log.scrollTop) {
      log.scrollTop = top;
    } else if (top + ROW_H > log.scrollTop + log.clientHeight) {
      log.scrollTop = top + ROW_H - log.clientHeight;
    }
  }

  function select(seq: number, reveal: boolean): void {
    actions.selectEvent(seq);
    if (reveal) {
      ensureVisible(seq);
      queueRender();
    }
  }

  function step(offset: number, list: readonly StreamEvent[]): void {
    if (list.length === 0) {
      return;
    }
    const at = list.findIndex((event) => event.seq === selectedSeq);
    const next = Number.isFinite(offset)
      ? at < 0
        ? 0
        : Math.max(0, Math.min(list.length - 1, at + offset))
      : offset < 0
        ? 0
        : list.length - 1;
    const event = list[next];
    if (event !== undefined) {
      select(event.seq, true);
    }
  }

  log.addEventListener("scroll", queueRender, { passive: true });
  log.addEventListener("click", (event) => {
    const row = event.target instanceof Element ? event.target.closest<HTMLElement>(".event-row") : null;
    const seq = Number(row?.dataset["seq"]);
    if (row !== null && Number.isFinite(seq)) {
      select(seq, true);
      log.focus({ preventScroll: true });
    }
  });
  log.addEventListener("keydown", (event) => {
    const page = Math.max(1, Math.floor(log.clientHeight / ROW_H) - 1);
    const moves: Record<string, number> = {
      ArrowDown: 1,
      ArrowUp: -1,
      PageDown: page,
      PageUp: -page,
      Home: -Infinity,
      End: Infinity,
    };
    const move = moves[event.key];
    if (move === undefined) {
      return;
    }
    event.preventDefault();
    step(move, filtered);
  });
  // The rail runs left (oldest) to right (newest); the log is newest-first.
  rail.element.addEventListener("keydown", (event) => {
    if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
      event.preventDefault();
      step(event.key === "ArrowLeft" ? 1 : -1, filtered);
    }
  });
  filterInput.addEventListener("input", () => {
    filterText = filterInput.value.trim();
    rebuildFiltered();
    log.scrollTop = 0;
    queueRender();
    announce(`${String(filtered.length)} events match`);
  });
  pauseButton.addEventListener("click", () => {
    paused = !paused;
    pauseButton.setAttribute("aria-pressed", String(paused));
    announce(paused ? "auto-scroll paused" : "auto-scroll on");
    if (!paused) {
      log.scrollTop = 0;
    }
  });

  // ---- render ------------------------------------------------------------------
  let lanesFor: object | null = null;
  let lanes: readonly string[] = NO_LANES;

  let deltaKey = "";
  function renderDelta(state: AppState): void {
    const seq = state.selection.eventSeq;
    const event = seq === null ? undefined : sourceEvents.find((item) => item.seq === seq);
    const key = `${String(seq)}:${event === undefined ? "missing" : "found"}`;
    if (key === deltaKey) {
      return;
    }
    deltaKey = key;
    delta.replaceChildren();
    if (event === undefined) {
      delta.append(
        el("span", {
          class: "muted",
          text: seq === null ? "Select an event to see its delta." : `Event seq ${String(seq)} is not in the ring.`,
        }),
      );
      return;
    }
    const line = el("div", { class: "gnmi-delta-line mono" });
    if (event.previous !== null && event.previous !== undefined) {
      line.append(el("span", { class: "gnmi-prev", text: formatValue(event.previous) }), el("span", { class: "muted", text: "→" }));
    }
    line.append(
      el("span", { class: "gnmi-val", text: event.op === "delete" ? "deleted" : formatValue(event.value) }),
      el("span", { class: "muted", text: "·" }),
      el("span", {
        class: "gnmi-delta-meta trunc",
        text: `seq ${String(event.seq)} · ${event.op} · ${event.mode} / ${event.reason} · ${formatTimestamp(event.ts_ns)}`,
      }),
    );
    delta.append(el("div", { class: "gnmi-delta-path mono trunc", text: event.path, title: event.path }), line);
  }

  function render(state: AppState): void {
    ensureIndex(state);
    const draft = state.telemetryDraft;
    renderPaths(draft.paths);
    if (document.activeElement !== heartbeatInput) {
      heartbeatInput.value = draft.heartbeatMs === null ? "" : formatInterval(draft.heartbeatMs);
    }
    suppressCheck.checked = draft.suppressRedundant;
    updatesOnlyCheck.checked = draft.updatesOnly;

    const telemetry = state.telemetry;
    session = telemetry.status === "ready" ? telemetry.data : null;
    live = telemetry.status === "loading" || (session !== null && session.streamStatus !== "closed");
    runButton.textContent = live ? "Stop" : "Start";
    runButton.className = live ? "btn btn-outline" : "btn btn-primary";
    runButton.disabled = !live && draft.paths.length === 0;
    runError.hidden = telemetry.status !== "error";
    let tone: "ok" | "error" | "warn" | "idle" = "idle";
    let text = "Idle";
    if (telemetry.status === "loading") {
      tone = "warn";
      text = "Subscribing…";
    } else if (telemetry.status === "error") {
      tone = "error";
      text = `Failed · ${telemetry.error.code}`;
      runError.textContent = telemetry.error.message;
    } else if (session !== null) {
      const seq = session.events[session.events.length - 1]?.seq ?? session.subscription.first_seq;
      const status = session.streamStatus;
      tone = status === "open" ? "ok" : status === "closed" ? "error" : "warn";
      text =
        status === "closed"
          ? `Closed · ${session.close?.code ?? "stream ended"}`
          : `${status.charAt(0).toUpperCase()}${status.slice(1)} · seq ${String(seq)}`;
    }
    runStatus.replaceChildren(statusDot(tone), el("span", { text }));

    const health = state.health.status === "ready" ? state.health.data : null;
    const clockNs = session?.clockNs ?? health?.clock.now_ns ?? 0;
    const manual = session?.manual ?? health?.clock.manual ?? false;
    clockTime.textContent = formatTimestamp(clockNs);
    clockMeta.textContent = `· tick ${String(session?.clockTick ?? health?.clock.tick ?? 0)} · ${manual ? "manual" : "auto"}`;
    for (const button of [plus1, plus10, plus60, autoButton]) {
      button.disabled = !manual;
      button.title = manual ? "" : "restart the server with --clock-manual to advance the clock";
    }
    if (!manual) {
      stopAuto();
    }

    const close = session?.close ?? null;
    closeNotice.hidden = close === null;
    if (close !== null) {
      closeNotice.replaceChildren(statusDot("error"), el("span", { text: `Stream closed · ${close.code} · ${close.message}` }));
    }

    const events = session?.events ?? NO_EVENTS;
    if (events !== sourceEvents) {
      sourceEvents = events;
      rebuildFiltered();
    }
    const dropped = session !== null && session.dropped > 0 ? ` · ${formatCount(session.dropped)} dropped` : "";
    logCount.textContent = `Events · ${formatCount(sourceEvents.length)} / ${formatCount(EVENT_RING)} ring${dropped}`;
    const nextSelected = state.selection.eventSeq;
    const selectionChanged = nextSelected !== selectedSeq;
    selectedSeq = nextSelected;
    if (selectionChanged && selectedSeq !== null) {
      ensureVisible(selectedSeq);
    }
    queueRender();
    renderDelta(state);

    const laneSource: object = session?.subscription ?? draft.paths;
    if (laneSource !== lanesFor) {
      lanesFor = laneSource;
      lanes = session !== null ? session.subscription.paths.map((item) => item.path) : draft.paths.map((item) => item.path);
    }
    const latest = sourceEvents[sourceEvents.length - 1]?.ts_ns ?? 0;
    rail.update(
      lanes,
      sourceEvents,
      Math.max(clockNs, latest),
      selectedSeq,
      session === null ? "No subscription · add a path and Start" : sourceEvents.length === 0 ? "Waiting for events · advance the clock" : "",
    );

    // With nothing chosen yet, follow the newest change (or the newest event).
    if (selectedSeq === null && sourceEvents.length > 0) {
      let pick: StreamEvent | undefined;
      for (let i = sourceEvents.length - 1; i >= 0 && pick === undefined; i -= 1) {
        const event = sourceEvents[i];
        if (event !== undefined && event.op !== "sync") {
          pick = event;
        }
      }
      pick ??= sourceEvents[sourceEvents.length - 1];
      if (pick !== undefined) {
        actions.selectEvent(pick.seq);
      }
    }
  }

  store.subscribe((state) => {
    if (active) {
      render(state);
    }
  });

  return {
    id: "gnmi",
    element: root,
    activate() {
      active = true;
      const state = store.getState();
      const firstPath = state.telemetryDraft.paths[0]?.path ?? "";
      if (getCombo.input.value.length === 0) {
        getCombo.input.value = firstPath;
      }
      if (setCombo.input.value.length === 0) {
        setCombo.input.value = firstPath;
      }
      render(state);
      rail.refresh();
    },
    deactivate() {
      active = false;
      stopAuto();
    },
  };
}
