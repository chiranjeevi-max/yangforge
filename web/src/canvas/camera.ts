/**
 * Camera for the schema tree: `{x, y, scale}` in CSS pixels, scale clamped to
 * [0.1, 4]. Wheel zoom anchors under the cursor, pan has no inertia, `0` fits,
 * `1` is 1:1. Fit and centring settle over 160 ms; reduced motion is instant.
 */

import { on } from "../util/dom.ts";
import { prefersReducedMotion } from "./dpr.ts";

export const MIN_SCALE = 0.1;
export const MAX_SCALE = 4;

export interface Camera {
  x: number;
  y: number;
  scale: number;
}

export interface Size {
  width: number;
  height: number;
}

export interface Bounds {
  minX: number;
  minY: number;
  maxX: number;
  maxY: number;
}

export interface CameraOptions {
  host: HTMLElement;
  getSize(): Size;
  onChange(): void;
  onScale(scale: number): void;
}

interface Tween {
  active: boolean;
  fromX: number;
  fromY: number;
  fromScale: number;
  toX: number;
  toY: number;
  toScale: number;
  start: number;
  duration: number;
}

export interface CameraController {
  camera: Camera;
  setBounds(bounds: Bounds | null): void;
  fit(padding?: number, animate?: boolean): void;
  setView(x: number, y: number, scale: number): void;
  animateTo(x: number, y: number, scale: number): void;
  zoomAt(screenX: number, screenY: number, factor: number): void;
  panBy(dx: number, dy: number): void;
  centreOn(worldX: number, worldY: number, scale: number): void;
  settle(nowMs: number): boolean;
  isSettling(): boolean;
  wasDragged(): boolean;
  screenToWorld(screenX: number, screenY: number): { x: number; y: number };
  worldToScreen(worldX: number, worldY: number): { x: number; y: number };
  dispose(): void;
}

export function clampScale(scale: number): number {
  if (!Number.isFinite(scale)) {
    return 1;
  }
  return Math.min(MAX_SCALE, Math.max(MIN_SCALE, scale));
}

const TWEEN_MS = 160;

