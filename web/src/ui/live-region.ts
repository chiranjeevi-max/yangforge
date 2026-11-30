/** Polite and assertive live regions. Status is not a toast. */

import { el } from "../util/dom.ts";

let polite: HTMLElement | null = null;
let assertive: HTMLElement | null = null;

export function mountLiveRegion(parent: HTMLElement): void {
  polite = el("div", {
    class: "sr-only",
    role: "status",
    ariaLive: "polite",
    attrs: { "aria-atomic": "true" },
    id: "live-polite",
  });
  assertive = el("div", {
    class: "sr-only",
    role: "alert",
    ariaLive: "assertive",
    attrs: { "aria-atomic": "true" },
    id: "live-assertive",
  });
  parent.append(polite, assertive);
}

export function announce(message: string, assertiveMode = false): void {
  const region = assertiveMode ? assertive : polite;
  if (region === null) {
    return;
  }
  // Clearing first makes a repeated message announce again in every screen
  // reader that deduplicates identical text.
  region.textContent = "";
  const target = region;
  window.setTimeout(() => {
    target.textContent = message;
  }, 30);
}
