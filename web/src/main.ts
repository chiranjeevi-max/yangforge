/** Boot, first paint, and the last-resort error boundary. */

import "./styles/tokens.css";
import "./styles/base.css";
import "./styles/chrome.css";
import "./styles/validate.css";
import "./styles/schema.css";
import "./styles/diff.css";
import "./styles/gnmi.css";
import "./styles/modules.css";

import type { SubscribeMode, WorkspaceId } from "./api/types";
import { createApiClient } from "./api/client.ts";
import { createActions, DIFF_FIXTURES, VALIDATE_FIXTURES, type AppActions } from "./app/actions.ts";
import { isWorkspace, parseHash, type Route } from "./app/router.ts";
import { initTheme } from "./app/theme.ts";
import { createShell } from "./app/shell.ts";
import { Foley } from "./audio/foley.ts";
import {
  createStore,
  DEFAULT_SUBSCRIPTION,
  MAX_SUBSCRIPTION_PATHS,
  type DiffPair,
  type StoreSeed,
  type SubscriptionPath,
} from "./store/store.ts";
import { announce } from "./ui/live-region.ts";
import { createToastHost } from "./ui/toast.ts";
import { el } from "./util/dom.ts";
import { readMuted, readStored, STORAGE_KEYS } from "./util/storage.ts";


function isFixture(value: unknown): value is string {
  return typeof value === "string" && VALIDATE_FIXTURES.includes(value);
}

function isDiffFixtures(value: unknown): value is DiffPair {
  if (typeof value !== "object" || value === null) {
    return false;
  }
  const record = value as Record<string, unknown>;
  return (
    typeof record["before"] === "string" &&
    typeof record["after"] === "string" &&
    DIFF_FIXTURES.includes(record["before"]) &&
    DIFF_FIXTURES.includes(record["after"])
  );
}

function isMode(value: unknown): value is SubscribeMode {
  return value === "SAMPLE" || value === "ON_CHANGE" || value === "TARGET_DEFINED";
}

function isPath(value: unknown): value is SubscriptionPath {
  if (typeof value !== "object" || value === null) {
    return false;
  }
  const record = value as Record<string, unknown>;
  return (
    typeof record["path"] === "string" &&
    record["path"].length > 0 &&
    isMode(record["mode"]) &&
    typeof record["intervalMs"] === "number" &&
    Number.isFinite(record["intervalMs"]) &&
    record["intervalMs"] > 0
  );
}

function isPathList(value: unknown): value is readonly SubscriptionPath[] {
  return Array.isArray(value) && value.length <= MAX_SUBSCRIPTION_PATHS && value.every(isPath);
}

function restoreRoute(): Route {
  const fromHash = parseHash(window.location.hash);
  if (fromHash !== null) {
    return fromHash;
  }
  const view: WorkspaceId = readStored<WorkspaceId>(STORAGE_KEYS.view, "validate", isWorkspace);
  return { view, target: null };
}

function restoreSeed(): StoreSeed {
  const seed: StoreSeed = {
    muted: readMuted(),
    validateFixture: readStored(STORAGE_KEYS.validateFixture, "faults.json", isFixture),
    diffPair: readStored(STORAGE_KEYS.diffPair, { before: "vlan-broken.json", after: "clean.json" }, isDiffFixtures),
  };
  const paths = readStored<readonly SubscriptionPath[]>(STORAGE_KEYS.gnmiPaths, [], isPathList);
  if (paths.length > 0) {
    seed.telemetryPaths = paths;
  } else {
    const legacy = readStored<string>(
      STORAGE_KEYS.legacyTelemetryPath,
      "",
      (value): value is string => typeof value === "string" && value.length > 0,
    );
    if (legacy.length > 0) {
      seed.telemetryPaths = [
        {
          ...DEFAULT_SUBSCRIPTION,
          path: legacy,
          mode: readStored(STORAGE_KEYS.legacyTelemetryMode, DEFAULT_SUBSCRIPTION.mode, isMode),
        },
      ];
    }
  }
  return seed;
}

function mountErrorBanner(message: string): void {
  let banner = document.getElementById("fault-banner");
  if (banner === null) {
    banner = el("div", { class: "fault-banner", id: "fault-banner", role: "alert" });
    const text = el("span", { class: "fault-text", text: "the interface hit an error" });
    banner.append(text);
    const detail = el("span", { class: "fault-detail mono", id: "fault-detail" });
    banner.append(detail);
    const actions = el("div", { class: "fault-actions" });
    const reload = el("button", { class: "btn btn-primary", type: "button", text: "reload" });
    reload.addEventListener("click", () => {
      window.location.reload();
    });
    const dismiss = el("button", { class: "btn btn-ghost", type: "button", text: "dismiss" });
    dismiss.addEventListener("click", () => {
      banner?.remove();
    });
    actions.append(reload, dismiss);
    banner.append(actions);
    document.body.append(banner);
  }
  banner.hidden = false;
  const detail = document.getElementById("fault-detail");
  if (detail !== null) {
    detail.textContent = message;
  }
}

function fatal(root: HTMLElement, error: unknown): void {
  root.replaceChildren();
  const panel = el("div", { class: "fatal" });
  panel.append(el("span", { class: "brand-mark", ariaHidden: true }));
  panel.append(el("h1", { class: "fatal-title", text: "yangforge could not start" }));
  panel.append(
    el("p", {
      class: "fatal-copy",
      text: "the workbench failed before the shell mounted. the API is still available under /api.",
    }),
  );
  panel.append(
    el("pre", {
      class: "fatal-detail mono",
      text: error instanceof Error ? `${error.name}: ${error.message}` : String(error),
    }),
  );
  const reload = el("button", { class: "btn btn-primary", type: "button", text: "reload" });
  reload.addEventListener("click", () => {
    window.location.reload();
  });
  panel.append(reload);
  const wrap = el("div", { class: "fatal-wrap" });
  wrap.append(panel);
  root.append(wrap);
}

function boot(root: HTMLElement): void {
  const initial = restoreRoute();
  const seed = restoreSeed();
  initTheme();
  const store = createStore({
    view: isWorkspace(initial.view)
      ? initial.view
      : readStored<WorkspaceId>(STORAGE_KEYS.view, "validate", isWorkspace),
    ...seed,
  });
  const api = createApiClient();
  const foley = new Foley(store.getState().muted);
  const toast = createToastHost();
  const actions: AppActions = createActions({
    store,
    api,
    foley,
    toast,
    announce,
  });
  const shell = createShell({
    store,
    api,
    actions,
    foley,
    toast,
    initialRoute: initial,
  });
  root.replaceChildren(shell.element);
  actions.boot();
}

const root = document.getElementById("app");
if (root === null) {
  throw new Error("the #app root is missing from index.html");
}

window.addEventListener("unhandledrejection", (event) => {
  const reason = event.reason instanceof Error ? event.reason.message : String(event.reason);
  mountErrorBanner(reason);
});

window.addEventListener("error", (event) => {
  if (event.error instanceof Error) {
    mountErrorBanner(event.error.message);
  }
});

try {
  boot(root);
} catch (error) {
  fatal(root, error);
}
