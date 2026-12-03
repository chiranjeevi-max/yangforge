/** Typed DOM construction. Text is always assigned with textContent. */

export type Child = Node | string | number | null | undefined | false;

export interface ElProps {
  class?: string;
  text?: string;
  id?: string;
  title?: string;
  role?: string;
  type?: "button" | "submit" | "reset";
  tabIndex?: number;
  disabled?: boolean;
  hidden?: boolean;
  value?: string;
  placeholder?: string;
  name?: string;
  href?: string;
  rel?: string;
  min?: string;
  max?: string;
  step?: string;
  colSpan?: number;
  ariaLabel?: string;
  ariaPressed?: boolean;
  ariaExpanded?: boolean;
  ariaModal?: boolean;
  ariaHidden?: boolean;
  ariaLive?: "off" | "polite" | "assertive";
  ariaSelected?: boolean;
  ariaBusy?: boolean;
  ariaCurrent?: "page" | "true" | "false";
  ariaControls?: string;
  ariaKeyshortcuts?: string;
  ariaDescribedby?: string;
  ariaActivedescendant?: string;
  ariaLevel?: number;
  ariaSetsize?: number;
  ariaPosinset?: number;
  ariaChecked?: boolean | "mixed";
  ariaInvalid?: boolean;
  ariaValueText?: string;
  dataset?: Record<string, string>;
  attrs?: Record<string, string>;
}

export const SVG_NS = "http://www.w3.org/2000/svg";

function toNode(child: Child): Node | null {
  if (child === null || child === undefined || child === false) {
    return null;
  }
  if (typeof child === "string" || typeof child === "number") {
    return document.createTextNode(String(child));
  }
  return child;
}

function setBooleanAttribute(element: Element, name: string, value: boolean): void {
  element.setAttribute(name, String(value));
}

export function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  props: ElProps = {},
  children: readonly Child[] = [],
): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  if (props.class !== undefined) {
    element.className = props.class;
  }
  if (props.id !== undefined) {
    element.id = props.id;
  }
  if (props.title !== undefined) {
    element.title = props.title;
  }
  if (props.role !== undefined) {
    element.setAttribute("role", props.role);
  }
  if (props.type !== undefined && element instanceof HTMLButtonElement) {
    element.type = props.type;
  }
  if (props.tabIndex !== undefined) {
    element.tabIndex = props.tabIndex;
  }
  if (props.disabled !== undefined && "disabled" in element) {
    element.disabled = props.disabled;
  }
  if (props.hidden !== undefined) {
    element.hidden = props.hidden;
  }
  if (
    props.value !== undefined &&
    (element instanceof HTMLInputElement ||
      element instanceof HTMLSelectElement ||
      element instanceof HTMLOptionElement ||
      element instanceof HTMLTextAreaElement)
  ) {
    element.value = props.value;
  }
  if (
    props.placeholder !== undefined &&
    (element instanceof HTMLInputElement || element instanceof HTMLTextAreaElement)
  ) {
    element.placeholder = props.placeholder;
  }
  if (props.name !== undefined && "name" in element) {
    element.name = props.name;
  }
  if (props.href !== undefined && element instanceof HTMLAnchorElement) {
    element.href = props.href;
  }
  if (props.rel !== undefined && element instanceof HTMLAnchorElement) {
    element.rel = props.rel;
  }
  if (props.min !== undefined && element instanceof HTMLInputElement) {
    element.min = props.min;
  }
  if (props.max !== undefined && element instanceof HTMLInputElement) {
    element.max = props.max;
  }
  if (props.step !== undefined && element instanceof HTMLInputElement) {
    element.step = props.step;
  }
  if (props.colSpan !== undefined && element instanceof HTMLTableCellElement) {
    element.colSpan = props.colSpan;
  }
  if (props.ariaLabel !== undefined) {
    element.setAttribute("aria-label", props.ariaLabel);
  }
  if (props.ariaPressed !== undefined) {
    setBooleanAttribute(element, "aria-pressed", props.ariaPressed);
  }
  if (props.ariaExpanded !== undefined) {
    setBooleanAttribute(element, "aria-expanded", props.ariaExpanded);
  }
  if (props.ariaModal !== undefined) {
    setBooleanAttribute(element, "aria-modal", props.ariaModal);
  }
  if (props.ariaHidden !== undefined) {
    setBooleanAttribute(element, "aria-hidden", props.ariaHidden);
  }
  if (props.ariaLive !== undefined) {
    element.setAttribute("aria-live", props.ariaLive);
  }
  if (props.ariaSelected !== undefined) {
    setBooleanAttribute(element, "aria-selected", props.ariaSelected);
  }
  if (props.ariaBusy !== undefined) {
    setBooleanAttribute(element, "aria-busy", props.ariaBusy);
  }
  if (props.ariaCurrent !== undefined) {
    element.setAttribute("aria-current", props.ariaCurrent);
  }
  if (props.ariaControls !== undefined) {
    element.setAttribute("aria-controls", props.ariaControls);
  }
  if (props.ariaKeyshortcuts !== undefined) {
    element.setAttribute("aria-keyshortcuts", props.ariaKeyshortcuts);
  }
  if (props.ariaDescribedby !== undefined) {
    element.setAttribute("aria-describedby", props.ariaDescribedby);
  }
  if (props.ariaActivedescendant !== undefined) {
    element.setAttribute("aria-activedescendant", props.ariaActivedescendant);
  }
  if (props.ariaLevel !== undefined) {
    element.setAttribute("aria-level", String(props.ariaLevel));
  }
  if (props.ariaSetsize !== undefined) {
    element.setAttribute("aria-setsize", String(props.ariaSetsize));
  }
  if (props.ariaPosinset !== undefined) {
    element.setAttribute("aria-posinset", String(props.ariaPosinset));
  }
  if (props.ariaChecked !== undefined) {
    element.setAttribute("aria-checked", String(props.ariaChecked));
  }
  if (props.ariaInvalid !== undefined) {
    setBooleanAttribute(element, "aria-invalid", props.ariaInvalid);
  }
  if (props.ariaValueText !== undefined) {
    element.setAttribute("aria-valuetext", props.ariaValueText);
  }
  if (props.dataset !== undefined) {
    for (const [key, value] of Object.entries(props.dataset)) {
      element.dataset[key] = value;
    }
  }
  if (props.attrs !== undefined) {
    for (const [key, value] of Object.entries(props.attrs)) {
      element.setAttribute(key, value);
    }
  }
  if (props.text !== undefined) {
    element.textContent = props.text;
  }
  for (const child of children) {
    const node = toNode(child);
    if (node !== null) {
      element.append(node);
    }
  }
  return element;
}

