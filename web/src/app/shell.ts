/**
 * The workbench shell: a 44px top bar (mark, four workspace tabs, the
 * Modules trigger, ⌘K, theme), one workspace at a time, and a 24px status
 * bar. The Modules & Features sheet is a right-anchored modal drawer opened by
 * the trigger, `g m`, or `#/modules`; while it is open the rest of the chrome
 * is inert, Escape closes it, and focus returns to whatever opened it.
 */

import type { ApiClient } from "../api/client";
import type { WorkspaceId } from "../api/types";
import type { AppActions } from "./actions";
import { openPalette } from "./palette.ts";
import { isWorkspace, startRouter, type Route, type Router, VIEWS } from "./router.ts";
import { openShortcuts } from "./shortcuts.ts";
import { currentTheme, onThemeChange, toggleTheme } from "./theme.ts";
import { pendingFeatureCount, type AppState, type Store } from "../store/store";
import type { Foley } from "../audio/foley";
import { announce, mountLiveRegion } from "../ui/live-region.ts";
import type { ToastHost } from "../ui/toast";
import { icon } from "../ui/icon.ts";
import { el, focusWithoutScroll, isTextEntry } from "../util/dom.ts";
import { formatCount, formatTimestamp, plural, shortId } from "../util/fmt.ts";
import { STORAGE_KEYS, writeMuted, writeStored } from "../util/storage.ts";
import { createValidateView } from "../views/validate-view.ts";
import { createSchemaView } from "../views/schema-view.ts";
import { createDiffView } from "../views/diff-view.ts";
import { createGnmiView } from "../views/gnmi-view.ts";
import { createModulesSheet } from "../views/modules-sheet.ts";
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

const FOCUSABLE =
  "button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex='-1'])";

