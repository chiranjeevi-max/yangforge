/** The fixed-row window shared by the schema mirror and the gNMI event log. */

export interface RowWindow {
  /** First row to render, inclusive. */
  start: number;
  /** One past the last row to render. */
  end: number;
}

/** Rows intersecting the viewport, padded by `overscan` on both sides. */
export function rowWindow(
  scrollTop: number,
  viewport: number,
  rowHeight: number,
  total: number,
  overscan: number,
): RowWindow {
  const start = Math.max(0, Math.floor(scrollTop / rowHeight) - overscan);
  const end = Math.min(total, Math.ceil((scrollTop + viewport) / rowHeight) + overscan);
  return { start, end };
}
