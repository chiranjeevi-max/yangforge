/**
 * Hash routing. The optional target is everything after the view segment, so a
 * schema path keeps its slashes: `#/schema/%2Fport%3Asonic-port%2FPORT`.
 */

import type { ViewId } from "../api/types";

export interface ViewMeta {
  id: ViewId;
  index: string;
  label: string;
  hint: string;
  key: string;
}

export const VIEWS: readonly ViewMeta[] = [
  { id: "schema", index: "01", label: "schema", hint: "tree, types, constraints", key: "s" },
  { id: "validate", index: "02", label: "validate", hint: "config_db findings", key: "v" },
  { id: "diff", index: "03", label: "diff", hint: "ordered change plan", key: "d" },
  { id: "telemetry", index: "04", label: "telemetry", hint: "gNMI stream rail", key: "t" },
  { id: "modules", index: "05", label: "modules", hint: "vendored provenance", key: "m" },
];

export const VIEW_IDS: readonly ViewId[] = VIEWS.map((view) => view.id);

function isView(value: string): value is ViewId {
  return (VIEW_IDS as readonly string[]).includes(value);
}

export interface Route {
  view: ViewId;
  target: string | null;
}

export function parseHash(hash: string): Route | null {
  const text = hash.startsWith("#") ? hash.slice(1) : hash;
  if (!text.startsWith("/")) {
    return null;
  }
  const rest = text.slice(1);
  const queryAt = rest.indexOf("?");
  const path = queryAt < 0 ? rest : rest.slice(0, queryAt);
  const slash = path.indexOf("/");
  const viewText = slash < 0 ? path : path.slice(0, slash);
  if (!isView(viewText)) {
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
  return { view: viewText, target };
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
  const label = meta === undefined ? route.view : meta.label;
  const target =
    route.target === null || route.target.length === 0 ? "" : ` \u00b7 ${route.target}`;
  return `${label}${target} \u00b7 yangforge`;
}

export interface Router {
  current(): Route;
  navigate(route: Route): void;
  replace(route: Route): void;
}

export function startRouter(initial: Route, onChange: (route: Route) => void): Router {
  let current = initial;
  if (parseHash(window.location.hash) === null) {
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
