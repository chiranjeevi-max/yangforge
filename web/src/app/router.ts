/**
 * Hash routing. Four workspaces (`#/validate`, `#/schema`, `#/diff`,
 * `#/gnmi`) plus `#/modules`, which opens the Modules sheet over whichever
 * workspace was last shown. The optional target is everything after the view
 * segment, so a schema path keeps its slashes:
 * `#/schema/%2Fport%3Asonic-port%2FPORT`. The retired `#/telemetry` route
 * answers as `#/gnmi`.
 */

import type { ViewId, WorkspaceId } from "../api/types";

export interface ViewMeta {
  id: WorkspaceId;
  label: string;
  key: string;
}

export const VIEWS: readonly ViewMeta[] = [
  { id: "validate", label: "Validate", key: "v" },
  { id: "schema", label: "Schema", key: "s" },
  { id: "diff", label: "Diff", key: "d" },
  { id: "gnmi", label: "gNMI", key: "t" },
];

export const WORKSPACE_IDS: readonly WorkspaceId[] = VIEWS.map((view) => view.id);
export const VIEW_IDS: readonly ViewId[] = [...WORKSPACE_IDS, "modules"];

const ALIASES: Readonly<Record<string, ViewId>> = { telemetry: "gnmi" };

export function isWorkspace(value: unknown): value is WorkspaceId {
  return typeof value === "string" && (WORKSPACE_IDS as readonly string[]).includes(value);
}

function asView(value: string): ViewId | null {
  if ((VIEW_IDS as readonly string[]).includes(value)) {
    return value as ViewId;
  }
  return Object.hasOwn(ALIASES, value) ? (ALIASES[value] ?? null) : null;
}

export interface Route {
  view: ViewId;
  target: string | null;
}

export const DEFAULT_ROUTE: Route = { view: "validate", target: null };

export function parseHash(hash: string): Route | null {
  const text = hash.startsWith("#") ? hash.slice(1) : hash;
  if (!text.startsWith("/")) {
    return null;
  }
  const rest = text.slice(1);
  const queryAt = rest.indexOf("?");
  const path = queryAt < 0 ? rest : rest.slice(0, queryAt);
  const slash = path.indexOf("/");
  const view = asView(slash < 0 ? path : path.slice(0, slash));
  if (view === null) {
    return null;
  }
  const targetText = slash < 0 ? "" : path.slice(slash + 1);
  let target: string | null = null;
  if (targetText.length > 0) {
    try {
      target = decodeURIComponent(targetText);
    } catch {
      target = targetText;
    }
  }
  return { view, target };
}

export function routeHash(route: Route): string {
  let path = `#/${route.view}`;
  if (route.target !== null && route.target.length > 0) {
    path += `/${encodeURIComponent(route.target)}`;
  }
  return path;
}

export function routeTitle(route: Route): string {
  const meta = VIEWS.find((view) => view.id === route.view);
  const label = meta === undefined ? "Modules" : meta.label;
  const target =
    route.target === null || route.target.length === 0 ? "" : ` · ${route.target}`;
  return `${label}${target} · yangforge`;
}

export interface Router {
  current(): Route;
  navigate(route: Route): void;
  replace(route: Route): void;
}

export function startRouter(initial: Route, onChange: (route: Route) => void): Router {
  let current = initial;
  if (window.location.hash !== routeHash(initial)) {
    window.history.replaceState(null, "", routeHash(initial));
  }

  const announce = (route: Route): void => {
    document.title = routeTitle(route);
    onChange(route);
  };

  const handleHash = (): void => {
    const parsed = parseHash(window.location.hash);
    if (parsed === null) {
      window.history.replaceState(null, "", routeHash(current));
      return;
    }
    current = parsed;
    if (routeHash(parsed) !== window.location.hash) {
      window.history.replaceState(null, "", routeHash(parsed));
    }
    announce(parsed);
  };

  window.addEventListener("hashchange", handleHash);
  document.title = routeTitle(initial);
  onChange(initial);

  return {
    current() {
      return current;
    },
    navigate(route) {
      current = route;
      const hash = routeHash(route);
      if (window.location.hash === hash) {
        announce(route);
        return;
      }
      window.location.hash = hash;
    },
    replace(route) {
      current = route;
      window.history.replaceState(null, "", routeHash(route));
      document.title = routeTitle(route);
    },
  };
}
