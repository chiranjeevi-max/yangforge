/**
 * Native <dialog> with an explicit focus trap, Escape handling, backdrop
 * dismissal, and focus returned to the element that opened it.
 */

import { el, on } from "../util/dom.ts";
import { iconButton } from "./button.ts";
import { focusable, trapTab } from "./focus.ts";

export interface DialogOptions {
  title: string;
  content: HTMLElement;
  className?: string;
  initialFocus?: HTMLElement;
  onClose?: () => void;
}

export interface DialogHandle {
  element: HTMLDialogElement;
  close(): void;
}

let sequence = 0;

export function openDialog(options: DialogOptions): DialogHandle {
  sequence += 1;
  const titleId = `dialog-title-${String(sequence)}`;
  const dialog = el("dialog", {
    class: options.className === undefined ? "dialog" : `dialog ${options.className}`,
    role: "dialog",
    ariaModal: true,
    attrs: { "aria-labelledby": titleId },
  });
  const head = el("header", { class: "dialog-head" });
  head.append(el("h2", { class: "dialog-title", id: titleId, text: options.title }));
  head.append(
    iconButton("close", "close dialog", () => {
      close();
    }, { className: "dialog-close" }),
  );
  const body = el("div", { class: "dialog-body" });
  body.append(options.content);
  dialog.append(head, body);
  document.body.append(dialog);

  const previous = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  let closed = false;
  const cleanups: Array<() => void> = [];

  const close = (): void => {
    if (closed) {
      return;
    }
    if (dialog.open) {
      dialog.close();
      finish();
      return;
    }
    finish();
  };

  const finish = (): void => {
    if (closed) {
      return;
    }
    closed = true;
    for (const cleanup of cleanups) {
      cleanup();
    }
    dialog.remove();
    previous?.focus({ preventScroll: true });
    options.onClose?.();
  };

  cleanups.push(
    on(dialog, "cancel", (event) => {
      event.preventDefault();
      close();
    }),
  );
  cleanups.push(
    on(dialog, "click", (event) => {
      if (event.target === dialog) {
        close();
      }
    }),
  );
  cleanups.push(
    on(dialog, "keydown", (event) => {
      trapTab(event, dialog, { preventScroll: false });
    }),
  );
  dialog.addEventListener("close", finish);
  dialog.showModal();

  const target = options.initialFocus ?? focusable(dialog)[0] ?? dialog;
  target.focus();

  return {
    element: dialog,
    close,
  };
}
