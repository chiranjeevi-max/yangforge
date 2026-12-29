/**
 * The contract every workspace shares with the shell, plus the small set of
 * primitives they compose: the 48px workspace header, a resizable split, a
 * menu/popover, status glyphs, a paste/drop/upload modal, and a line-numbered
 * code block.
 */

import type { ApiClient } from "../api/client";
import type { Severity, WorkspaceId } from "../api/types";
import type { AppActions } from "../app/actions";
import type { Route } from "../app/router";
import type { Foley } from "../audio/foley";
import type { Store } from "../store/store";
import { openDialog } from "../ui/dialog.ts";
import { announce } from "../ui/live-region.ts";
import { el, isTextEntry } from "../util/dom.ts";
import { readStored, STORAGE_KEYS, writeStored } from "../util/storage.ts";

export interface ViewContext {
  store: Store;
  api: ApiClient;
  actions: AppActions;
  foley: Foley;
  navigate(route: Route): void;
}

export interface View {
  id: WorkspaceId;
  element: HTMLElement;
  activate(): void;
  deactivate(): void;
}

/** The workspace root with a screen-reader heading the shell focuses. */
export function workspace(id: WorkspaceId, label: string): HTMLElement {
  const root = el("section", {
    class: `workspace ws-${id}`,
    attrs: { "aria-labelledby": `ws-title-${id}`, "data-workspace": id },
  });
  root.append(el("h1", { class: "view-title sr-only", id: `ws-title-${id}`, text: label }));
  return root;
}

/** The single 48px header row: left group and right group. */
export function wsHead(
  label: string,
  left: readonly Node[],
  right: readonly Node[],
): HTMLElement {
  const head = el("div", { class: "ws-head", role: "toolbar", ariaLabel: label });
  const l = el("div", { class: "ws-head-group ws-head-left" });
  l.append(...left);
  const r = el("div", { class: "ws-head-group ws-head-right" });
  r.append(...right);
  head.append(l, r);
  return head;
}

export function sectionLabel(text: string, tag: "h2" | "h3" | "span" = "h2"): HTMLElement {
  return el(tag, { class: "label", text });
}

export function vsep(): HTMLElement {
  return el("span", { class: "vsep", ariaHidden: true });
}

// ---- split -----------------------------------------------------------------

export interface SplitOptions {
  id: string;
  /** Initial primary-pane fraction, 0..1. */
  initial: number;
  minPx: number;
  maxPx: number;
  primaryLabel: string;
  stageLabel: string;
}

export interface Split {
  element: HTMLElement;
  primary: HTMLElement;
  stage: HTMLElement;
}

/**
 * A two-pane horizontal split with a pointer- and keyboard-resizable 1px
 * handle (`role="separator"`). The fraction is persisted per workspace. At
 * ≤900px CSS stacks the panes and hides the handle.
 */
