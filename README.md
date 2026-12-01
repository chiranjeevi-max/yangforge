# ![YangForge — SONiC configuration workbench](docs/images/yangforge-hero.png)

[![Rust 1.99.0][rust-badge]](rust-toolchain.toml) [![Node.js 22.18 or newer][node-badge]](#quick-start) [![PRs welcome][prs-badge]](#build-and-test)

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

## Quick start

From a checkout with Rust 1.99.0 and Node.js 22.18 or newer, run

```bash
bash scripts/serve-built.sh \
  --schema fixtures/yang/openconfig
```

Open [localhost:4400](http://127.0.0.1:4400/). The script builds the web app
and starts the Rust server on loopback with the vendored SONiC, IETF, and
OpenConfig modules and the `clean.json` snapshot.

The compiler resolves imports and submodules, expands groupings and augments,
and follows leafrefs. The **modules** view shows each module’s source,
revision, license, and compile diagnostics.

In **schema**, select `sonic-port` and enter `/port:sonic-port/PORT/PORT_LIST/mtu`
in the path field. Press `Enter` to select the leaf shown below.

[![Schema canvas filtered to sonic-port, with the selected mtu leaf and its declared range in the inspector](docs/images/schema-inspector.webp)](docs/images/schema-inspector.webp?raw=true)

*The selected `mtu` leaf shows its type, range, and source in the model.*

## Follow a validation finding

Open **validate**, choose `config_db/faults.json`, and select the
`range_violation` at `/PORT/Ethernet1/mtu`. The inspector shows `99999` beside
the allowed range `1..9216` and the line from the supplied JSON. Select
**open in schema** to inspect the `uint16` leaf that defines the range.

[![Validation inspector comparing Ethernet1 MTU 99999 with its allowed range of 1 through 9216 and showing the source JSON](docs/images/validation-finding.webp)](docs/images/validation-finding.webp?raw=true)

*The finding pairs the JSON pointer and source excerpt with the range that failed.*

Validation reports unsupported checks as `unverifiable` and names unmapped
tables and unknown fields. **strict** promotes unmapped tables and unknown
fields to errors. To run the same snapshot from the CLI, use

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

Run **start telemetry port-mtu** from the palette, then select **+10s**.
The manual clock produces one-second samples you can inspect by timestamp
and value. Schema-aware completion supplies module paths and list keys.

The simulator accepts gNMI-shaped Get, Set, and Subscribe requests over HTTP.
Subscriptions deliver Server-Sent Events. Set applies its writes together to
an in-memory datastore. Use validation to check cross-table references and
the supported `must` and `when` expressions.

## HTTP API

With the server running, use `curl` and `jq` to run the same validation and
fetch its range findings.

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
```

For telemetry, `POST /api/gnmi/subscribe` returns a `subscription` ID.
Read its stream with `GET /api/gnmi/subscribe/{id}/events` and close it with
`DELETE /api/gnmi/subscribe/{id}`.

The [endpoint reference](ARCHITECTURE.md#92-endpoints) lists every GET, POST,
and DELETE route with its request and response details.

## Build and test

PRs are welcome. For parser or validation fixes, a small YANG module or
`config_db` fixture helps reviewers reproduce the issue.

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
- [Fixture provenance](fixtures/yang/PROVENANCE.md) lists pinned sources,
  upstream terms, and checksums.

## License

Copyright 2026 Chiranjeevi Uddanti

YangForge’s original work is licensed under the [Apache License 2.0](LICENSE).
Vendored YANG modules retain the terms in the [fixture provenance](fixtures/yang/PROVENANCE.md).
