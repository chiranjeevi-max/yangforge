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

Slices S1 and S2 are implemented. S1 added the Cargo workspace, the corrected
gate scripts, the YANG 1.1 lexer, parser, AST, canonical printer, the
hand-written RFC 7950 corpus, and the fixture generator and verifier. S2 adds
the resolver, type system, schema slab, SONiC and OpenConfig fixtures, the
hand-written JSON reader, `config_db` projection, binding manifests, the
validator, and the diff planner with a replay proof. `yangforge-cli` still
exposes only `parse`; the full command set lands in S3.

S3 lands the axum server, gNMI simulation endpoints, the full CLI, and the
compose environment. S4 lands the web workbench. S5 lands Playwright, axe,
screenshots, and the final gates. This file is updated by each slice.

## Build

Requires Rust 1.99.0, pinned by `rust-toolchain.toml`.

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
observed total are reported.

## Corpus

`fixtures/yang/corpus/valid` holds 52 valid modules, including
SONiC-shaped and OpenConfig-shaped modules. `fixtures/yang/corpus/invalid`
holds 96 failing fragments, each paired with a hand-written sibling
`.expect.json` naming the diagnostic class, line, column, and RFC clause.
`fixtures/yang/sonic` and `fixtures/yang/openconfig` hold the vendored modules
named in `fixtures/yang/PROVENANCE.md`, and `fixtures/yang/real` holds the
IETF modules. `verify-yang` parses every one; the resolver tests compile the
SONiC and OpenConfig sets together.
`fixtures/yang/stress/stress-1000.yang` is generated and labelled in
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
bash scripts/test-gate-c.sh
bash scripts/gate-c.sh
```

Gate A runs formatting, clippy, the Rust tests, the proptest corpus at 2,000
cases per property,
the panic and TypeScript escape scans, the motion-property scan, the fixture
check, and the corpus verification. The web and compose blocks are guarded by
`web/package.json` and `docker/compose.yaml`; S3 and S4 land those trees.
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
