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
  });
  const table = el("table", {
    class: "data-table",
    ariaLabel: options.label,
  });
  const thead = el("thead");
  const headRow = el("tr");
  for (const column of options.columns) {
    const cell = el("th", {
      class: column.className === undefined
        ? `col-${column.align ?? "left"}`
        : column.className,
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

  const setRows = (rows: readonly HTMLElement[]): void => {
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
