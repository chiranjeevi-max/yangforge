# YangForge architecture

System contracts and limits for YangForge. [Rulings](#rulings) records changes to those decisions.

## 1. Scope

yangforge compiles YANG 1.1 module text into a queryable schema, validates SONiC `config_db.json` against that schema and its table bindings, orders the changes between two snapshots into a dependency-safe plan, and simulates the gNMI paths, reads, writes, and telemetry a switch would expose. Inputs are files: YANG modules, binding manifests, config_db snapshots, gNMI request bodies. It never contacts a switch, never opens a gRPC session, never writes a configuration, and never needs a network namespace. gNMI is simulated over an in-memory datastore; `Set` mutates only that store and only after the whole transaction validates. Non-goals: full XPath 1.0, the complete XSD regular-expression language, YIN, NETCONF, RESTCONF, protobuf/gRPC wire compatibility, OpenConfig model completeness, and SONiC tables outside the binding manifests. It listens on `http://127.0.0.1:4400`.

## 2. System map and crate boundaries

```text
 fixtures/yang/**       fixtures/bindings/**       fixtures/config_db/**
        └──────────────────────┬──────────────────────────┘
                               ▼
   yangforge-core: lex → parse → AST → resolve → schema → validate → diff → gnmi
                               │
                 ┌─────────────┼──────────────┐
                 ▼             ▼              ▼
          yangforge-fixtures  cli          server ── web/dist (Vite)
```

| Crate | Responsibility | I/O |
| --- | --- | --- |
| `yangforge-core` | lexer, parser, AST, resolver, type system, schema, JSON reader with spans, config_db projection, validator, diff, gNMI paths, datastore, subscription state machine, report model | none |
| `yangforge-fixtures` | vendored-module manifest, corpus generators, snapshot and plan goldens, binding check | write-only |
| `yangforge-cli` | `parse`, `compile`, `tree`, `validate`, `diff`, `get`, `set`, `stream`, `serve` | yes |
| `yangforge-server` | HTTP API, SSE streams, static assets, run and schema-generation lifecycle | yes |
| `yangforge-integration` | raw HTTP conformance client used by the compose `test` profile | yes |

`yangforge-core` is `#![forbid(unsafe_code)]` and depends on no `std::fs`, `std::net`, `std::time`, `tokio`, or `axum`. It is panic-free outside `#[cfg(test)]`: no `unwrap`, `expect`, `panic!`, `todo!`, `unimplemented!`, or `unreachable!`, no unchecked slice indexing, and no release-mode integer overflow. It takes module text, snapshot bytes, an explicit clock value, and produces typed results. Its JSON reader is hand-written because no general parser reports duplicate object names or a byte span per value, and both are mandatory here. Core renders report DTOs with its own `to_json()` and has no serde dependency. Compose uses project `yangforge`: `modules` (one-shot vendored-module compile), `server` (publishes only `127.0.0.1:4400`, read-only root, non-root uid 10001), and `integration` under the `test` profile. No service needs a capability, a volume, or host networking; `down -v` leaves nothing behind. Five invariants hold across the tree:

1. Every diagnostic carries `{module|source, line, column, offset, end_offset}`; a parser that stops early sets `truncated: true` and the exact `total`.
2. Every recursive structure has a depth cap and a stack identity; the caps are in section 4.4, and exceeding one is a typed error naming the chain, never a crash or a hang.
3. Identity is `(module namespace, local name, keys)`, never a bare node name, for every lookup, finding, plan edge, and stream path.
4. Nothing outside the modelled subset becomes a pass: an unsupported pattern, XPath, deviation, or feature-disabled target yields `unverifiable` with the reason, and the report counts it separately.
5. Compilation, findings, plan operations, and stream events sort by a documented key; two runs over identical bytes produce identical JSON and identical screenshots. No clock, hash seed, or hash-map iteration order reaches an output.

## 3. The grammar accepted

### 3.1 Lexical layer

A module is UTF-8 without a BOM, at most 4 MiB; the whole load is at most 256 modules and 64 MiB of source. The lexer emits `{`, `}`, `;`, a standalone `+`, a quoted string, an unquoted word, and EOF, each with a byte span. Newlines and whitespace separate tokens and are otherwise insignificant, except inside strings.

| Rule | Accepted | Rejected |
| --- | --- | --- |
| comment | `//` to end of line; `/* ... */` ends at the first `*/` | an unterminated block (`unterminated_comment`); a `/*` inside is content, not a nested start |
| single-quoted string | every byte up to the next `'`, backslash literal | an embedded `'` (split and concatenate instead) |
| double-quoted string | `\n`, `\t`, `\"`, `\\`, and every other character literally | a backslash before any other character (`invalid_escape`) |
| concatenation | quoted `+` quoted, across newlines and comments; trimming precedes escape substitution and concatenation is last | an unquoted operand (`unquoted_concat`) |
| indentation | in a double-quoted multi-line string, strip trailing whitespace before each newline and strip leading whitespace up to and including the column of the opening quote, or to the first non-space, whichever comes first; a tab in the examined whitespace counts as 8 spaces (RFC 7950 §6.1.3) | none; the rule is exact, not best effort |
| unquoted word | ends at whitespace (space, tab, CR, LF), a single or double quote, `;`, `{`, `}`, `//`, `/*`, or `*/`; `+` is an ordinary character inside the word and a token only when it follows a quoted string or stands alone | a leading `//` or `/*` is a comment, never a word; an embedded quote splits the word, so the statement is rejected rather than read as one argument |
| identifier | `[A-Za-z_][A-Za-z0-9_.-]*`, at most 64 characters | longer, or starting with a digit |
| keyword | an identifier, or `prefix:identifier` for an extension statement | a second colon |

Spans are byte offsets plus 1-based line and column; a tab in the source advances the column to the next multiple of 8, while a tab in the whitespace examined by the string-indentation rule counts as eight spaces (RFC 7950 §6.1.3). Errors are capped at 200 per module and 1,000 per compile, each cap recorded as `truncated` with the total.

### 3.2 Statement forms

```text
module    = "module" identifier "{" *statement "}"
statement = keyword [ argument ] ( ";" | "{" *statement "}" )
argument  = quoted *( "+" quoted ) / unquoted
```

| Statement | Argument | Allowed under | Compiled as |
| --- | --- | --- | --- |
| `module`, `submodule` | identifier | root | one load unit; submodule merged into the parent's definition table |
| `yang-version` | `1.1` or `1` | root, first statement | semantics are always 1.1; absent or `1` raises `legacy-yang-version` info |
| `namespace`, `prefix`, `belongs-to` | URI, identifier, module | header / submodule | namespace registry key, module-local alias, parent alias |
| `import`, `include`, `revision` | module, submodule, date | header | loaded dependency, merged submodule, selected revision |
| `organization`, `contact`, `description`, `reference` | string | any | preserved for the inspector; no semantics |
| `extension`, `argument` | identifier | module | registered and ignored; prefixed statements are preserved as opaque text |
| `feature`, `if-feature` | identifier, expression | module / any data | feature registry, evaluated at compile; disabled subtrees are recorded by path |
| `identity`, `base` | identifier | module / identity | identity graph; derived identities resolve through `base` |
| `typedef` | identifier | any | scoped type alias; restrictions checked against the base |
| `grouping`, `uses`, `refine`, `augment` | identifier, schema node id | any; `refine` and `augment` under `uses` | template expansion, property refinement, child insertion |
| `container`, `presence` | identifier, string | data | non-leaf node; presence distinguishes absent from empty |
| `leaf`, `leaf-list`, `list` | identifier | data | value node, repeated value node, keyed collection |
| `choice`, `case` | identifier | data | discriminated alternatives; no instance node |
| `anydata`, `anyxml` | identifier | data | opaque subtree, always `unverifiable` below it |
| `type` and its restrictions | identifier, literals | leaf / typedef | type slab entry; see section 5.3 |
| `key`, `unique`, `min-elements`, `max-elements`, `ordered-by` | names, bounds, enum | list / leaf-list | schema invariants and instance cardinality |
| `config`, `mandatory`, `default`, `status` | true/false, bool, value, enum | data | datastore partition, presence rules, default materialisation |
| `must`, `when` | XPath | data; `when` also `uses` and `augment` | parsed always; evaluated only in the subset below |
| `deviation`, `deviate` | schema node id | module | parsed, indexed, never applied; the target is marked `deviation_unapplied` |
| `rpc`, `action`, `input`, `output`, `notification` | identifier | module / data | separate operation tree; never addressable as datastore data |

Statement cardinality is checked, not assumed: exactly one `type` per leaf or leaf-list, at most one `key` per list, `path` only inside a `leafref`, `fraction-digits` only inside `decimal64`, `require-instance` only inside `leafref` or `instance-identifier`, and `modifier invert-match` only inside `pattern`. A key leaf may not carry `when` or `if-feature` (RFC 7950 §7.8.2). A keyword in the wrong parent is `statement_not_allowed` with both spans.

### 3.3 Subset boundaries

- **XPath.** `must` and `when` accept location paths with at most four `..` steps, one predicate per step whose form is `[leaf = literal]` or `[leaf = current()/../leaf]`, the operators `= != < <= > >=`, `and`, `or`, `not()`, `count()`, and `current()`. The YANG 1.1 functions `deref()`, `derived-from()`, `derived-from-or-self()`, `enum-value()`, `bit-is-set()`, and `text()` are outside the evaluated subset; every one is classified `xpath_unsupported`, never evaluated. Anything else is `xpath_unsupported` too; the constrained node is reported `unverifiable`, never valid. A supported expression is evaluated at each populated instance inside the bound tables; a false result is `must_violation` or `when_violation`, and a `when` on a `case` or `choice` applies to every populated node below it.
- **Regular expressions.** XSD syntax with YANG 1.1's implicit anchoring at head and tail (RFC 7950 §10.2.1): literals, `.` (any character except LF and CR), character classes with ranges and `^` negation, groups, alternation, and `? * + {m} {m,} {m,n}`. Class subtraction, `\p{...}`, and Unicode block escapes are `pattern_unsupported`. Supported patterns compile to a bounded NFA; evaluation never backtracks.
- **Deviation.** A module containing `deviation` loads, but its target is not modified. Every constraint inherited from a deviated target, and the target itself, is `unverifiable` with the deviation's span, so a green report cannot mean "this module was applied".
- **Features.** Features default to disabled, so an unrequested feature cannot silently enable constraints. A `--feature module:name` flag enables one; the compile records every excluded path. A snapshot row that targets an excluded node is `node_not_enabled`, naming the feature, not `unknown_table`.
- **Opaque nodes.** `anydata` and `anyxml` are typed nodes with no modelled children. State, notification, and action payloads are outside the datastore and outside config_db.
- **YANG 1.0.** `yang-version 1` loads with 1.1 semantics and a `legacy-yang-version` info; the 1.1-only keywords are still accepted, because silently rejecting them would reject real vendor modules that mislabel themselves.

### 3.4 Fixtures and corpus

`fixtures/yang/sonic/` and `fixtures/yang/openconfig/` hold copies of the public modules at a pinned commit, with `PROVENANCE.md` naming the repository, commit, and license; a compile test parses every one. The pinned SONiC set includes six copies with the `yang-version` statement moved before namespace and prefix and seven with the blank line moved below it. The modified copies carry a change notice near the module header. The remaining SONiC copy and the IETF and OpenConfig modules match their pinned upstream files. See [fixture provenance](fixtures/yang/PROVENANCE.md) for the file list and checksums. The corpus under `fixtures/yang/corpus/` is hand-written: at least 40 valid modules and 60 invalid fragments, each paired with `<name>.expect.json` naming the diagnostic class, line, and column, and the RFC 7950 clause the case exercises. A corpus case is never regenerated from the parser under test; the expectation is written from the RFC, and `verify-yang` compares both directions. Generated fixtures are limited to scale (`stress-1000.yang`, the 12,000-row snapshot) and are labelled as generated in their manifest, so real text and synthetic text cannot be mistaken for each other.

## 4. Resolution

### 4.1 Load and namespaces

`compile` indexes a directory by filename (`<module>[@<revision>].yang`), parses every file, then resolves imports by module name. An import with `revision-date` selects that revision or fails `revision_not_found`; without one, the newest revision wins and a tie is `module_conflict`. Two loaded modules may not share a namespace URI. An import cycle is `import_cycle` with the full chain, because a cycle makes augment order and prefix scope ambiguous. Prefixes are module-local: inside a module, `p:name` resolves only through that module's `import` list (or, in a submodule, `belongs-to`); an unprefixed name resolves in the current module's definition table. A prefix may not shadow a built-in type name, and duplicate prefixes in one module are `duplicate_prefix`.

### 4.2 Definition scopes

A `typedef`, `grouping`, `identity`, or `feature` is visible from the statement that defines it and every descendant, including inside `grouping` bodies. A definition nested in a container or grouping is invisible to siblings and to importers; a top-level definition is visible to importers through a prefix. Resolution walks an explicit scope stack built during the AST pass, so a grouping copied by `uses` carries the typedef bindings of its original scope, not the use site's. A name that resolves to two definitions at the same scope is `duplicate_definition` before any schema is built.

### 4.3 `uses`, `refine`, `augment`

`uses` expands depth-first. Each expansion pushes `(module, grouping, source span)` on a stack; a repeat of the same pair is `grouping_cycle` naming the chain, and 64 open expansions is `grouping_depth`. `refine` is applied to the expanded copy only, with the RFC 7950 §7.13.2 substatement set; a refine target that does not exist in the copy is `refine_target_missing`. A `uses` may carry `when`, which is inherited by every node it copies.

`augment` targets an absolute schema node identifier (`/prefix:a/prefix:b`) or a relative path inside a `uses`. All modules expand before any augment applies, so an augment may target a node another module's `uses` produced. Application order is the import topological order, then module name, then source order. An augment that targets a node added earlier in that order resolves; one that targets a node added later is `augment_late_target`, and a target that still does not exist after the pass is `augment_target_missing`. A target removed or never created by a feature is `augment_target_disabled`. Two augments that add the same child name to the same parent are `duplicate_child` with both spans.

### 4.4 Recursive structures

| Structure | Cap | On repeat |
| --- | --- | --- |
| `uses` expansion | 64 open | `grouping_cycle` with the chain |
| `typedef` chain | 32 | `typedef_cycle` with the chain |
| `leafref` chain | 16 | `leafref_cycle` with the chain |
| `identity` base chain | 32 | `identity_cycle` with the chain |
| `if-feature` expression nesting | 32 | `if_feature_depth` |
| augment path depth | 32 | `augment_depth` |
| XPath expression nesting | 32 | `xpath_depth` |
| JSON document nesting | 64 | `json_depth` |
| statement nesting | 64 | `statement_depth` |

A cycle is detected before the fourth visit, so the error names at least three edges even for a two-node loop; detection uses the stack itself, not a visited set, so the message is the actual chain.

## 5. Compiled schema

### 5.1 Node identity and path canonicalisation

Every node is a `NodeId(u32)` into one slab. A schema node's stable identity is the canonical path of `{namespace, local name}` steps; an instance identity adds the list key values in key order at each list step. The display form of `sonic-port`'s port list is `/sonic-port:sonic-port/PORT/PORT_LIST`; a leaf inside it is that path plus `/name`, and its identity is the four `{namespace, name}` pairs. Node ids are per compile generation and never cross an API boundary. Three renderings exist:

| Form | Example | Used for |
| --- | --- | --- |
| identity | `{(sonic-port-ns,sonic-port),(sonic-port-ns,PORT),(sonic-port-ns,PORT_LIST)}` | map keys, plan edges, dedup |
| display | `/sonic-port:sonic-port/PORT/PORT_LIST` | UI, docs, messages |
| gNMI | `sonic-port:/sonic-port/PORT/PORT_LIST[name=Ethernet0]` | paths, subscriptions |

The first column shows the module's namespace URI as `sonic-port-ns`; the identity is the URI, never the prefix, because two modules may choose the same prefix.

The display form prints the prefix at the root and whenever the defining module changes, so an augmented child cannot be mistaken for a local one. A gNMI path uses the root data node's module as its origin, even when another module adds a child by augment. Its steps omit prefixes, choices, and cases. A bare path whose first step matches two modules is `ambiguous_node` (409) with both origins, never a first-match. List keys canonicalise by schema key order, and keys sort by name in rendering while retaining schema order in identity. A key value keeps the RFC 3986 unreserved bytes plus `=` and `:` literal and percent-encodes every other byte (`%` `%25`, `/` `%2F`, `[` `%5B`, `]` `%5D`); this matches the §8.1 grammar, where `=` and `:` are legal in a value.

### 5.2 Node model

A compile-time assertion pins each `Node` at 36 bytes. The fields are `{name: u32, module: u16, kind: u8, flags: u8, parent: u32, first_child: u32, next_sibling: u32, type_id: u32, first_key: u32, line: u32, column: u16, key_count: u8}`. Sibling links keep the children in display order. A module is `{namespace: u32, prefix: u32, revision: u32, source: u32}` with the source bytes retained for finding excerpts.

### 5.3 Type system

| Type | Value | Restrictions | JSON / config_db lexical form |
| --- | --- | --- | --- |
| `int8`..`int64`, `uint8`..`uint64` | signed or unsigned integer | `range` intervals | JSON number for 8/16/32-bit, string for 64-bit (RFC 7951); config_db canonical decimal, no `+`, leading zero is `noncanonical_value` |
| `decimal64` | scaled `i128` with `fraction-digits` 1..18 | `range` over the decimal form | JSON string (RFC 7951); config_db decimal with at most that many fraction digits |
| `string` | UTF-8 | `length` in characters, `pattern` list | JSON string; any UTF-8 |
| `boolean` | two values | none | JSON boolean; config_db `true` or `false` |
| `enumeration` | name to `i32` | enum set; automatic values start at 0 | name, case-sensitive |
| `bits` | name to position 0..2^32-1 | bit set, automatic positions from 0 | space-separated names in position order |
| `binary` | octets | `length` in octets | base64 string |
| `empty` | presence | none | JSON `[null]`; config_db `""` or `"true"` |
| `identityref` | QName | `base` identities | `module:name` when foreign, else `name` |
| `instance-identifier` | schema path | `require-instance` | path with key predicates |
| `leafref` | target's type | `path`, `require-instance` | the target's form |
| `union` | ordered members | member types | first member that parses; the resolved member index is retained |

`range` and `length` are unions of inclusive intervals: values ascend strictly and may not overlap, `min` and `max` mean the base type's bounds, and a restriction outside the parent's intervals is `range_out_of_base`. A decimal64 range compares scaled integers, so `0.1` is exact. A pattern list is conjunctive; `modifier invert-match` inverts one member. An enum's automatic value is one greater than the previous, starting at 0; an explicit duplicate value is `enum_value_duplicate`. A key leaf is implicitly mandatory; a `default` on a key is `key_default`. A `default` must satisfy its type's restrictions at compile time (`default_invalid`), and a `config true` node under `config false` is `config_under_state`.

A `leafref` path is evaluated with the leafref node as the context node (or, inside a typedef, the node that uses the typedef), so a relative `../name` names its parent's child and an absolute path starts at the schema root. One equality predicate per key at a list step (`[key = current()/../name]`) is accepted; multiple adjacent predicates are allowed when a list has several keys. The target must be a leaf or leaf-list of the same schema tree, its type becomes the leafref's type, and a container or list target is `leafref_target_kind`. `require-instance` defaults to true and controls existence; `false` makes the reference syntactic only and is recorded as `leafref_not_required`. A leafref inside a union is supported only when it is the union's sole member; otherwise the leaf is `leafref_unsupported` and every instance is `unverifiable`, because a union of several reference targets has no single existence rule.

The compiler resolves prefixes through the path's declaring unit and records the immediate target separately from the inherited value type. The instance check uses the binding for that target list and compares the target key component or mapped field value. A relative path within a bound list checks the current row. Predicates, nested lists, implicit default targets, and paths outside the mapped projection yield `leafref_unverifiable` when the snapshot lacks the context to evaluate them.

### 5.4 Memory bounds

The slab holds at most 200,000 nodes (7.2 MB for node records). Retained source is at most 64 MiB across modules. Type definitions, restriction tables, and interned names are bounded by the source and statement caps rather than by a separate byte budget. A compile that would exceed the node bound is refused `SCHEMA_TOO_LARGE` with the exact node count; a statement or source bound is refused `LIMIT_EXCEEDED` with the exact count or byte total, and the previous generation stays active. A live subscription holds an `Arc` that keeps its generation alive; the server publishes one active generation and both stores as a single snapshot.

## 6. Validation

### 6.1 Two instance shapes, one engine

`config_db.json` snapshot is projected into the canonical instance tree through binding manifests; a gNMI datastore is already that tree. Both are validated by the same rule engine, and every canonical node keeps `origin: Option<RowOrigin>` so a finding can be rendered against the source row and byte span. A manifest declares `{format: "yangforge.binding.v1", module, table, schema_path, key: {separator, leaves[], defaults{}}, fields{config_db name -> leaf}, constraints{leaf -> {range?, pattern?, kind?, canonical?, unicast?}}, refs[{leaf, tables[], kind: identity|member}], rank}`. Seven tables ship: `PORT`, `PORTCHANNEL`, `VLAN`, `VLAN_MEMBER`, `ACL_TABLE`, `ACL_RULE`, `BGP_NEIGHBOR`. A reference is `identity` when the field names a target key (`VLAN_MEMBER.name`), `member` when an array field lists target keys (`ACL_TABLE.ports`), and `tables[]` may hold more than one target: `VLAN_MEMBER.port` resolves to `PORT` or `PORTCHANNEL`, and a value present in both is `ref_ambiguous`.

### 6.2 Projection rules

Keys split on the manifest separator and right-align to the declared leaves, so `BGP_NEIGHBOR` accepts both `10.0.0.1` and `default|10.0.0.1` with the leading `vrf_name` defaulting to `default`. Excess tokens produce `key_shape` with the actual token count and expected leaf count. An omitted leaf without a default produces `missing_key`. Every config_db value is a JSON string and every array element is a string; any other scalar is `invalid_type` naming the expected string. Coercion then follows section 5.3, and a failure is `invalid_type` with the expected lexical form. Field names not mapped by the manifest are `unknown_field` warnings; tables with no manifest are `unmapped_table` warnings with their row counts. `--strict` promotes both to errors, and the report always states its scope: `coverage` carries `tables_total`, `tables_mapped`, `rows`, `rows_validated`, `rows_skipped`, `fields_unmapped`, and `findings_total`. A green report therefore says exactly which tables were not checked.

Validation and diagnostic import retain the projected instance and its issues.
Diff, datastore loading, and config_db export require a complete projection.
They stop at the offending pointer for an invalid field value, too many
key tokens, a missing key leaf without a default, or a duplicate normalized
key. Export rejects repeated JSON member names before projection and
applies the same key checks to raw snapshots and instance tables.
Unmapped tables and unknown fields remain available for comparison and export.

### 6.3 Diagnostic classes

`broken_leafref(P) :=` a YANG leafref at `P` has `require-instance true`, its immediate target can be checked in the projection, and no instance of the target leaf has the referenced value. `unreferenced_binding(R,F) :=` row `R`'s manifest reference field `F` names no row in any of its declared target tables, including a key-borne reference. Manifest references use projected values even when the active schema excludes the source leaf. `range_violation(P) :=` the value parses as the leaf's base type and lies outside every declared interval, or a string/binary length is outside `length`. `pattern_mismatch(P) :=` the pattern is in the supported subset and the whole value does not match. `invalid_cidr(P) :=` a field typed as an address or prefix by its YANG leaf or by a manifest constraint fails its parser. `invalid_mac(P) :=` a field declared `mac` by its YANG leaf or by a manifest constraint is not six colon- or hyphen-separated hex octets, or a manifest with `unicast: true` carries the group bit. Findings identify their constraint source as `yang` or `binding`.

For a leafref union backed by an identity manifest reference, the validator
checks the manifest tables and can report `broken_leafref` with `source: yang`.
Member references backed by a leafref union retain the manifest finding class
and use `source: yang`. Other manifest references use `source: binding`.

| Class | Severity | Extra predicate or detail |
| --- | --- | --- |
| `broken_leafref` | error | no target value after a required leafref check or its identity-manifest fallback |
| `unreferenced_binding` | error | the named row is absent from every declared target table |
| `ref_ambiguous` | error | a reference with several target tables matches a row in more than one |
| `range_violation` | error | interval list and the failing bound |
| `pattern_mismatch` | error | pattern index, expression, and the first failing offset |
| `invalid_cidr` | error | family, prefix length, and the failing octet or group |
| `invalid_mac` | error | octet index and `multicast` reason |
| `invalid_type`, `missing_key`, `duplicate_key`, `missing_mandatory` | error | expected form, key leaf, or owning row |
| `value_conflict` | error | two VLAN rows with one `vlan_id`, or a name/ID disagreement |
| `must_violation` | error | a supported `must` is false for the populated instance |
| `when_violation` | error | a populated node has a supported `when` that is false |
| `unknown_field`, `unmapped_table` | warning | promoted by `--strict` |
| `noncanonical_value` | info | MAC case, leading zero, host bits set, key default applied |
| `pattern_unsupported`, `xpath_unsupported`, `deviation_unapplied`, `node_not_enabled`, `leafref_unverifiable` | unverifiable | reason and the statement span |

`invalid_cidr` is exact: IPv4 is four decimal octets 0..255 with no leading zero unless the octet is `0`; IPv6 follows RFC 4291 (at most one `::`, 1..4 hex digits per group, optional embedded IPv4 in the low 32 bits, no zone id); a prefix form requires `/0..32` or `/0..128`; a host-bits-set prefix is `noncanonical_value` unless the manifest declares `canonical: true`. `invalid_mac` accepts either separator consistently, rejects mixed separators, and exports uppercase colon form. A VLAN row whose key name and `vlan_id` disagree, or two VLAN rows that carry the same `vlan_id`, is `value_conflict`. `missing_key` means a declared key leaf is absent from a row, `duplicate_key` means two rows normalise to one key, and `missing_mandatory` means a manifest-mapped mandatory leaf is absent.

### 6.4 Pointers and evidence

Every finding carries the RFC 6901 pointer into the submitted document, with `~` escaped `~0` and `/` escaped `~1`, plus `table`, `key`, `field`, `value`, `schema_path`, `module`, `line`, `column`, and a trimmed source excerpt of at most 240 characters. A key-borne reference points at the row object (`/VLAN_MEMBER/Vlan4094|Ethernet0`) and names the synthetic leaf in `field`; a field reference points at the value (`/ACL_TABLE/DATAACL/ports/1`). A missing mandatory child points at the parent and sets `missing: true`. The JSON reader records a span per value, so line and column are exact even after duplicate-key rejection, which is itself `duplicate_json_key` and fails the snapshot closed before any rule runs.

### 6.5 Unverifiable, precisely

A check is `unverifiable` when the pattern or XPath is outside the subset (including the unsupported functions `deref()`, `derived-from()`, `derived-from-or-self()`, `enum-value()`, `bit-is-set()`, and `text()`), when the target module carries an unapplied deviation, when the projection cannot evaluate a leafref target, or when the type is `anydata`/`anyxml`. The API summary counts errors, warnings, informational findings, and unverifiable checks separately. The validation workspace shows error, warning, and unverifiable counts and reports how many findings the active filter hides.

### 6.6 Findings bounds

A validation run retains 20,000 findings, counts every finding by class and severity, and sets `truncated: true` once the cap is reached. `findings_total` and the class counts stay exact. Export returns 2,000 rows and states `total`, `exported`, `truncated` in the body. Finding ids are `F-<class>-<8 hex of fnv1a64(pointer|field|constraint)>` and are stable across runs. A run retains 16 validation results; a 17th evicts the oldest, and an evicted id answers 404 rather than a stale report.

## 7. Diff engine

### 7.1 Operations

The unit is an instance: a config_db row `(table, key)` or a YANG list entry `(schema path, keys)`. Rows are compared field by field. Given before `B` and after `A`: `create(r)` for `r ∈ A \ B`, `delete(r)` for `r ∈ B \ A`, and `update(r, Δ)` for `r ∈ A ∩ B` with a non-empty Δ; a key that survives with changed fields is never a delete plus create. Array fields diff element-wise for display, but the stored change is the whole array. A plan carries `{id, before, after, status: ok|blocked, applicable, ops[], trimmed_edges[], findings[], counts}`.

### 7.2 Dependency edges

The planner uses manifest references and required YANG leafrefs to global,
single-field row keys. It compares supported typed keys, such as decimal64, by
value. For union alternatives, it checks values that identify a target row in B
or A. A reference inferred from YANG adds no edge between a row operation and
itself. The following rules apply to a reference `r.f -> t`.

| Condition | Edge | Meaning |
| --- | --- | --- |
| `create(t)` and `create(r)` with `f -> t` | `create(t) → create(r)` | the target exists first |
| `create(t)` and `update(r, +f=t)` | `create(t) → update(r)` | a new binding needs its target |
| `delete(r)` where `r.f -> t` in B | `delete(r) → delete(t)` | unbind before removing the target |
| `update(r, −f=t)` and `delete(t)` | `update(r) → delete(t)` | remove the last reference first |
| `delete(t)` where `t` still referenced in A | none; plan is `blocked` | `delete_while_referenced` with the referrers |

A `member` reference expands to one edge per array element. An `identity` reference with several target tables expands to one edge per table that actually holds the key. A trimmed edge identifies the existing row by table and key. A new reference whose required target is absent from A blocks the plan with `dangling_after`.

### 7.3 Order and determinism

The graph is condensed with Tarjan's algorithm. Before condensation, every edge whose target already exists in B, is not deleted, and carries no field change is dropped as `satisfied_by_existing`, which breaks the common create-order cycle without weakening a real dependency. A remaining component larger than one node is `plan_cycle`, listing every member and edge, and the plan is blocked. Components are ordered topologically; members inside one component and ready nodes across components are ordered by `(phase, table_rank, key bytes, field)`, with phase `detach=0`, `create=1`, `update=2`, `delete=3`. Table ranks come from the manifest (`PORT` 10, `PORTCHANNEL` 11, `VLAN` 20, `VLAN_MEMBER` 30, `ACL_TABLE` 40, `ACL_RULE` 50, `BGP_NEIGHBOR` 60) and exist only as a tie-break; they never override an edge. Every operation reports the edge that placed it (`reason`), so an operator can see why `VLAN_MEMBER` follows `VLAN`, and why `ACL_RULE` precedes the `ACL_TABLE` delete.

### 7.4 Ambiguity and convergence

`plan_ambiguous` is reported when a reference matches more than one target table or two rows in one table share a key. The planner rejects duplicate normalised row keys and equal typed keys in indexed target tables in either snapshot before it builds edges. After ordering, the engine applies the plan to a clone of B and compares the semantic result with A; any difference is `plan_not_convergent` with the first divergent pointer, and the plan is `applicable: false`. A plan is capped at 10,000 operations; beyond it the response is `plan_too_large` with the exact count and **no partial plan**, because a truncated plan is the one artifact that must never be applied.

## 8. gNMI simulation

### 8.1 Path grammar

```text
path   = [ origin ":" ] *( "/" elem )
elem   = name *( "[" key "=" value "]" )
name   = 1*( ALPHA / DIGIT / "_" / "-" / "." )
value  = *( pct / unreserved / "=" / ":" )     ; "/", "[", "]", "%" must be pct-encoded
```

An empty path and a bare `/` both denote the root. A trailing slash is `path_trailing_slash`, never a synonym for the root. Duplicate keys in one element are `path_duplicate_key`; an unclosed `[` is `path_unclosed_key`; an empty element name is `path_empty_elem`. Requests accept keys in any order. The path parser sorts keys by name when rendering a request. Resolved datastore paths use the list's declared key order. A list element addressed without keys in `Get` or `Subscribe` is a prefix expansion only when it ends the path; a `Set` path without keys is `path_key_required`. `*` is accepted only as the final element for a prefix wildcard in Get/Subscribe and is refused in Set.

### 8.2 Resolution

Resolution walks the schema from the root, matching each element name against the parent's children. If a request omits the origin and the root name matches a single module, the resolver uses that module as the origin. For example, `/sonic-port/PORT` and `sonic-port:/sonic-port/PORT` address the same subtree. If multiple modules match, the resolver returns `ambiguous_node` with the candidate origins. Duplicate child names under one parent are a compile error. No match is `path_not_found` with the nearest three names and the node's key requirements. Keys are checked against the list's key leaves; an unknown key is `path_unknown_key`, a missing one `path_key_required`. A path that reaches a choice or case passes through it. RPC, action, and notification nodes are not datastore data and answer `path_not_data`.

### 8.3 Get and Set

`Get {path[], type: ALL|CONFIG|STATE|OPERATIONAL, encoding: JSON|JSON_IETF}` returns one notification per path with the longest common prefix, `update[]`, and the simulated timestamp. Defaults are materialised at read time, not stored, so deleting a leaf restores its default. `STATE` reads `fixtures/state/<name>.json`, an overlay keyed by canonical schema path; `OPERATIONAL` is declared equal to `STATE` here. An `ALL` read reports the configuration value when the configuration datastore and the overlay both hold a path, so a written leaf is never masked by an overlay; the overlay value remains visible under `STATE` and `OPERATIONAL`.

`Set {delete[], replace[], update[]}` is a single transaction: decode every value by schema type, apply to a candidate copy, then swap. The candidate check covers leaf types, list keys, direct mandatory leaves of a list entry, `config false`, and key conflicts. It does **not** evaluate choice, the manifest reference graph, or `must`/`when`; the response's `checks` object reports `references: false` and `must_when: false`. A Set verdict is therefore a type/key/mandatory verdict, not the full report `POST /api/config/validate` produces. A failure applies nothing and returns the first finding with its path and pointer. The `pointer` is an RFC 6901 pointer into the Set request body: `/delete/{i}`, `/{replace|update}/{i}/path`, or `/{replace|update}/{i}/value` followed by the offending payload member (for example `/replace/0/value/VLAN_LIST/0/vlanid`). A whole-candidate check points at the operand that wrote the failing entry, or at the whole document (`""`) when no operand did. `delete` of an absent path is a successful no-op and the result says `noop: true`; deleting a key leaf is `key_delete`; a write to a `config false` node is `read_only`. `update` merges leaves; `replace` replaces the addressed subtree and creates containers on the way, but a list ancestor must exist or be created in the same transaction with all its keys. A key supplied in the path and a different key value in the payload is `key_conflict`. The datastore is immutable: a Set builds a new value arena and swaps it inside the one published `LiveSnapshot`, so a concurrent Get sees one complete generation. A schema install rebases both stores and publishes them with the new generation. The generation and stores agree for Get and other readers that take all three from one snapshot.

### 8.4 Subscribe

`SubscribeRequest {prefix, subscription[{path, mode, sample_interval, heartbeat_interval, suppress_redundant, updates_only}], encoding}` creates a subscription; `GET /api/gnmi/subscribe/{id}/events` is the SSE stream; `DELETE` cancels it. Modes are `ON_CHANGE`, `SAMPLE`, and `TARGET_DEFINED`, which maps to `ON_CHANGE` for config leaves and 1,000 ms `SAMPLE` for telemetry counters. `SAMPLE` requires an explicit 100 ms..3,600 s interval; `0` is refused `sample_interval_required` rather than silently choosing a rate, and the target-defined default is reachable only through `TARGET_DEFINED`. `heartbeat_interval` is 1 s..3,600 s and is accepted only with `ON_CHANGE`; `suppress_redundant` only with `SAMPLE`. The first event is `sync` unless `updates_only`; then only `update`/`delete` events. Every event carries `{seq, subscription, path, op, value, previous, ts_ns, mode, reason}` and seq is monotonic per subscription. A counter path refuses `ON_CHANGE` (`on_change_unsupported`) because the simulated counter changes only when sampled, and pretending otherwise would fabricate events.

Each requested path has its own sample ordinal, heartbeat deadline, and
previous values. The initial read seeds this history even when `updates_only`
suppresses its sync. Sample intervals follow the simulated clock from its
start and skip boundaries at or before subscription creation. A Set resets
the heartbeat only on paths whose values changed. For each Set, an
`ON_CHANGE` subscription emits one event per changed canonical path, even
when several watches match. Each watch still updates its own history and
heartbeat deadline. If a heartbeat sees a deletion first, the subscription
emits one delete with the previous value and clears it from all matching
`ON_CHANGE` watches. Neither another heartbeat nor the Set notification
repeats the deletion. A leaf-list stays a JSON array in Get, sync, update,
and previous values, including for a single item.

Schema replacement checks retained configuration and state before publishing
either store. A stored path missing from the new schema returns 422 with
`unresolved_stored_path` and leaves the current generation active. Callers
can opt into dropping those paths with `discard_unresolved: true`. The module
paste dialog leaves this option unchecked. A leaf-list can become a leaf
only if it contains exactly one value, even when discarding missing paths.

Existing subscriptions read the current stores through their original schema.
If a later Set puts zero or multiple items at a path the pinned schema treats
as a leaf, the stream closes with `incompatible_value_shape`.

Stop closes the browser reader immediately. Server cancellation is
best-effort. The browser sends a DELETE for the original subscription ID,
even if the ID arrives after Stop. Each attempt has a three-second timeout.
On network errors, timeouts or HTTP 408, 502, 503 and 504 responses, the
browser retries twice, after 250 ms and then 1 s. A 404 ends the retries.

If the server never receives the DELETE, the subscription can occupy one
of the 64 slots until it closes or expires after ten simulated hours. In
manual mode the clock must advance for expiry. To release a known ID,
repeat `DELETE /api/gnmi/subscribe/{id}`. A terminal stream event such as
`stream_expired` or `cancelled` flushes queued updates and closes the reader
without scheduling a reconnect.

### 8.5 Clock and telemetry

The clock starts at 2026-01-01T00:00:00Z (`1767225600000000000` ns) and advances by 10 ms ticks at `--clock-rate` (default 1.0); `--clock-manual` replaces the ticker, and `POST /api/gnmi/clock {"advance_ms": N}` advances it explicitly, so Playwright runs are reproducible. No event timestamp ever comes from wall time. A telemetry fixture at `fixtures/telemetry/<name>.json` declares `{path, kind: counter|gauge, base, step, period, max}`; a counter is `min(max, base + ordinal*step)`, a gauge is `base + step*tri(ordinal mod period)` with integer triangle arithmetic, and the ordinal is the 10 ms tick since the clock start, so a counter begins at `base` and a gauge at phase zero. There is no random source.

### 8.6 Stream bounds

Each subscription has a 2 MiB budget for previous values across all its
paths, including overlapping watches and `updates_only` baselines. The estimate
counts path and string bytes, inline keys and values, and list elements.
It excludes map and allocator overhead. Exceeding the budget returns 413 at
creation or closes a live stream with `subscription_too_large`. Closing a
stream releases its path histories independently of the replay ring.

At most 256 paths per subscription, 64 subscriptions per process, and one SSE reader per subscription id (a second is `stream_consumed`). A subscription whose path resolves to more than 8 KiB of values is refused `subscription_too_large` with the measured size. Each subscription keeps a 1,024-event ring for the inspector and reports `history_start_seq`; the ring never silently drops an event that the SSE writer has not sent. A reconnect carrying `Last-Event-ID` replays from the ring; a gap closes with `stream_gap` and the exact missing sequence range. The per-subscription channel holds 1,024 events; overflow closes the stream with `stream_overflow` and the exact dropped count. Sample emissions draw from one process-wide token bucket that refills at 2,000 events per simulated second and is capped at a 2,000-event burst; an advance whose due samples exceed the bucket closes the heaviest sample subscriptions with `stream_rate_limit`, naming the pending count, rather than queuing without a bound. One million events per subscription ends it with `stream_event_limit`. A subscription past its `expiry_tick` is closed with `stream_expired`. Closed, expired, and cancelled subscriptions release their slots, so the 64-subscription cap is live rather than cumulative, and the cap check and insert share one lock scope.

## 9. HTTP API and CLI

### 9.1 Request policy, from day one

Validation, plan and subscription IDs are opaque and scoped to one server
instance. After a restart, an old findings URL returns 404 and cancelling
an old subscription returns `cancelled: false`.

Base `http://127.0.0.1:4400`; JSON UTF-8; `Cache-Control: no-store` for computed responses. `Host` must be `127.0.0.1:4400`, `localhost:4400`, or `server:4400`; `--allowed-host <authority>` appends one exact authority for the e2e port, and the loopback names for `--port` remain accepted. No CORS headers are sent. Every body-bearing `POST`/`PUT`/`PATCH` must be `application/json`; a bodyless `POST` is allowed but still passes the origin checks. A present `Origin` must be a loopback origin or an allowed host; `Sec-Fetch-Site: cross-site` is refused before a handler runs. Bodies cap at 8 MiB through a custom extractor that returns the JSON envelope, not a framework text rejection; path parameters are parsed by hand. A load path resolves inside `fixtures/` or an explicit `--allow-path`, and `..` or a symlink escape is refused. Inline module source is capped at 1 MiB per module and 8 MiB per request and is never written to disk. Errors are `{"error":{"code","message","details","request_id"}}`: `INVALID_REQUEST` 400, `NOT_FOUND` 404, `AMBIGUOUS_NODE` 409, `BUSY` 503, `FORBIDDEN` 403, `LIMIT_EXCEEDED` 413, `UNSUPPORTED_MEDIA_TYPE` 415, `COMPILE_ERROR`/`VALIDATION_FAILED` 422, `PLAN_BLOCKED` 409, `INTERNAL` 500.

### 9.2 Endpoints

| Method | Path | Purpose |
| --- | --- | --- |
| GET | `/api/health` | `{status, version, uptime_s, schema_id}` |
| GET | `/api/schema` | modules, revisions, node and type counts, feature set, strong `ETag` |
| POST | `/api/schema/replace` (also `/api/schema/compile`) | `{modules:[{name,source\|path}], features[], discard_unresolved?}`; generation id, diagnostics, counts |
| GET | `/api/schema/tree?module=&parent=&offset=&limit=` | paged node rows with kind, type, config, keys |
| GET | `/api/schema/node?path=` | one node: restrictions, leafref target, must/when support, description |
| GET | `/api/schema/search?q=&limit=` | ranked path completions for the editor |
| POST | `/api/config/validate` | `{snapshot: path\|inline, strict?}`; run id, summary, coverage; findings paged through the run route |
| GET | `/api/config/runs/{id}/findings?class=&severity=&table=&offset=&limit=` | findings with pointers and excerpts; `severity=unverifiable` selects the unverifiable classes before paging, and `total` counts the filtered rows; `unverifiable_hidden` counts the retained unverifiable findings the filters exclude |
| GET | `/api/config/runs/{id}/export?format=json\|markdown` | attachment for the selected run, 404 on an unknown run or an older server that lacks this route |
| POST | `/api/config/import` | config_db to canonical instance JSON with row provenance |
| POST | `/api/config/export` | raw snapshot or imported tree to config_db with canonical key and field order |
| POST | `/api/diff` | `{before, after}`; plan id, status, ops, edges, counts |
| GET | `/api/diff/{id}` | plan header, paged operations, findings |
| POST | `/api/gnmi/get` | `{path[], type, encoding}`; notifications |
| POST | `/api/gnmi/set` | `{delete[], replace[], update[]}`; atomic result |
| POST | `/api/gnmi/subscribe` | subscription id, pinned schema generation, expiry |
| GET | `/api/gnmi/subscribe/{id}/events` | SSE, `text/event-stream`, no compression |
| DELETE | `/api/gnmi/subscribe/{id}` | cancel; idempotent |
| POST | `/api/gnmi/clock` | advance the simulated clock when `--clock-manual` |
| GET | `/api/export?view=findings\|plan\|schema&format=json\|markdown` | attachment capped at 2,000 rows with total/exported/truncated. Findings default to the latest run. Use `/api/config/runs/{id}/export` for a specific report. An optional `plan_id` selects a plan or returns 404 if it is no longer available. |
| GET | `/`, `/assets/*` | Vite production build from `web/dist` |

#### Configuration export

`POST /api/config/export` accepts a raw config_db snapshot, a
`yangforge.instance.v1` import response or its `{"tables": ...}` wrapper.
A raw table may be named `tables`. An object-valued `rows` inside a wrapped
table identifies an instance tree. Mixing raw data with an instance tree
returns 400. The legacy input `{"tables": {}}` means an empty instance.
To preserve a single empty table named `tables`, submit its import response.

The base of an RFC 6901 error pointer depends on when export fails.

- A repeated JSON name returns 400 with `duplicate_json_key`. The pointer
  follows the request body, including wrapper members, for example
  `/tables/PORT/rows/Ethernet0/fields/mtu`.
- An invalid row key returns 422. Its pointer follows the config_db snapshot
  for either input form. An extra key token under `PORT` gives
  `/PORT/Ethernet0|extra`. An issue carried over from import keeps its
  original snapshot pointer.

When present, line and column refer to the submitted JSON, starting at 1.

#### Saving findings before rollback

Replace saved findings links that pass `run_id` in the query string. Older
servers ignore it and can return a different report. The run-specific route
returns 404 on those servers. Do not retry against the generic export route.

Before rollback, save the unfiltered findings pages for every report you
need. The JSON and Markdown exports omit run metadata and some finding
fields, even below the 2,000-row export limit.

1. Save the full response from `GET /api/config/runs/{id}/findings?offset=0&limit=500`.
   Keep this page even for zero findings. It records the run ID, schema ID,
   strict mode, coverage and counts.
2. Add `returned` to `offset` and save each subsequent page for the same run
   until the offset reaches `retained_matching`. If the server returns 404,
   the run is no longer available.
3. Compare `retained_matching` with `findings_total`. The server retains at
   most 20,000 findings and sets `truncated` at that threshold. Only a higher
   total means findings are missing from the saved pages. Keep the input
   snapshot, schema sources, enabled features and validation settings to
   reproduce the run.

#### Server limits

A missing `web/dist` answers `/` with `503 UI_NOT_BUILT` naming `npm --prefix web run build`; the API is unaffected. Compiles retain 4 generations, validations 16, diffs 8. At most 2 compiles run at once with a 15 s budget each. Validation, diff, import and export share 4 slots with a 10 s budget per request. A full pool answers `BUSY` 503, and a timed-out blocking task holds its permit until it ends. `Set` has a single writer; a second concurrent Set gets 409 `BUSY`. The server binary accepts `--bind`, `--port`, `--static-dir`, `--fixtures-root`, `--allow-path`, `--schema`, `--datastore`, `--allowed-host`, `--clock-manual`, `--clock-rate`, `--max-retained-runs`.

### 9.3 CLI

| Command | Purpose |
| --- | --- |
| `parse <module.yang>... [--ast] [--json]` | lex and parse only; diagnostics with spans |
| `compile <dir> [--feature m:f] [--out schema.json]` | full compile; node counts and diagnostics |
| `tree <schema.json> [--path <p>] [--depth N]` | print a subtree with types |
| `validate --schema <dir> --config <config_db.json> [--strict] [--format table\|json\|markdown] [--fail-on error\|warning]` | section 6 report |
| `diff --schema <dir> --before <a.json> --after <b.json> [--format] [--check-convergence]` | section 7 plan |
| `get --schema <dir> --datastore <json> --path <gnmi-path> [--type config\|state\|all]` | one simulated Get |
| `set --schema <dir> --datastore <json> --ops <ops.json> [--out <json>]` | offline atomic Set |
| `stream --schema <dir> --datastore <json> --path <p> --mode on_change\|sample --interval 1s --events 20 [--clock-step 1s]` | deterministic offline stream |
| `serve [--port 4400] [--bind 127.0.0.1] [--static-dir web/dist]` | HTTP server |

`compile --out` saves the module sources as `yangforge.schema.v1` when no
features are enabled. With enabled features it writes `yangforge.schema.v2`,
which requires a nonempty `features` list. Older readers reject v2. Loading
several manifests combines their selections across both versions.

Some earlier v1 manifests include enabled features. An older CLI ignores
those selections and can reject the entire datastore when one path depends
on a feature. Keep the original manifest, datastore and matching CLI
together. Before a rollback, write a separate v2 copy using the current
CLI and the same sources and `--feature` flags. If only the v1 manifest is
available, copy its module sources and selections unchanged into a new file.

```bash
(
  set -o noclobber
  manifest=$(jq -e 'select(.format == "yangforge.schema.v1" and (.features | length > 0))
    | .format = "yangforge.schema.v2"' schema.json) &&
    printf '%s\n' "$manifest" > schema-v2.json
)
```

Check each expected feature path explicitly. The default tree view can
omit deep nodes and truncate long listings. This example checks the leaf
enabled by `features:fast-path` in `fixtures/yang/corpus/valid/features.yang`.
Substitute the display path for each expected node in your schema.

```bash
yangforge tree schema-v2.json --path /f:c/x --json
```

A missing path exits with code 1. Switch to the verified v2 copy and keep
the feature-aware CLI to read the datastore. Older readers reject v2 up front.

The `yangforge.datastore.v1` manifest written by `set --out` stores lexical
strings for leaves and arrays of strings for leaf-lists. The reader accepts
older singleton arrays for scalar leaves and rejects arrays that would lose
values. Offline `stream` uses the same path validation and change detection as
Subscribe. Its JSON output preserves the types used by Get. Both `stream --ops`
and `set` exit with 1 for invalid paths, 2 for invalid values and 3 for
refused operations. In `on_change` mode, `--events` limits output only. The CLI
validates supplied operations even if sync fills the limit.

Global flags: `--json`, `--limit`, `--no-color`, `--quiet`, `--max-bytes`. `--schema` and `--strict` are per-command options, because only the commands that read a schema or promote warnings take them. `--json` forces the JSON renderer for every one-shot command and overrides `--format`; `--limit` caps printed table rows; `--max-bytes` caps every input file a command reads. Exit codes: `0` success; `1` usage, I/O, parse, or compile failure; `2` findings at or above `--fail-on` or a blocked plan; `3` refused (path outside the allowlist, read-only write, unsupported statement); `4` a section 11 bound exceeded.

## 10. Frontend

Framework-free TypeScript under `web/src`, strict with `noUncheckedIndexedAccess` and `exactOptionalPropertyTypes`, no `any`, no CDN, no web fonts (system sans and mono stacks), no icon fonts (inline SVG), no wasm. The workbench is achromatic in a Light and a Dark theme. Primary actions use `--action-bg`/`--action-ink` (near-black in Light, near-white in Dark) and are never coloured. The only hue outside status meaning is the copper leaf of the Schema fork mark, which ships as a light and a dark raster in `web/public/assets` and switches with the theme. Status is never a pill: a 6 px dot or a glyph plus plain text (`● error`, `▲ warn`, `? unverifiable`), separated by 1 px hairlines. Unverifiable results keep their own violet tone (`--unverifiable`), a 2 px dashed left rule, and `?`. They are never folded into pass or error, and any filter that hides them says `N unverifiable hidden`.

See [DESIGN.md](DESIGN.md) for the Schema fork mark and the interaction rules that guide frontend changes.

| Module | Responsibility |
| --- | --- |
| `styles/tokens.css` | every colour, size, and duration as a custom property; `:root[data-theme=light\|dark]` plus a `prefers-color-scheme` fallback |
| `styles/{base,chrome}.css`, `styles/{validate,schema,diff,gnmi,modules}.css` | primitives (buttons, inputs, segmented, split, rows, code), shell chrome, one sheet per workspace |
| `app/shell.ts`, `app/router.ts` | 44 px top bar, one workspace, 24 px status bar, 720 px Modules sheet; hash routes `#/validate` (default), `#/schema`, `#/diff`, `#/gnmi`, `#/modules`; `#/telemetry` answers as `#/gnmi` |
| `app/theme.ts` | `data-theme` on `<html>`; follows the system until the user picks, then persists `yangforge.v1.theme` |
| `app/palette.ts`, `app/shortcuts.ts` | Cmd/Ctrl+K palette (also the only place to toggle interface audio), `?` sheet, `g v`/`g s`/`g d`/`g t`/`g m` |
| `api/client.ts`, `api/types.ts` | typed fetch, ETag, abort, one error normaliser, SSE lifecycle with retry and `last-event-id`, export links |
| `store/store.ts` | one immutable tree; `idle\|loading\|ready\|error`; selection `{node, finding, op, event}`; feature draft; run history; multi-path subscription draft |
| `views/shared.ts` | workspace, 48 px header, persisted resizable split, menus, paste/drop dialog, status glyphs, code viewer |
| `views/{validate,schema,diff,gnmi}-view.ts`, `views/modules-sheet.ts` | the four workspaces and the Modules & Features sheet |
| `canvas/{dpr,camera,hit,text,palette,schema-tree}.ts` | shared primitives, the CSS-token palette, and the schema-tree painter |
| `util/path-complete.ts` | pure completion engine: context, keys, values, ranking |
| `util/fmt.ts`, `util/storage.ts` | canonical path and pointer text, typed values, namespaced storage |
| `ui/*`, `audio/foley.ts` | icons, dialog, toast, live region; lazy `AudioContext`, persisted `yangforge.mute`, muted by default |

**Shell.** The top bar holds the fork mark and `yangforge`, the tabs Validate, Schema, Diff, and gNMI, and on the right the Modules trigger (`sonic · N modules`, with a dot while feature edits are unsaved), the `⌘K` button, and the Light/Dark toggle. There is no side rail and no mute button. The status bar shows a health dot, `schema <short digest> · local sim`, `● SSE open · N paths` only while a stream is open, the simulated clock (which opens gNMI), and `? Shortcuts`. Metrics that belong to one view stay in that view's footer. The body never scrolls on desktop: the root is `100dvh` with `overflow: hidden`, and every pane scrolls internally. Splits are resizable by pointer or by arrow keys on the handle, and the fraction persists per view. At 900 px and below the split stacks, and there is no horizontal overflow at 390 px.

**Modules sheet.** `#/modules`, `g m`, or the trigger opens a 720 px right drawer over the current workspace. It is modal: the chrome is inert, focus is trapped, Escape closes it, and focus returns to the opener. The header gives the module, node, excluded, and unapplied-deviation counts, along with `+ Paste / Upload .yang`, `Recompile (N)` (the primary action while edits are pending), and `Reset pending`. Each module lists its `if-feature` checkboxes. Recompiling sends `POST /api/schema/replace` with an empty `modules` array and the drafted `features`. Both feature edits and pasted modules use this route so older servers that ignore `discard_unresolved` return 404. The browser keeps the draft and never retries on `/api/schema/compile`. A pasted module is compiled as `[{name, source}]`, which replaces the compiled set, and the dialog says so. Diagnostics carry line and column. Unapplied deviations use the unverifiable rule, and `Filter in Schema →` scopes the tree.

**Schema canvas.** Deterministic layered layout: `x = depth * 200`, `y = leaf ordinal * 26` from an in-order walk, internal nodes at the midpoint of their children, node box 176x20. The layout is pure and golden-tested, so the canvas and the DOM mirror cannot disagree. Colours come from a `CanvasPalette` that reads the `--canvas-*` tokens on mount and on every theme change, so the draw loop names no colour literal. Backing store `css * min(devicePixelRatio, 2)`, `setTransform(dpr,0,0,dpr,0,0)`, hairlines at `Math.round(x) + 0.5`, one dirty-flag `requestAnimationFrame`, no allocation in the draw loop, no `shadowBlur`. The connector chain from the selected node to its root is drawn in `--canvas-edge-active`. Mandatory and list nodes are not given a colour. Camera `{x,y,scale}` clamps to `[0.1, 4]`. Culling uses per-depth arrays sorted by `y` and two binary searches. LOD: below 0.3, one aggregate row per depth with node counts; 0.3..0.6, 2 px marks, no edges or labels; 0.6..1.0, boxes and edges, with labels only for the selected and hovered node; at or above 1.0, labels for at most 200 visible nodes. The frame budget is 4,000 drawn nodes; above it the painter takes every `k`-th node and reports `sampled <drawn> of <visible>`. Hit-testing is a 64 px spatial hash. Every canvas is `aria-hidden`. A virtualized DOM tree (`role="tree"`) is the keyboard and screen-reader surface.

**Autocomplete.** The engine parses the text before the cursor into a `(resolved prefix, pending segment)` pair, then returns at most the caller's limit. Candidates are child names of the resolved node; key names inside `[`; and distinct key values seen in the bracketed paths of the crawled schema, plus a fixed seed table of SONiC names. It accepts display paths and gNMI paths. Ranking is exact prefix, case-insensitive prefix, subsequence, then schema order. `Enter` accepts, `Tab` accepts and keeps editing, `Esc` closes, `aria-activedescendant` tracks the highlight, and the dropdown footer lists the keys.

**Views.**

- **Validate** (36/64): the header holds a fixture selector, `Paste / Drop JSON` (submits `{snapshot:{inline}}`), clickable `● errors ▲ warnings ? unverifiable` counts, Strict, Validate, and a `⋯` menu with run history and `GET /api/config/runs/{id}/export` as JSON or Markdown. The left pane filters by text, table, and class, and shows two-line rows with real offset pagination plus an expandable coverage line. The stage shows the diagnosis header, the pointer, ACTUAL VALUE / ALLOWED CONSTRAINT / SCHEMA NODE, and a source viewer that highlights the failing line. For an inline snapshot the viewer shows the whole pasted document. For a disk fixture it shows the finding's server-side excerpt: there is no fixture-source endpoint, so `--allow-path` stays the only file boundary.
- **Schema** (32/68): the header holds the bounded path autocomplete, Module and Kind filters, and [Spec | Split | Graph]. The left pane is a pyang-style virtualized tree. It hides the default `rw` and shows `ro`, `key`, and `*` with right-aligned types. The initial crawl reserves space for roots first, then loads whole branches up to 6,000 nodes. Expand a deferred branch to load its children. If the schema has more than 6,000 roots, `More roots` fetches up to 500 more per click. The tree rejects pages from a different schema generation. The Spec stage shows the breadcrumb, `Watch in gNMI →`, description, copyable display and gNMI paths, type and restrictions, constraints (supported, or unverifiable with the reason), and the SONiC binding. A bad path offers `Clear path` and `Retry`.
  **Watch in gNMI** requests the ancestor list keys from the node detail's
  `required_keys` in schema order. Each `step` is a zero-based data path
  index. The form requires a nonempty value only when `allow_empty` is false.
  With older servers, Watch reads ancestor keys from the schema tree.
  A list at the end of the path can be watched as a prefix.
- **Diff** (46/54): the header holds Before ⇄ After pickers, inline paste, the verdict (`✓ Replay converges` or `✕ Blocked`), an `ops · deps · trimmed` popover for `satisfied_by_existing` edges, Plan, and the `/api/export?view=plan` menu. The left pane groups ops by phase (DETACH, CREATE, UPDATE, DELETE), marks dependencies ↑ and dependents ↓, and ends with a create/update/delete tally. The stage shows the placement reason, a unified field diff, clickable MUST RUN AFTER / REQUIRED BY rows, and trimmed edges. A blocked plan shows its class, message, cycle members, and refusing edges, with `Validate After Snapshot →`.
- **gNMI** (32/68): the composer holds up to 256 subscription paths, each with a SAMPLE/ON_CHANGE/TARGET_DEFINED mode and an interval, plus advanced heartbeat, suppress_redundant, and updates_only. Start and Stop show the stream state. Below them is a [Subscribe | Get | Set] tab group. Get offers ALL, CONFIG, and STATE. Set always carries the notice that it checks types, keys, and mandatory leaves only. The stage holds the manual clock bar, a 150 px canvas rail with one lane per path (hollow square for sync, amber for update, red for delete, a selection frame, and the playhead), the event log with the 1,024-event ring and paused auto-scroll, and a delta strip showing `previous → value`.

**Chrome and states.** The command palette, the `?` sheet, a 2 px focus ring, and a polite live region announce compile, validation, Set, and stream start/stop/error, never every telemetry event. Empty states name the artifact and the action that creates it. Errors name the module, line, column, and expected shape, and a failed schema offers a retry, never a destructive reload. Motion is `transform`/`opacity`/colour only, 100–150 ms, and reduced motion still changes state. Interface audio is muted by default and toggled only from the palette.

## 11. Numeric limits

| Input | Bound | Behaviour |
| --- | --- | --- |
| module file / load source / modules | 4 MiB / 64 MiB / 256 | `LIMIT_EXCEEDED`, nothing compiled |
| statements per module / compile | 2,000,000 / 5,000,000 | refused with the exact count |
| parser diagnostics | 200 per module, 1,000 per compile | `truncated: true`, exact totals |
| schema nodes / retained source | 200,000 / 64 MiB | `SCHEMA_TOO_LARGE` for nodes, `LIMIT_EXCEEDED` for source, previous generation kept |
| type chain, uses, leafref, identity, XPath, JSON depth | 32, 64, 16, 32, 32, 64 | typed cycle or depth error naming the chain |
| range intervals / patterns / enums / bits / union members | 64 / 32 / 4,096 / 1,024 / 64 | compile error with the statement span |
| config_db file / rows / mapped tables | 32 MiB / 200,000 / 7 | `LIMIT_EXCEEDED` or a bounded coverage report |
| findings per run / export rows | 20,000 / 2,000 | `truncated: true`, exact class counts |
| plan operations | 10,000 | `plan_too_large`, no partial plan |
| validation / diff runs retained | 16 / 8 | oldest evicted, 404 afterwards |
| compile / shared validation, diff, import and export concurrency | 2 / 4 | `BUSY` 503; a timed-out task holds its permit |
| API body / SSE event / subscription paths | 8 MiB / 8 KiB / 256 | 413 / `subscription_too_large` / refused |
| retained path history per subscription | 2 MiB | 413 or `subscription_too_large` on growth |
| subscriptions / ring / channel | 64 / 1,024 / 1,024 | typed stream close with exact dropped count |
| stream rate / events per subscription | 2,000/s / 1,000,000 | `stream_rate_limit` / `stream_event_limit` |
| canvas drawn nodes / labels | 4,000 / 200 per frame | deterministic stride, `sampled` readout |

## 12. Failure modes

| Condition | Detection | Result | Recovery |
| --- | --- | --- | --- |
| module ends inside a string or statement | lexer or parser span at EOF | `parse_error` with line/column, module rejected, previous generation kept | fix the module; the UI links the line |
| import, revision, or prefix missing | load-time index miss | `import_not_found`/`revision_not_found`/`unknown_prefix` with the chain | add the module or flag |
| grouping, typedef, leafref, or identity cycle | stack repeat before the cap | typed cycle error naming every edge | break the chain |
| augment target missing or late | post-expansion lookup | `augment_target_missing` or `augment_late_target` with module and path | move the augment after its target or remove it |
| unsupported pattern or XPath | subset classifier at compile | node marked `unverifiable`, never valid | extend the subset; the report states the gap |
| duplicate JSON object name | reader sees a repeated name | `duplicate_json_key` at the second span, snapshot fails closed | fix the file; no partial validation |
| config_db table outside the manifests | table index miss | `unmapped_table` warning plus coverage counts, rows not validated | add a manifest or accept the stated scope |
| broken reference | manifest or leafref lookup | `unreferenced_binding`/`broken_leafref` with pointer and target table | create the target or remove the value |
| plan cycle | Tarjan component > 1 after trimming | `plan_cycle` with members and edges, `applicable: false` | change one side of the cycle |
| plan not convergent | replay against A | `plan_not_convergent` at the first divergent pointer | report it; the ordering has a bug |
| Set validation failure | candidate types, keys, mandatory, config, key conflicts | 422, nothing applied, first finding with path; references and `must`/`when` are not evaluated and `checks` says so | fix the value; the store is unchanged |
| stalled SSE reader | channel at 1,024 | `stream_overflow`, stream closed, exact dropped count | resubscribe; the inspector keeps its ring |
| schema generation evicted while streaming | subscription holds an `Arc` | the stream continues on its pinned generation | none needed; new requests use the newest |

## 13. Tradeoffs

| Decision | Chosen because | Cost |
| --- | --- | --- |
| Hand-written lexer, parser, and JSON reader | exact string indentation, duplicate-key rejection, and a span per value are not available from a generic parser | grammar and reader maintenance; the corpus must carry the weight a generated parser would |
| Own schema model, no libyang binding | no C dependency, no panic path, bounded memory, deterministic order, one process for CLI and server | no full XSD regex or XPath, and deviations are reported instead of applied |
| Binding manifests instead of inferring SONiC table grammar | config_db uses `:`/`\|` separators, `Vlan100` names, string values, and keys that are leafrefs only by convention; guessing produces confident wrong rows | one checked-in artifact per table, and validation is explicitly scoped to the mapped tables |
| `unverifiable` for the unmodelled subset | a pattern or `must` that is not evaluated must never read as a pass | more report vocabulary, and a green run can still carry unverifiable rows |
| Plan as a DAG with a convergence replay | the artifact is applied to a switch; topological intuition is not proof | Tarjan, a clone, and a replay per diff |
| JSON over HTTP and SSE, no gRPC/protobuf | browser-native, no protoc, no generated code, and the simulator is honest about not being a gNMI endpoint | not wire-compatible with real gNMI clients; documented in scope and in every response's `transport` field |
| Simulated clock and closed-form telemetry | two runs and two screenshots are byte-identical; no flaky timing | timestamps are not real, and a counter cannot prove a real device's rate |
| Fail-closed plan size | a truncated plan is worse than no plan | a 10,001-row change needs to be split by table |

## Rulings

Amendments are appended here by the arbiter, each with the reason it was needed.

- **2026-11-30, §6.1, manifest references are not YANG leafrefs.** SONiC's cross-table references are conventions in `config_db.json`, not `leafref` statements in the vendored modules. They are compiled from the binding manifest into the same rule engine, and the finding class is `unreferenced_binding` rather than `broken_leafref`; the `broken_leafref` class is reserved for a real YANG `leafref`. Both carry the same pointer and target evidence, and the report names the constraint source, so the two cannot be confused.
- **2026-11-30, §8, SSE instead of gRPC.** A browser workbench needs a stream without generated protobuf clients. Subscriptions are gNMI-shaped JSON over Server-Sent Events, the datastore and path grammar follow gNMI, and `transport: "sse-sim"` is present in every response. This is a simulator, not a gNMI endpoint, and the scope section says so.
- **2026-11-30, §3.1, unquoted strings end at a quote.** RFC 7950 §6.1.3 forbids both quote characters in an unquoted string. The lexer terminates the word at either quote, so `default foo"bar";` becomes an unquoted word followed by a quoted string and the parser rejects the statement; treating the bytes as one argument would accept text the RFC forbids.
- **2026-11-30, §5.1/§6.1, vendored SONiC leaf names.** The pinned SONiC modules name the `PORT` key `name` and the `VLAN_MEMBER` key `name port`; the examples and manifest keys use those names. The earlier `port_name` and `vlan_name` spellings belong to a different SONiC generation and are not in the vendored text.
- **2026-11-30, §3.4, one-line `yang-version` normalization.** Several upstream SONiC modules place `yang-version` after `namespace` and `prefix`, which RFC 7950 §7.1.2 forbids and the parser refuses. For those modules only, the vendored copy moves that one line to the first statement; `PROVENANCE.md` records it and the hashes are of the normalized copies. Every other byte is upstream.
- **2026-12-01, §5.1, `=` stays literal in a key value.** The §8.1 grammar already admitted `=` and `:`, and `escape_key_value` emitted them literally. The §5.1 example that rendered `=` as `%3D` was the error; encoding now matches the grammar and the encoder. A unit test pins `a=b`.
- **2026-12-01, §3.4, thirteen SONiC copies moved one line.** The original note covered only the six files where upstream put `yang-version` after `namespace` and `prefix`. Seven more files already had it first and differ only because the blank line after `module` moved below it. `PROVENANCE.md` now lists both groups separately, and `sonic-vrf.yang` remains byte-identical. No semantic content changed in any copy.
- **2026-12-01, §3.3, the five YANG functions are unsupported.** The evaluator has no identity or bits context, so `deref()`, `derived-from()`, `derived-from-or-self()`, `enum-value()`, and `bit-is-set()` cannot be answered without inventing a value. The parser recognises each name and returns `xpath_unsupported`; the constrained node is `unverifiable`. This corrects the earlier §3.3 list, which named them as accepted.
- **2026-11-30, §3.2, `error-app-tag` spelling.** RFC 7950 §7.5.4.1 spells the substatement `error-app-tag`; the S1 keyword table had `error-appender`. The table now accepts the RFC spelling under `must`, `range`, `length`, and `pattern`.
- **2026-11-30, §8.3 and §12, the Set candidate check is narrower than the validation report.** The implementation validates leaf types, list keys, direct mandatory leaves, `config false`, and key conflicts on the candidate copy. It does not run the manifest reference graph, choice analysis, or `must`/`when`; the JSON response exposes `checks.references: false` and `checks.must_when: false` rather than implying a full pass. The full rule engine remains `POST /api/config/validate`, and README states the same boundary. This is recorded rather than hidden because a Set that returns `applied: true` must not be read as a complete config_db validation.
- **2026-12-01, §5.4/§11, only implemented memory bounds are documented.** The compiler enforces the node, statement, diagnostic, and source caps. It has no separate symbol, type, or restriction byte budget: the interned local-name table is bounded by the node cap, and the type and restriction slabs by the statement and source caps. The earlier 500,000-symbol, 16 MB type, and 32 MB symbol-table rows described budgets that do not exist. Those rows are removed; the remaining bounds are the ones the code refuses with a typed error.
- **2026-12-08, §8.3, the server publishes one atomic snapshot.** The generation, configuration datastore, and state overlay live in one `LiveSnapshot`; an install or Set swaps the whole value under the single-writer lock. The version-marker retry and the four-generation cache were removed. Each subscription still retains its generation directly.
