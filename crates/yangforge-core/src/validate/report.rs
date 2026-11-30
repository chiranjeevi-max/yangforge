//! The validation report.

use crate::configdb::Coverage;
use crate::validate::findings::{Finding, FindingClass, Findings, MAX_FINDINGS};
use std::collections::BTreeMap;

/// Summary counts, including unverifiable findings separately.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Summary {
    /// Error findings.
    pub error: u64,
    /// Warning findings.
    pub warning: u64,
    /// Informational findings.
    pub info: u64,
    /// Findings whose constraint cannot be evaluated.
    pub unverifiable: u64,
}

/// One validation run.
#[derive(Debug, Clone)]
pub struct ValidationReport {
    /// Summary counts.
    pub summary: Summary,
    /// Every finding seen, including any not retained.
    pub findings_total: u64,
    /// Whether the 20,000-finding cap was reached.
    pub truncated: bool,
    /// Coverage of the submitted document.
    pub coverage: Coverage,
    /// Exact count by class name.
    pub by_class: BTreeMap<&'static str, u64>,
    /// Retained findings, sorted by pointer and class.
    pub findings: Vec<Finding>,
    /// Whether warnings were promoted to errors.
    pub strict: bool,
}

impl ValidationReport {
    /// Builds a report from the collector.
    pub fn from_findings(findings: &Findings, coverage: Coverage, strict: bool) -> Self {
        let (error, warning, info, unverifiable) = findings.severity_totals();
        let mut by_class = BTreeMap::new();
        for class in ALL_CLASSES {
            let total = findings.class_total(*class);
            if total > 0 {
                by_class.insert(class.as_str(), total);
            }
        }
        Self {
            summary: Summary {
                error,
                warning,
                info,
                unverifiable,
            },
            findings_total: findings.total(),
            truncated: findings.truncated(),
            coverage,
            by_class,
            findings: findings.sorted().into_iter().cloned().collect(),
            strict,
        }
    }

    /// A report for a document that failed before any rule ran.
    pub fn failed(
        class: FindingClass,
        pointer: &str,
        line: u32,
        column: u32,
        message: &str,
    ) -> Self {
        let mut findings = Findings::new();
        let finding = Finding {
            id: crate::validate::findings::finding_id(class, pointer, None, message),
            class,
            severity: class.severity(),
            pointer: pointer.to_string(),
            table: String::new(),
            key: String::new(),
            field: None,
            value: None,
            schema_path: None,
            module: None,
            line,
            column,
            excerpt: String::new(),
            message: message.to_string(),
            source: class.source(),
            missing: class == FindingClass::MissingMandatory,
        };
        findings.push(finding);
        Self::from_findings(&findings, Coverage::default(), false)
    }

    /// Whether any error was retained or counted.
    pub fn has_errors(&self) -> bool {
        self.summary.error > 0
    }

    /// The retained findings.
    pub fn findings(&self) -> &[Finding] {
        &self.findings
    }

    /// The cap that applied.
    pub const fn cap(&self) -> usize {
        MAX_FINDINGS
    }

    /// Renders the report as JSON.
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        out.push('{');
        out.push_str("\"summary\":{");
        out.push_str(&format!(
            "\"error\":{},\"warning\":{},\"info\":{},\"unverifiable\":{}",
            self.summary.error, self.summary.warning, self.summary.info, self.summary.unverifiable
        ));
        out.push_str("},\"findings_total\":");
        out.push_str(&self.findings_total.to_string());
        out.push_str(",\"truncated\":");
        out.push_str(if self.truncated { "true" } else { "false" });
        out.push_str(",\"strict\":");
        out.push_str(if self.strict { "true" } else { "false" });
        out.push_str(",\"coverage\":{");
        out.push_str(&format!(
            "\"tables_total\":{},\"tables_mapped\":{},\"rows\":{},\"rows_validated\":{},\"rows_skipped\":{},\"fields_unmapped\":{}",
            self.coverage.tables_total,
            self.coverage.tables_mapped,
            self.coverage.rows,
            self.coverage.rows_validated,
            self.coverage.rows_skipped,
            self.coverage.fields_unmapped
        ));
        out.push_str("},\"by_class\":{");
        for (index, (class, total)) in self.by_class.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            out.push_str(&format!("\"{class}\":{total}"));
        }
        out.push_str("},\"findings\":[");
        for (index, finding) in self.findings.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            out.push_str(&finding_json(finding));
        }
        out.push_str("]}");
        out
    }
}

fn finding_json(finding: &Finding) -> String {
    let mut out = String::new();
    out.push('{');
    out.push_str(&format!("\"id\":\"{}\",", finding.id));
    out.push_str(&format!("\"class\":\"{}\",", finding.class.as_str()));
    out.push_str(&format!("\"severity\":\"{}\",", finding.severity.as_str()));
    out.push_str(&format!("\"pointer\":{},", json_string(&finding.pointer)));
    out.push_str(&format!("\"table\":{},", json_string(&finding.table)));
    out.push_str(&format!("\"key\":{},", json_string(&finding.key)));
    out.push_str(&format!(
        "\"field\":{},",
        finding
            .field
            .as_deref()
            .map_or_else(|| "null".to_string(), json_string)
    ));
    out.push_str(&format!(
        "\"value\":{},",
        finding
            .value
            .as_deref()
            .map_or_else(|| "null".to_string(), json_string)
    ));
    out.push_str(&format!(
        "\"schema_path\":{},",
        finding
            .schema_path
            .as_deref()
            .map_or_else(|| "null".to_string(), json_string)
    ));
    out.push_str(&format!(
        "\"module\":{},",
        finding
            .module
            .as_deref()
            .map_or_else(|| "null".to_string(), json_string)
    ));
    out.push_str(&format!(
        "\"line\":{},\"column\":{},",
        finding.line, finding.column
    ));
    out.push_str(&format!("\"excerpt\":{},", json_string(&finding.excerpt)));
    out.push_str(&format!("\"message\":{},", json_string(&finding.message)));
    out.push_str(&format!(
        "\"source\":\"{}\",\"missing\":{}",
        finding.source.as_str(),
        finding.missing
    ));
    out.push('}');
    out
}

fn json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len().saturating_add(2));
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if ch < '\u{0020}' => out.push_str(&format!("\\u{:04x}", u32::from(ch))),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

/// Every class in declaration order.
pub const ALL_CLASSES: &[FindingClass] = &[
    FindingClass::BrokenLeafref,
    FindingClass::UnreferencedBinding,
    FindingClass::RefAmbiguous,
    FindingClass::RangeViolation,
    FindingClass::PatternMismatch,
    FindingClass::InvalidCidr,
    FindingClass::InvalidMac,
    FindingClass::InvalidType,
    FindingClass::MissingKey,
    FindingClass::KeyShape,
    FindingClass::DuplicateKey,
    FindingClass::DuplicateJsonKey,
    FindingClass::MissingMandatory,
    FindingClass::ValueConflict,
    FindingClass::UnknownField,
    FindingClass::UnmappedTable,
    FindingClass::NoncanonicalValue,
    FindingClass::PatternUnsupported,
    FindingClass::XPathUnsupported,
    FindingClass::MustViolation,
    FindingClass::WhenViolation,
    FindingClass::DeviationUnapplied,
    FindingClass::NodeNotEnabled,
    FindingClass::LeafrefUnverifiable,
];
