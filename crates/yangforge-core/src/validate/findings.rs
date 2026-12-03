//! Finding classes, stable ids, and the bounded collector.

use crate::error::Severity;
use crate::span::Span;
use std::collections::BTreeMap;

/// The constraint that produced a finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConstraintSource {
    /// A YANG statement.
    Yang,
    /// A binding manifest.
    Binding,
}

impl ConstraintSource {
    /// Stable lower-case name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Yang => "yang",
            Self::Binding => "binding",
        }
    }
}

/// Every validation finding class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FindingClass {
    /// A YANG leafref has no target instance.
    BrokenLeafref,
    /// A manifest reference names no row.
    UnreferencedBinding,
    /// A reference matches more than one target table.
    RefAmbiguous,
    /// A value lies outside every interval.
    RangeViolation,
    /// A supported pattern did not match.
    PatternMismatch,
    /// An address or prefix is malformed.
    InvalidCidr,
    /// A MAC address is malformed or multicast.
    InvalidMac,
    /// A value is not the type's lexical form.
    InvalidType,
    /// A declared key leaf is absent.
    MissingKey,
    /// A key has more tokens than the manifest's key leaves.
    KeyShape,
    /// Two rows normalise to one key.
    DuplicateKey,
    /// The JSON document repeats an object member.
    DuplicateJsonKey,
    /// A mandatory leaf is absent.
    MissingMandatory,
    /// Two rows or fields disagree.
    ValueConflict,
    /// A field has no manifest mapping.
    UnknownField,
    /// A table has no manifest.
    UnmappedTable,
    /// A value is valid but not canonical.
    NoncanonicalValue,
    /// A pattern is outside the subset.
    PatternUnsupported,
    /// A `must` or `when` is outside the subset.
    XPathUnsupported,
    /// A supported `must` evaluated to false.
    MustViolation,
    /// A supported `when` evaluated to false.
    WhenViolation,
    /// A deviation was not applied.
    DeviationUnapplied,
    /// A row targets a feature-disabled node.
    NodeNotEnabled,
    /// A leafref cannot be checked.
    LeafrefUnverifiable,
}

impl FindingClass {
    /// Stable lower-case name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BrokenLeafref => "broken_leafref",
            Self::UnreferencedBinding => "unreferenced_binding",
            Self::RefAmbiguous => "ref_ambiguous",
            Self::RangeViolation => "range_violation",
            Self::PatternMismatch => "pattern_mismatch",
            Self::InvalidCidr => "invalid_cidr",
            Self::InvalidMac => "invalid_mac",
            Self::InvalidType => "invalid_type",
            Self::MissingKey => "missing_key",
            Self::KeyShape => "key_shape",
            Self::DuplicateKey => "duplicate_key",
            Self::DuplicateJsonKey => "duplicate_json_key",
            Self::MissingMandatory => "missing_mandatory",
            Self::ValueConflict => "value_conflict",
            Self::UnknownField => "unknown_field",
            Self::UnmappedTable => "unmapped_table",
            Self::NoncanonicalValue => "noncanonical_value",
            Self::PatternUnsupported => "pattern_unsupported",
            Self::XPathUnsupported => "xpath_unsupported",
            Self::MustViolation => "must_violation",
            Self::WhenViolation => "when_violation",
            Self::DeviationUnapplied => "deviation_unapplied",
            Self::NodeNotEnabled => "node_not_enabled",
            Self::LeafrefUnverifiable => "leafref_unverifiable",
        }
    }

    /// Default severity.
    pub const fn severity(self) -> Severity {
        match self {
            Self::UnknownField | Self::UnmappedTable => Severity::Warning,
            Self::NoncanonicalValue => Severity::Info,
            Self::PatternUnsupported
            | Self::XPathUnsupported
            | Self::DeviationUnapplied
            | Self::NodeNotEnabled
            | Self::LeafrefUnverifiable => Severity::Info,
            _ => Severity::Error,
        }
    }

    /// Whether the class marks a constraint that could not be checked.
    pub const fn is_unverifiable(self) -> bool {
        matches!(
            self,
            Self::PatternUnsupported
                | Self::XPathUnsupported
                | Self::DeviationUnapplied
                | Self::NodeNotEnabled
                | Self::LeafrefUnverifiable
        )
    }

    /// Default constraint source.
    pub const fn source(self) -> ConstraintSource {
        match self {
            Self::UnreferencedBinding
            | Self::RefAmbiguous
            | Self::UnknownField
            | Self::UnmappedTable => ConstraintSource::Binding,
            _ => ConstraintSource::Yang,
        }
    }
}

