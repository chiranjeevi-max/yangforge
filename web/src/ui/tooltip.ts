/** One global tooltip for icon-only controls and clipped labels. */

import { el } from "../util/dom.ts";

let host: HTMLElement | null = null;
let sequence = 0;

function ensureHost(): HTMLElement {
  if (host === null) {
    host = el("div", { class: "tooltip", role: "tooltip", hidden: true });
    // The tooltip is part of the topbar landmark; a role="tooltip" left
    // directly under body is outside every landmark and fails the region rule
    // while it is visible.
    const landmark = document.querySelector("header.topbar") ?? document.body;
    landmark.append(host);
  }
  return host;
}

export function attachTooltip(target: HTMLElement, text: string): () => void {
  if (text.length === 0) {
    return () => undefined;
  }
  sequence += 1;
  const id = `tooltip-${String(sequence)}`;
  target.setAttribute("aria-describedby", id);
  const show = (): void => {
    const node = ensureHost();
    node.textContent = text;
    node.id = id;
    node.hidden = false;
    const rect = target.getBoundingClientRect();
    const width = node.getBoundingClientRect().width;
    const left = Math.min(
      Math.max(6, rect.left + rect.width / 2 - width / 2),
      Math.max(6, window.innerWidth - width - 6),
    );
    const above = rect.top > 36;
    node.style.left = `${String(Math.round(left))}px`;
    node.style.top = `${String(Math.round(above ? rect.top - 26 : rect.bottom + 6))}px`;
  };
  const hide = (): void => {
    const node = host;
    if (node !== null) {
      node.hidden = true;
    }
  };
  const onEnter = (): void => {
    show();
  };
  const onLeave = (): void => {
    hide();
  };
  target.addEventListener("mouseenter", onEnter);
  target.addEventListener("mouseleave", onLeave);
  target.addEventListener("focus", onEnter);
  target.addEventListener("blur", onLeave);
  return () => {
    target.removeEventListener("mouseenter", onEnter);
    target.removeEventListener("mouseleave", onLeave);
    target.removeEventListener("focus", onEnter);
    target.removeEventListener("blur", onLeave);
    hide();
  };
}