export function frag(children: readonly Child[]): DocumentFragment {
  const fragment = document.createDocumentFragment();
  for (const child of children) {
    const node = toNode(child);
    if (node !== null) {
      fragment.append(node);
    }
  }
  return fragment;
}

export function appendChild(parent: Element, child: Child): void {
  const node = toNode(child);
  if (node !== null) {
    parent.append(node);
  }
}

export function replace(node: Element, children: readonly Child[]): void {
  node.replaceChildren(frag(children));
}

/**
 * Adds a listener whose event is narrowed by the element event map. The cast
 * holds because the map key and the listener type are the same event name.
 */
export function on<K extends keyof HTMLElementEventMap>(
  target: HTMLElement,
  type: K,
  handler: (event: HTMLElementEventMap[K]) => void,
): () => void {
  const listener = (event: Event): void => {
    handler(event as HTMLElementEventMap[K]);
  };
  target.addEventListener(type, listener);
  return () => {
    target.removeEventListener(type, listener);
  };
}

export function onMedia(query: MediaQueryList, handler: () => void): () => void {
  const listener = (): void => {
    handler();
  };
  query.addEventListener("change", listener);
  return () => {
    query.removeEventListener("change", listener);
  };
}

export function svgEl<K extends keyof SVGElementTagNameMap>(
  tag: K,
  attrs: Record<string, string>,
): SVGElementTagNameMap[K] {
  const element = document.createElementNS(SVG_NS, tag);
  for (const [key, value] of Object.entries(attrs)) {
    element.setAttribute(key, value);
  }
  return element;
}

export function isTextEntry(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) {
    return false;
  }
  if (target.isContentEditable) {
    return true;
  }
  return (
    target instanceof HTMLInputElement ||
    target instanceof HTMLTextAreaElement ||
    target instanceof HTMLSelectElement
  );
}

export function focusWithoutScroll(element: HTMLElement): void {
  element.focus({ preventScroll: true });
}

export function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}
