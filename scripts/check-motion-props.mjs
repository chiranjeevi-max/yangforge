#!/usr/bin/env node
// Fails when CSS animates layout properties. Scans `web/src/**/*.css` and
// inline `<style>` in `web/index.html`; dependencies and the Vite build output
// are not project sources. Compositor-only properties and canvas animation are
// the only allowed motion sources.

import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { extname, join, relative } from "node:path";

const root = process.cwd();
const failures = [];
const layoutProperty = /^(width|height|top|left|right|bottom|margin(-.+)?|padding(-.+)?)$/;

function walk(directory) {
  if (!existsSync(directory)) return [];
  const files = [];
  for (const entry of readdirSync(directory)) {
    const path = join(directory, entry);
    const stats = statSync(path);
    if (stats.isDirectory()) {
      files.push(...walk(path));
    } else if (extname(path) === ".css" || extname(path) === ".html") {
      files.push(path);
    }
  }
  return files;
}

function lineOf(text, index) {
  return text.slice(0, index).split("\n").length;
}

function isLayoutProperty(property) {
  return layoutProperty.test(property.trim().toLowerCase());
}

function isDisabledValue(value) {
  const trimmed = value.trim().toLowerCase();
  return trimmed === "none" || /^0(\.0+)?(s|ms)?$/.test(trimmed);
}

function report(file, text, index, message) {
  failures.push(`${relative(root, file)}:${lineOf(text, index)} ${message}`);
}

function scanDeclarations(text, file, offset = 0) {
  const declaration = /([a-zA-Z-]+)\s*:\s*([^;{}]+)[;}]/g;
  for (const match of text.matchAll(declaration)) {
    const property = match[1];
    const value = match[2];
    if (isDisabledValue(value)) continue;
    const lower = property.toLowerCase();
    if (lower !== "transition" && lower !== "transition-property") continue;
    for (const token of value.split(/[,\s]+/)) {
      const candidate = token.trim().toLowerCase();
      if (candidate && isLayoutProperty(candidate)) {
        report(
          file,
          text,
          offset + (match.index ?? 0),
          `${lower} animates ${candidate}`,
        );
      }
    }
  }
}

function keyframeBlock(text, start) {
  const open = text.indexOf("{", start);
  if (open < 0) return null;
  let depth = 0;
  for (let index = open; index < text.length; index += 1) {
    const character = text[index];
    if (character === "{") depth += 1;
    if (character === "}") {
      depth -= 1;
      if (depth === 0) return { body: text.slice(open + 1, index), start: open + 1 };
    }
  }
  return null;
}

function scanKeyframes(text, file) {
  const atRule = /@keyframes\s+[A-Za-z0-9_-]+\s*/g;
  for (const match of text.matchAll(atRule)) {
    const block = keyframeBlock(text, (match.index ?? 0) + match[0].length);
    if (block === null) continue;
    const declaration = /([a-zA-Z-]+)\s*:\s*([^;{}]+)[;}]/g;
    for (const frame of block.body.matchAll(declaration)) {
      const property = frame[1].trim().toLowerCase();
      const value = frame[2].trim().toLowerCase();
      if (isLayoutProperty(property) && !isDisabledValue(value)) {
        report(
          file,
          text,
          block.start + (frame.index ?? 0),
          `@keyframes animates ${property}`,
        );
      }
    }
  }
}

function styleChunks(text, file) {
  if (!file.endsWith(".html")) return [{ content: text, offset: 0 }];
  const chunks = [];
  const style = /<style[^>]*>([\s\S]*?)<\/style>/gi;
  for (const match of text.matchAll(style)) {
    const content = match[1] ?? "";
    const offset = (match.index ?? 0) + match[0].indexOf(">") + 1;
    chunks.push({ content, offset });
  }
  return chunks;
}

const html = join(root, "web/index.html");
const files = [
  ...walk(join(root, "web/src")),
  ...(existsSync(html) ? [html] : []),
];

if (files.length === 0) {
  console.log("motion props: no CSS or HTML sources");
  process.exit(0);
}

for (const file of files) {
  const text = readFileSync(file, "utf8");
  for (const chunk of styleChunks(text, file)) {
    scanDeclarations(chunk.content, file, chunk.offset);
    scanKeyframes(chunk.content, file);
  }
}

if (failures.length > 0) {
  for (const failure of failures) console.error(failure);
  console.error(`motion props: ${failures.length} layout-animating declaration(s)`);
  process.exit(1);
}

console.log("motion props: clean");