export function createSplit(options: SplitOptions): Split {
  const key = `${STORAGE_KEYS.split}${options.id}`;
  let fraction = readStored(
    key,
    options.initial,
    (value): value is number => typeof value === "number" && value >= 0.1 && value <= 0.9,
  );
  const element = el("div", { class: "split" });
  const primary = el("div", {
    class: "split-pane split-primary",
    id: `split-${options.id}-primary`,
    role: "region",
    ariaLabel: options.primaryLabel,
  });
  const stage = el("div", {
    class: "split-pane split-stage",
    role: "region",
    ariaLabel: options.stageLabel,
  });
  const handle = el("div", {
    class: "split-handle",
    role: "separator",
    tabIndex: 0,
    ariaLabel: `resize ${options.primaryLabel}`,
    attrs: {
      "aria-orientation": "vertical",
      "aria-controls": primary.id,
      "aria-valuemin": "10",
      "aria-valuemax": "90",
    },
  });
  primary.style.minWidth = `${String(options.minPx)}px`;
  primary.style.maxWidth = `${String(options.maxPx)}px`;

  const apply = (): void => {
    primary.style.width = `${(fraction * 100).toFixed(2)}%`;
    handle.setAttribute("aria-valuenow", String(Math.round(fraction * 100)));
  };
  const commit = (): void => {
    writeStored(key, fraction);
  };
  const clamp = (value: number): number => Math.min(0.9, Math.max(0.1, value));
  apply();

  handle.addEventListener("pointerdown", (event) => {
    event.preventDefault();
    if ("dragging" in handle.dataset) {
      return;
    }
    handle.setPointerCapture(event.pointerId);
    handle.dataset["dragging"] = "";
    const rect = element.getBoundingClientRect();
    const move = (moveEvent: PointerEvent): void => {
      if (moveEvent.pointerId !== event.pointerId) {
        return;
      }
      fraction = clamp((moveEvent.clientX - rect.left) / Math.max(1, rect.width));
      apply();
    };
    const up = (upEvent: PointerEvent): void => {
      if (upEvent.pointerId !== event.pointerId) {
        return;
      }
      delete handle.dataset["dragging"];
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", up);
      handle.removeEventListener("pointercancel", up);
      commit();
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", up);
    handle.addEventListener("pointercancel", up);
  });
  handle.addEventListener("keydown", (event) => {
    const step = event.shiftKey ? 0.1 : 0.02;
    if (event.key === "ArrowLeft") {
      fraction = clamp(fraction - step);
    } else if (event.key === "ArrowRight") {
      fraction = clamp(fraction + step);
    } else if (event.key === "Home") {
      fraction = options.initial;
    } else {
      return;
    }
    event.preventDefault();
    apply();
    commit();
  });

  element.append(primary, handle, stage);
  return { element, primary, stage };
}

// ---- menu ------------------------------------------------------------------

export interface MenuOptions {
  /** Visible trigger content. */
  label: string | Node;
  ariaLabel: string;
  className?: string;
  align?: "left" | "right";
  /** Built on every open so the items reflect current state. */
  build(close: () => void): readonly Node[];
}

export interface MenuHandle {
  element: HTMLElement;
  button: HTMLButtonElement;
  close(): void;
}

let sequence = 0;

/** A disclosure-style popover menu: Escape and outside clicks close it. */
export function menu(options: MenuOptions): MenuHandle {
  sequence += 1;
  const id = `menu-${String(sequence)}`;
  const element = el("div", {
    class: "menu-wrap",
    dataset: { align: options.align ?? "right" },
  });
  const button = el("button", {
    class: options.className === undefined ? "btn" : `btn ${options.className}`,
    type: "button",
    ariaLabel: options.ariaLabel,
    ariaExpanded: false,
    attrs: { "aria-controls": id },
  });
  if (typeof options.label === "string") {
    button.textContent = options.label;
  } else {
    button.append(options.label);
  }
  const panel = el("div", { class: "menu", id, hidden: true, role: "group", ariaLabel: options.ariaLabel });
  element.append(button, panel);

  const items = (): HTMLElement[] =>
    [...panel.querySelectorAll<HTMLElement>("button, a[href], input, select")].filter(
      (item) => !item.hasAttribute("disabled"),
    );

  const outside = (event: PointerEvent): void => {
    if (!element.contains(event.target as Node)) {
      close(false);
    }
  };

  const close = (restore = true): void => {
    if (panel.hidden) {
      return;
    }
    panel.hidden = true;
    button.setAttribute("aria-expanded", "false");
    document.removeEventListener("pointerdown", outside, true);
    if (restore) {
      button.focus({ preventScroll: true });
    }
  };

  const open = (): void => {
    panel.replaceChildren(...options.build(() => {
      close();
    }));
    panel.hidden = false;
    panel.style.translate = "";
    const bounds = panel.getBoundingClientRect();
    const gutter = 8;
    const rightSpace = document.documentElement.clientWidth - gutter - bounds.right;
    const offset = Math.max(gutter - bounds.left, Math.min(0, rightSpace));
    if (offset !== 0) {
      panel.style.translate = `${String(offset)}px`;
    }
    button.setAttribute("aria-expanded", "true");
    document.addEventListener("pointerdown", outside, true);
    items()[0]?.focus({ preventScroll: true });
  };

  button.addEventListener("click", () => {
    if (panel.hidden) {
      open();
    } else {
      close();
    }
  });
  element.addEventListener("keydown", (event) => {
    if (panel.hidden) {
      return;
    }
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      close();
      return;
    }
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") {
      return;
    }
    if (isTextEntry(event.target)) {
      return;
    }
    const list = items();
    if (list.length === 0) {
      return;
    }
    event.preventDefault();
    const at = list.indexOf(document.activeElement as HTMLElement);
    const next = event.key === "ArrowDown" ? (at + 1) % list.length : (at - 1 + list.length) % list.length;
    list[next]?.focus();
  });

  return {
    element,
    button,
    close() {
      close(false);
    },
  };
}

