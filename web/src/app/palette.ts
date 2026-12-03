/**
 * Cmd/Ctrl+K command palette. Filtering is a pure subsequence score; focus
 * stays in the search field and the highlight travels through
 * `aria-activedescendant`, so the arrow keys work everywhere.
 */

import type { AppActions } from "./actions";
import { DIFF_FIXTURES, VALIDATE_FIXTURES } from "./actions.ts";
import { openDialog } from "../ui/dialog.ts";
import { icon } from "../ui/icon.ts";
import type { Route } from "./router";
import { VIEWS } from "./router.ts";
import { el, on } from "../util/dom.ts";
import type { Store } from "../store/store";
import type { Foley } from "../audio/foley";
import { toggleTheme } from "./theme.ts";
import { DEFAULT_SUBSCRIPTION } from "../store/store.ts";

type Section = "navigate" | "fixtures" | "chrome";

interface Command {
  id: string;
  label: string;
  hint: string;
  section: Section;
  run(): void;
}

interface PaletteDeps {
  store: Store;
  actions: AppActions;
  foley: Foley;
  navigate(route: Route): void;
}

const SECTION_LABEL: Record<Section, string> = {
  navigate: "navigate",
  fixtures: "fixtures",
  chrome: "chrome",
};

function fuzzyMatch(query: string, text: string): { score: number; positions: number[] } | null {
  const needle = query.trim().toLowerCase();
  if (needle.length === 0) {
    return { score: 0, positions: [] };
  }
  const haystack = text.toLowerCase();
  const positions: number[] = [];
  let index = 0;
  let score = 0;
  let last = -2;
  for (const character of needle) {
    const found = haystack.indexOf(character, index);
    if (found < 0) {
      return null;
    }
    if (found === last + 1) {
      score += 6;
    } else if (found === 0 || haystack[found - 1] === " ") {
      score += 4;
    } else {
      score += 1;
    }
    positions.push(found);
    last = found;
    index = found + 1;
  }
  return { score: score + Math.max(0, 18 - haystack.length), positions };
}

function marked(text: string, positions: readonly number[]): DocumentFragment {
  const fragment = document.createDocumentFragment();
  if (positions.length === 0) {
    fragment.append(document.createTextNode(text));
    return fragment;
  }
  const hits = new Set(positions);
  let start = 0;
  let active = hits.has(0);
  for (let index = 0; index < text.length; index += 1) {
    const hit = hits.has(index);
    if (hit !== active) {
      const span = el("span", {
        class: active ? "palette-hit" : "",
        text: text.slice(start, index),
      });
      fragment.append(span);
      start = index;
      active = hit;
    }
  }
  fragment.append(
    el("span", {
      class: active ? "palette-hit" : "",
      text: text.slice(start),
    }),
  );
  return fragment;
}

