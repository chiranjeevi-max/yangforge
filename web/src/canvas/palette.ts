/**
 * Canvas colours come from the `--canvas-*` CSS tokens. A surface reads them
 * into one CanvasPalette on mount and again on a theme change; draw loops only
 * ever index this object, so they allocate nothing and name no hex value.
 */

export interface CanvasPalette {
  bg: string;
  band: string;
  line: string;
  structure: string;
  node: string;
  nodeHover: string;
  ink: string;
  ink2: string;
  ink3: string;
  edgeActive: string;
  selected: string;
  sync: string;
  update: string;
  delete: string;
}

export const CANVAS_TOKENS: Readonly<Record<keyof CanvasPalette, string>> = {
  bg: "--canvas-bg",
  band: "--canvas-band",
  line: "--canvas-line",
  structure: "--canvas-structure",
  node: "--canvas-node",
  nodeHover: "--canvas-node-hover",
  ink: "--canvas-ink",
  ink2: "--canvas-ink-2",
  ink3: "--canvas-ink-3",
  edgeActive: "--canvas-edge-active",
  selected: "--canvas-selected",
  sync: "--canvas-sync",
  update: "--canvas-update",
  delete: "--canvas-delete",
};

/** Reads every canvas token from the computed style of `root`. */
export function readCanvasPalette(root: Element = document.documentElement): CanvasPalette {
  const style = getComputedStyle(root);
  const read = (key: keyof CanvasPalette): string => {
    const value = style.getPropertyValue(CANVAS_TOKENS[key]).trim();
    // A missing token falls back to the system text colour, never a literal.
    return value.length > 0 ? value : "CanvasText";
  };
  return {
    bg: read("bg"),
    band: read("band"),
    line: read("line"),
    structure: read("structure"),
    node: read("node"),
    nodeHover: read("nodeHover"),
    ink: read("ink"),
    ink2: read("ink2"),
    ink3: read("ink3"),
    edgeActive: read("edgeActive"),
    selected: read("selected"),
    sync: read("sync"),
    update: read("update"),
    delete: read("delete"),
  };
}
