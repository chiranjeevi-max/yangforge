/** Buttons. A real `<button>`, a verb label, and an optional leading icon. */

import { el } from "../util/dom.ts";
import type { IconName } from "./icon";
import { icon } from "./icon.ts";

export interface ButtonOptions {
  className?: string;
  disabled?: boolean;
  title?: string;
  ariaPressed?: boolean;
}

export function iconButton(
  iconName: IconName,
  label: string,
  onClick: () => void,
  options: ButtonOptions = {},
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
  label?: string,
): HTMLElement {
  const element = el("div", {
    class: "segmented",
    role: "group",
    ...(label === undefined ? {} : { ariaLabel: label }),
  });
  let activeButton: HTMLButtonElement | undefined;
  for (const item of items) {
    const pressed = item.value === active;
    const itemButton = el("button", {
      class: "seg-item",
      type: "button",
      text: item.label,
      ariaPressed: pressed,
    });
    if (pressed) {
      activeButton = itemButton;
    }
    itemButton.addEventListener("click", () => {
      if (activeButton !== itemButton) {
        activeButton?.setAttribute("aria-pressed", "false");
        itemButton.setAttribute("aria-pressed", "true");
        activeButton = itemButton;
      }
      onPick(item.value);
    });
    element.append(itemButton);
  }
  return element;
}