export function openPalette(deps: PaletteDeps): void {
  const state = deps.store.getState();
  const navigateCommands: Command[] = VIEWS.map((view) => ({
    id: `go-${view.id}`,
    label: `go to ${view.label}`,
    hint: `g ${view.key}`,
    section: "navigate",
    run() {
      deps.navigate({ view: view.id, target: null });
    },
  }));
  navigateCommands.push({
    id: "go-modules",
    label: "open Modules & Features",
    hint: "g m",
    section: "navigate",
    run() {
      deps.navigate({ view: "modules", target: null });
    },
  });
  const fixtures: Command[] = [
    {
      id: "validate-faults",
      label: "validate config_db/faults.json",
      hint: "every diagnostic class",
      section: "fixtures",
      run() {
        deps.actions.runValidate({ kind: "fixture", fixture: "faults.json" }, false);
        deps.navigate({ view: "validate", target: null });
      },
    },
    {
      id: "validate-clean",
      label: "validate config_db/clean.json",
      hint: "a clean SONiC snapshot",
      section: "fixtures",
      run() {
        deps.actions.runValidate({ kind: "fixture", fixture: "clean.json" }, false);
        deps.navigate({ view: "validate", target: null });
      },
    },
    ...VALIDATE_FIXTURES.filter((fixture) => fixture !== "faults.json" && fixture !== "clean.json").map(
      (fixture): Command => ({
        id: `validate-${fixture}`,
        label: `validate config_db/${fixture}`,
        hint: "config_db fixture",
        section: "fixtures",
        run() {
          deps.actions.runValidate({ kind: "fixture", fixture }, false);
          deps.navigate({ view: "validate", target: null });
        },
      }),
    ),
    {
      id: "diff-ordered",
      label: "diff vlan-broken \u2192 clean",
      hint: "an ordered, convergent plan",
      section: "fixtures",
      run() {
        deps.actions.runDiff({ before: "vlan-broken.json", after: "clean.json" });
        deps.navigate({ view: "diff", target: null });
      },
    },
    {
      id: "diff-acl",
      label: "diff create-target before \u2192 after",
      hint: "PORT and VLAN before VLAN_MEMBER",
      section: "fixtures",
      run() {
        deps.actions.runDiff({
          before: "diff/create-target-before.json",
          after: "diff/create-target-after.json",
        });
        deps.navigate({ view: "diff", target: null });
      },
    },
    {
      id: "diff-blocked",
      label: "diff blocked delete before \u2192 after",
      hint: "delete_while_referenced",
      section: "fixtures",
      run() {
        deps.actions.runDiff({
          before: "diff/blocked-delete-before.json",
          after: "diff/blocked-delete-after.json",
        });
        deps.navigate({ view: "diff", target: null });
      },
    },
    ...DIFF_FIXTURES.filter((fixture) => fixture === "large-12k.json").map(
      (fixture): Command => ({
        id: `diff-${fixture}`,
        label: `diff clean \u2192 ${fixture}`,
        hint: "plan_too_large is refused whole",
        section: "fixtures",
        run() {
          deps.actions.runDiff({ before: "clean.json", after: fixture });
          deps.navigate({ view: "diff", target: null });
        },
      }),
    ),
    {
      id: "telemetry-fixture",
      label: "subscribe Ethernet0 mtu",
      hint: "SAMPLE 1s",
      section: "fixtures",
      run() {
        deps.actions.setTelemetryDraft({ paths: [DEFAULT_SUBSCRIPTION] });
        deps.actions.startTelemetry();
        deps.navigate({ view: "gnmi", target: null });
      },
    },
  ];
  const chrome: Command[] = [
    {
      id: "audio",
      label: "Toggle interface audio",
      hint: state.muted ? "currently muted" : "currently on",
      section: "chrome",
      run() {
        deps.actions.toggleMute();
      },
    },
    {
      id: "theme",
      label: "Toggle light / dark theme",
      hint: "persisted",
      section: "chrome",
      run() {
        toggleTheme();
      },
    },
    {
      id: "shortcuts",
      label: "keyboard shortcuts",
      hint: "?",
      section: "chrome",
      run() {
        document.dispatchEvent(new CustomEvent("yangforge:shortcuts"));
      },
    },
    {
      id: "refresh-schema",
      label: "reload schema summary",
      hint: "ETag revalidation",
      section: "chrome",
      run() {
        deps.actions.refreshSchema();
      },
    },
  ];
  const commands = [...navigateCommands, ...fixtures, ...chrome];

  let filtered: Array<{ command: Command; positions: number[] }> = commands.map((command) => ({
    command,
    positions: [],
  }));
  let activeIndex = 0;

  const content = el("div", { class: "palette" });
  const searchRow = el("div", { class: "palette-search" });
  searchRow.append(icon("search"));
  const input = el("input", {
    class: "palette-input",
    id: "palette-input",
    ariaLabel: "search commands",
    attrs: {
      type: "text",
      role: "combobox",
      autocomplete: "off",
      spellcheck: "false",
      placeholder: "search commands",
      "aria-expanded": "true",
      "aria-controls": "palette-list",
      "aria-autocomplete": "list",
    },
  });
  searchRow.append(input);
  const count = el("span", { class: "palette-count mono", text: `${String(commands.length)}` });
  searchRow.append(count);
  const list = el("div", { class: "palette-list", id: "palette-list", role: "listbox", ariaLabel: "commands" });
  const footer = el("div", { class: "palette-footer" });
  footer.append(el("span", { class: "palette-key" }, [
    el("kbd", { class: "kbd", text: "\u2191" }),
    el("kbd", { class: "kbd", text: "\u2193" }),
    el("span", { text: "move" }),
  ]));
  footer.append(el("span", { class: "palette-key" }, [
    el("kbd", { class: "kbd", text: "\u21b5" }),
    el("span", { text: "run" }),
  ]));
  footer.append(el("span", { class: "palette-key" }, [
    el("kbd", { class: "kbd", text: "esc" }),
    el("span", { text: "close" }),
  ]));
  content.append(searchRow, list, footer);

  let optionCount = 0;
  const render = (): void => {
    list.replaceChildren();
    optionCount = 0;
    let lastSection: Section | null = null;
    for (const { command, positions } of filtered) {
      if (command.section !== lastSection) {
        lastSection = command.section;
        list.append(el("div", { class: "palette-section", text: SECTION_LABEL[command.section] }));
      }
      const index = optionCount;
      const option = el("div", {
        class: "palette-option",
        role: "option",
        id: `palette-option-${String(index)}`,
        ariaSelected: index === activeIndex,
        dataset: { index: String(index) },
      });
      const label = el("span", { class: "palette-label" });
      label.append(marked(command.label, positions));
      option.append(label);
      option.append(el("span", { class: "palette-hint", text: command.hint }));
      option.addEventListener("mouseenter", () => {
        activeIndex = index;
        render();
      });
      option.addEventListener("click", () => {
        run(index);
      });
      optionCount += 1;
      list.append(option);
    }
    if (optionCount === 0) {
      list.append(el("div", { class: "palette-empty", text: "no matching command" }));
      input.removeAttribute("aria-activedescendant");
    } else {
      activeIndex = Math.min(activeIndex, optionCount - 1);
      input.setAttribute("aria-activedescendant", `palette-option-${String(activeIndex)}`);
      const active = list.querySelector<HTMLElement>(`#palette-option-${String(activeIndex)}`);
      active?.scrollIntoView({ block: "nearest" });
    }
    count.textContent = `${String(optionCount)}/${String(commands.length)}`;
  };

  const run = (index: number): void => {
    const hit = filtered[index];
    if (hit === undefined) {
      return;
    }
    handle.close();
    deps.foley.confirm();
    hit.command.run();
  };

  const applyFilter = (): void => {
    const query = input.value;
    const scored: Array<{ command: Command; positions: number[]; score: number }> = [];
    for (const command of commands) {
      const match = fuzzyMatch(query, `${command.label} ${command.hint}`);
      if (match === null) {
        continue;
      }
      scored.push({ command, positions: match.positions, score: match.score });
    }
    if (query.trim().length > 0) {
      scored.sort((left, right) => right.score - left.score);
    }
    filtered = scored.map(({ command, positions }) => ({ command, positions }));
    activeIndex = 0;
    render();
  };

  const handle = openDialog({
    title: "command palette",
    content,
    className: "palette-dialog",
    initialFocus: input,
  });

  on(input, "keydown", (event) => {
    if (event.key === "ArrowDown") {
      event.preventDefault();
      activeIndex = optionCount === 0 ? 0 : (activeIndex + 1) % optionCount;
      render();
      return;
    }
    if (event.key === "ArrowUp") {
      event.preventDefault();
      activeIndex = optionCount === 0 ? 0 : (activeIndex - 1 + optionCount) % optionCount;
      render();
      return;
    }
    if (event.key === "Enter") {
      event.preventDefault();
      run(activeIndex);
    }
  });
  input.addEventListener("input", () => {
    applyFilter();
  });
  applyFilter();
  render();
}
