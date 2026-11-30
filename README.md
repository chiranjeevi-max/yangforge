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
The server will bind `http://127.0.0.1:4400` and works offline.

## Status

Slices S1 through S5 are implemented. S1 added the Cargo workspace, the gate
scripts, the YANG 1.1 lexer, parser, AST, canonical printer, the hand-written
RFC 7950 corpus, and the fixture generator and verifier. S2 added the resolver,
type system, schema slab, SONiC and OpenConfig fixtures, the hand-written JSON
reader, `config_db` projection, binding manifests, the validator, and the diff
planner with a replay proof. S3 added the gNMI path, datastore, Set,
subscription, clock and telemetry model; the axum HTTP server with the section
9.2 endpoint table, request policy, run retention, and SSE streams; the full
CLI; the compose harness; and the dependency-free integration client.

S4 added the framework-free TypeScript workbench under `web/`: the
deterministic schema canvas and its virtualized DOM mirror, gNMI path
completion, the validation and ordered-diff scenes, the telemetry stream rail,
and the modules index. S5 added the production image, the Playwright and axe
suite, deterministic screenshots, the CI jobs, and the final gate run. The
image always builds `web/dist`; a source checkout with no build still gets the
documented `503 UI_NOT_BUILT` response.

## Build

Requires Rust 1.99.0, pinned by `rust-toolchain.toml`. The web workspace and
the end-to-end suite require Node 22.18 or newer (`web/package.json`), and the
Playwright suite requires its Chromium browser.

```bash
cargo build --workspace
cargo test --workspace
```

## Parse a module

```bash
cargo run -q -p yangforge-cli -- parse fixtures/yang/corpus/valid/minimal.yang
cargo run -q -p yangforge-cli -- parse fixtures/yang/corpus/valid/all-statements.yang --ast
cargo run -q -p yangforge-cli -- parse fixtures/yang/corpus/invalid/unterminated-double.yang --json
```

`parse` prints each diagnostic as `file:line:column: severity: message [code]`
and exits 0 on success, 1 on a parse or I/O failure, and 4 when a documented
bound is exceeded. `--json` emits the module header, diagnostics, and, with
`--ast`, the statement tree. In text mode `--ast` prints the tree after the
summary.

## Server

```bash
cargo run -q -p yangforge-server -- \
  --schema fixtures/yang/sonic \
  --schema fixtures/yang/real \
  --datastore fixtures/config_db/clean.json \
  --clock-manual
```

It listens on `http://127.0.0.1:4400`. `Host` must be `127.0.0.1:4400`,
`localhost:4400`, or `server:4400`; `--allowed-host` appends one exact authority.
Every body-bearing `POST` must be `application/json`, an 8 MiB body cap answers
`413 LIMIT_EXCEEDED`, and `Origin` or `Sec-Fetch-Site: cross-site` from a foreign
origin is refused before a handler runs. There are no CORS headers.

| Method | Path | Purpose |
|---|---|---|
| GET | `/api/health` | status, version, uptime, schema id |
| GET | `/api/schema` | modules, counts, strong ETag, 304 |
| POST | `/api/schema/compile` | inline or allowlisted modules, 2 permits |
| GET | `/api/schema/tree` | paged node rows |
| GET | `/api/schema/node` | one node with type and constraint support |
| GET | `/api/schema/search` | ranked path completions |
| POST | `/api/config/validate` | section 6 report; runs retained 16 |
| GET | `/api/config/runs/{id}/findings` | filtered, paged findings |
| POST | `/api/config/import` | canonical instance JSON with provenance |
| POST | `/api/config/export` | canonical config_db text |
| POST | `/api/diff` | ordered plan; runs retained 8 |
| GET | `/api/diff/{id}` | plan header and paged operations |
| POST | `/api/gnmi/get` | gNMI-shaped notifications with defaults |
| POST | `/api/gnmi/set` | atomic delete/replace/update |
| POST | `/api/gnmi/subscribe` | SAMPLE, ON_CHANGE, TARGET_DEFINED |
| GET | `/api/gnmi/subscribe/{id}/events` | SSE, `Last-Event-ID` replay |
| DELETE | `/api/gnmi/subscribe/{id}` | idempotent cancel |
| POST | `/api/gnmi/clock` | manual clock advance |
| GET | `/api/export` | attachment; 2,000-row cap |

A gNMI Get of the clean datastore:

```bash
curl -s -X POST http://127.0.0.1:4400/api/gnmi/get \
  -H 'Content-Type: application/json' \
  -d '{"path":"sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu","type":"ALL"}'
```

A Set is one transaction. A rejected value applies nothing and returns the first
finding with its request path and an RFC 6901 pointer into the request operand
(for example `/update/0/value`):

```bash
curl -s -X POST http://127.0.0.1:4400/api/gnmi/set \
  -H 'Content-Type: application/json' \
  -d '{"update":[{"path":"sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu","value":9000}]}'
```