export function createShell(deps: ShellDeps): Shell {
  const { store, actions, foley } = deps;
  const app = el("div", { class: "app" });

  // ---- top bar ----------------------------------------------------------
  const topbar = el("header", { class: "topbar" });
  const left = el("div", { class: "topbar-left" });
  const brand = el("a", {
    class: "brand",
    attrs: { href: "#/validate", "aria-label": "yangforge, go to Validate" },
  });
  brand.append(
    el("span", { class: "brand-mark", ariaHidden: true }),
    el("span", { class: "brand-word", text: "yangforge" }),
  );
  const tabs = el("nav", { class: "tabs", attrs: { "aria-label": "Workspaces" } });
  const tabLinks = new Map<WorkspaceId, HTMLAnchorElement>();
  for (const view of VIEWS) {
    const link = el("a", {
      class: "tab",
      text: view.label,
      attrs: { href: `#/${view.id}`, "data-view": view.id, "aria-keyshortcuts": `g ${view.key}` },
    });
    link.addEventListener("click", () => {
      foley.click();
    });
    tabs.append(link);
    tabLinks.set(view.id, link);
  }
  left.append(brand, tabs);

  const right = el("div", { class: "topbar-right" });
  const modulesTrigger = el("button", {
    class: "btn modules-trigger",
    type: "button",
    ariaExpanded: false,
    attrs: { "aria-controls": "modules-sheet", "aria-keyshortcuts": "g m" },
  });
  const modulesText = el("span", { class: "modules-trigger-text", text: "sonic \u00b7 \u2014 modules" });
  // The accessible name is the visible text plus sr-only context, so it
  // always contains what a speech-input user reads on the button.
  const modulesShort = el("span", { class: "sr-only", text: ", Modules & Features" });
  const modulesPending = el("span", { class: "sr-only" });
  const modulesDot = el("span", { class: "dot dot-warn", ariaHidden: true, hidden: true });
  modulesTrigger.append(icon("list"), modulesText, modulesShort, modulesPending, modulesDot);

  const paletteButton = el("button", {
    class: "btn palette-button",
    type: "button",
    text: "\u2318K",
    ariaKeyshortcuts: "Meta+K Control+K",
  });
  paletteButton.append(el("span", { class: "sr-only", text: " Open command palette" }));
  const themeButton = el("button", {
    class: "btn btn-icon theme-toggle",
    type: "button",
  });
  right.append(modulesTrigger, paletteButton, themeButton);
  topbar.append(left, right);

  // ---- main -------------------------------------------------------------
  const main = el("main", { class: "main", id: "main", tabIndex: -1 });

  // ---- status bar -------------------------------------------------------
  const statusbar = el("footer", { class: "statusbar" });
  const statusLeft = el("div", { class: "status-left" });
  const healthDot = el("span", { class: "dot dot-idle", ariaHidden: true });
  const schemaText = el("span", { class: "trunc", text: "schema \u2014 \u00b7 local sim" });
  const streamButton = el("button", {
    class: "btn status-link status-stream",
    type: "button",
    hidden: true,
  });
  statusLeft.append(healthDot, schemaText, streamButton);
  const statusRight = el("div", { class: "status-right" });
  const clockButton = el("button", {
    class: "btn status-link status-hide-narrow",
    type: "button",
    text: "\u2014",
    title: "simulated clock \u00b7 open gNMI",
  });
  const shortcutsButton = el("button", {
    class: "btn status-link",
    type: "button",
    text: "? Shortcuts",
    ariaKeyshortcuts: "?",
  });
  statusRight.append(clockButton, el("span", { class: "status-hide-narrow", ariaHidden: true, text: "\u00b7" }), shortcutsButton);
  statusbar.append(statusLeft, statusRight);

  // ---- views --------------------------------------------------------------
  let router: Router | null = null;
  const navigate = (route: Route): void => {
    router?.navigate(route);
  };
  const context: ViewContext = { store, api: deps.api, actions, foley, navigate };
  const viewList: View[] = [
    createValidateView(context),
    createSchemaView(context),
    createDiffView(context),
    createGnmiView(context),
  ];
  const views = new Map<WorkspaceId, View>();
  for (const view of viewList) {
    views.set(view.id, view);
    view.element.hidden = true;
    main.append(view.element);
  }

  // ---- Modules sheet -----------------------------------------------------
  const scrim = el("div", { class: "scrim", ariaHidden: true, hidden: true });
  const sheet = el("section", {
    class: "sheet",
    id: "modules-sheet",
    role: "dialog",
    ariaModal: true,
    hidden: true,
    attrs: { "aria-labelledby": "modules-sheet-title" },
  });
  const modules = createModulesSheet(context, () => {
    closeSheet();
  });
  sheet.append(modules.element);

  app.append(topbar, main, statusbar, scrim, sheet, deps.toast.element);
  mountLiveRegion(app);

  const skip = document.getElementById("skip-to-content");
  skip?.addEventListener("click", () => {
    main.focus({ preventScroll: true });
  });

  let sheetOpener: HTMLElement | null = null;
  let lastInput: "keyboard" | "pointer" = "pointer";
  document.addEventListener("keydown", () => {
    lastInput = "keyboard";
  }, true);
  document.addEventListener("pointerdown", () => {
    lastInput = "pointer";
  }, true);

  const syncSheet = (open: boolean): void => {
    if (sheet.hidden === !open) {
      return;
    }
    sheet.hidden = !open;
    scrim.hidden = !open;
    modulesTrigger.setAttribute("aria-expanded", String(open));
    for (const region of [topbar, main, statusbar, deps.toast.element]) {
      region.toggleAttribute("inert", open);
    }
    skip?.toggleAttribute("inert", open);
    if (open) {
      const active = document.activeElement;
      sheetOpener = active instanceof HTMLElement && active !== document.body ? active : modulesTrigger;
      modules.activate();
      if (app.isConnected) {
        focusWithoutScroll(modules.initialFocus());
      } else {
        // A boot at #/modules opens the sheet before main.ts mounts the shell.
        queueMicrotask(() => {
          if (!sheet.hidden) {
            focusWithoutScroll(modules.initialFocus());
          }
        });
      }
      announce("Modules & Features sheet open");
    } else {
      modules.deactivate();
      const restore = sheetOpener !== null && sheetOpener.isConnected ? sheetOpener : modulesTrigger;
      sheetOpener = null;
      focusWithoutScroll(restore);
    }
  };

  function closeSheet(): void {
    if (!store.getState().modulesOpen) {
      return;
    }
    actions.setModulesOpen(false);
    // Leave #/modules for the workspace underneath without a history entry.
    if (router?.current().view === "modules") {
      router.replace({ view: store.getState().view, target: null });
    }
  }

  sheet.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && !event.defaultPrevented) {
      event.preventDefault();
      closeSheet();
      return;
    }
    if (event.key !== "Tab") {
      return;
    }
    const items = [...sheet.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(
      (item) => item.getClientRects().length > 0,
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
  });
  scrim.addEventListener("click", closeSheet);
  modulesTrigger.addEventListener("click", () => {
    navigate({ view: "modules", target: null });
  });

  // ---- routing -------------------------------------------------------------
  let activeView: View | null = null;
  let settled = false;

  const showWorkspace = (id: WorkspaceId, focus: boolean): void => {
    const next = views.get(id);
    if (next === undefined || next === activeView) {
      return;
    }
    activeView?.deactivate();
    for (const view of viewList) {
      view.element.hidden = view !== next;
    }
    next.activate();
    activeView = next;
    for (const [viewId, link] of tabLinks) {
      if (viewId === id) {
        link.setAttribute("aria-current", "page");
      } else {
        link.removeAttribute("aria-current");
      }
    }
    app.dataset["activeView"] = id;
    writeStored(STORAGE_KEYS.view, id);
    if (!focus) {
      return;
    }
    // A route change is a context change: focus the new heading, announce it.
    const heading = next.element.querySelector<HTMLElement>(".view-title");
    if (heading !== null) {
      heading.tabIndex = -1;
      heading.toggleAttribute("data-programmatic-focus", lastInput === "pointer");
      focusWithoutScroll(heading);
    }
    const meta = VIEWS.find((view) => view.id === id);
    announce(`${meta?.label ?? id} workspace`);
  };

  const onRoute = (route: Route): void => {
    if (route.view === "modules") {
      showWorkspace(store.getState().view, false);
      actions.openRoute(route);
      return;
    }
    if (store.getState().modulesOpen) {
      actions.setModulesOpen(false);
    }
    actions.openRoute(route);
    if (isWorkspace(route.view)) {
      showWorkspace(route.view, settled);
    }
  };

  // ---- chrome rendering ------------------------------------------------------
  const renderTheme = (): void => {
    const dark = currentTheme() === "dark";
    themeButton.replaceChildren(icon(dark ? "sun" : "moon", 16));
    const label = dark ? "Switch to light theme" : "Switch to dark theme";
    themeButton.setAttribute("aria-label", label);
    themeButton.title = label;
  };
  themeButton.addEventListener("click", () => {
    const theme = toggleTheme();
    announce(`${theme} theme`);
  });
  onThemeChange(renderTheme);
  renderTheme();

  const renderChrome = (state: AppState): void => {
    const schema = state.schema.status === "ready" ? state.schema.data : null;
    const health = state.health.status === "ready" ? state.health.data : null;
    const pending = pendingFeatureCount(state);
    const moduleCount = schema?.module_count;
    modulesText.textContent =
      moduleCount === undefined ? "sonic \u00b7 \u2014 modules" : `sonic \u00b7 ${plural(moduleCount, "module", "modules")}`;
    modulesDot.hidden = pending === 0;
    modulesPending.textContent = pending > 0 ? `, ${plural(pending, "unsaved feature edit", "unsaved feature edits")}` : "";
    syncSheet(state.modulesOpen);

    const digest = schema?.digest ?? health?.schema_digest ?? "";
    const failed = state.health.status === "error" || state.schema.status === "error" || state.tree.status === "error";
    healthDot.className = `dot ${failed ? "dot-error" : health !== null ? "dot-ok" : "dot-idle"}`;
    schemaText.textContent = `schema ${digest.length > 0 ? shortId(digest) : "\u2014"} \u00b7 local sim`;
    schemaText.title = digest.length > 0 ? `${digest} \u00b7 ${formatCount(schema?.node_count ?? 0)} nodes` : "no schema yet";

    const session = state.telemetry.status === "ready" ? state.telemetry.data : null;
    const streaming = session !== null && session.streamStatus !== "closed";
    streamButton.hidden = !streaming;
    if (session !== null && streaming) {
      const paths = session.subscription.paths.length;
      const label = session.streamStatus === "open" ? "SSE open" : `SSE ${session.streamStatus}`;
      streamButton.replaceChildren(
        el("span", { class: `dot ${session.streamStatus === "open" ? "dot-ok" : "dot-warn"}`, ariaHidden: true }),
        el("span", { text: `${label} \u00b7 ${plural(paths, "path", "paths")}` }),
      );
      streamButton.setAttribute("aria-label", `${label}, ${plural(paths, "path", "paths")}; open gNMI`);
    }
    const nowNs = session?.clockNs ?? health?.clock.now_ns;
    clockButton.textContent = nowNs === undefined ? "\u2014" : formatTimestamp(nowNs);
    clockButton.setAttribute("aria-label", `simulated clock ${clockButton.textContent}; open gNMI`);
  };

  streamButton.addEventListener("click", () => {
    navigate({ view: "gnmi", target: null });
  });
  clockButton.addEventListener("click", () => {
    navigate({ view: "gnmi", target: null });
  });
  shortcutsButton.addEventListener("click", () => {
    openShortcuts();
  });

  const showPalette = (): void => {
    openPalette({ store, actions, foley, navigate });
  };
  paletteButton.addEventListener("click", showPalette);
  document.addEventListener("yangforge:shortcuts", () => {
    openShortcuts();
  });

  // ---- keyboard --------------------------------------------------------------
  let pendingG = false;
  let pendingTimer: number | null = null;
  const clearChord = (): void => {
    pendingG = false;
    if (pendingTimer !== null) {
      window.clearTimeout(pendingTimer);
      pendingTimer = null;
    }
  };

  document.addEventListener("keydown", (event) => {
    if (document.querySelector("dialog[open]") !== null) {
      return;
    }
    const command = event.metaKey || event.ctrlKey;
    if (command && event.key.toLowerCase() === "k") {
      event.preventDefault();
      clearChord();
      showPalette();
      return;
    }
    if (event.key === "Escape" && store.getState().modulesOpen) {
      event.preventDefault();
      closeSheet();
      return;
    }
    if (isTextEntry(event.target) || command || event.altKey) {
      clearChord();
      return;
    }
    if (event.key === "?") {
      event.preventDefault();
      clearChord();
      openShortcuts();
      return;
    }
    if (event.key === "g" && !pendingG) {
      event.preventDefault();
      pendingG = true;
      pendingTimer = window.setTimeout(clearChord, 900);
      return;
    }
    if (!pendingG) {
      return;
    }
    clearChord();
    if (event.key === "m") {
      event.preventDefault();
      navigate({ view: "modules", target: null });
      return;
    }
    const meta = VIEWS.find((view) => view.key === event.key);
    if (meta !== undefined) {
      event.preventDefault();
      navigate({ view: meta.id, target: null });
    }
  });

  // ---- store -----------------------------------------------------------------
  store.subscribe(renderChrome);
  let persistedMuted = store.getState().muted;
  store.subscribe((state) => {
    if (state.muted !== persistedMuted) {
      persistedMuted = state.muted;
      writeMuted(state.muted);
    }
  });

  router = startRouter(deps.initialRoute, onRoute);
  settled = true;
  renderChrome(store.getState());

  return { element: app, router };
}