export function createCameraController(options: CameraOptions): CameraController {
  const camera: Camera = { x: 0, y: 0, scale: 1 };
  let bounds: Bounds | null = null;
  let dragPointer: number | null = null;
  let lastX = 0;
  let lastY = 0;
  let dragged = false;
  let announced = camera.scale;
  const tween: Tween = {
    active: false,
    fromX: 0,
    fromY: 0,
    fromScale: 1,
    toX: 0,
    toY: 0,
    toScale: 1,
    start: 0,
    duration: TWEEN_MS,
  };

  const notifyScale = (): void => {
    if (Math.abs(camera.scale - announced) < 0.0005) {
      return;
    }
    announced = camera.scale;
    options.onScale(camera.scale);
  };

  const changed = (): void => {
    notifyScale();
    options.onChange();
  };

  const moveTo = (x: number, y: number, scale: number, animate: boolean): void => {
    if (!animate || prefersReducedMotion()) {
      camera.x = x;
      camera.y = y;
      camera.scale = scale;
      tween.active = false;
      changed();
      return;
    }
    tween.active = true;
    tween.fromX = camera.x;
    tween.fromY = camera.y;
    tween.fromScale = camera.scale;
    tween.toX = x;
    tween.toY = y;
    tween.toScale = scale;
    tween.start = performance.now();
    tween.duration = TWEEN_MS;
    changed();
  };

  const fit = (padding = 40, animate = true): void => {
    const size = options.getSize();
    if (bounds === null) {
      moveTo(0, 0, 1, animate);
      return;
    }
    if (size.width <= 0 || size.height <= 0) {
      return;
    }
    const width = Math.max(1, bounds.maxX - bounds.minX);
    const height = Math.max(1, bounds.maxY - bounds.minY);
    const usableWidth = Math.max(32, size.width - padding * 2);
    const usableHeight = Math.max(32, size.height - padding * 2);
    const scale = clampScale(Math.min(usableWidth / width, usableHeight / height));
    const x = (size.width - width * scale) / 2 - bounds.minX * scale;
    const y = (size.height - height * scale) / 2 - bounds.minY * scale;
    moveTo(x, y, scale, animate);
  };

  const zoomAt = (screenX: number, screenY: number, factor: number): void => {
    const next = clampScale(camera.scale * factor);
    if (next === camera.scale) {
      return;
    }
    tween.active = false;
    const ratio = next / camera.scale;
    camera.x = screenX - (screenX - camera.x) * ratio;
    camera.y = screenY - (screenY - camera.y) * ratio;
    camera.scale = next;
    changed();
  };

  const wheel = (event: WheelEvent): void => {
    event.preventDefault();
    const unit = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? 400 : 1;
    const factor = Math.exp(-event.deltaY * unit * 0.0015);
    const rect = options.host.getBoundingClientRect();
    zoomAt(event.clientX - rect.left, event.clientY - rect.top, factor);
  };

  const pointerDown = (event: PointerEvent): void => {
    if (event.button !== 0) {
      return;
    }
    dragPointer = event.pointerId;
    lastX = event.clientX;
    lastY = event.clientY;
    dragged = false;
    tween.active = false;
    options.host.classList.add("is-panning");
    try {
      options.host.setPointerCapture(event.pointerId);
    } catch {
      // Synthetic events have no capture target; the host still sees moves.
    }
  };

  const pointerMove = (event: PointerEvent): void => {
    if (dragPointer === null || event.pointerId !== dragPointer) {
      return;
    }
    const dx = event.clientX - lastX;
    const dy = event.clientY - lastY;
    lastX = event.clientX;
    lastY = event.clientY;
    if (dx === 0 && dy === 0) {
      return;
    }
    if (Math.abs(dx) + Math.abs(dy) > 2) {
      dragged = true;
    }
    camera.x += dx;
    camera.y += dy;
    changed();
  };

  const endDrag = (event: PointerEvent): void => {
    if (dragPointer === null || event.pointerId !== dragPointer) {
      return;
    }
    dragPointer = null;
    options.host.classList.remove("is-panning");
    if (options.host.hasPointerCapture(event.pointerId)) {
      options.host.releasePointerCapture(event.pointerId);
    }
  };

  const doubleClick = (event: MouseEvent): void => {
    event.preventDefault();
    fit(40, true);
  };

  const disposers = [
    on(options.host, "pointerdown", pointerDown),
    on(options.host, "pointermove", pointerMove),
    on(options.host, "pointerup", endDrag),
    on(options.host, "pointercancel", endDrag),
    on(options.host, "dblclick", doubleClick),
  ];
  options.host.addEventListener("wheel", wheel, { passive: false });
  disposers.push(() => {
    options.host.removeEventListener("wheel", wheel);
  });

  return {
    camera,
    setBounds(next) {
      bounds = next;
    },
    fit,
    setView(x, y, scale) {
      tween.active = false;
      camera.x = x;
      camera.y = y;
      camera.scale = clampScale(scale);
      changed();
    },
    animateTo(x, y, scale) {
      moveTo(x, y, clampScale(scale), true);
    },
    zoomAt,
    panBy(dx, dy) {
      if (dx === 0 && dy === 0) {
        return;
      }
      tween.active = false;
      camera.x += dx;
      camera.y += dy;
      changed();
    },
    centreOn(worldX, worldY, scale) {
      const size = options.getSize();
      moveTo(
        size.width / 2 - worldX * scale,
        size.height / 2 - worldY * scale,
        clampScale(scale),
        true,
      );
    },
    settle(nowMs) {
      if (!tween.active) {
        return false;
      }
      const elapsed = Math.max(0, nowMs - tween.start);
      const t = Math.min(1, elapsed / Math.max(1, tween.duration));
      const eased = 1 - (1 - t) * (1 - t) * (1 - t);
      camera.x = tween.fromX + (tween.toX - tween.fromX) * eased;
      camera.y = tween.fromY + (tween.toY - tween.fromY) * eased;
      camera.scale = tween.fromScale + (tween.toScale - tween.fromScale) * eased;
      if (t >= 1) {
        tween.active = false;
        camera.x = tween.toX;
        camera.y = tween.toY;
        camera.scale = tween.toScale;
      }
      changed();
      return tween.active;
    },
    isSettling() {
      return tween.active;
    },
    wasDragged() {
      return dragged;
    },
    screenToWorld(screenX, screenY) {
      return {
        x: (screenX - camera.x) / camera.scale,
        y: (screenY - camera.y) / camera.scale,
      };
    },
    worldToScreen(worldX, worldY) {
      return {
        x: worldX * camera.scale + camera.x,
        y: worldY * camera.scale + camera.y,
      };
    },
    dispose() {
      for (const dispose of disposers) {
        dispose();
      }
      options.host.classList.remove("is-panning");
    },
  };
}