`SAMPLE` needs an explicit interval. Advance the manual clock, then read the SSE
stream; timestamps come from the simulated clock, never wall time:

```bash
curl -s -X POST http://127.0.0.1:4400/api/gnmi/subscribe \
  -H 'Content-Type: application/json' \
  -d '{"subscription":[{"path":"sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu","mode":"SAMPLE","sample_interval":"100ms"}]}'
curl -s -X POST http://127.0.0.1:4400/api/gnmi/clock \
  -H 'Content-Type: application/json' -d '{"advance_ms":500}'
curl -sN http://127.0.0.1:4400/api/gnmi/subscribe/S-1/events
```

When `web/dist` is absent, `/` answers `503 UI_NOT_BUILT` naming
`npm --prefix web run build`; every API route still works.

## Web

The workbench is framework-free TypeScript with no runtime dependency and no
CDN asset. The production build is the only thing the Rust server serves.

```bash
npm --prefix web ci
npm --prefix web run typecheck
npm --prefix web run lint
npm --prefix web run test
npm --prefix web run build
cargo run -q -p yangforge-server -- --static-dir web/dist --schema fixtures/yang/sonic \
  --schema fixtures/yang/real --datastore fixtures/config_db/clean.json --clock-manual
```

Open `http://127.0.0.1:4400/`. The views are `#/schema`, `#/validate`, `#/diff`,
`#/telemetry`, and `#/modules`; `Cmd/Ctrl+K` opens the command palette and `?`
opens the shortcut sheet. The telemetry view advances the manual clock with
`+1s`/`+10s`/`+1m` so a `SAMPLE` stream and its screenshots are reproducible.
It subscribes to one path at a time and says so; the rail can draw several
lanes when a subscription request carries several paths.

`ON_CHANGE` reads a config leaf. Selecting it with the default counter-shaped
`mtu` path switches the draft to `admin_status`, and a `on_change_unsupported`
answer offers a one-click switch to `SAMPLE`.

### gNMI Set semantics and limits

`Set` is one transaction over a candidate copy. It checks the YANG type, list
keys, direct mandatory leaves of a list entry, `config false`, and key
conflicts. It does **not** evaluate the cross-table binding references or
`must`/`when` expressions; the response states this in
`checks.references: false` and `checks.must_when: false`. A verdict from `Set`
is therefore a type/key/mandatory verdict, not the full validation report that
`POST /api/config/validate` produces. A failing Set applies nothing and returns
the first finding with its request path and an RFC 6901 pointer into the
offending operand, such as `/update/0/value` or
`/replace/0/value/VLAN_LIST/0/vlanid`.

### End-to-end tests

The Playwright suite drives the production build through the Rust server on
loopback 4473, with the simulated clock and a clean datastore, on desktop
1440x900 and mobile 390x844 at DPR 2. It covers boot, the schema canvas and its
DOM mirror, completion, validation, ordered and blocked diffs, SAMPLE and
ON_CHANGE streams, module provenance, the palette and shortcuts sheet,
persistence, reduced motion, a generated 7,000-leaf schema, and axe on every
view and both dialogs.

```bash
npm ci
npx playwright install --with-deps chromium
npx playwright test
bash scripts/gate-b.sh
```

Screenshots default to
`../../.overnight-state/screenshots/yangforge/round-0`; set `SWSYF_SHOT_DIR` to
place them elsewhere. `scripts/serve-e2e.sh` rebuilds `web/dist` when a source
file is newer, then runs `target/debug/yangforge-server` with `--clock-manual`.

## CLI

```bash
cargo run -q -p yangforge-cli -- compile fixtures/yang/real fixtures/yang/sonic --out /tmp/schema.json
cargo run -q -p yangforge-cli -- tree /tmp/schema.json --depth 2
cargo run -q -p yangforge-cli -- validate --schema fixtures/yang/real --schema fixtures/yang/sonic \
  --config fixtures/config_db/clean.json
cargo run -q -p yangforge-cli -- get --schema fixtures/yang/real --schema fixtures/yang/sonic \
  --datastore fixtures/config_db/clean.json \
  --path 'sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu'
cargo run -q -p yangforge-cli -- stream --schema fixtures/yang/real --schema fixtures/yang/sonic \
  --datastore fixtures/config_db/clean.json \
  --path 'sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]/mtu' --events 3
```

Exit codes are 0 success, 1 usage/I/O/parse/compile, 2 findings at or above
`--fail-on` or a blocked plan, 3 refused, and 4 a documented bound exceeded.
`parse`, `compile`, `tree`, `validate`, `diff`, `get`, `set`, and `stream` all
accept `--json`; `--limit` caps their printed table rows. `set --out` writes a
canonical datastore manifest that `get` and `stream` read back.

## Compose

```bash
docker compose -p yangforge -f docker/compose.yaml build
docker compose -p yangforge -f docker/compose.yaml up -d --wait
docker compose -p yangforge -f docker/compose.yaml run --rm integration
docker compose -p yangforge -f docker/compose.yaml down --remove-orphans
```