/// One validation finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// Stable id.
    pub id: String,
    /// Class.
    pub class: FindingClass,
    /// Severity.
    pub severity: Severity,
    /// RFC 6901 pointer into the submitted document.
    pub pointer: String,
    /// Table name.
    pub table: String,
    /// Row key.
    pub key: String,
    /// Field name.
    pub field: Option<String>,
    /// Offending value.
    pub value: Option<String>,
    /// Schema path of the constrained node.
    pub schema_path: Option<String>,
    /// Module that defines the constraint.
    pub module: Option<String>,
    /// Source line.
    pub line: u32,
    /// Source column.
    pub column: u32,
    /// Trimmed source excerpt.
    pub excerpt: String,
    /// Human-readable explanation.
    pub message: String,
    /// Which constraint produced the finding.
    pub source: ConstraintSource,
    /// Whether the finding points at a parent because a mandatory child is absent.
    pub missing: bool,
}

/// A finding under construction.
pub struct FindingBuilder<'a> {
    /// Class.
    pub class: FindingClass,
    /// Severity; defaults to the class severity.
    pub severity: Option<Severity>,
    /// Pointer.
    pub pointer: String,
    /// Table.
    pub table: &'a str,
    /// Key.
    pub key: &'a str,
    /// Field.
    pub field: Option<&'a str>,
    /// Value.
    pub value: Option<String>,
    /// Schema path.
    pub schema_path: Option<String>,
    /// Module.
    pub module: Option<String>,
    /// Span.
    pub span: Span,
    /// Message.
    pub message: String,
    /// Constraint source; defaults to the class source.
    pub source: Option<ConstraintSource>,
}

impl<'a> FindingBuilder<'a> {
    /// Builds a finding with the class defaults.
    pub fn build(self, text: &str) -> Finding {
        let severity = self.severity.unwrap_or_else(|| self.class.severity());
        let source = self.source.unwrap_or_else(|| self.class.source());
        let id = finding_id(self.class, &self.pointer, self.field, &self.message);
        Finding {
            id,
            class: self.class,
            severity,
            pointer: self.pointer,
            table: self.table.to_string(),
            key: self.key.to_string(),
            field: self.field.map(str::to_string),
            value: self.value,
            schema_path: self.schema_path,
            module: self.module,
            line: self.span.line,
            column: self.span.column,
            excerpt: excerpt(text, self.span),
            message: self.message,
            source,
            missing: self.class == FindingClass::MissingMandatory,
        }
    }
}

/// Computes a stable finding id.
pub fn finding_id(
    class: FindingClass,
    pointer: &str,
    field: Option<&str>,
    constraint: &str,
) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for part in [pointer, field.unwrap_or(""), constraint] {
        for byte in part.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("F-{}-{:08x}", class.as_str(), hash as u32)
}

fn excerpt(text: &str, span: Span) -> String {
    let start = usize::try_from(span.offset).unwrap_or(0);
    let end = usize::try_from(span.end_offset).unwrap_or(start);
    let Some(slice) = text.get(start..end) else {
        return String::new();
    };
    let mut out: String = slice.chars().take(240).collect();
    if slice.chars().count() > 240 {
        out.push('…');
    }
    out
}

/// Maximum findings retained by one run.
pub const MAX_FINDINGS: usize = 20_000;

/// The bounded finding collector.
#[derive(Debug, Clone)]
pub struct Findings {
    items: Vec<Finding>,
    totals: BTreeMap<FindingClass, u64>,
    total: u64,
    errors: u64,
    warnings: u64,
    infos: u64,
    unverifiable: u64,
    truncated: bool,
}

