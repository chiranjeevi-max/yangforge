/**
 * The instrument shell: 40 px top bar, 240 px view rail, flexible main,
 * 320 px inspector, 26 px status bar. At ≤1024 the inspector is a right
 * drawer; at ≤720 the view rail is a left drawer. Both are modal, make the
 * rest of the chrome inert, close on Escape, and return focus to the toggle.
 */

import type { ApiClient } from "../api/client";
import type { AppActions } from "./actions";
import { openPalette } from "./palette.ts";
import { startRouter, type Route, type Router, VIEWS } from "./router.ts";
import { openShortcuts } from "./shortcuts.ts";
import type { AppState, Store } from "../store/store";
import type { Foley } from "../audio/foley";
import { announce, mountLiveRegion } from "../ui/live-region.ts";
import type { ToastHost } from "../ui/toast";
import { icon } from "../ui/icon.ts";
import { iconButton } from "../ui/button.ts";
import { attachTooltip } from "../ui/tooltip.ts";
import { el, focusWithoutScroll, isTextEntry, onMedia } from "../util/dom.ts";
import {
  formatCount,
  formatDpr,
  formatTimestamp,
  middlePathText,
  shortId,
} from "../util/fmt";
import { STORAGE_KEYS, writeMuted, writeStored } from "../util/storage.ts";
import { createSchemaView } from "../views/schema-view.ts";
import { createValidateView } from "../views/validate-view.ts";
import { createDiffView } from "../views/diff-view.ts";
import { createTelemetryView } from "../views/telemetry-view.ts";
import { createModulesView } from "../views/modules-view.ts";
import type { View, ViewContext } from "../views/shared";

export interface ShellDeps {
  store: Store;
  api: ApiClient;
  actions: AppActions;
  foley: Foley;
  toast: ToastHost;
  initialRoute: Route;
}

export interface Shell {
  element: HTMLElement;
  router: Router;
}

function viewLoading(state: AppState): boolean {
  if (state.schema.status === "loading" || state.tree.status === "loading") {
    return true;
  }
  if (state.health.status === "loading") {
    return true;
  }
  return false;
}

