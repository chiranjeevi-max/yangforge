/** Chips and badges. Severity is colour, never the copper accent. */

import { el } from "../util/dom.ts";
import type { NodeKind, Severity } from "../api/types";

export type Tone = "ok" | "critical" | "major" | "minor" | "info" | "neutral" | "accent";

export function badge(text: string, tone: Tone = "neutral", title?: string): HTMLElement {
  const element = el("span", {
    class: `badge badge-${tone}`,
    text,
    ...(title === undefined ? {} : { title }),
  });
  return element;
}

export function severityBadge(severity: Severity): HTMLElement {
  return badge(severity, severityTone(severity), severity);
}

export function severityTone(severity: Severity): Tone {
  switch (severity) {
    case "error":
      return "critical";
    case "warning":
      return "major";
    case "info":
      return "info";
    case "unverifiable":
      return "minor";
  }
}

export function kindBadge(kind: NodeKind): HTMLElement {
  return badge(kind, kind === "list" ? "accent" : "neutral", `schema node kind: ${kind}`);
}

export function sourceBadge(source: string): HTMLElement {
  return badge(source, source === "yang" ? "minor" : "neutral", "constraint source");
}

export function configBadge(config: boolean): HTMLElement {
  return badge(config ? "config" : "state", config ? "accent" : "neutral");
}
