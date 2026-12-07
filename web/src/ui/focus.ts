/** Focus containment shared by dialogs and the Modules sheet. */

import { focusWithoutScroll } from "../util/dom.ts";

const FOCUSABLE =
  "button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex='-1'])";

/** Visible focusable descendants, in document order. */
export function focusable(root: ParentNode): HTMLElement[] {
  const found = root.querySelectorAll<HTMLElement>(FOCUSABLE);
  return [...found].filter((element) => element.getClientRects().length > 0);
}

/** Wraps Tab and Shift+Tab inside `root`; other keys are left alone. */
export function trapTab(event: KeyboardEvent, root: ParentNode): void {
  if (event.key !== "Tab") {
    return;
  }
  const items = focusable(root);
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
}
