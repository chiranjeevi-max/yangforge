/** The `?` sheet: a real dialog, two columns, no scrolling at desktop size. */

import { openDialog } from "../ui/dialog.ts";
import { el } from "../util/dom.ts";

interface ShortcutRow {
  keys: readonly string[];
  action: string;
}

const ROWS: readonly ShortcutRow[] = [
  { keys: ["\u2318K"], action: "command palette" },
  { keys: ["?"], action: "this sheet" },
  { keys: ["g", "s"], action: "schema" },
  { keys: ["g", "v"], action: "validate" },
  { keys: ["g", "d"], action: "diff" },
  { keys: ["g", "t"], action: "telemetry" },
  { keys: ["g", "m"], action: "modules" },
  { keys: ["m"], action: "mute interface audio" },
  { keys: ["0"], action: "fit the schema tree" },
  { keys: ["1"], action: "one to one on the selection" },
  { keys: ["+", "\u2212"], action: "zoom the schema tree" },
  { keys: ["\u2190", "\u2191", "\u2192", "\u2193"], action: "pan the schema canvas" },
  { keys: ["enter"], action: "expand or collapse the selected node" },
  { keys: ["esc"], action: "clear selection or close a dialog" },
  { keys: ["tab"], action: "move focus" },
  { keys: ["\u21b5"], action: "accept the completion or run the command" },
];

function column(rows: readonly ShortcutRow[]): HTMLElement {
  const box = el("div", { class: "shortcut-column" });
  for (const row of rows) {
    const line = el("div", { class: "shortcut-row" });
    const keys = el("span", { class: "shortcut-keys" });
    for (const key of row.keys) {
      keys.append(el("kbd", { class: "kbd", text: key }));
    }
    line.append(keys, el("span", { class: "shortcut-action", text: row.action }));
    box.append(line);
  }
  return box;
}

export function openShortcuts(): void {
  const content = el("div", { class: "shortcuts" });
  const columns = el("div", { class: "shortcut-columns" });
  const half = Math.ceil(ROWS.length / 2);
  columns.append(column(ROWS.slice(0, half)), column(ROWS.slice(half)));
  content.append(columns);
  content.append(
    el("p", {
      class: "shortcuts-note",
      text: "shortcuts are ignored while a text field has focus, or while a modifier is held. g jumps start a 900 ms chord.",
    }),
  );
  openDialog({
    title: "keyboard shortcuts",
    content,
    className: "shortcuts-dialog",
  });
}