impl Findings {
    /// An empty collector.
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            totals: BTreeMap::new(),
            total: 0,
            errors: 0,
            warnings: 0,
            infos: 0,
            unverifiable: 0,
            truncated: false,
        }
    }

    /// Records one finding.
    pub fn push(&mut self, finding: Finding) {
        self.total = self.total.saturating_add(1);
        *self.totals.entry(finding.class).or_insert(0) += 1;
        match finding.severity {
            Severity::Error => self.errors = self.errors.saturating_add(1),
            Severity::Warning => self.warnings = self.warnings.saturating_add(1),
            Severity::Info => {
                if finding.class.is_unverifiable() {
                    self.unverifiable = self.unverifiable.saturating_add(1);
                } else {
                    self.infos = self.infos.saturating_add(1);
                }
            }
        }
        if self.items.len() >= MAX_FINDINGS {
            self.truncated = true;
            return;
        }
        self.items.push(finding);
        if self.items.len() >= MAX_FINDINGS {
            self.truncated = true;
        }
    }

    /// Retained findings, sorted by pointer, class, and field.
    pub fn sorted(&self) -> Vec<&Finding> {
        let mut items: Vec<&Finding> = self.items.iter().collect();
        items.sort_by(|left, right| {
            (
                left.pointer.as_str(),
                left.class,
                left.field.as_deref().unwrap_or(""),
                left.id.as_str(),
            )
                .cmp(&(
                    right.pointer.as_str(),
                    right.class,
                    right.field.as_deref().unwrap_or(""),
                    right.id.as_str(),
                ))
        });
        items
    }

    /// Retained findings in insertion order.
    pub fn items(&self) -> &[Finding] {
        &self.items
    }

    /// Every finding seen, including any not retained.
    pub fn total(&self) -> u64 {
        self.total
    }

    /// Whether the cap was reached.
    pub fn truncated(&self) -> bool {
        self.truncated
    }

    /// Exact count by class.
    pub fn class_total(&self, class: FindingClass) -> u64 {
        self.totals.get(&class).copied().unwrap_or(0)
    }

    /// Exact counts by class.
    pub fn totals(&self) -> &BTreeMap<FindingClass, u64> {
        &self.totals
    }

    /// Exact counts by severity, including findings not retained.
    pub fn severity_totals(&self) -> (u64, u64, u64, u64) {
        (self.errors, self.warnings, self.infos, self.unverifiable)
    }
}

impl Default for Findings {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::{Finding, FindingClass, Findings, MAX_FINDINGS, finding_id};
    use crate::error::Severity;
    use crate::span::Span;

    fn finding(pointer: &str) -> Finding {
        Finding {
            id: finding_id(FindingClass::InvalidType, pointer, None, "x"),
            class: FindingClass::InvalidType,
            severity: Severity::Error,
            pointer: pointer.to_string(),
            table: "PORT".to_string(),
            key: "Ethernet0".to_string(),
            field: None,
            value: None,
            schema_path: None,
            module: None,
            line: 1,
            column: 1,
            excerpt: String::new(),
            message: "x".to_string(),
            source: super::ConstraintSource::Yang,
            missing: false,
        }
    }

    #[test]
    fn ids_are_stable_and_distinct() {
        assert_eq!(
            finding_id(FindingClass::InvalidType, "/a", Some("f"), "m"),
            finding_id(FindingClass::InvalidType, "/a", Some("f"), "m")
        );
        assert_ne!(
            finding_id(FindingClass::InvalidType, "/a", Some("f"), "m"),
            finding_id(FindingClass::InvalidType, "/a", Some("f"), "n")
        );
    }

    #[test]
    fn the_cap_keeps_exact_totals() {
        let mut findings = Findings::new();
        for index in 0..(MAX_FINDINGS + 5) {
            findings.push(finding(&format!("/{index}")));
        }
        assert_eq!(findings.items().len(), MAX_FINDINGS);
        assert_eq!(findings.total(), (MAX_FINDINGS as u64) + 5);
        assert!(findings.truncated());
        assert_eq!(
            findings.class_total(FindingClass::InvalidType),
            (MAX_FINDINGS as u64) + 5
        );
    }

    #[test]
    fn sorted_order_is_pointer_then_class() {
        let mut findings = Findings::new();
        findings.push(finding("/b"));
        findings.push(finding("/a"));
        let sorted = findings.sorted();
        assert_eq!(
            sorted.first().map(|finding| finding.pointer.as_str()),
            Some("/a")
        );
    }

    #[test]
    fn span_excerpts_are_trimmed() {
        let span = Span::new(0, 5, 1, 1);
        let builder = super::FindingBuilder {
            class: FindingClass::InvalidType,
            severity: None,
            pointer: "/x".to_string(),
            table: "T",
            key: "k",
            field: None,
            value: None,
            schema_path: None,
            module: None,
            span,
            message: "bad".to_string(),
            source: None,
        };
        assert_eq!(builder.build("hello world").excerpt, "hello");
    }
}
