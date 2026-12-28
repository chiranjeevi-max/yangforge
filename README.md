# ![YangForge — SONiC configuration workbench](docs/images/yangforge-hero.png)

[![CI][ci-badge]](https://github.com/chiranjeevi-max/yangforge/actions/workflows/ci.yml) [![Rust 1.99.0][rust-badge]](rust-toolchain.toml) [![Node.js 22.18 or newer][node-badge]](#quick-start) [![Apache-2.0][license-badge]](LICENSE) [![PRs welcome][prs-badge]](#build-and-test)

[ci-badge]: https://img.shields.io/github/actions/workflow/status/chiranjeevi-max/yangforge/ci.yml?branch=main&label=CI&labelColor=30363d&style=flat
[license-badge]: https://img.shields.io/badge/License-Apache--2.0-42515c?labelColor=30363d&style=flat
[rust-badge]: https://img.shields.io/badge/Rust-1.99.0-42515c?labelColor=30363d&style=flat
[node-badge]: https://img.shields.io/badge/Node.js-22.18%2B-42515c?labelColor=30363d&style=flat
[prs-badge]: https://img.shields.io/badge/PRs-welcome-944d35?labelColor=30363d&style=flat

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="web/public/assets/yangforge-mark-dark.png">
  <img src="web/public/assets/yangforge-mark-light.png" width="48" height="48" alt="YangForge Schema fork mark" align="right">
</picture>

YangForge compiles YANG 1.1 and validates SONiC configuration snapshots locally.
It shows the value and constraint behind a validation finding and orders
changes between snapshots by dependency. Its gNMI simulator lets you inspect
data and replay telemetry on a manual clock.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/validate-dark.webp">
  <img src="docs/images/validate-light.webp" width="1440" alt="Validate workspace with the Ethernet1 mtu range_violation selected: actual value 99999, allowed range 1..9216, schema node, and the highlighted source line">
</picture>

Everything runs on your machine. YangForge reads YANG modules and
`config_db` snapshots from disk, serves the workbench on loopback, and
simulates gNMI over an in-memory datastore. It never contacts a switch, opens
a gRPC session, or writes a device configuration. The
[scope](ARCHITECTURE.md#1-scope) lists what it deliberately leaves out.

## Quick start

With Docker, run

```bash
docker compose -f docker/compose.yaml up --build
```

and open [localhost:4400](http://127.0.0.1:4400/). The image builds the web
app, compiles the vendored SONiC and IETF modules, and publishes the server
on loopback only, with a read-only root and every capability dropped.

To build from a checkout with Rust 1.99.0 and Node.js 22.18 or newer, which
also loads the OpenConfig modules, run

```bash
bash scripts/serve-built.sh \
  --schema fixtures/yang/openconfig
```

Open [localhost:4400](http://127.0.0.1:4400/). The script builds the web app
and starts the Rust server on loopback with the vendored SONiC, IETF, and
OpenConfig modules and the `clean.json` snapshot. The workbench opens on
**Validate**; the top bar switches between Light and Dark, `Cmd/Ctrl+K`
opens the command palette, and `?` lists the keyboard shortcuts.

The compiler resolves imports and submodules, expands groupings and augments,
and follows leafrefs. The **Modules & Features** sheet (the `sonic · N modules`
button in the top bar, or `g m`) lists each module’s revision, its
`if-feature` toggles, and compile diagnostics; **Recompile** applies the
feature edits.

In **Schema**, enter `/port:sonic-port/PORT/PORT_LIST/mtu` in the path field
and press `Enter` to open the leaf’s spec shown below.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/schema-dark.webp">
  <img src="docs/images/schema-light.webp" width="1440" alt="Schema workspace with the sonic-port mtu leaf selected in the tree and its spec showing base type uint16 and range 1..9216">
</picture>

*The selected `mtu` leaf shows its type, range, and source in the model.*

## Follow a validation finding

On **Validate**, choose `config_db/faults.json`, select **Validate**, and pick
the `range_violation` at `/PORT/Ethernet1/mtu`. The stage shows `99999` under
ACTUAL VALUE beside the ALLOWED CONSTRAINT `1..9216` and highlights the line
from the supplied JSON, as in the screenshot at the top. Select
**Open in Schema →** to inspect the `uint16` leaf that defines the range.
Select **Watch in gNMI →** and enter `Ethernet0` for the port name. Select
**Start** in gNMI to watch that port’s MTU.

To validate your own snapshot, use **Paste / Drop JSON** on **Validate**.

Validation reports unsupported checks as `unverifiable` and names unmapped
tables and unknown fields; it never counts them as passed or failed.
**Strict** promotes unmapped tables and unknown fields to errors. To run the same snapshot from the CLI, use

```bash
cargo run --locked -q -p yangforge-cli -- validate \
  --schema fixtures/yang/real \
  --schema fixtures/yang/sonic \
  --config fixtures/config_db/faults.json --json
```

The command emits a JSON report and exits `2` when it finds errors.

## Review a change plan

Open the command palette with `Cmd/Ctrl+K`, type
**diff create-target before → after**, and press `Enter`. The plan creates the
port and VLAN before the `VLAN_MEMBER` row that references them. Each
dependency has a reason you can inspect in the workbench.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/diff-dark.webp">
  <img src="docs/images/diff-light.webp" width="1440" alt="Diff workspace planning create-target before to after: VLAN_MEMBER Vlan100|Ethernet0 selected, ordered after the PORT and VLAN rows it references">
</picture>

```bash
cargo run --locked -q -p yangforge-cli -- diff \
  --schema fixtures/yang/real \
  --schema fixtures/yang/sonic \
  --before fixtures/diff/create-target-before.json \
  --after fixtures/diff/create-target-after.json --check-convergence
```

The planner replays the operations on a copy of the projected before snapshot
and checks that its rows and field values match the projected after snapshot.
Try **diff blocked delete before → after** to see which ACL reference prevents
a port deletion.

## Replay telemetry

Open **gNMI**, select **Start**, then select **+10s**. The manual clock
produces one-second samples you can inspect by timestamp and value on the
stream rail and in the event log. Schema-aware completion supplies module
paths and list keys, and a subscription can hold up to 256 paths. The
**Get** and **Set** tabs send one-off requests; Set checks types, keys, and
mandatory leaves only, so run Validate for full verification.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/gnmi-dark.webp">
  <img src="docs/images/gnmi-light.webp" width="1440" alt="gNMI workspace streaming SAMPLE updates for Ethernet0 mtu: the stream rail, the event log, and the previous-to-current delta for the selected event">
</picture>

The simulator accepts gNMI-shaped Get, Set, and Subscribe requests over HTTP.
Subscriptions deliver Server-Sent Events. Set applies its writes together to
an in-memory datastore. Use validation to check cross-table references and
the supported `must` and `when` expressions.

## HTTP API

With the server running, use `curl` and `jq` to run the same validation and
fetch its range findings. Use the run-specific export URL below for up to
2,000 rows. Older servers ignore a run ID passed to the generic export URL
and may return the latest report.

```bash
api=http://127.0.0.1:4400/api
curl -fsS "$api/health" | jq '{status, schema_id}'

run_id=$(
  curl -fsS "$api/config/validate" \
    --json '{"snapshot":"config_db/faults.json"}' | jq -er '.run_id'
)
curl -fsS \
  "$api/config/runs/$run_id/findings?class=range_violation" |
  jq '.findings[] | {pointer, line, schema_path}'
curl -fsS "$api/config/runs/$run_id/export?format=json" |
  jq '{total, exported, truncated}'
```

For telemetry, `POST /api/gnmi/subscribe` returns a `subscription` ID.
Read its stream with `GET /api/gnmi/subscribe/{id}/events` and close it with
`DELETE /api/gnmi/subscribe/{id}`.

The [endpoint reference](ARCHITECTURE.md#92-endpoints) lists every GET, POST,
and DELETE route with its request and response details.

## Build and test

PRs are welcome. [CONTRIBUTING.md](CONTRIBUTING.md) covers setup, the
checks a change must pass, and the workbench rules. Report security issues
privately as described in [SECURITY.md](SECURITY.md).

```bash
cargo test --locked --workspace
npm --prefix web ci
npm --prefix web run test
```

The parser corpus holds 53 valid modules and 96 invalid cases. Each invalid
case has an expected diagnostic class and source location. The scale
fixtures exercise a 1,000-leaf schema and a 12,000-row `config_db` snapshot.

For the production browser tests on desktop and mobile, install Chromium with
`npx playwright install chromium` after `npm ci`, then run
`bash scripts/gate-b.sh`. Run `bash scripts/gate-a.sh` for the compiler,
fixture, web, and Docker Compose checks.

- [Architecture](ARCHITECTURE.md) covers the HTTP API, CLI, and supported
  language subsets.
- [Design](DESIGN.md) records the mark and workbench interaction rules.
- [Changelog](CHANGELOG.md) records what changed in each release.
- [Roadmap](ROADMAP.md) lists planned work, from model coverage to device
  sessions and configuration writes.
- [Fixture provenance](fixtures/yang/PROVENANCE.md) lists pinned sources,
  upstream terms, and checksums.

## License

Copyright 2026 Chiranjeevi Uddanti

YangForge’s original work is licensed under the [Apache License 2.0](LICENSE).
Vendored YANG modules retain the terms in the [fixture provenance](fixtures/yang/PROVENANCE.md).
