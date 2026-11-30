/**
 * Namespaced localStorage with a versioned envelope. A corrupt value, a version
 * mismatch, or a blocked storage API returns the caller's typed default, so a
 * stale bundle can never crash the shell on boot.
 */

const VERSION = 1;

export const STORAGE_KEYS = {
  view: "yangforge.v1.view",
  // Fixed by ARCHITECTURE: the version lives inside the envelope.
  mute: "yangforge.mute",
  validateFixture: "yangforge.v1.validate-fixture",
  diffPair: "yangforge.v1.diff-pair",
  telemetryPath: "yangforge.v1.telemetry-path",
  telemetryMode: "yangforge.v1.telemetry-mode",
} as const;

interface Envelope {
  v: number;
  value: unknown;
}

function readRaw(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

export function readStored<T>(
  key: string,
  fallback: T,
  accept: (value: unknown) => value is T,
): T {
  const raw = readRaw(key);
  if (raw === null) {
    return fallback;
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw) as unknown;
  } catch {
    return fallback;
  }
  if (typeof parsed !== "object" || parsed === null) {
    return fallback;
  }
  const envelope = parsed as Partial<Envelope>;
  if (envelope.v !== VERSION || !accept(envelope.value)) {
    return fallback;
  }
  return envelope.value;
}

export function writeStored(key: string, value: unknown): void {
  const envelope: Envelope = { v: VERSION, value };
  try {
    window.localStorage.setItem(key, JSON.stringify(envelope));
  } catch {
    // Storage quota or a private mode; the in-memory state stays authoritative.
  }
}

/** The mute key is a bare JSON boolean, as the architecture fixes it. */
export function readMuted(): boolean {
  const raw = readRaw(STORAGE_KEYS.mute);
  if (raw === null) {
    return false;
  }
  try {
    return JSON.parse(raw) === true;
  } catch {
    return false;
  }
}

export function writeMuted(muted: boolean): void {
  try {
    window.localStorage.setItem(STORAGE_KEYS.mute, JSON.stringify(muted));
  } catch {
    // The in-memory state remains authoritative.
  }
}