export function menuItem(
  label: string | Node,
  onPick: () => void,
  options: { checked?: boolean; hint?: string; disabled?: boolean } = {},
): HTMLButtonElement {
  const item = el("button", {
    class: "menu-item",
    type: "button",
    ...(options.disabled === true ? { disabled: true } : {}),
  });
  if (options.checked !== undefined) {
    item.setAttribute("aria-pressed", String(options.checked));
  }
  const text = el("span", { class: "trunc" });
  text.append(label);
  item.append(text);
  if (options.hint !== undefined) {
    item.append(el("span", { class: "muted", text: options.hint }));
  }
  item.addEventListener("click", () => {
    onPick();
  });
  return item;
}

export function menuLabel(text: string): HTMLElement {
  return el("div", { class: "label menu-label", text });
}

export function menuSep(): HTMLElement {
  return el("div", { class: "menu-sep", role: "separator" });
}

/** A menu entry that is a real download link. */
export function menuLink(label: string, href: string): HTMLAnchorElement {
  return el("a", { class: "menu-item", attrs: { href, download: "" }, text: label });
}

// ---- status glyphs ---------------------------------------------------------

const GLYPH: Readonly<Record<Severity, string>> = {
  error: "●",
  warning: "▲",
  info: "i",
  unverifiable: "?",
};

/** `●` error, `▲` warning, `?` unverifiable — glyph plus text, never a pill. */
export function severityGlyph(severity: Severity): HTMLElement {
  return el("span", {
    class: `glyph glyph-${severity}`,
    ariaHidden: true,
    text: GLYPH[severity],
  });
}

export function statusDot(tone: "ok" | "error" | "warn" | "idle"): HTMLElement {
  return el("span", { class: `dot dot-${tone}`, ariaHidden: true });
}

/** Rendered whenever a filter hides unverifiable findings. */
export function hiddenUnverifiableNotice(count: number): HTMLElement | null {
  if (count <= 0) {
    return null;
  }
  return el("span", {
    class: "hidden-notice",
    text: `? ${String(count)} unverifiable hidden`,
  });
}

// ---- small controls ----------------------------------------------------------

export function copyButton(label: string, text: () => string, className = "btn btn-link"): HTMLButtonElement {
  const button = el("button", { class: className, type: "button", text: label });
  button.addEventListener("click", () => {
    const clipboard = navigator.clipboard as Clipboard | undefined;
    if (clipboard === undefined) {
      announce("copying is unavailable in this browser", true);
      return;
    }
    void clipboard.writeText(text()).then(
      () => {
        button.textContent = "Copied";
        announce(`${label.toLowerCase()} copied`);
        window.setTimeout(() => {
          button.textContent = label;
        }, 1200);
      },
      () => {
        announce("the clipboard refused the copy", true);
      },
    );
  });
  return button;
}

