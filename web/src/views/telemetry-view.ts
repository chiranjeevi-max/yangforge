/**
 * Telemetry scene: a gNMI path with schema completion, ON_CHANGE versus SAMPLE,
 * the live stream rail, per-path value deltas, and the simulated clock. The
 * rail is screen-space at 60 s; event marks are drawn from the store ring and
 * the draw loop allocates nothing.
 */

import type { StreamEvent, SubscribePath } from "../api/types";
import { buildCompletionIndex, completePath, type CompletionIndex, type PathCandidate } from "../util/path-complete.ts";
import { createCanvasHost, type CanvasHost } from "../canvas/dpr.ts";
import { fitMiddleWith, monoFont, type MeasureFn } from "../canvas/text.ts";
import { plotTicks, type AxisTick } from "../canvas/ticks.ts";
import { badge } from "../ui/badge.ts";
import { button, segmented } from "../ui/button.ts";
import { createTable } from "../ui/table.ts";
import { icon } from "../ui/icon.ts";
import { el } from "../util/dom.ts";
import {
  formatClockTime,
  formatCount,
  formatInterval,
  formatTimestamp,
  formatValue,
  middleText,
  plural,
} from "../util/fmt";
import type { AppState, TelemetrySession } from "../store/store";
import {
  emptyPanel,
  inspectorSection,
  type View,
  type ViewContext,
} from "./shared";

const SAMPLE_PATH = "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu";
const ON_CHANGE_PATH =
  "sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/admin_status";
const FIXTURE_PATH = SAMPLE_PATH;
const WINDOW_NS = 60_000_000_000;
const GRID_LABELS: readonly string[] = ["-60s", "-50s", "-40s", "-30s", "-20s", "-10s", "now"];
const LANE_LABEL_WIDTH = 184;
const FONT_10 = monoFont(10);
const EMPTY_EVENTS: readonly StreamEvent[] = [];

function latestValues(events: readonly StreamEvent[], path: string): StreamEvent[] {
  const out: StreamEvent[] = [];
  for (let index = events.length - 1; index >= 0 && out.length < 2; index -= 1) {
    const event = events[index];
    if (event !== undefined && event.path === path) {
      out.push(event);
    }
  }
  return out;
}

function changedValue(event: StreamEvent): boolean {
  return event.previous !== null && event.previous !== event.value;
}

