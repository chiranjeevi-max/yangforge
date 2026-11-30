/** Buttons. A real `<button>`, a verb label, and an optional leading icon. */

import { el } from "../util/dom.ts";
import type { IconName } from "./icon";
import { icon } from "./icon.ts";

export type ButtonVariant = "default" | "primary" | "ghost";

export interface ButtonOptions {
  variant?: ButtonVariant;
  className?: string;
  disabled?: boolean;
  title?: string;
  ariaPressed?: boolean;
  iconName?: IconName;
}

function variantClass(variant: ButtonVariant): string {
  if (variant === "primary") {
    return "btn btn-primary";
  }
  if (variant === "ghost") {
    return "btn btn-ghost";
  }
  return "btn";
}

export function button(
  label: string,
  onClick: () => void,
  options: ButtonOptions = {},
): HTMLButtonElement {
  const classes = options.className === undefined
    ? variantClass(options.variant ?? "default")
    : `${variantClass(options.variant ?? "default")} ${options.className}`;
  const element = el("button", {
    class: classes,
    type: "button",
    text: label,
    ...(options.disabled === undefined ? {} : { disabled: options.disabled }),
    ...(options.title === undefined ? {} : { title: options.title }),
    ...(options.ariaPressed === undefined ? {} : { ariaPressed: options.ariaPressed }),
  });
  if (options.iconName !== undefined) {
    element.prepend(icon(options.iconName));
  }
  element.addEventListener("click", (event) => {
    event.preventDefault();
    onClick();
  });
  return element;
}

export function iconButton(
  iconName: IconName,
  label: string,
  onClick: () => void,
  options: Omit<ButtonOptions, "iconName"> = {},
): HTMLButtonElement {
  const classes = options.className === undefined
    ? "btn btn-icon"
    : `btn btn-icon ${options.className}`;
  const element = el("button", {
    class: classes,
    type: "button",
    ariaLabel: label,
    title: options.title ?? label,
    ...(options.disabled === undefined ? {} : { disabled: options.disabled }),
    ...(options.ariaPressed === undefined ? {} : { ariaPressed: options.ariaPressed }),
  });
  element.append(icon(iconName));
  element.addEventListener("click", (event) => {
    event.preventDefault();
    onClick();
  });
  return element;
}

export function segmented<T extends string>(
  items: readonly { value: T; label: string }[],
  active: T,
  onPick: (value: T) => void,
): { element: HTMLElement; setActive(value: T): void } {
  const element = el("div", { class: "segmented", role: "group" });
  const buttons = new Map<T, HTMLButtonElement>();
  for (const item of items) {
    const itemButton = el("button", {
      class: "seg-item",
      type: "button",
      text: item.label,
      ariaPressed: item.value === active,
    });
    itemButton.addEventListener("click", () => {
      onPick(item.value);
    });
    buttons.set(item.value, itemButton);
    element.append(itemButton);
  }
  return {
    element,
    setActive(value) {
      for (const [key, itemButton] of buttons) {
        itemButton.setAttribute("aria-pressed", String(key === value));
      }
    },
  };
}
