/**
 * Light/dark theme. An explicit choice is persisted; without one the theme
 * follows `prefers-color-scheme` live. The resolved theme is always written to
 * `<html data-theme>` so CSS and the canvas palettes read one source.
 */

import { readStored, STORAGE_KEYS, writeStored } from "../util/storage.ts";

export type Theme = "light" | "dark";

export const THEME_EVENT = "yangforge:theme";

function isTheme(value: unknown): value is Theme {
  return value === "light" || value === "dark";
}

function systemTheme(): Theme {
  return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}

let explicit: Theme | null = null;

function apply(theme: Theme): void {
  const root = document.documentElement;
  if (root.dataset["theme"] === theme) {
    return;
  }
  root.dataset["theme"] = theme;
  document.dispatchEvent(new CustomEvent(THEME_EVENT, { detail: theme }));
}

export function currentTheme(): Theme {
  const value = document.documentElement.dataset["theme"];
  return isTheme(value) ? value : systemTheme();
}

export function initTheme(): void {
  const stored = readStored<Theme | null>(
    STORAGE_KEYS.theme,
    null,
    (value): value is Theme | null => value === null || isTheme(value),
  );
  explicit = stored;
  apply(stored ?? systemTheme());
  window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => {
    if (explicit === null) {
      apply(systemTheme());
    }
  });
}

export function toggleTheme(): Theme {
  const next: Theme = currentTheme() === "dark" ? "light" : "dark";
  explicit = next;
  writeStored(STORAGE_KEYS.theme, next);
  apply(next);
  return next;
}

export function onThemeChange(listener: (theme: Theme) => void): () => void {
  const handler = (): void => {
    listener(currentTheme());
  };
  document.addEventListener(THEME_EVENT, handler);
  return () => {
    document.removeEventListener(THEME_EVENT, handler);
  };
}
