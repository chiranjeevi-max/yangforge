/**
 * One DPR-correct canvas surface per scene. The backing store is
 * `css * min(devicePixelRatio, 2)`, every invalidation is coalesced into one
 * rAF, and a `resolution` matchMedia listener re-arms after every change so a
 * window dragged across monitors is re-measured. The frame object is reused.
 */

export const DPR_CAP = 2;

export interface CanvasSize {
  width: number;
  height: number;
  dpr: number;
}

export interface CanvasFrame {
  ctx: CanvasRenderingContext2D;
  width: number;
  height: number;
  dpr: number;
}

export type DrawListener = (frame: CanvasFrame) => void;
export type ResizeListener = (size: CanvasSize) => void;

export interface CanvasHost {
  root: HTMLDivElement;
  canvas: HTMLCanvasElement;
  ctx: CanvasRenderingContext2D;
  refresh(): void;
  requestDraw(): void;
  onDraw(listener: DrawListener): () => void;
  onResize(listener: ResizeListener): () => void;
  size(): CanvasSize;
  lastFrameMs(): number;
  dispose(): void;
}

const EMPTY_SIZE: CanvasSize = { width: 0, height: 0, dpr: 1 };

export interface CanvasHostOptions {
  className: string;
  label: string;
  keys?: string;
}

function clampDpr(dpr: number): number {
  if (!Number.isFinite(dpr) || dpr <= 0) {
    return 1;
  }
  return Math.min(DPR_CAP, dpr);
}

export function prefersReducedMotion(): boolean {
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

export function createCanvasHost(options: CanvasHostOptions): CanvasHost {
  const root = document.createElement("div");
  root.className = `canvas-surface-host ${options.className}`;
  root.tabIndex = 0;
  root.setAttribute("role", "group");
  root.setAttribute(
    "aria-label",
    options.keys === undefined ? options.label : `${options.label}; ${options.keys}`,
  );

  const canvas = document.createElement("canvas");
  canvas.className = "canvas-surface";
  canvas.setAttribute("aria-hidden", "true");
  root.append(canvas);

  const motionMedia = window.matchMedia("(prefers-reduced-motion: reduce)");
  const syncMotion = (): void => {
    root.dataset["motion"] = motionMedia.matches ? "reduced" : "full";
  };
  syncMotion();
  motionMedia.addEventListener("change", syncMotion);

  const context = canvas.getContext("2d", { alpha: true });
  if (context === null) {
    throw new Error("the browser refused a 2d canvas context");
  }
  const ctx = context;

  let current: CanvasSize = EMPTY_SIZE;
  let frameHandle: number | null = null;
  let measureHandle: number | null = null;
  let disposed = false;
  let lastFrameMs = 0;
  let resolutionMedia: MediaQueryList | null = null;

  const drawListeners: DrawListener[] = [];
  const resizeListeners: ResizeListener[] = [];
  const frame: CanvasFrame = { ctx, width: 0, height: 0, dpr: 1 };

  const measure = (): void => {
    if (disposed) {
      return;
    }
    const width = root.clientWidth;
    const height = root.clientHeight;
    const dpr = clampDpr(window.devicePixelRatio);
    if (width <= 0 || height <= 0) {
      current = { width: 0, height: 0, dpr };
      delete root.dataset["measured"];
      return;
    }
    const backingWidth = Math.max(1, Math.round(width * dpr));
    const backingHeight = Math.max(1, Math.round(height * dpr));
    if (canvas.width !== backingWidth || canvas.height !== backingHeight) {
      canvas.width = backingWidth;
      canvas.height = backingHeight;
    }
    root.dataset["measured"] = `${String(width)}x${String(height)}@${String(dpr)}`;
    const changed = width !== current.width || height !== current.height || dpr !== current.dpr;
    current = { width, height, dpr };
    if (changed) {
      for (let index = 0; index < resizeListeners.length; index += 1) {
        resizeListeners[index]?.(current);
      }
    }
  };

  const draw = (): void => {
    frameHandle = null;
    if (disposed || current.width <= 0 || current.height <= 0) {
      return;
    }
    const started = performance.now();
    ctx.setTransform(current.dpr, 0, 0, current.dpr, 0, 0);
    ctx.clearRect(0, 0, current.width, current.height);
    frame.width = current.width;
    frame.height = current.height;
    frame.dpr = current.dpr;
    for (let index = 0; index < drawListeners.length; index += 1) {
      drawListeners[index]?.(frame);
    }
    lastFrameMs = performance.now() - started;
  };

  const requestDraw = (): void => {
    if (disposed || frameHandle !== null) {
      return;
    }
    frameHandle = window.requestAnimationFrame(draw);
  };

  const queueMeasure = (): void => {
    if (disposed || measureHandle !== null) {
      return;
    }
    measureHandle = window.requestAnimationFrame(() => {
      measureHandle = null;
      measure();
      requestDraw();
    });
  };

  const armResolution = (): void => {
    resolutionMedia?.removeEventListener("change", onResolutionChange);
    const dpr = window.devicePixelRatio;
    resolutionMedia = window.matchMedia(`(resolution: ${String(dpr)}dppx)`);
    resolutionMedia.addEventListener("change", onResolutionChange);
  };

  function onResolutionChange(): void {
    if (disposed) {
      return;
    }
    armResolution();
    queueMeasure();
  }

  const observer = new ResizeObserver(() => {
    queueMeasure();
  });
  observer.observe(root);
  armResolution();
  measure();
  requestDraw();

  return {
    root,
    canvas,
    ctx,
    refresh() {
      measure();
      requestDraw();
    },
    requestDraw,
    onDraw(listener) {
      drawListeners.push(listener);
      return () => {
        const index = drawListeners.indexOf(listener);
        if (index >= 0) {
          drawListeners.splice(index, 1);
        }
      };
    },
    onResize(listener) {
      resizeListeners.push(listener);
      return () => {
        const index = resizeListeners.indexOf(listener);
        if (index >= 0) {
          resizeListeners.splice(index, 1);
        }
      };
    },
    size() {
      return current;
    },
    lastFrameMs() {
      return lastFrameMs;
    },
    dispose() {
      disposed = true;
      observer.disconnect();
      resolutionMedia?.removeEventListener("change", onResolutionChange);
      motionMedia.removeEventListener("change", syncMotion);
      if (frameHandle !== null) {
        window.cancelAnimationFrame(frameHandle);
        frameHandle = null;
      }
      if (measureHandle !== null) {
        window.cancelAnimationFrame(measureHandle);
        measureHandle = null;
      }
      drawListeners.length = 0;
      resizeListeners.length = 0;
      root.remove();
    },
  };
}
