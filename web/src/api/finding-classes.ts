/**
 * Every finding class the server can emit.
 *
 * This array is the single TypeScript source for `FindingClass`; the Rust test
 * in `crates/yangforge-server/tests/contract.rs` checks it against
 * `yangforge_core::validate::ALL_CLASSES`, so a new class cannot ship on one
 * side only.
 */
export const FINDING_CLASSES = [
  "broken_leafref",
  "unreferenced_binding",
  "ref_ambiguous",
  "range_violation",
  "pattern_mismatch",
  "invalid_cidr",
  "invalid_mac",
  "invalid_type",
  "missing_key",
  "key_shape",
  "duplicate_key",
  "duplicate_json_key",
  "missing_mandatory",
  "value_conflict",
  "unknown_field",
  "unmapped_table",
  "noncanonical_value",
  "pattern_unsupported",
  "xpath_unsupported",
  "must_violation",
  "when_violation",
  "deviation_unapplied",
  "node_not_enabled",
  "leafref_unverifiable",
] as const;

export type FindingClass = (typeof FINDING_CLASSES)[number];
