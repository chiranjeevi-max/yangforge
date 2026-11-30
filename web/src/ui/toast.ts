/** Toasts are short visual confirmations; the live region carries the same news. */

import { el } from "../util/dom.ts";
import { icon } from "./icon.ts";

export type ToastTone = "info" | "ok" | "error";

export interface ToastHost {
  element: HTMLElement;
  show(message: string, tone?: ToastTone): void;
  clear(): void;
}

const LIMIT = 3;
const LIFETIME_MS = 4_800;

export function createToastHost(): ToastHost {
  const element = el("div", {
    class: "toast-host",
    attrs: { "aria-live": "polite", "aria-relevant": "additions" },
  });

  const removeOldest = (): void => {
    while (element.childElementCount >= LIMIT) {
      element.firstElementChild?.remove();
    }
  };

  return {
    element,
    show(message, tone = "info") {
      removeOldest();
      const toast = el("div", { class: `toast toast-${tone}`, role: "status" });
      toast.append(icon(tone === "error" ? "alert" : "check"));
      toast.append(el("span", { class: "toast-text", text: message }));
      element.append(toast);
      window.setTimeout(() => {
        toast.remove();
      }, LIFETIME_MS);
    },
    clear() {
      element.replaceChildren();
    },
  };
}