export function switchControl(
  label: string,
  checked: boolean,
  onChange: (checked: boolean) => void,
): { element: HTMLButtonElement; set(checked: boolean): void } {
  const element = el("button", {
    class: "switch",
    type: "button",
    role: "switch",
    ariaChecked: checked,
  });
  element.append(el("span", { class: "switch-track", ariaHidden: true }), el("span", { text: label }));
  element.addEventListener("click", () => {
    const next = element.getAttribute("aria-checked") !== "true";
    element.setAttribute("aria-checked", String(next));
    onChange(next);
  });
  return {
    element,
    set(value) {
      element.setAttribute("aria-checked", String(value));
    },
  };
}

export function emptyPanel(
  title: string,
  message: string,
  recovery: readonly HTMLElement[] = [],
): HTMLElement {
  const panel = el("div", { class: "empty-panel" });
  panel.append(el("div", { class: "empty-title", text: title }));
  panel.append(el("p", { class: "empty-copy", text: message }));
  if (recovery.length > 0) {
    const row = el("div", { class: "empty-actions" });
    row.append(...recovery);
    panel.append(row);
  }
  return panel;
}

// ---- code block --------------------------------------------------------------

export interface CodeLine {
  number: number;
  text: string;
}

/** Line-numbered monospace source; `hit` gets the critical row and a note. */
export function codeBlock(
  lines: readonly CodeLine[],
  hit: number | null,
  note: string | null = null,
  tone: "hit" | "warn" = "hit",
): HTMLElement {
  const block = el("div", { class: "code" });
  for (const line of lines) {
    const row = el("div", { class: "code-line", dataset: { line: String(line.number) } });
    if (line.number === hit) {
      row.classList.add(tone === "hit" ? "is-hit" : "is-warn");
    }
    row.append(el("span", { class: "code-gutter", text: String(line.number) }));
    const text = el("span", { class: "code-text", text: line.text });
    if (line.number === hit && note !== null) {
      text.append(el("span", { class: "code-note", text: `← ${note}` }));
    }
    row.append(text);
    block.append(row);
  }
  return block;
}

// ---- paste / drop / upload modal -----------------------------------------------

export interface PasteField {
  label: string;
  placeholder: string;
  initial?: string;
}

export interface PasteOptions {
  title: string;
  note: string;
  fields: readonly PasteField[];
  submitLabel: string;
  /** File-picker filter, e.g. `.json,application/json`. */
  accept: string;
  /** Optional single-line name field shown above the text areas. */
  nameField?: { label: string; initial: string };
  extraField?: HTMLElement;
  /** Throw or reject to keep the dialog open with the message shown. */
  onSubmit(values: readonly string[], name: string): Promise<void> | void;
}

interface FileRead {
  token: number;
  state: "idle" | "loading" | "failed";
  message: string;
}

/**
 * A modal with one textarea per field. Each accepts paste, a dropped file,
 * or a picked file; the submit button runs `onSubmit` and closes on success.
 */