`modules` runs the vendored-module compile once and must finish before `server`
starts. `server` is non-root uid 10001 with `cap_drop: [ALL]`, a read-only root,
and only `127.0.0.1:4400:4400` published. The image's Node stage always builds
`web/dist`, so `/` answers `200 text/html` and serves a content-hashed asset.
`integration` is under the `test` profile and runs the raw HTTP conformance
client against `http://server:4400`. It requires that UI response and the hashed
asset, checks the ETag/304, the exact fault counts, plan order, an atomic failing
Set, SAMPLE and ON_CHANGE streams, the 404/405/413/415 envelopes, Host
rejection, and one export.

## What the syntax layer accepts

- UTF-8 module text up to 4 MiB, with no byte-order mark.
- `//` line comments and `/* ... */` block comments. The first `*/` ends a
  block, and a `/*` inside is content.
- Single-quoted strings with no escape processing, and double-quoted strings
  with `\n`, `\t`, `\"`, and `\\`.
- RFC 7950 section 6.1.3 indentation. Trailing whitespace before a line break
  is removed; continuation lines are stripped to the column of the opening
  quote, with tabs at eight-column stops.
- Quoted `+` quoted concatenation across whitespace and comments. An unquoted
  operand is refused with `unquoted_concat`.
- The YANG 1.1 keyword set with parent, cardinality, argument, and type
  restriction checks. `prefix:name` extension statements are preserved as
  opaque statements.
- Statement nesting to 64 levels and 2,000,000 statements per module, each a
  typed error rather than a crash.

Every diagnostic carries the byte offset, end offset, 1-based line, and 1-based
column. At most 200 diagnostics are retained per module; `truncated` and the
exact total the parser produced are reported.

## Corpus

`fixtures/yang/corpus/valid` holds 52 valid modules, including
SONiC-shaped and OpenConfig-shaped modules. `fixtures/yang/corpus/invalid`
holds 96 failing fragments, each paired with a hand-written sibling
`.expect.json` naming the diagnostic class, line, column, and RFC clause.
`fixtures/yang/sonic` and `fixtures/yang/openconfig` hold the vendored modules
named in `fixtures/yang/PROVENANCE.md`, and `fixtures/yang/real` holds the
IETF modules. `verify-yang` parses every one; the resolver tests compile the
SONiC and OpenConfig sets together.
`fixtures/yang/stress/stress-1000.yang` and the 12,000-row
`fixtures/config_db/large-12k.json` are generated and labelled in
`fixtures/corpus.json`.

```bash
cargo run -q -p yangforge-fixtures --bin verify-yang -- --dir fixtures/yang
cargo run -q -p yangforge-fixtures --bin verify-bindings -- --dir fixtures
cargo run -q -p yangforge-fixtures --bin gen-fixtures -- --out fixtures --check
cargo run -q -p yangforge-fixtures --bin gen-schema -- --out fixtures --check
cargo run -q -p yangforge-fixtures --bin gen-config-db -- --out fixtures --check
cargo run -q -p yangforge-fixtures --bin gen-golden -- --out fixtures --check
```

`verify-yang` parses every case and vendored module, compares the first error
with the hand-written expectation in both directions, and fails on a missing or
orphan expectation. `verify-bindings` compiles the SONiC set and proves every
manifest leaf, key, default, and reference against the schema. `gen-fixtures
--check` rebuilds the corpus index, stress module, seven binding manifests, the
config_db snapshots, the diff pairs, and the validator and plan goldens, and
fails on a byte difference.

## Gates

```bash
bash scripts/gate-a.sh
bash scripts/gate-b.sh
bash scripts/test-gate-c.sh
bash scripts/gate-c.sh
```

Gate A runs formatting, clippy, the Rust tests, the proptest corpus at 2,000
cases per property,
the panic and TypeScript escape scans, the motion-property scan, the fixture
check, and the corpus verification. The web and compose blocks are guarded by
`web/package.json` and `docker/compose.yaml`, so a partial checkout can still
run the Rust gates. Gate B runs the production build through both Playwright
projects and fails on any serious or critical axe violation.
Gate C verifies every commit signature, the `Signed-off-by` trailer, linear
history, a clean tree, and the attribution and slop scans. `test-gate-c.sh`
proves the gate rejects both probes on a disposable clone.

## Design notes

`yangforge-core` performs no I/O, reads no clock, forbids unsafe code, and has
no panic path outside `#[cfg(test)]`. It takes module text and returns typed
diagnostics. The AST walk and digest are iterative; the parser's only recursion
is the statement body, capped at 64 levels. The canonical printer emits one
statement per line and every argument as a double-quoted string; parsing the
printed form reproduces the AST digest, which the corpus round-trip test checks
for every valid module.

`ARCHITECTURE.md` is the binding design for S1-S5 and records each amendment
under Rulings.
