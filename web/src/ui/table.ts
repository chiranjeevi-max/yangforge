/**
 * A table with a sticky head, a bounded scroll box, and an empty row that
 * names what is missing. Rows are built by the view so each cell can carry its
 * own semantics.
 */

import { el } from "../util/dom.ts";

export interface ColumnSpec {
  label: string;
  className?: string;
  width?: string;
  align?: "left" | "right";
  /**
   * Pins the column to the left edge while the table scrolls horizontally.
   * One sticky column per table; it carries the row's identity.
   */
  sticky?: boolean;
}

export interface TableOptions {
  label: string;
  columns: readonly ColumnSpec[];
  empty: string;
  className?: string;
}

export interface TableHandle {
  element: HTMLElement;
  tbody: HTMLElement;
  setRows(rows: readonly HTMLElement[]): void;
  setEmpty(message: string): void;
}

export function createTable(options: TableOptions): TableHandle {
  const wrapper = el("div", {
    class: options.className === undefined
      ? "table-scroll"
      : `table-scroll ${options.className}`,
    tabIndex: 0,
    role: "group",
    ariaLabel: `${options.label} scroll region`,
  });
  const table = el("table", {
    class: "data-table",
    ariaLabel: options.label,
  });
  const stickyIndex = options.columns.findIndex((column) => column.sticky === true);
  const thead = el("thead");
  const headRow = el("tr");
  for (const column of options.columns) {
    const classes = [
      column.className === undefined ? `col-${column.align ?? "left"}` : column.className,
    ];
    if (column.sticky === true) {
      classes.push("col-sticky");
    }
    const cell = el("th", {
      class: classes.join(" "),
      text: column.label,
      attrs: {
        scope: "col",
        ...(column.width === undefined ? {} : { style: `width:${column.width}` }),
      },
    });
    headRow.append(cell);
  }
  thead.append(headRow);
  const tbody = el("tbody");
  table.append(thead, tbody);
  wrapper.append(table);
  const colCount = options.columns.length;

  // The wrapper is a focusable scroll region. Rows keep their own tab stops,
  // so arrows and page keys scroll the frame no matter which row has focus.
  wrapper.addEventListener("keydown", (event) => {
    if (event.target instanceof HTMLInputElement || event.target instanceof HTMLSelectElement) {
      return;
    }
    switch (event.key) {
      case "ArrowLeft":
        wrapper.scrollLeft -= 64;
        break;
      case "ArrowRight":
        wrapper.scrollLeft += 64;
        break;
      case "PageDown":
        wrapper.scrollTop += Math.max(28, wrapper.clientHeight - 28);
        break;
      case "PageUp":
        wrapper.scrollTop -= Math.max(28, wrapper.clientHeight - 28);
        break;
      default:
        return;
    }
    event.preventDefault();
  });

  const setRows = (rows: readonly HTMLElement[]): void => {
    if (stickyIndex >= 0) {
      for (const row of rows) {
        const cell = row.children[stickyIndex];
        if (cell instanceof HTMLElement) {
          cell.classList.add("col-sticky");
        }
      }
    }
    tbody.replaceChildren(...rows);
    if (rows.length === 0) {
      setEmpty(options.empty);
    }
  };

  const setEmpty = (message: string): void => {
    const row = el("tr", { class: "empty-row" });
    row.append(
      el("td", {
        class: "empty-cell",
        text: message,
        colSpan: colCount,
      }),
    );
    tbody.replaceChildren(row);
  };

  setEmpty(options.empty);
  return { element: wrapper, tbody, setRows, setEmpty };
}