export function openPasteDialog(options: PasteOptions): void {
  const content = el("form", { class: "dropzone" });
  content.append(el("p", { class: "dialog-note", text: options.note }));
  let nameInput: HTMLInputElement | null = null;
  if (options.nameField !== undefined) {
    const label = el("label", { class: "field" });
    label.append(el("span", { text: options.nameField.label }));
    nameInput = el("input", { class: "input", attrs: { type: "text", spellcheck: "false" } });
    nameInput.value = options.nameField.initial;
    label.append(nameInput);
    content.append(label);
  }
  const error = el("p", { class: "dialog-error", role: "alert" });
  const areas: HTMLTextAreaElement[] = [];
  // Per field: a token that a newer edit or upload bumps, and the latest read's state.
  const reads: FileRead[] = [];
  // A read that succeeds or is overwritten by an edit drops its error, unless another field still failed.
  const settle = (read: FileRead): void => {
    const shown = read.message !== "" && error.textContent === read.message;
    read.state = "idle";
    read.message = "";
    if (shown) {
      error.textContent = reads.find((other) => other.state === "failed")?.message ?? "";
    }
  };
  for (const field of options.fields) {
    const read: FileRead = { token: 0, state: "idle", message: "" };
    reads.push(read);
    sequence += 1;
    const areaId = `paste-${String(sequence)}`;
    const wrap = el("div", { class: "field" });
    const head = el("div", { class: "ws-head-group" });
    head.append(el("label", { text: field.label, attrs: { for: areaId } }));
    const area = el("textarea", {
      class: "textarea",
      id: areaId,
      attrs: { spellcheck: "false", placeholder: field.placeholder },
    });
    area.value = field.initial ?? "";
    const picker = el("input", {
      class: "sr-only",
      tabIndex: -1,
      ariaHidden: true,
      attrs: { type: "file", accept: options.accept },
    });
    const pick = el("button", { class: "btn btn-link", type: "button", text: "Upload file…" });
    const load = (file: File): void => {
      read.token += 1;
      read.state = "loading";
      const token = read.token;
      file.text().then(
        (text) => {
          if (token !== read.token) {
            return;
          }
          settle(read);
          area.value = text;
          if (nameInput !== null && nameInput.value.trim().length === 0) {
            nameInput.value = file.name;
          }
        },
        () => {
          if (token !== read.token) {
            return;
          }
          read.state = "failed";
          read.message = `could not read ${file.name}; pick another file or paste the text`;
          error.textContent = read.message;
        },
      );
    };
    area.addEventListener("input", () => {
      read.token += 1;
      settle(read);
    });
    pick.addEventListener("click", () => {
      picker.click();
    });
    picker.addEventListener("change", () => {
      const file = picker.files?.[0];
      picker.value = "";
      if (file !== undefined) {
        load(file);
      }
    });
    area.addEventListener("dragover", (event) => {
      event.preventDefault();
      content.dataset["over"] = "";
    });
    area.addEventListener("dragleave", () => {
      delete content.dataset["over"];
    });
    area.addEventListener("drop", (event) => {
      event.preventDefault();
      delete content.dataset["over"];
      const file = event.dataTransfer?.files[0];
      if (file !== undefined) {
        load(file);
      }
    });
    head.append(pick, picker);
    wrap.append(head, area);
    content.append(wrap);
    areas.push(area);
  }
  if (options.extraField !== undefined) {
    content.append(options.extraField);
  }
  const actions = el("div", { class: "dialog-actions" });
  const cancel = el("button", { class: "btn", type: "button", text: "Cancel" });
  const submit = el("button", { class: "btn btn-primary", type: "submit", text: options.submitLabel });
  actions.append(cancel, submit);
  content.append(error, actions);

  const first = nameInput ?? areas[0];
  const handle = openDialog({
    title: options.title,
    content,
    className: "dialog-wide",
    ...(first === undefined ? {} : { initialFocus: first }),
  });
  cancel.addEventListener("click", () => {
    handle.close();
  });
  content.addEventListener("submit", (event) => {
    event.preventDefault();
    if (reads.some((read) => read.state === "loading")) {
      error.textContent = "a file is still loading";
      return;
    }
    const failed = reads.find((read) => read.state === "failed");
    if (failed !== undefined) {
      error.textContent = failed.message;
      return;
    }
    const values = areas.map((area) => area.value);
    if (values.some((value) => value.trim().length === 0)) {
      error.textContent = "every field needs content";
      return;
    }
    submit.disabled = true;
    error.textContent = "";
    void (async () => {
      try {
        await options.onSubmit(values, nameInput?.value.trim() ?? "");
        handle.close();
      } catch (reason: unknown) {
        submit.disabled = false;
        error.textContent = reason instanceof Error ? reason.message : String(reason);
      }
    })();
  });
}
