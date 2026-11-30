# yangforge

A YANG 1.1 compiler, SONiC `config_db.json` validator, dependency-safe diff
planner, and gNMI path and telemetry workbench, all on loopback.

It answers four questions over one compiled schema and one snapshot:

- Does this YANG 1.1 module text parse and resolve, and what does the resulting
  tree contain? The compiler is written here: lexer, recursive-descent parser,
  resolver, type system, and schema model, with no libyang and no C dependency.
- Is this `config_db.json` valid? Every mapped row is checked for type, range,
  pattern, CIDR, MAC, keys, mandatory leaves, and cross-table references, and
  every finding carries an RFC 6901 pointer, a source line, and the constraint
  it broke.
- What is the safe order to turn one snapshot into another? The diff engine
  builds a reference graph, orders creates before their dependants and deletes
  after their referrers, and refuses to emit a plan it cannot replay.
- What would a gNMI client see? `Get`, atomic `Set`, and `ON_CHANGE`/`SAMPLE`
  subscriptions run against an in-memory datastore and an integer simulated
  clock, so a stream and a screenshot are reproducible.

Nothing here contacts a switch. `Set` writes only the simulator's datastore.
The server binds `http://127.0.0.1:4400` and works offline.

## Status

The workspace is built in five slices. S1 lands the lexer, parser, AST, gate
scripts, and the RFC corpus. S2 lands the resolver, type system, validator,
config_db projection, diff engine, and the SONiC/OpenConfig fixtures. S3 lands
the axum server, CLI, and compose environment. S4 lands the web workbench. S5
lands the Playwright and axe suite, screenshots, and final gates. This file is
updated by each slice to match the tree that exists at its commit.

## Build

Requires Rust 1.99.0 (pinned by `rust-toolchain.toml`), Node 22.18 or newer for
`web/`, and Docker for the compose test environment.

```bash
cargo build --workspace
cargo test --workspace
npm --prefix web ci
npm --prefix web run build
```

## Quickstart

```bash
cargo run -q -p yangforge-cli -- compile fixtures/yang
cargo run -q -p yangforge-cli -- validate \
  --schema fixtures/yang \
  --config fixtures/config_db/faults.json
cargo run -q -p yangforge-cli -- diff \
  --schema fixtures/yang \
  --before fixtures/config_db/clean.json \
  --after fixtures/config_db/acl-orphan.json
cargo run -q -p yangforge-server --bin yangforge-server -- \
  --bind 127.0.0.1 --port 4400 \
  --schema fixtures/yang \
  --datastore fixtures/config_db/clean.json \
  --static-dir web/dist
```

Then open <http://127.0.0.1:4400/>. A source checkout without `web/dist` answers
`503 UI_NOT_BUILT` on `/` and keeps the API available; the compose image always
contains the build.

## HTTP API

The server checks `Host`, requires `application/json` on body-bearing requests,
refuses a foreign `Origin` and `Sec-Fetch-Site: cross-site`, caps bodies at
8 MiB, and sends no CORS headers. Load paths resolve inside `fixtures/` or an
explicit `--allow-path`.

| Endpoint | Purpose |
|---|---|
| `GET /api/health`, `/api/schema` | health; modules, revisions, counts, strong `ETag` |
| `POST /api/schema/compile` | compile inline modules or a directory, return diagnostics |
| `GET /api/schema/tree`, `/api/schema/node` | paged tree rows; one node's type and restrictions |
| `GET /api/schema/search` | ranked path completions |
| `POST /api/config/validate` | one validation run with summary, coverage, findings |
| `GET /api/config/runs/{id}/findings` | paged findings with pointers and excerpts |
| `POST /api/config/import`, `/api/config/export` | config_db to canonical tree and back |
| `POST /api/diff`, `GET /api/diff/{id}` | plan and paged operations |
| `POST /api/gnmi/get`, `/api/gnmi/set` | simulated read and atomic write |
| `POST /api/gnmi/subscribe` | subscription id; events at `/events`, `DELETE` cancels |
| `POST /api/gnmi/clock` | advance the simulated clock in manual mode |
| `GET /api/export` | JSON or Markdown, 2,000 rows with total/exported/truncated |

