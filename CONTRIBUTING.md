# Contributing

Bug reports, fixes, and roadmap work are welcome. This page covers how to
build YangForge, which checks a change has to pass, and the rules the code
follows.

## Report a bug

Open an issue with the smallest input that reproduces it: a YANG module, a
`config_db` snippet, or a gNMI request body. Include the command or the
workbench steps you ran, what you expected, and what happened. For a parser
or validation bug, a fixture that fails today is the fastest way to a fix.

Report security issues privately, as described in [SECURITY.md](SECURITY.md).

## Pick up work

[ROADMAP.md](ROADMAP.md) lists planned features by area. Before starting on a
roadmap item, open an issue that names it, so the approach can be agreed
first. Smaller slices are easier to review than whole sections.

YangForge works on files and never contacts a device today. Work that adds
device sessions or writes follows the ground rules in the roadmap and updates
the [scope](ARCHITECTURE.md#1-scope) in the same change.

## Set up

You need Rust 1.99.0 (pinned in `rust-toolchain.toml`), Node.js 22.18 or
newer, and Docker for the compose check.

```bash
npm ci
npm --prefix web ci
npx playwright install chromium
```

`bash scripts/serve-built.sh` builds the web app and serves the workbench on
<http://127.0.0.1:4400>. For frontend work, `npm --prefix web run dev` starts
Vite against a running server.

## Checks

CI runs the same two gates you can run locally. A pull request needs both to
pass.

```bash
bash scripts/gate-a.sh
```

Gate A runs `cargo fmt`, `clippy`, the Rust tests and property tests, the
static scans, the fixture checks, the web typecheck, lint, unit tests and
build, and the Docker Compose integration run. Start Docker first.

```bash
bash scripts/gate-b.sh
```

Gate B builds the web app and runs the Playwright suite against the real
server at 1440 and 390 px, with axe accessibility checks in both themes.

For a quicker loop while you work:

```bash
cargo test --workspace
npm --prefix web run typecheck
npm --prefix web run test
```

Markdown is linted in CI with `npx --yes markdownlint-cli2@0.24.2`.

## Code rules

- **Tests come with the change.** A bug fix adds a test that fails without
  it. Parser and validation changes add a corpus case or fixture.
- **Rust:** no `unwrap`, `expect`, `panic!`, `todo!`, `unimplemented!`, or
  `unreachable!` in `crates/*/src` outside tests
  (`scripts/check-no-panics.sh`). A `#[cfg(test)]` module must be the last
  item in its file. Clippy runs with `-D warnings`.
- **TypeScript:** strict mode, no `any` (`scripts/check-no-any.sh`), no
  framework, no new runtime dependencies without discussion.
- **Limits:** every input has a bound, listed in
  [ARCHITECTURE.md](ARCHITECTURE.md#11-numeric-limits). A new input gets one.
- **Comments** explain why, not what.

## Workbench rules

[DESIGN.md](DESIGN.md) records the interaction rules. Every frontend change
keeps these:

- The interface is achromatic. Primary actions use `--action-bg` and are not
  coloured. Colour means status only.
- Every colour, size, and duration comes from `web/src/styles/tokens.css`.
  Canvas painters read the `CanvasPalette`, never a colour literal.
- A result the tool could not check is unverifiable: violet, a dashed rule,
  and `?`. It is never shown as passed or failed.
- Both themes pass axe, every control works from the keyboard, and nothing
  scrolls sideways at 390 px.
- Motion uses `transform`, `opacity`, or colour only
  (`scripts/check-motion-props.mjs`), and reduced motion still changes state.
- Interface audio stays muted by default.

## Fixtures

Vendored YANG modules keep their upstream licences. Add a new module to
[fixtures/yang/PROVENANCE.md](fixtures/yang/PROVENANCE.md) with its source,
revision, and checksum. Generated fixtures are checked by `gen-*` binaries in
`crates/yangforge-fixtures`; regenerate them with the matching command in
`scripts/gate-a.sh` without `--check`.

## Pull requests

Keep a pull request to one change, describe what it changes and how you
tested it, and update `CHANGELOG.md` under **Unreleased** when users would
notice the change. By contributing, you agree that your work is licensed
under the [Apache License 2.0](LICENSE).