export function createTelemetryView(context: ViewContext): View {
  const { store, actions, revealInspector } = context;
  const root = el("section", { class: "view telemetry-view" });
  const inspector = el("div", { class: "inspector-scene" });

  // ---- header -----------------------------------------------------------
  const header = el("div", { class: "view-toolbar" });
  const titleGroup = el("div", { class: "view-title-group" });
  titleGroup.append(el("h1", { class: "view-title", text: "telemetry" }));
  const subtitle = el("span", { class: "view-sub", text: "gNMI over simulated SSE" });
  titleGroup.append(subtitle);
  header.append(titleGroup);
  const headerBadges = el("div", { class: "toolbar-controls" });
  const streamBadgeBox = el("span", { class: "stream-badge-box" });
  const historyBadgeBox = el("span", { class: "stream-badge-box" });
  headerBadges.append(streamBadgeBox, historyBadgeBox);
  header.append(headerBadges);

  // ---- path and controls ------------------------------------------------
  const runBar = el("div", { class: "telemetry-runbar" });
  const combo = el("div", { class: "combo" });
  const pathInput = el("input", {
    class: "input combo-input",
    id: "telemetry-path",
    ariaLabel: "gNMI path",
    value: store.getState().telemetryDraft.path,
    placeholder: FIXTURE_PATH,
    attrs: {
      type: "text",
      role: "combobox",
      spellcheck: "false",
      autocomplete: "off",
      "aria-autocomplete": "list",
      "aria-expanded": "false",
      "aria-controls": "telemetry-combo-list",
    },
  });
  const comboList = el("div", {
    class: "combo-list",
    id: "telemetry-combo-list",
    role: "listbox",
    hidden: true,
    ariaLabel: "gNMI path completions",
  });
  combo.append(pathInput, comboList);
  const modeControl = segmented(
    [
      { value: "SAMPLE", label: "SAMPLE" },
      { value: "ON_CHANGE", label: "ON_CHANGE" },
    ],
    store.getState().telemetryDraft.mode,
    (mode) => {
      const nextPath =
        mode === "ON_CHANGE" && pathInput.value.trim() === SAMPLE_PATH
          ? ON_CHANGE_PATH
          : pathInput.value.trim();
      actions.setTelemetryDraft({ mode, path: nextPath });
      modeSeg.setActive(mode);
      intervalSelect.disabled = mode !== "SAMPLE";
      if (nextPath !== pathInput.value.trim()) {
        pathInput.value = nextPath;
        actions.announceStatus(
          "ON_CHANGE reads a config leaf; path switched to admin_status",
        );
      } else {
        actions.announceStatus(`subscription mode ${mode}`);
      }
    },
  );
  const modeSeg = modeControl;
  const intervalSelect = el("select", { class: "select", ariaLabel: "sample interval" });
  for (const interval of [100, 250, 1_000, 5_000]) {
    const option = el("option", { text: formatInterval(interval) });
    option.value = String(interval);
    if (interval === store.getState().telemetryDraft.intervalMs) {
      option.selected = true;
    }
    intervalSelect.append(option);
  }
  intervalSelect.disabled = store.getState().telemetryDraft.mode !== "SAMPLE";
  const startButton = button("start stream", () => {
    const interval = Number.parseInt(intervalSelect.value, 10);
    actions.setTelemetryDraft({
      path: pathInput.value.trim(),
      intervalMs: Number.isFinite(interval) ? interval : 1_000,
    });
    closeCombo();
    actions.startTelemetry();
  }, { variant: "primary", iconName: "play" });
  const stopButton = button("stop", () => {
    stopClock();
    actions.stopTelemetry();
  }, { variant: "ghost", iconName: "pause" });
  const startControl = el("div", { class: "telemetry-start" });
  startControl.append(startButton, stopButton);
  const singlePathBadge = badge("single path", "neutral", "one path per subscription; the rail can draw several lanes");
  singlePathBadge.classList.add("single-path-badge");
  runBar.append(combo, singlePathBadge, modeControl.element, intervalSelect, startControl);
  const pathHint = el("div", {
    class: "path-hint",
    text: "single path per subscription; ON_CHANGE needs a config leaf such as admin_status; completion reads the compiled schema; enter accepts, tab accepts and edits",
  });
  intervalSelect.addEventListener("change", () => {
    const interval = Number.parseInt(intervalSelect.value, 10);
    if (Number.isFinite(interval)) {
      actions.setTelemetryDraft({ intervalMs: interval });
    }
  });

  // ---- clock ------------------------------------------------------------
  const clockBar = el("div", { class: "clock-bar" });
  const clockIcon = el("span", { class: "clock-icon", ariaHidden: true });
  clockIcon.append(icon("clock"));
  const clockTime = el("span", { class: "clock-time mono", text: "\u2014" });
  const clockTick = el("span", { class: "clock-tick mono", text: "tick \u2014" });
  const manualBadge = el("span", { class: "clock-manual" });
  const clockButtons = el("div", { class: "clock-buttons" });
  const plus1 = button("+1s", () => {
    actions.advanceClock(1_000);
  }, { variant: "ghost", className: "btn-small" });
  const plus10 = button("+10s", () => {
    actions.advanceClock(10_000);
  }, { variant: "ghost", className: "btn-small" });
  const plus60 = button("+1m", () => {
    actions.advanceClock(60_000);
  }, { variant: "ghost", className: "btn-small" });
  const runClockButton = button("run clock", () => {
    if (clockRunning) {
      stopClock();
    } else {
      startClock();
    }
  }, { variant: "ghost", className: "btn-small", iconName: "play", ariaPressed: false });
  clockButtons.append(plus1, plus10, plus60, runClockButton);
  clockBar.append(clockIcon, clockTime, clockTick, manualBadge, el("span", { class: "clock-spacer" }), clockButtons);

  // ---- stream -----------------------------------------------------------
  const streamWrap = el("div", { class: "stream-wrap" });
  const streamHead = el("div", { class: "stream-head" });
  const streamTitle = el("span", { class: "rail-label", text: "stream rail" });
  const streamMeta = el("span", { class: "stream-meta mono", text: "no subscription" });
  streamHead.append(streamTitle, streamMeta);
  const host: CanvasHost = createCanvasHost({
    className: "stream-canvas",
    label: "telemetry stream rail",
    keys: "the rail is decorative; values are listed in the event table",
  });
  streamWrap.append(streamHead, host.root);

  const eventHead = el("div", { class: "event-head" });
  eventHead.append(el("span", { class: "rail-label", text: "events" }));
  const eventMeta = el("span", { class: "stream-meta mono", text: "0" });
  eventHead.append(eventMeta);
  const eventTable = createTable({
    label: "telemetry events",
    empty: "waiting for the first sync event",
    className: "event-table-scroll",
    columns: [
      { label: "seq", width: "58px", align: "right" },
      { label: "time", width: "104px" },
      { label: "op", width: "56px" },
      { label: "path", width: "34%", sticky: true },
      { label: "value", width: "18%" },
      { label: "previous", width: "18%" },
      { label: "reason", width: "72px" },
    ],
  });
  const closeNotice = el("div", { class: "notice notice-critical", hidden: true });
  const streamBody = el("div", { class: "stream-body" });
  streamBody.append(streamWrap, closeNotice, eventHead, eventTable.element);
  root.append(header, runBar, pathHint, clockBar, streamBody);

  // ---- completion -------------------------------------------------------
  let completion: CompletionIndex | null = null;
  let candidates: PathCandidate[] = [];
  let highlight = 0;
  let comboOpen = false;
  let completionSignature = "";
  let clockRunning = false;
  let clockTimer: number | null = null;
  let active = false;
  let session: TelemetrySession | null = null;
  let laneLabels: string[] = [];
  let lanePaths: string[] = [];
  let laneIndex: ReadonlyMap<string, number> = new Map();
  let laneLabelWidth = LANE_LABEL_WIDTH;
  let axisTicks: AxisTick[] = [];
  let axisKey = "";
  let railFooter = "";
  let lastSessionKey = "";
  let lastSubscriptionId = "";
  let lastEventLength = -1;
  let lastSelectedEvent: number | null | undefined;
  let userSelected = false;

  const measure: MeasureFn = (text, font) => {
    host.ctx.font = font;
    return host.ctx.measureText(text).width;
  };

  function ensureIndex(state: AppState): void {
    if (state.tree.status !== "ready") {
      return;
    }
    const signature = `${String(state.tree.data.schemaId)}:${String(state.tree.data.nodes.size)}`;
    if (signature !== completionSignature) {
      completionSignature = signature;
      completion = buildCompletionIndex(state.tree.data.nodes.values());
      const fixture = state.tree.data.nodes.get(
        "/port:sonic-port/PORT/PORT_LIST/mtu",
      );
      if (fixture !== undefined) {
        pathHint.title = fixture.gnmi_path;
      }
    }
  }

  function renderCombo(): void {
    comboList.replaceChildren();
    comboOpen = candidates.length > 0;
    pathInput.setAttribute("aria-expanded", String(comboOpen));
    comboList.hidden = !comboOpen;
    if (!comboOpen) {
      pathInput.removeAttribute("aria-activedescendant");
      return;
    }
    highlight = Math.min(highlight, candidates.length - 1);
    for (let index = 0; index < candidates.length; index += 1) {
      const candidate = candidates[index];
      if (candidate === undefined) {
        continue;
      }
      const option = el("div", {
        class: "combo-option",
        id: `telemetry-opt-${String(index)}`,
        role: "option",
        ariaSelected: index === highlight,
        dataset: { index: String(index) },
      });
      const label = el("span", { class: "combo-label mono", text: candidate.label });
      const detail = el("span", { class: "combo-detail", text: candidate.detail });
      const mark = el("span", {
        class: candidate.config ? "combo-mark is-config" : "combo-mark is-state",
        text: candidate.config ? "cfg" : "state",
      });
      option.append(label, detail, mark);
      option.addEventListener("mousedown", (event) => {
        event.preventDefault();
        accept(index);
      });
      comboList.append(option);
    }
    pathInput.setAttribute("aria-activedescendant", `telemetry-opt-${String(highlight)}`);
  }

  function closeCombo(): void {
    comboOpen = false;
    candidates = [];
    comboList.hidden = true;
    pathInput.setAttribute("aria-expanded", "false");
    pathInput.removeAttribute("aria-activedescendant");
  }

  function accept(index: number): void {
    const candidate = candidates[index];
    if (candidate === undefined) {
      return;
    }
    pathInput.value = candidate.path;
    actions.setTelemetryDraft({ path: candidate.path });
    actions.announceStatus(`path ${candidate.path}`);
    closeCombo();
    pathInput.focus();
  }

  function switchDraft(path: string, mode: "SAMPLE" | "ON_CHANGE"): void {
    pathInput.value = path;
    modeSeg.setActive(mode);
    intervalSelect.disabled = mode !== "SAMPLE";
    actions.setTelemetryDraft({ path, mode, intervalMs: 1_000 });
  }

  function updateCompletion(): void {
    if (completion === null) {
      closeCombo();
      return;
    }
    candidates = completePath(completion, pathInput.value, 12);
    highlight = 0;
    renderCombo();
  }

  pathInput.addEventListener("input", () => {
    updateCompletion();
  });
  pathInput.addEventListener("focus", () => {
    updateCompletion();
  });
  pathInput.addEventListener("blur", () => {
    window.setTimeout(() => {
      closeCombo();
    }, 120);
  });
  pathInput.addEventListener("keydown", (event) => {
    if (event.key === "ArrowDown") {
      if (!comboOpen) {
        updateCompletion();
      }
      event.preventDefault();
      highlight = Math.min(candidates.length - 1, highlight + 1);
      renderCombo();
      return;
    }
    if (event.key === "ArrowUp") {
      event.preventDefault();
      highlight = Math.max(0, highlight - 1);
      renderCombo();
      return;
    }
    if (event.key === "Enter") {
      if (comboOpen) {
        event.preventDefault();
        accept(highlight);
      }
      return;
    }
    if (event.key === "Tab") {
      if (comboOpen) {
        event.preventDefault();
        accept(highlight);
      }
      return;
    }
    if (event.key === "Escape") {
      event.preventDefault();
      closeCombo();
    }
  });

  document.addEventListener("pointerdown", (event) => {
    if (!combo.contains(event.target as Node)) {
      closeCombo();
    }
  });

  // ---- clock controls ---------------------------------------------------
  function startClock(): void {
    if (clockRunning) {
      return;
    }
    clockRunning = true;
    runClockButton.setAttribute("aria-pressed", "true");
    runClockButton.textContent = "clock running";
    runClockButton.prepend(icon("pause"));
    actions.advanceClock(1_000);
    clockTimer = window.setInterval(() => {
      actions.advanceClock(1_000);
    }, 1_000);
    actions.announceStatus("simulated clock running at 1 s per tick");
  }

  function stopClock(): void {
    if (!clockRunning) {
      return;
    }
    clockRunning = false;
    if (clockTimer !== null) {
      window.clearInterval(clockTimer);
      clockTimer = null;
    }
    runClockButton.setAttribute("aria-pressed", "false");
    runClockButton.replaceChildren(icon("play"), document.createTextNode("run clock"));
    actions.announceStatus("simulated clock paused");
  }

  // ---- rail painter -----------------------------------------------------
  host.onDraw((frame) => {
    if (!active) {
      return;
    }
    const ctx = frame.ctx;
    const width = frame.width;
    const height = frame.height;
    // The lane column shrinks with the rail so the plot keeps a usable width;
    // labels are re-fitted only when that width actually changes.
    const nextLabelWidth = Math.min(
      LANE_LABEL_WIDTH,
      Math.max(96, Math.round(width * 0.36)),
    );
    if (nextLabelWidth !== laneLabelWidth) {
      laneLabelWidth = nextLabelWidth;
      laneLabels = lanePaths.map((path) =>
        fitMiddleWith(measure, path, laneLabelWidth - 24, FONT_10),
      );
    }
    const nowNs = session?.clockNs ?? 0;
    const events = session?.events ?? EMPTY_EVENTS;
    const laneCount = Math.max(1, lanePaths.length);
    const laneTop = 22;
    const laneArea = Math.max(24, height - laneTop - 18);
    const laneH = Math.max(8, Math.min(30, laneArea / laneCount));
    const railLeft = laneLabelWidth;
    const railRight = width - 20;
    const railWidth = Math.max(80, railRight - railLeft);
    const windowStart = nowNs - WINDOW_NS;

    const ticksKey = `${String(railLeft)}:${String(railRight)}`;
    if (ticksKey !== axisKey) {
      axisKey = ticksKey;
      ctx.font = FONT_10;
      axisTicks = plotTicks(
        GRID_LABELS,
        railLeft,
        railRight,
        (label) => ctx.measureText(label).width,
      );
      host.root.dataset["axis"] = axisTicks.map((tick) => tick.label).join(" ");
    }

    ctx.strokeStyle = "#1e242a";
    ctx.lineWidth = 1;
    ctx.beginPath();
    for (let index = 0; index < GRID_LABELS.length; index += 1) {
      const x = Math.round(railLeft + (railWidth * index) / (GRID_LABELS.length - 1)) + 0.5;
      ctx.moveTo(x, laneTop - 8.5);
      ctx.lineTo(x, height - 16.5);
    }
    ctx.stroke();
    ctx.font = FONT_10;
    ctx.textBaseline = "middle";
    ctx.fillStyle = "#7a868d";
    for (const tick of axisTicks) {
      ctx.textAlign = tick.align;
      ctx.fillText(tick.label, tick.x, laneTop - 15);
    }

    for (let lane = 0; lane < lanePaths.length; lane += 1) {
      const y = laneTop + lane * laneH + laneH / 2;
      ctx.strokeStyle = "#181d22";
      ctx.beginPath();
      ctx.moveTo(railLeft, Math.round(y) + 0.5);
      ctx.lineTo(railRight, Math.round(y) + 0.5);
      ctx.stroke();
      const label = laneLabels[lane] ?? "";
      ctx.font = FONT_10;
      ctx.textAlign = "left";
      ctx.fillStyle = "#98a2a8";
      ctx.fillText(label, 12, y + 0.5, laneLabelWidth - 20);
    }

    const selectedSeq = store.getState().selection.eventSeq;
    for (let index = 0; index < events.length; index += 1) {
      const event = events[index];
      if (event === undefined) {
        continue;
      }
      if (event.ts_ns < windowStart || event.ts_ns > nowNs + 1_000_000_000) {
        continue;
      }
      const lane = laneIndex.get(event.path);
      if (lane === undefined) {
        continue;
      }
      const x = railLeft + ((event.ts_ns - windowStart) / WINDOW_NS) * railWidth;
      const y = laneTop + lane * laneH + laneH / 2;
      const changed = changedValue(event);
      if (selectedSeq === event.seq) {
        ctx.strokeStyle = "#d2794a";
        ctx.lineWidth = 1;
        ctx.strokeRect(Math.round(x) - 4.5, Math.round(y) - 7.5, 9, 15);
      }
      if (event.op === "sync") {
        ctx.strokeStyle = "#7f8b92";
        ctx.lineWidth = 1;
        ctx.strokeRect(Math.round(x) - 2.5, Math.round(y) - 2.5, 5, 5);
      } else if (event.op === "delete") {
        ctx.fillStyle = "#e4573d";
        ctx.fillRect(Math.round(x) - 1, Math.round(y) - 5, 2, 10);
      } else {
        ctx.fillStyle = changed ? "#d2794a" : "#7f8b92";
        ctx.fillRect(Math.round(x) - 1, Math.round(y) - 5, 2, 10);
      }
    }

    ctx.strokeStyle = "#d2794a";
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.moveTo(railRight + 0.5, laneTop - 8);
    ctx.lineTo(railRight + 0.5, height - 16);
    ctx.stroke();
    ctx.fillStyle = "#7a868d";
    ctx.font = FONT_10;
    ctx.textAlign = "left";
    ctx.textBaseline = "middle";
    if (session === null) {
      ctx.fillStyle = "#7a868d";
      ctx.textAlign = "left";
      const lineHeight = 14;
      const instructionTop = laneTop + 16;
      ctx.fillText("no subscription", railLeft, instructionTop);
      ctx.fillText("choose a path and start", railLeft, instructionTop + lineHeight);
    } else {
      ctx.fillText(railFooter, railLeft, height - 8);
    }
  });

  // ---- rendering --------------------------------------------------------
  function updateClockBar(state: AppState): void {
    const live = state.telemetry.status === "ready" ? state.telemetry.data : null;
    const health = state.health.status === "ready" ? state.health.data : null;
    const nowNs = live?.clockNs ?? health?.clock.now_ns ?? 0;
    const manual = live?.manual ?? health?.clock.manual ?? false;
    clockTime.textContent = formatTimestamp(nowNs);
    clockTick.textContent = `tick ${String(live?.clockTick ?? health?.clock.tick ?? 0)}`;
    manualBadge.replaceChildren();
    manualBadge.append(badge(manual ? "manual clock" : "auto clock", manual ? "accent" : "neutral"));
    plus1.disabled = !manual;
    plus10.disabled = !manual;
    plus60.disabled = !manual;
    runClockButton.disabled = !manual;
    if (!manual) {
      clockTime.title = "restart the server with --clock-manual to advance the clock";
    }
  }

  function updateHeader(state: AppState): void {
    streamBadgeBox.replaceChildren();
    historyBadgeBox.replaceChildren();
    if (state.telemetry.status !== "ready") {
      if (state.telemetry.status === "loading") {
        streamBadgeBox.append(badge("subscribing", "info"));
      } else if (state.telemetry.status === "error") {
        streamBadgeBox.append(badge("subscribe failed", "critical"));
      } else {
        streamBadgeBox.append(badge("idle", "neutral"));
      }
      eventMeta.textContent = "0";
      return;
    }
    const data = state.telemetry.data;
    const status = data.streamStatus;
    const tone =
      status === "open" ? "ok" : status === "closed" ? "critical" : status === "reconnecting" ? "major" : "info";
    streamBadgeBox.append(badge(status, tone));
    streamBadgeBox.append(badge(data.subscription.subscription, "neutral"));
    if (data.dropped > 0) {
      streamBadgeBox.append(badge(`${formatCount(data.dropped)} dropped`, "critical"));
    }
    historyBadgeBox.append(
      badge(`history from seq ${String(data.subscription.history_start_seq)}`, "info"),
    );
    historyBadgeBox.append(
      badge(`${formatCount(data.events.length)} events`, "neutral"),
    );
    eventMeta.textContent = `${formatCount(data.events.length)} \u00b7 ${plural(data.subscription.paths.length, "lane", "lanes")}`;
    streamMeta.textContent = `${data.subscription.subscription} \u00b7 ${data.subscription.encoding} \u00b7 seq ${String(data.events[data.events.length - 1]?.seq ?? data.subscription.first_seq)}`;
    const sessionKey = `${data.subscription.subscription}:${String(data.subscription.paths.length)}`;
    if (sessionKey !== lastSessionKey) {
      lastSessionKey = sessionKey;
      lanePaths = data.subscription.paths.map((item: SubscribePath) => item.path);
      laneLabels = lanePaths.map((path) => fitMiddleWith(measure, path, laneLabelWidth - 24, FONT_10));
      const index = new Map<string, number>();
      for (let lane = 0; lane < lanePaths.length; lane += 1) {
        const lanePath = lanePaths[lane];
        if (lanePath !== undefined) {
          index.set(lanePath, lane);
        }
      }
      laneIndex = index;
    }
    railFooter = data.events.length === 0
      ? "no events yet \u00b7 advance the simulated clock"
      : `${formatCount(data.events.length)} events in the ring \u00b7 ${formatClockTime(data.clockNs)}`;
    closeNotice.hidden = data.close === null;
    if (data.close !== null) {
      closeNotice.replaceChildren();
      closeNotice.append(badge(data.close.code, "critical"));
      closeNotice.append(el("span", { text: data.close.message }));
    }
    startButton.disabled = status === "connecting" || status === "open";
    stopButton.disabled = status === "closed" && data.close !== null;
    subtitle.textContent = `${plural(data.subscription.paths.length, "path", "paths")} \u00b7 ${data.subscription.encoding} \u00b7 ${data.subscription.subscription}`;
  }

  function renderEvents(state: AppState): void {
    if (state.telemetry.status !== "ready") {
      eventTable.setEmpty(
        state.telemetry.status === "loading"
          ? "creating the subscription\u2026"
          : "no subscription yet",
      );
      lastEventLength = -1;
      lastSelectedEvent = undefined;
      return;
    }
    const data = state.telemetry.data;
    const selectedEvent = state.selection.eventSeq;
    if (data.events.length === lastEventLength && selectedEvent === lastSelectedEvent) {
      return;
    }
    lastEventLength = data.events.length;
    lastSelectedEvent = selectedEvent;
    const rows: HTMLElement[] = [];
    const selected = state.selection.eventSeq;
    const start = Math.max(0, data.events.length - 160);
    for (let index = data.events.length - 1; index >= start; index -= 1) {
      const event = data.events[index];
      if (event === undefined) {
        continue;
      }
      rows.push(eventRow(event, event.seq === selected));
    }
    eventTable.setRows(rows);
    if (rows.length === 0) {
      eventTable.setEmpty("waiting for the first sync event \u00b7 advance the simulated clock");
    }
  }

  function eventRow(event: StreamEvent, selected: boolean): HTMLElement {
    const changed = changedValue(event);
    const row = el("tr", {
      class: `event-row${changed ? " has-change" : ""}`,
      tabIndex: 0,
      ariaSelected: selected,
      dataset: { seq: String(event.seq) },
    });
    const seq = el("td", { class: "mono event-seq", text: String(event.seq) });
    const time = el("td", { class: "mono", text: formatClockTime(event.ts_ns) });
    const op = el("td");
    op.append(badge(event.op, event.op === "delete" ? "critical" : event.op === "sync" ? "info" : "neutral"));
    const path = el("td", { class: "mono path-cell", title: event.path });
    path.append(el("span", { class: "cell-clip", text: middleText(event.path, 52) }));
    const value = el("td", { class: "mono value-cell" });
    value.append(el("span", { class: changed ? "delta-value is-changed" : "delta-value", text: formatValue(event.value) }));
    const previous = el("td", { class: "mono value-cell" });
    if (event.previous === null) {
      previous.append(el("span", { class: "muted", text: "\u2014" }));
    } else {
      previous.append(el("span", { class: "delta-prev", text: formatValue(event.previous) }));
    }
    const reason = el("td", { class: "muted reason-cell", text: event.reason });
    row.append(seq, time, op, path, value, previous, reason);
    row.addEventListener("click", () => {
      const hadFocus = document.activeElement === row;
      userSelected = true;
      actions.selectEvent(event.seq);
      if (hadFocus) {
        const next = eventTable.tbody.querySelector<HTMLElement>(`[data-seq="${String(event.seq)}"]`);
        next?.focus();
      }
      revealInspector();
    });
    row.addEventListener("keydown", (eventKey) => {
      if (eventKey.key === "Enter" || eventKey.key === " ") {
        eventKey.preventDefault();
        row.click();
      }
    });
    return row;
  }

  function renderInspector(state: AppState): void {
    if (state.telemetry.status === "loading") {
      inspector.replaceChildren(
        el("div", { class: "inspector-head" }, [
          el("span", { class: "rail-label", text: "event" }),
          badge("loading", "info"),
        ]),
        skel(6),
      );
      return;
    }
    if (state.telemetry.status === "error") {
      const className =
        typeof state.telemetry.error.details["class"] === "string"
          ? state.telemetry.error.details["class"]
          : "";
      const recovery: HTMLElement[] = [];
      if (className === "on_change_unsupported") {
        recovery.push(
          button("use admin_status", () => {
            switchDraft(ON_CHANGE_PATH, "ON_CHANGE");
            actions.startTelemetry();
          }, { variant: "primary" }),
          button("switch to SAMPLE", () => {
            switchDraft(SAMPLE_PATH, "SAMPLE");
            actions.startTelemetry();
          }),
        );
      } else {
        recovery.push(
          button("use the telemetry fixture", () => {
            switchDraft(FIXTURE_PATH, "SAMPLE");
            actions.startTelemetry();
          }, { variant: "primary" }),
          button("retry", () => {
            actions.startTelemetry();
          }),
        );
      }
      inspector.replaceChildren(
        emptyPanel(
          "subscription failed",
          className === "on_change_unsupported"
            ? "a simulated counter changes only when sampled. admin_status is a config leaf and accepts ON_CHANGE."
            : `${state.telemetry.error.code}: ${state.telemetry.error.message}`,
          recovery,
        ),
      );
      return;
    }
    if (state.telemetry.status !== "ready") {
      inspector.replaceChildren(
        emptyPanel(
          "no subscription",
          `choose ${FIXTURE_PATH}, SAMPLE, 1s and start. advance the simulated clock to produce events.`,
          [
            button("start the fixture stream", () => {
              pathInput.value = FIXTURE_PATH;
              actions.setTelemetryDraft({ path: FIXTURE_PATH, mode: "SAMPLE", intervalMs: 1_000 });
              actions.startTelemetry();
            }, { variant: "primary" }),
          ],
        ),
      );
      return;
    }
    const data = state.telemetry.data;
    const event = state.selection.eventSeq === null
      ? null
      : data.events.find((item) => item.seq === state.selection.eventSeq) ?? null;
    if (event !== null) {
      const head = el("div", { class: "inspector-head" });
      head.append(el("span", { class: "rail-label", text: "event" }));
      head.append(badge(event.op, event.op === "delete" ? "critical" : "accent"));
      head.append(el("span", { class: "inspector-id mono", text: `seq ${String(event.seq)}` }));
      const body = el("div", { class: "inspector-scroll" });
      const pathBox = el("div", { class: "inspector-path" });
      pathBox.append(el("div", { class: "mono inspector-path-text", text: event.path, title: event.path }));
      body.append(pathBox);
      body.append(
        inspectorSection("event", [
          ["seq", String(event.seq)],
          ["mode", event.mode],
          ["reason", event.reason],
          ["time", formatTimestamp(event.ts_ns)],
          ["subscription", event.subscription],
        ]),
      );
      const delta = el("div", { class: "telemetry-delta" });
      const before = el("div", { class: "telemetry-delta-cell before" });
      before.append(el("div", { class: "compare-label", text: "previous" }));
      before.append(el("pre", { class: "compare-value mono", text: event.previous === null ? "\u2205" : formatValue(event.previous) }));
      const arrow = el("div", { class: "telemetry-delta-arrow" });
      arrow.append(icon("arrow-right"));
      const after = el("div", { class: "telemetry-delta-cell after" });
      after.append(el("div", { class: "compare-label", text: "value" }));
      after.append(el("pre", { class: "compare-value mono", text: formatValue(event.value) }));
      delta.append(before, arrow, after);
      body.append(delta);
      const lanes = el("section", { class: "inspector-section" });
      lanes.append(el("div", { class: "inspector-label", text: "latest by path" }));
      for (const item of data.subscription.paths) {
        const recent = latestValues(data.events, item.path);
        const current = recent[0];
        const previous = recent[1];
        const line = el("div", { class: "lane-value" });
        line.append(el("div", { class: "lane-value-path mono", text: middleText(item.path, 34), title: item.path }));
        const values = el("div", { class: "lane-value-values mono" });
        if (previous !== undefined) {
          values.append(el("span", { class: "delta-prev", text: formatValue(previous.value) }));
        }
        values.append(el("span", { class: "lane-arrow", text: "\u2192" }));
        values.append(
          el("span", {
            class: current === undefined ? "muted" : "delta-value is-changed",
            text: current === undefined ? "\u2014" : formatValue(current.value),
          }),
        );
        line.append(values);
        lanes.append(line);
      }
      body.append(lanes);
      inspector.replaceChildren(head, body);
      return;
    }
    const head = el("div", { class: "inspector-head" });
    head.append(el("span", { class: "rail-label", text: "stream" }));
    head.append(badge(data.streamStatus, data.streamStatus === "open" ? "ok" : "info"));
    const body = el("div", { class: "inspector-scroll" });
    body.append(
      inspectorSection("subscription", [
        ["id", data.subscription.subscription],
        ["schema", String(data.subscription.schema_id)],
        ["encoding", data.subscription.encoding],
        ["history from", `seq ${String(data.subscription.history_start_seq)}`],
        ["first seq", String(data.subscription.first_seq)],
        ["manual clock", data.manual ? "true" : "false"],
      ]),
    );
    if (data.close !== null) {
      body.append(
        inspectorSection("closed", [
          ["code", data.close.code],
          ["message", data.close.message],
          ["detail", formatValue(data.close.detail)],
        ]),
      );
    }
    const lanes = el("section", { class: "inspector-section" });
    lanes.append(el("div", { class: "inspector-label", text: "lanes" }));
    for (const item of data.subscription.paths) {
      const recent = latestValues(data.events, item.path);
      const current = recent[0];
      const previous = recent[1];
      const line = el("div", { class: "lane-value" });
      line.append(el("div", { class: "lane-value-path mono", text: middleText(item.path, 34), title: item.path }));
      const values = el("div", { class: "lane-value-values mono" });
      if (previous !== undefined) {
        values.append(el("span", { class: "delta-prev", text: formatValue(previous.value) }));
        values.append(el("span", { class: "lane-arrow", text: "\u2192" }));
      }
      values.append(
        el("span", {
          class: current === undefined ? "muted" : "delta-value is-changed",
          text: current === undefined ? "\u2014" : formatValue(current.value),
        }),
      );
      line.append(values);
      lanes.append(line);
    }
    body.append(lanes);
    inspector.replaceChildren(head, body);
  }

  function skel(count: number): HTMLElement {
    const box = el("div", { class: "skeleton-stack", ariaHidden: true });
    for (let index = 0; index < count; index += 1) {
      box.append(el("div", { class: "skeleton-row" }));
    }
    return box;
  }

  function renderAll(state: AppState): void {
    ensureIndex(state);
    const nextSession = state.telemetry.status === "ready" ? state.telemetry.data : null;
    if (nextSession !== session) {
      session = nextSession;
      if (session !== null && session.subscription.subscription !== lastSubscriptionId) {
        lastSubscriptionId = session.subscription.subscription;
        userSelected = false;
        pathInput.value = session.subscription.paths[0]?.path ?? pathInput.value;
      }
      host.requestDraw();
    } else if (nextSession !== null) {
      host.requestDraw();
    }
    updateHeader(state);
    updateClockBar(state);
    renderEvents(state);
    renderInspector(state);
    if (state.telemetry.status === "ready") {
      const status = state.telemetry.data.streamStatus;
      startButton.disabled = status === "connecting" || status === "open";
      stopButton.disabled = false;
    } else {
      startButton.disabled = state.telemetry.status === "loading";
      stopButton.disabled = true;
    }
  }

  store.subscribe((state) => {
    if (!active) {
      return;
    }
    renderAll(state);
    if (
      state.telemetry.status === "ready" &&
      !userSelected &&
      state.telemetry.data.events.length > 0
    ) {
      const firstChanged = [...state.telemetry.data.events]
        .reverse()
        .find((event) => event.op !== "sync");
      const event = firstChanged ?? state.telemetry.data.events[0];
      if (event !== undefined && event.seq !== state.selection.eventSeq) {
        actions.selectEvent(event.seq);
      }
    }
  });

  host.onResize(() => {
    host.requestDraw();
  });

  return {
    id: "telemetry",
    element: root,
    inspector,
    activate() {
      active = true;
      const state = store.getState();
      if (
        state.telemetryDraft.mode === "ON_CHANGE" &&
        state.telemetryDraft.path === SAMPLE_PATH
      ) {
        switchDraft(ON_CHANGE_PATH, "ON_CHANGE");
      } else {
        pathInput.value = state.telemetryDraft.path;
      }
      intervalSelect.value = String(state.telemetryDraft.intervalMs);
      modeSeg.setActive(state.telemetryDraft.mode);
      intervalSelect.disabled = state.telemetryDraft.mode !== "SAMPLE";
      ensureIndex(state);
      renderAll(state);
      host.refresh();
    },
    deactivate() {
      active = false;
      stopClock();
      host.requestDraw();
    },
  };
}