export function createShell(deps: ShellDeps): Shell {
  const { store, actions, foley } = deps;
  const app = el("div", { class: "app" });

  // ---- top bar ----------------------------------------------------------
  const topbar = el("header", { class: "topbar" });
  const brand = el("a", {
    class: "brand",
    attrs: { href: "#/schema", "aria-label": "yangforge schema" },
  });
  brand.append(el("span", { class: "brand-mark", ariaHidden: true }));
  brand.append(el("span", { class: "brand-word", text: "yangforge" }));

  const schemaButton = el("button", {
    class: "schema-id",
    type: "button",
  });
  const schemaPrefix = el("span", { class: "schema-prefix", text: "schema" });
  const schemaHex = el("span", { class: "schema-hex mono", text: "\u2014" });
  // The accessible name starts with the visible text, then names the action.
  schemaButton.append(
    el("span", { class: "sr-only", text: "copy digest " }),
    schemaPrefix,
    schemaHex,
  );

  const modeChip = el("span", {
    class: "mode-chip mono",
    text: "sim",
    title: "gNMI-shaped JSON over Server-Sent Events; no gRPC, no network",
  });
  const busyChip = el("span", { class: "chip", text: "loading", hidden: true });
  const spacer = el("div", { class: "topbar-spacer" });

  const leftToggle = iconButton("menu", "toggle views", () => {
    setPanel("left", !leftOpen);
  }, { className: "rail-toggle rail-toggle-left" });
  leftToggle.setAttribute("aria-controls", "rail-left");
  leftToggle.setAttribute("aria-expanded", "false");

  const rightToggle = iconButton("panel-right", "toggle inspector", () => {
    setPanel("right", !rightOpen);
  }, { className: "rail-toggle rail-toggle-right" });
  rightToggle.setAttribute("aria-controls", "rail-right");
  rightToggle.setAttribute("aria-expanded", "false");

  const paletteButton = el("button", {
    class: "btn palette-button",
    type: "button",
    ariaLabel: "open command palette \u2318K",
    ariaKeyshortcuts: "Meta+K Control+K",
  });
  paletteButton.append(icon("search"));
  paletteButton.append(el("span", { class: "kbd", text: "\u2318K" }));

  const muteButton = iconButton("speaker", "mute interface audio", () => {
    actions.toggleMute();
  }, { className: "mute-button" });

  topbar.append(
    brand,
    schemaButton,
    modeChip,
    busyChip,
    spacer,
    leftToggle,
    rightToggle,
    paletteButton,
    muteButton,
  );

  // ---- left rail --------------------------------------------------------
  const rail = el("aside", {
    class: "rail",
    id: "rail-left",
    attrs: { "aria-label": "views and schema summary" },
  });
  const navSection = el("div", { class: "rail-section" });
  navSection.append(el("div", { class: "rail-label", text: "views" }));
  const nav = el("nav", { class: "view-nav", attrs: { "aria-label": "views" } });
  const navLinks = new Map<string, HTMLAnchorElement>();
  for (const view of VIEWS) {
    const link = el("a", {
      class: "view-link",
      attrs: { href: `#/${view.id}`, "data-view": view.id },
    });
    link.append(el("span", { class: "view-index mono", text: view.index }));
    link.append(el("span", { class: "view-label", text: view.label }));
    link.append(el("span", { class: "view-hint", text: view.hint }));
    link.addEventListener("click", () => {
      foley.click();
    });
    nav.append(link);
    navLinks.set(view.id, link);
  }
  navSection.append(nav);

  const schemaSection = el("div", { class: "rail-section" });
  schemaSection.append(el("div", { class: "rail-label", text: "compiled" }));
  const railStats = el("div", { class: "rail-stats" });
  schemaSection.append(railStats);

  const clockSection = el("div", { class: "rail-section" });
  clockSection.append(el("div", { class: "rail-label", text: "simulated clock" }));
  const railClock = el("div", { class: "rail-clock mono", text: "\u2014" });
  const railClockMeta = el("div", { class: "rail-clock-meta", text: "manual" });
  clockSection.append(railClock, railClockMeta);

  const transportSection = el("div", { class: "rail-section rail-section-foot" });
  transportSection.append(el("div", { class: "rail-label", text: "transport" }));
  const transportLine = el("div", { class: "rail-transport mono", text: "sse-sim \u00b7 127.0.0.1:4400" });
  const transportLine2 = el("div", { class: "rail-transport", text: "fixtures on disk \u00b7 no switch contacted" });
  transportSection.append(transportLine, transportLine2);

  const railFoot = el("div", { class: "rail-foot" });
  railFoot.append(el("span", { class: "rail-foot-version mono", text: "web 0.1.0" }));
  const railClose = iconButton("close", "close views", () => {
    setPanel("left", false);
  }, { className: "rail-close" });
  rail.append(railClose, navSection, schemaSection, clockSection, transportSection, railFoot);

  // ---- main -------------------------------------------------------------
  const main = el("main", { class: "main", id: "main", tabIndex: -1 });

  // ---- inspector --------------------------------------------------------
  const inspector = el("div", {
    class: "inspector",
    id: "rail-right",
    role: "complementary",
    attrs: { "aria-label": "inspector" },
  });
  const inspectorSheetHead = el("div", { class: "inspector-sheet-head" });
  inspectorSheetHead.append(el("span", { class: "inspector-sheet-title", text: "details" }));
  inspectorSheetHead.append(el("span", { class: "inspector-sheet-hint", text: "esc closes" }));
  const inspectorClose = iconButton("close", "close inspector", () => {
    setPanel("right", false);
  }, { className: "inspector-shell-close" });
  inspectorSheetHead.append(inspectorClose);
  const inspectorMount = el("div", { class: "inspector-mount" });
  inspector.append(inspectorSheetHead, inspectorMount);

  const body = el("div", { class: "body" });
  body.append(rail, main, inspector);

  // ---- status bar -------------------------------------------------------
  const statusbar = el("footer", { class: "statusbar" });
  const statusIdGroup = el("div", { class: "status-group status-group-id" });
  const statusDot = el("span", { class: "state-dot", ariaHidden: true });
  const statusId = el("span", { class: "mono status-id", text: "no schema" });
  statusIdGroup.append(statusDot, statusId);
  const statusCounts = el("div", { class: "status-group status-optional" });
  statusCounts.append(el("span", { class: "status-label", text: "counts" }));
  const statusCountValue = el("span", { class: "status-value mono", text: "\u2014" });
  statusCounts.append(statusCountValue);
  const statusKeysGroup = el("div", { class: "status-group" });
  statusKeysGroup.append(el("span", { class: "status-label", text: "keys" }));
  const statusKeys = el("span", { class: "status-value mono", text: "\u2014" });
  statusKeysGroup.append(statusKeys);
  const statusLast = el("div", { class: "status-group status-group-last status-optional" });
  statusLast.append(el("span", { class: "status-label", text: "last" }));
  const statusLastValue = el("span", { class: "status-value", text: "boot" });
  statusLast.append(statusLastValue);
  const statusSpacer = el("div", { class: "topbar-spacer" });
  const statusDprGroup = el("div", { class: "status-group status-optional" });
  statusDprGroup.append(el("span", { class: "status-label", text: "dpr" }));
  const statusDpr = el("span", { class: "status-value mono", text: formatDpr(window.devicePixelRatio) });
  statusDprGroup.append(statusDpr);
  const statusTransport = el("div", { class: "status-group status-optional" });
  statusTransport.append(el("span", { class: "status-label", text: "transport" }));
  statusTransport.append(el("span", { class: "status-value mono", text: "sse-sim" }));
  statusbar.append(
    statusIdGroup,
    statusKeysGroup,
    statusCounts,
    statusLast,
    statusSpacer,
    statusDprGroup,
    statusTransport,
  );

  const scrim = el("div", { class: "scrim", ariaHidden: true, hidden: true });
  app.append(topbar, body, statusbar, scrim, deps.toast.element);
  mountLiveRegion(app);

  const skip = document.getElementById("skip-to-content");
  if (skip !== null) {
    skip.addEventListener("click", () => {
      main.focus({ preventScroll: true });
    });
  }

  // ---- panels -----------------------------------------------------------
  let leftOpen = false;
  let rightOpen = false;
  let leftOpener: HTMLElement | null = null;
  let rightOpener: HTMLElement | null = null;
  let lastInput: "keyboard" | "pointer" = "pointer";
  document.addEventListener("keydown", () => {
    lastInput = "keyboard";
  }, true);
  document.addEventListener("pointerdown", () => {
    lastInput = "pointer";
  }, true);

  const tabletMedia = window.matchMedia("(max-width: 1024px)");
  const mobileMedia = window.matchMedia("(max-width: 720px)");
  const FOCUSABLE =
    "button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex='-1'])";

  const trapTab = (container: HTMLElement, event: KeyboardEvent): void => {
    if (event.key !== "Tab") {
      return;
    }
    const items = [...container.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(
      (element) => element.getClientRects().length > 0,
    );
    const first = items[0];
    const last = items[items.length - 1];
    if (first === undefined || last === undefined) {
      event.preventDefault();
      return;
    }
    if (event.shiftKey && document.activeElement === first) {
      event.preventDefault();
      focusWithoutScroll(last);
    } else if (!event.shiftKey && document.activeElement === last) {
      event.preventDefault();
      focusWithoutScroll(first);
    }
  };

  /*
   * Closed rails are translated off-screen, not removed from the document, so
   * inert keeps their links out of the tab order and the accessibility tree.
   * While a drawer or the sheet is open it is the only interactive surface.
   */
  const syncInert = (): void => {
    const modal = leftOpen || rightOpen;
    topbar.toggleAttribute("inert", modal);
    main.toggleAttribute("inert", modal);
    statusbar.toggleAttribute("inert", modal);
    deps.toast.element.toggleAttribute("inert", modal);
    if (skip !== null) {
      skip.toggleAttribute("inert", modal);
    }
    if (modal) {
      rail.toggleAttribute("inert", !leftOpen);
      inspector.toggleAttribute("inert", !rightOpen);
    } else {
      rail.toggleAttribute("inert", mobileMedia.matches);
      inspector.toggleAttribute("inert", tabletMedia.matches);
    }
  };

  const syncPanels = (): void => {
    rail.classList.toggle("open", leftOpen);
    inspector.classList.toggle("open", rightOpen);
    leftToggle.setAttribute("aria-expanded", String(leftOpen));
    rightToggle.setAttribute("aria-expanded", String(rightOpen));
    scrim.hidden = !(leftOpen || rightOpen);
    if (leftOpen) {
      rail.setAttribute("role", "dialog");
      rail.setAttribute("aria-modal", "true");
    } else {
      rail.setAttribute("role", "complementary");
      rail.removeAttribute("aria-modal");
    }
    if (rightOpen) {
      inspector.setAttribute("role", "dialog");
      inspector.setAttribute("aria-modal", "true");
      inspector.setAttribute("aria-label", "details");
    } else {
      inspector.setAttribute("role", "complementary");
      inspector.removeAttribute("aria-modal");
      inspector.setAttribute("aria-label", "inspector");
    }
    syncInert();
  };

  const openerNow = (): HTMLElement | null => {
    const active = document.activeElement;
    if (!(active instanceof HTMLElement) || active === document.body) {
      return null;
    }
    if (rail.contains(active) || inspector.contains(active)) {
      return null;
    }
    return active;
  };

  function setPanel(which: "left" | "right", open: boolean): void {
    if (!open) {
      closePanels();
      return;
    }
    if (which === "left" && !mobileMedia.matches) {
      return;
    }
    if (which === "right" && !tabletMedia.matches) {
      return;
    }
    const opener = openerNow();
    if (which === "left") {
      leftOpener = opener;
      rightOpener = null;
      leftOpen = true;
      rightOpen = false;
    } else {
      rightOpener = opener;
      leftOpener = null;
      rightOpen = true;
      leftOpen = false;
    }
    syncPanels();
    focusWithoutScroll(which === "left" ? railClose : inspectorClose);
  }

  const closePanels = (): void => {
    if (!leftOpen && !rightOpen) {
      return;
    }
    const which = leftOpen ? "left" : "right";
    const opener = which === "left" ? leftOpener : rightOpener;
    leftOpen = false;
    rightOpen = false;
    leftOpener = null;
    rightOpener = null;
    syncPanels();
    const fallback = which === "left" ? leftToggle : rightToggle;
    const restore =
      opener !== null && opener.isConnected && opener.closest("[inert]") === null
        ? opener
        : fallback;
    focusWithoutScroll(restore);
  };

  rail.addEventListener("keydown", (event) => {
    if (leftOpen) {
      trapTab(rail, event);
    }
  });
  inspector.addEventListener("keydown", (event) => {
    if (rightOpen) {
      trapTab(inspector, event);
    }
  });

  scrim.addEventListener("click", closePanels);
  onMedia(tabletMedia, () => {
    if (!tabletMedia.matches) {
      rightOpen = false;
      rightOpener = null;
    }
    syncPanels();
  });
  onMedia(mobileMedia, () => {
    if (!mobileMedia.matches) {
      leftOpen = false;
      leftOpener = null;
    }
    syncPanels();
  });
  syncPanels();

  // ---- views ------------------------------------------------------------
  const context: ViewContext = {
    store,
    api: deps.api,
    actions,
    foley,
    revealInspector() {
      if (!tabletMedia.matches) {
        return;
      }
      setPanel("right", true);
    },
  };
  const viewList: View[] = [
    createSchemaView(context),
    createValidateView(context),
    createDiffView(context),
    createTelemetryView(context),
    createModulesView(context),
  ];
  const views = new Map<string, View>();
  for (const view of viewList) {
    views.set(view.id, view);
    view.element.hidden = true;
    main.append(view.element);
  }
  let activeView: View | null = null;
  let routerSettled = false;

  const switchView = (route: Route): void => {
    const next = views.get(route.view);
    if (next === undefined) {
      return;
    }
    if (activeView === next) {
      actions.openRoute(route);
      return;
    }
    activeView?.deactivate();
    for (const view of viewList) {
      view.element.hidden = view !== next;
    }
    inspectorMount.replaceChildren(next.inspector);
    next.activate();
    activeView = next;
    for (const [id, link] of navLinks) {
      const current = id === route.view;
      link.classList.toggle("is-active", current);
      if (current) {
        link.setAttribute("aria-current", "page");
      } else {
        link.removeAttribute("aria-current");
      }
    }
    closePanels();
    app.dataset["activeView"] = route.view;
    writeStored(STORAGE_KEYS.view, route.view);
    actions.openRoute(route);
    if (!routerSettled) {
      return;
    }
    // A route change is a context change: move focus to the new heading and
    // say which view opened. A pointer-driven change suppresses the ring.
    const heading = next.element.querySelector<HTMLElement>(".view-title");
    if (heading !== null) {
      heading.tabIndex = -1;
      if (lastInput === "pointer") {
        heading.setAttribute("data-programmatic-focus", "");
      } else {
        heading.removeAttribute("data-programmatic-focus");
      }
      focusWithoutScroll(heading);
    }
    const meta = VIEWS.find((view) => view.id === route.view);
    announce(`${meta?.label ?? route.view} view`);
  };

  // ---- status and chrome ------------------------------------------------
  function renderChrome(state: AppState): void {
    const schema = state.schema.status === "ready" ? state.schema.data : null;
    const health = state.health.status === "ready" ? state.health.data : null;
    const digest = schema?.digest ?? health?.schema_digest ?? "";
    schemaHex.textContent = digest.length > 0 ? shortId(digest) : "\u2014";
    schemaButton.title = digest.length > 0 ? `${digest} \u00b7 click to copy` : "no schema digest";
    busyChip.hidden = !viewLoading(state);
    const loading = state.telemetry.status === "loading" || state.validate.status === "loading" || state.diff.status === "loading";
    if (loading && busyChip.hidden) {
      busyChip.hidden = false;
    }
    muteButton.replaceChildren(icon(state.muted ? "speaker-muted" : "speaker"));
    muteButton.setAttribute("aria-pressed", String(state.muted));
    muteButton.setAttribute(
      "aria-label",
      state.muted ? "turn interface audio on" : "mute interface audio",
    );
    muteButton.title = state.muted ? "audio muted \u00b7 m" : "mute interface audio \u00b7 m";

    railStats.replaceChildren();
    if (schema !== null) {
      const pairs: Array<[string, string]> = [
        ["modules", formatCount(schema.module_count)],
        ["nodes", formatCount(schema.node_count)],
        ["types", formatCount(schema.type_count)],
        ["keys", formatCount(schema.key_count)],
      ];
      for (const [label, value] of pairs) {
        const row = el("div", { class: "rail-stat" });
        row.append(el("span", { class: "rail-stat-label", text: label }));
        row.append(el("span", { class: "rail-stat-value mono", text: value }));
        railStats.append(row);
      }
      const status = state.tree.status === "ready"
        ? `tree ${formatCount(state.tree.data.nodes.size)}`
        : state.tree.status;
      const treeRow = el("div", { class: "rail-stat" });
      treeRow.append(el("span", { class: "rail-stat-label", text: "tree" }));
      treeRow.append(el("span", { class: `rail-stat-value mono tree-${state.tree.status}`, text: status }));
      railStats.append(treeRow);
    } else {
      railStats.append(el("div", { class: "rail-stat muted", text: state.schema.status }));
    }

    const live = state.telemetry.status === "ready" ? state.telemetry.data : null;
    const nowNs = live?.clockNs ?? health?.clock.now_ns;
    railClock.textContent = nowNs === undefined ? "\u2014" : formatTimestamp(nowNs);
    const manual = live?.manual ?? health?.clock.manual ?? false;
    railClockMeta.textContent = manual ? "manual \u00b7 POST /api/gnmi/clock" : "tick 10 ms";

    statusId.textContent = digest.length > 0 ? shortId(digest) : schema === null ? "no schema" : `S-${String(schema.schema_id)}`;
    statusDot.className = schema === null
      ? "state-dot is-idle"
      : state.tree.status === "error" || state.schema.status === "error"
        ? "state-dot is-critical"
        : "state-dot";
    statusCountValue.textContent = schema === null
      ? "\u2014"
      : `${String(schema.module_count)}m ${formatCount(schema.node_count)}n ${formatCount(schema.type_count)}t`;
    statusKeys.textContent = schema === null ? "\u2014" : formatCount(schema.key_count);
    statusLastValue.textContent = middlePathText(state.lastAction, 64);
    statusLastValue.title = state.lastAction;
    statusDpr.textContent = formatDpr(window.devicePixelRatio);
  }

  schemaButton.addEventListener("click", () => {
    const state = store.getState();
    const digest = state.schema.status === "ready"
      ? state.schema.data.digest
      : state.health.status === "ready"
        ? state.health.data.schema_digest
        : "";
    if (digest.length === 0) {
      return;
    }
    void navigator.clipboard.writeText(digest).then(() => {
      announce("schema digest copied");
      deps.toast.show("schema digest copied", "ok");
    }).catch(() => {
      announce("clipboard refused", true);
    });
  });

  paletteButton.addEventListener("click", () => {
    openPalette({
      store,
      actions,
      foley,
      navigate(route) {
        router.navigate(route);
      },
    });
  });

  attachTooltip(muteButton, "mute interface audio \u00b7 m");
  attachTooltip(paletteButton, "command palette \u00b7 \u2318K");

  // ---- keyboard ---------------------------------------------------------
  let pendingG = false;
  let pendingTimer: number | null = null;

  const clearChord = (): void => {
    pendingG = false;
    if (pendingTimer !== null) {
      window.clearTimeout(pendingTimer);
      pendingTimer = null;
    }
  };

  const openShortcutSheet = (): void => {
    openShortcuts();
  };
  document.addEventListener("yangforge:shortcuts", openShortcutSheet);

  document.addEventListener("keydown", (event) => {
    if (document.querySelector("dialog[open]") !== null) {
      return;
    }
    const target = event.target;
    const command = event.metaKey || event.ctrlKey;
    if (command && event.key.toLowerCase() === "k") {
      event.preventDefault();
      openPalette({
        store,
        actions,
        foley,
        navigate(route) {
          router.navigate(route);
        },
      });
      return;
    }
    if (event.key === "Escape") {
      if (leftOpen || rightOpen) {
        event.preventDefault();
        closePanels();
      }
      return;
    }
    if (isTextEntry(target) || command || event.altKey) {
      clearChord();
      return;
    }
    if (event.key === "?") {
      event.preventDefault();
      clearChord();
      openShortcuts();
      return;
    }
    if (event.key === "m") {
      event.preventDefault();
      clearChord();
      actions.toggleMute();
      return;
    }
    if (event.key === "g") {
      event.preventDefault();
      pendingG = true;
      if (pendingTimer !== null) {
        window.clearTimeout(pendingTimer);
      }
      pendingTimer = window.setTimeout(() => {
        pendingG = false;
        pendingTimer = null;
      }, 900);
      return;
    }
    if (pendingG) {
      const meta = VIEWS.find((view) => view.key === event.key);
      if (meta !== undefined) {
        event.preventDefault();
        clearChord();
        router.navigate({ view: meta.id, target: null });
        return;
      }
      clearChord();
    }
  });

  // ---- store subscription ----------------------------------------------
  store.subscribe((state) => {
    renderChrome(state);
  });

  // ---- router -----------------------------------------------------------
  const router: Router = startRouter(deps.initialRoute, (route) => {
    switchView(route);
  });
  routerSettled = true;
  router.replace(deps.initialRoute);

  // Initial chrome paint and mute persistence.
  renderChrome(store.getState());
  let persistedMuted = store.getState().muted;
  store.subscribe((state) => {
    if (state.muted !== persistedMuted) {
      persistedMuted = state.muted;
      writeMuted(state.muted);
    }
  });

  return { element: app, router };
}
