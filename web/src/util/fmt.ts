/**
 * Display formatting. Every number renders with tabular figures; paths keep
 * their discriminating tail, and wire values keep a canonical width so an
 * inspector never guesses at case or separators.
 */

const THIN_SPACE = "\u2009";

export function shortId(id: string): string {
  const text = id.startsWith("sha256:") ? id.slice("sha256:".length) : id;
  const hex = text.replace(/[^0-9a-f]/gi, "").toLowerCase();
  return hex.length >= 12 ? hex.slice(0, 12) : text.slice(0, 12);
}

export function formatCount(value: number): string {
  const safe = Number.isFinite(value) ? Math.trunc(value) : 0;
  const sign = safe < 0 ? "-" : "";
  const digits = Math.abs(safe).toString();
  let grouped = "";
  for (let index = 0; index < digits.length; index += 1) {
    if (index > 0 && (digits.length - index) % 3 === 0) {
      grouped += THIN_SPACE;
    }
    grouped += digits[index] ?? "";
  }
  return `${sign}${grouped}`;
}

export function plural(count: number, singular: string, many: string): string {
  return `${formatCount(count)} ${count === 1 ? singular : many}`;
}

export function formatBytes(bytes: number): string {
  const safe = Number.isFinite(bytes) ? Math.max(0, bytes) : 0;
  if (safe < 1024) {
    return `${safe.toFixed(0)} B`;
  }
  const units = ["KiB", "MiB", "GiB"] as const;
  let value = safe / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value.toFixed(value < 10 ? 1 : 0)} ${units[unit] ?? "KiB"}`;
}

export function formatDpr(dpr: number): string {
  return `${dpr.toFixed(dpr % 1 === 0 ? 0 : 1)}\u00d7`;
}

export function formatMs(value: number): string {
  const safe = Number.isFinite(value) ? Math.max(0, value) : 0;
  if (safe < 1) {
    return `${safe.toFixed(2)} ms`;
  }
  if (safe < 10) {
    return `${safe.toFixed(1)} ms`;
  }
  return `${safe.toFixed(0)} ms`;
}

/** UTC instants from the simulated clock, never wall time. */
export function formatTimestamp(ns: number): string {
  const safe = Number.isFinite(ns) ? Math.max(0, Math.trunc(ns)) : 0;
  const millis = Math.floor(safe / 1_000_000);
  const date = new Date(millis);
  const year = date.getUTCFullYear();
  const month = String(date.getUTCMonth() + 1).padStart(2, "0");
  const day = String(date.getUTCDate()).padStart(2, "0");
  const hours = String(date.getUTCHours()).padStart(2, "0");
  const minutes = String(date.getUTCMinutes()).padStart(2, "0");
  const seconds = String(date.getUTCSeconds()).padStart(2, "0");
  const millisText = String(date.getUTCMilliseconds()).padStart(3, "0");
  return `${String(year)}-${month}-${day} ${hours}:${minutes}:${seconds}.${millisText}Z`;
}

export function formatClockTime(ns: number): string {
  return formatTimestamp(ns).slice(11);
}

export function formatInterval(ms: number): string {
  if (!Number.isFinite(ms) || ms <= 0) {
    return "\u2014";
  }
  if (ms % 60_000 === 0) {
    return `${String(ms / 60_000)}m`;
  }
  if (ms % 1_000 === 0) {
    return `${String(ms / 1_000)}s`;
  }
  return `${String(ms)}ms`;
}

export function middleText(text: string, maxChars: number): string {
  if (maxChars <= 1 || text.length <= maxChars) {
    return text;
  }
  const keep = Math.max(2, maxChars - 1);
  const head = Math.ceil(keep * 0.45);
  const tail = keep - head;
  return `${text.slice(0, head)}\u2026${text.slice(text.length - tail)}`;
}

/** Keeps the module and the last two path segments when it has to cut. */
export function middlePathText(path: string, maxChars: number): string {
  if (path.length <= maxChars) {
    return path;
  }
  const segments = path.split("/");
  const tail: string[] = [];
  let length = 0;
  for (let index = segments.length - 1; index >= 0; index -= 1) {
    const segment = segments[index] ?? "";
    const next = length + segment.length + 1;
    if (tail.length >= 2 && next > maxChars) {
      break;
    }
    tail.unshift(segment);
    length = next;
  }
  if (length < maxChars) {
    return `\u2026/${tail.join("/")}`;
  }
  const last = segments[segments.length - 1] ?? "";
  const one = `\u2026/${last}`;
  if (one.length <= maxChars) {
    return one;
  }
  return `\u2026/${middleText(last, Math.max(2, maxChars - 2))}`;
}

/** RFC 6901 pointer tail: the value, field, and owning key stay visible. */
export function middlePointer(pointer: string, maxChars: number): string {
  if (pointer.length <= maxChars) {
    return pointer;
  }
  const segments = pointer.split("/");
  const tail: string[] = [];
  let length = 0;
  for (let index = segments.length - 1; index >= 0; index -= 1) {
    const segment = segments[index] ?? "";
    const next = length + segment.length + 1;
    if (tail.length >= 2 && next > maxChars) {
      break;
    }
    tail.unshift(segment);
    length = next;
  }
  return `\u2026/${tail.join("/")}`;
}

/** A gNMI path keeps its origin and its final element plus key. */
export function shortenGnmiPath(path: string, maxChars: number): string {
  if (path.length <= maxChars) {
    return path;
  }
  const colon = path.indexOf(":");
  const origin = colon > 0 ? `${path.slice(0, colon)}:` : "";
  const rest = colon > 0 ? path.slice(colon + 1) : path;
  const slash = rest.lastIndexOf("/");
  const tail = slash < 0 ? rest : rest.slice(slash + 1);
  if (origin.length + tail.length + 2 <= maxChars) {
    return `${origin}\u2026/${tail}`;
  }
  return middleText(path, maxChars);
}

export function formatYangName(name: string, module: string | null): string {
  if (module === null || module.length === 0) {
    return name;
  }
  return `${module}:${name}`;
}

export function formatLineColumn(line: number | null, column: number | null): string {
  if (line === null || line <= 0) {
    return "\u2014";
  }
  return column === null || column <= 0
    ? `${String(line)}`
    : `${String(line)}:${String(column)}`;
}

export function formatMac(value: string): string {
  const text = value.trim();
  const colon = /^[0-9a-f]{2}(:[0-9a-f]{2}){5}$/i;
  const hyphen = /^[0-9a-f]{2}(-[0-9a-f]{2}){5}$/i;
  if (!colon.test(text) && !hyphen.test(text)) {
    return text;
  }
  const octets: string[] = [];
  for (let index = 0; index < 12; index += 2) {
    octets.push(text.replace(/[:-]/g, "").slice(index, index + 2).toUpperCase());
  }
  return octets.join(":");
}

export function formatCidr(value: string): string {
  const text = value.trim();
  if (/^\d{1,3}(\.\d{1,3}){3}\/\d{1,3}$/.test(text)) {
    return text;
  }
  if (/^[0-9a-f:.]+\/\d{1,3}$/i.test(text)) {
    return text.toLowerCase();
  }
  return text;
}

export function formatVlanId(value: string): string {
  const text = value.trim();
  return /^\d{1,4}$/.test(text) ? text : value;
}

export function formatMtu(value: string): string {
  const text = value.trim();
  return /^\d{1,5}$/.test(text) ? `${text} B` : value;
}

export function formatPercent(value: number): string {
  if (!Number.isFinite(value)) {
    return "\u2014";
  }
  return `${value.toFixed(value < 10 ? 1 : 0)}%`;
}

export function formatRate(count: number, elapsedMs: number): string {
  if (!Number.isFinite(elapsedMs) || elapsedMs <= 0) {
    return "\u2014";
  }
  return `${formatCount(Math.round((count * 1000) / elapsedMs))}/s`;
}

export function formatCountShort(value: number): string {
  const safe = Number.isFinite(value) ? Math.max(0, Math.trunc(value)) : 0;
  if (safe < 1000) {
    return String(safe);
  }
  if (safe < 1_000_000) {
    return `${(safe / 1000).toFixed(safe < 10_000 ? 1 : 0)}k`;
  }
  return `${(safe / 1_000_000).toFixed(1)}M`;
}

export function formatValue(value: unknown): string {
  if (value === null || value === undefined) {
    return "null";
  }
  if (typeof value === "string") {
    return value;
  }
  if (typeof value === "number" || typeof value === "boolean") {
    return String(value);
  }
  try {
    return JSON.stringify(value) ?? "[unserialisable]";
  } catch {
    return "[unserialisable]";
  }
}

export function formatPointerSegment(segment: string): string {
  return segment.replace(/~/g, "~0").replace(/\//g, "~1");
}

export function joinPointer(base: string, segment: string): string {
  return `${base}/${formatPointerSegment(segment)}`;
}
