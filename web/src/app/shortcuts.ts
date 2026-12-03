/** The `?` sheet: a real dialog, two columns, no scrolling at desktop size. */

import { openDialog } from "../ui/dialog.ts";
import { el } from "../util/dom.ts";

interface ShortcutRow {
  keys: readonly string[];
  action: string;
}

const ROWS: readonly ShortcutRow[] = [
  { keys: ["\u2318K", "ctrl K"], action: "command palette (audio, theme, fixtures)" },
  { keys: ["?"], action: "this sheet" },
  { keys: ["g", "v"], action: "Validate" },
  { keys: ["g", "s"], action: "Schema" },
  { keys: ["g", "d"], action: "Diff" },
  { keys: ["g", "t"], action: "gNMI" },
  { keys: ["g", "m"], action: "Modules & Features" },
  { keys: ["\u2191", "\u2193"], action: "move through a list" },
  { keys: ["\u2190", "\u2192"], action: "collapse or expand a tree row" },
  { keys: ["enter"], action: "open the focused row" },
  { keys: ["\u2190", "\u2192"], action: "resize a focused split handle" },
  { keys: ["0", "1", "+", "\u2212"], action: "fit, 1:1, and zoom the schema graph" },
  { keys: ["esc"], action: "close a sheet, menu, or dialog" },
  { keys: ["tab"], action: "move focus" },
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
      text: "shortcuts other than \u2318K / ctrl K are ignored while a text field has focus, or while a modifier is held. g jumps start a 900 ms chord.",
    }),
  );
  openDialog({
    title: "Keyboard shortcuts",
    content,
    className: "shortcuts-dialog",
  });
}
