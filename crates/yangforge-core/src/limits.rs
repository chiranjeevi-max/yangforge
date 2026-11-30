//! Numeric bounds from `ARCHITECTURE.md` sections 3.1, 4.4, and 11.
//!
//! The syntax layer enforces the module-size, nesting, statement-count,
//! diagnostic-count, identifier, and argument bounds. The load-level bounds are
//! defined here so the resolver in S2 reads the same constants.

/// Maximum bytes in one module source (4 MiB).
pub const MAX_MODULE_BYTES: usize = 4 * 1024 * 1024;

/// Maximum bytes across one load (64 MiB).
pub const MAX_LOAD_BYTES: usize = 64 * 1024 * 1024;

/// Maximum modules in one load (256).
pub const MAX_MODULES_PER_LOAD: usize = 256;

/// Maximum rows in one config_db snapshot (200,000).
pub const MAX_CONFIG_DB_ROWS: u64 = 200_000;

/// Maximum statement nesting depth, including the module body (64).
pub const MAX_STATEMENT_DEPTH: u32 = 64;

/// Maximum statements in one module (2,000,000).
pub const MAX_STATEMENTS_PER_MODULE: u64 = 2_000_000;

/// Maximum statements across one compile (5,000,000).
pub const MAX_STATEMENTS_PER_COMPILE: u64 = 5_000_000;

/// Maximum nodes in one compiled schema (200,000).
pub const MAX_SCHEMA_NODES: usize = 200_000;

/// Maximum diagnostics retained for one module (200).
pub const MAX_DIAGNOSTICS_PER_MODULE: usize = 200;

/// Maximum diagnostics retained for one compile (1,000).
pub const MAX_DIAGNOSTICS_PER_COMPILE: usize = 1_000;

/// Maximum bytes in one statement argument (1 MiB).
///
/// This matches the inline-module request bound in `ARCHITECTURE.md` section
/// 9.1 and is far above the largest argument in any published module.
pub const MAX_ARGUMENT_BYTES: usize = 1024 * 1024;

/// Maximum bytes in one identifier (64 characters, all ASCII).
pub const MAX_IDENTIFIER_BYTES: usize = 64;

#[cfg(test)]
mod tests {
    use super::{
        MAX_ARGUMENT_BYTES, MAX_CONFIG_DB_ROWS, MAX_DIAGNOSTICS_PER_COMPILE,
        MAX_DIAGNOSTICS_PER_MODULE, MAX_IDENTIFIER_BYTES, MAX_LOAD_BYTES, MAX_MODULE_BYTES,
        MAX_MODULES_PER_LOAD, MAX_SCHEMA_NODES, MAX_STATEMENT_DEPTH, MAX_STATEMENTS_PER_COMPILE,
        MAX_STATEMENTS_PER_MODULE,
    };

    #[test]
    fn bounds_match_the_architecture() {
        assert_eq!(MAX_MODULE_BYTES, 4_194_304);
        assert_eq!(MAX_LOAD_BYTES, 67_108_864);
        assert_eq!(MAX_MODULES_PER_LOAD, 256);
        assert_eq!(MAX_CONFIG_DB_ROWS, 200_000);
        assert_eq!(MAX_STATEMENT_DEPTH, 64);
        assert_eq!(MAX_STATEMENTS_PER_MODULE, 2_000_000);
        assert_eq!(MAX_STATEMENTS_PER_COMPILE, 5_000_000);
        assert_eq!(MAX_SCHEMA_NODES, 200_000);
        assert_eq!(MAX_DIAGNOSTICS_PER_MODULE, 200);
        assert_eq!(MAX_DIAGNOSTICS_PER_COMPILE, 1_000);
        assert_eq!(MAX_IDENTIFIER_BYTES, 64);
        assert_eq!(MAX_ARGUMENT_BYTES, 1_048_576);
    }
}