## CLI

```bash
cargo run -q -p yangforge-cli -- parse fixtures/yang/sonic/sonic-vlan.yang --json
cargo run -q -p yangforge-cli -- compile fixtures/yang --out schema.json
cargo run -q -p yangforge-cli -- tree schema.json --path /sonic-vlan:sonic-vlan/VLAN
cargo run -q -p yangforge-cli -- validate \
  --schema fixtures/yang --config fixtures/config_db/clean.json
cargo run -q -p yangforge-cli -- diff \
  --schema fixtures/yang --before a.json --after b.json
cargo run -q -p yangforge-cli -- get --schema fixtures/yang --datastore clean.json \
  --path /sonic-port:sonic-port/PORT/PORT_LIST[port_name=Ethernet0]
cargo run -q -p yangforge-cli -- set \
  --schema fixtures/yang --datastore clean.json --ops ops.json
cargo run -q -p yangforge-cli -- stream \
  --schema fixtures/yang --datastore clean.json \
  --path /interfaces/interface[name=Ethernet0]/state/counters/in-octets \
  --mode sample --interval 1s --events 20
cargo run -q -p yangforge-cli -- serve --port 4400
```

Exit codes: `0` success, `1` usage/I/O/parse/compile failure, `2` findings at or
above `--fail-on` or a blocked plan, `3` refused (path outside the allowlist,
read-only write, unsupported statement), `4` a documented bound exceeded.

## Compose

```bash
docker compose -p yangforge -f docker/compose.yaml build
docker compose -p yangforge -f docker/compose.yaml up -d --wait
docker compose -p yangforge -f docker/compose.yaml run --rm integration
docker compose -p yangforge -f docker/compose.yaml down -v --remove-orphans
```

`server` publishes only `127.0.0.1:4400`, runs as uid 10001 with a read-only
root, and needs no capability. `integration` is in the `test` profile and
asserts the API contract with a raw HTTP client. `down -v` leaves no volume.

## Fixtures

`fixtures/yang/sonic/` and `fixtures/yang/openconfig/` are byte-identical
vendored modules with their provenance; `fixtures/yang/corpus/` is the
hand-written RFC 7950 corpus, each invalid case paired with an expectation
naming the class, line, column, and clause. `fixtures/bindings/` maps the seven
SONiC tables onto schema paths. `fixtures/config_db/` holds clean, fault, and
12,000-row snapshots; `fixtures/golden/` holds the expected validation and plan
reports.

```bash
cargo run -q -p yangforge-fixtures --bin verify-yang -- --dir fixtures/yang
cargo run -q -p yangforge-fixtures --bin verify-bindings -- --dir fixtures/bindings
cargo run -q -p yangforge-fixtures --bin gen-golden -- --check
```

## Gates

```bash
bash scripts/gate-a.sh
node scripts/check-motion-props.mjs
bash scripts/gate-b.sh
bash scripts/gate-c.sh
```

Gate A runs formatting, clippy, the Rust tests, the proptest corpus, both static
scans, the fixture and binding checks, the web typecheck/lint/unit/build, and
the compose integration client. Gate B runs Playwright at 1440x900 and 390x844
with axe-core on every view. Gate C verifies every commit signature, the
`Signed-off-by` trailer, linear history, a clean tree, and the attribution and
slop scans.

## Design notes

The schema tree and telemetry rail are Canvas surfaces with virtualized DOM
mirrors; the accent is copper `#D2794A` and is never used for severity. All
fonts are system stacks, all icons are inline SVG, and no request leaves
loopback. gNMI is simulated: paths and payloads are gNMI-shaped JSON over HTTP
and Server-Sent Events, not protobuf on a gRPC transport. `ARCHITECTURE.md` is
the binding design and records each amendment under Rulings.
