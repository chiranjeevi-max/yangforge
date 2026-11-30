//! Schema digest over sorted, length-prefixed module bytes.
//!
//! The digest is FNV-1a-64. Modules are sorted by name and revision; each
//! contributes its name, revision, and source length before its bytes, so two
//! different module sets cannot hash the same byte stream by concatenation.

use std::collections::BTreeSet;

/// FNV-1a offset basis.
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
/// FNV-1a prime.
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// One module input to the digest.
#[derive(Debug, Clone, Copy)]
pub struct DigestModule<'a> {
    /// Module name.
    pub name: &'a str,
    /// Selected revision, when declared.
    pub revision: Option<&'a str>,
    /// Module source bytes.
    pub source: &'a [u8],
}

/// Computes the schema digest.
pub fn schema_digest(modules: &[DigestModule<'_>]) -> u64 {
    let mut ordered: Vec<&DigestModule<'_>> = modules.iter().collect();
    ordered.sort_by(|left, right| {
        (left.name, left.revision, left.source).cmp(&(right.name, right.revision, right.source))
    });
    let mut state = FNV_OFFSET;
    let mut seen: BTreeSet<(&str, Option<&str>)> = BTreeSet::new();
    for module in ordered {
        if !seen.insert((module.name, module.revision)) {
            continue;
        }
        hash_bytes(&mut state, module.name.as_bytes());
        hash_byte(&mut state, 0);
        hash_bytes(&mut state, module.revision.unwrap_or("").as_bytes());
        hash_byte(&mut state, 0);
        let length = u64::try_from(module.source.len()).unwrap_or(u64::MAX);
        hash_bytes(&mut state, &length.to_le_bytes());
        hash_bytes(&mut state, module.source);
    }
    state
}

fn hash_byte(state: &mut u64, byte: u8) {
    *state ^= u64::from(byte);
    *state = state.wrapping_mul(FNV_PRIME);
}

fn hash_bytes(state: &mut u64, bytes: &[u8]) {
    for byte in bytes {
        hash_byte(state, *byte);
    }
}

#[cfg(test)]
mod tests {
    use super::{DigestModule, schema_digest};

    #[test]
    fn order_and_duplicates_do_not_change_the_digest() {
        let first = DigestModule {
            name: "a",
            revision: Some("2026-01-01"),
            source: b"module a {}",
        };
        let second = DigestModule {
            name: "b",
            revision: None,
            source: b"module b {}",
        };
        assert_eq!(
            schema_digest(&[first, second]),
            schema_digest(&[second, first])
        );
        assert_eq!(
            schema_digest(&[first, second]),
            schema_digest(&[second, first, first])
        );
    }

    #[test]
    fn different_bytes_change_the_digest() {
        let first = DigestModule {
            name: "a",
            revision: None,
            source: b"module a {}",
        };
        let second = DigestModule {
            name: "a",
            revision: None,
            source: b"module a { }",
        };
        assert_ne!(schema_digest(&[first]), schema_digest(&[second]));
    }
}
