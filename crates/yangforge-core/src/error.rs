//! Diagnostic codes, severities, and the diagnostic record.
//!
//! A diagnostic always carries the source name, the byte span, and the 1-based
//! line and column of its first byte, per `ARCHITECTURE.md` invariant 1. The
//! `related` span names a second location when the failure is a relationship:
//! the first copy of a duplicate, or the parent that forbids a statement.

use crate::span::Span;
use std::fmt;

/// How a diagnostic affects a module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    /// The module is rejected.
    Error,
    /// The module loads, but the condition needs attention.
    Warning,
    /// Informational only; the module loads unchanged.
    Info,
}

impl Severity {
    /// Stable lower-case name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "info",
        }
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Stable identifier for every syntax diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DiagCode {
    /// The module starts with a UTF-8 byte-order mark.
    Bom,
    /// The input is not valid UTF-8.
    InvalidUtf8,
    /// The module exceeds the 4 MiB source bound.
    InputTooLarge,
    /// One argument exceeds the 1 MiB bound.
    ArgumentTooLong,
    /// A character outside the YANG character set appears in the source.
    InvalidCharacter,
    /// A quoted string reaches end of file before its closing quote.
    UnterminatedString,
    /// A block comment reaches end of file before `*/`.
    UnterminatedComment,
    /// A double-quoted string contains an unsupported backslash escape.
    InvalidEscape,
    /// `*/` appears outside a block comment.
    UnexpectedCloseComment,
    /// The first token is not `module` or `submodule`.
    ExpectedModule,
    /// A statement keyword was expected.
    ExpectedKeyword,
    /// The `{` after the module name is missing.
    ExpectedBrace,
    /// A statement that requires an argument has none.
    MissingArgument,
    /// `input` or `output` carries an argument.
    UnexpectedArgument,
    /// An argument does not match the form its keyword requires.
    InvalidArgument,
    /// An identifier or prefixed identifier is malformed.
    InvalidIdentifier,
    /// An unprefixed keyword is not a YANG 1.1 keyword.
    UnknownKeyword,
    /// A statement is missing its `;` or `{`.
    MissingTerminator,
    /// End of file is reached inside a statement body.
    MissingClosingBrace,
    /// Tokens remain after the module's closing `}`.
    TrailingTokens,
    /// A keyword appears under a parent that does not accept it.
    StatementNotAllowed,
    /// A substatement that may appear once appears more than once.
    DuplicateSubstatement,
    /// A required substatement is absent.
    MissingSubstatement,
    /// `yang-version` is not the first statement in the module body.
    YangVersionNotFirst,
    /// A list key leaf carries `when` or `if-feature`.
    KeyLeafRestriction,
    /// `+` joins a quoted string with an unquoted operand.
    UnquotedConcat,
    /// `+` at end of file has no right-hand quoted operand.
    UnterminatedConcat,
    /// A quoted string was expected after `+`.
    ExpectedString,
    /// A token cannot appear at this point in the grammar.
    UnexpectedToken,
    /// A statement that never has a body is followed by `{`.
    UnexpectedBody,
    /// Statement nesting exceeds the 64-level bound.
    StatementDepth,
    /// The module exceeds the 2,000,000-statement bound.
    StatementCount,
    /// The per-module diagnostic cap was reached.
    TooManyErrors,
    /// `yang-version 1` or an absent version loads with YANG 1.1 semantics.
    LegacyYangVersion,
    /// An import names a module that is not in the load.
    ImportNotFound,
    /// An import names a revision that is not in the load.
    RevisionNotFound,
    /// Two loaded modules share a name and revision.
    ModuleConflict,
    /// Two loaded modules share a namespace URI.
    DuplicateNamespace,
    /// Two imports in one module declare the same prefix.
    DuplicatePrefix,
    /// A prefixed name uses a prefix the module did not import.
    UnknownPrefix,
    /// The import graph contains a cycle.
    ImportCycle,
    /// An included submodule is not in the load.
    SubmoduleNotFound,
    /// The include graph contains a cycle.
    SubmoduleCycle,
    /// A submodule's `belongs-to` does not name its including module.
    BelongsToMismatch,
    /// The file name and the module name disagree.
    FilenameMismatch,
    /// A name resolves to two definitions in one scope.
    DuplicateDefinition,
    /// A `uses` expansion repeats a grouping.
    GroupingCycle,
    /// A `uses` expansion exceeds the 64-level bound.
    GroupingDepth,
    /// A `uses` names a grouping that is not visible.
    GroupingNotFound,
    /// A typedef chain repeats.
    TypedefCycle,
    /// A typedef chain exceeds the 32-level bound.
    TypedefDepth,
    /// A type names a typedef that is not visible.
    TypedefNotFound,
    /// An identity base chain repeats.
    IdentityCycle,
    /// An identity base chain exceeds the 32-level bound.
    IdentityDepth,
    /// An identity base is not defined.
    IdentityNotFound,
    /// A leafref path repeats through its target.
    LeafrefCycle,
    /// A leafref chain exceeds the 16-level bound.
    LeafrefDepth,
    /// A leafref path names no schema node.
    LeafrefTargetMissing,
    /// A leafref path names a container, list, or choice.
    LeafrefTargetKind,
    /// A leafref is a non-sole union member.
    LeafrefUnsupported,
    /// An augment targets a node a later augment creates.
    AugmentLateTarget,
    /// An augment target does not exist after every augment ran.
    AugmentTargetMissing,
    /// A deviation target does not exist in the compiled schema.
    DeviationTargetMissing,
    /// An augment target is excluded by a feature or deviation.
    AugmentTargetDisabled,
    /// An augment path exceeds the 32-level bound.
    AugmentDepth,
    /// Two augments add the same child to one parent.
    DuplicateChild,
    /// A refine path names no node in the expanded copy.
    RefineTargetMissing,
    /// A range restriction is not a subset of the base type.
    RangeOutOfBase,
    /// A length restriction is not a subset of the base type.
    LengthOutOfBase,
    /// Two enums declare one value.
    EnumValueDuplicate,
    /// Two enums declare one name.
    EnumNameDuplicate,
    /// Two bits declare one position.
    BitPositionDuplicate,
    /// Two bits declare one name.
    BitNameDuplicate,
    /// A default value does not satisfy its type.
    DefaultInvalid,
    /// A key leaf carries a default.
    KeyDefault,
    /// A `config true` node sits under `config false`.
    ConfigUnderState,
    /// A pattern uses a construct outside the documented subset.
    PatternUnsupported,
    /// A `must` or `when` expression uses a construct outside the subset.
    XPathUnsupported,
    /// An `if-feature` expression exceeds the 32-level bound.
    IfFeatureDepth,
    /// An `if-feature` names a feature that is not defined.
    UnknownFeature,
    /// The compiled schema exceeds a section 5.4 bound.
    SchemaTooLarge,
    /// A load or compile bound from section 11 was exceeded.
    LimitExceeded,
    /// A statement is parsed but has no semantics in the modelled subset.
    UnsupportedStatement,
    /// A span or token invariant failed; this is a bug, not bad input.
    InternalInvariant,
}

impl DiagCode {
    /// Every code, in declaration order.
    pub const ALL: &'static [Self] = &[
        Self::Bom,
        Self::InvalidUtf8,
        Self::InputTooLarge,
        Self::ArgumentTooLong,
        Self::InvalidCharacter,
        Self::UnterminatedString,
        Self::UnterminatedComment,
        Self::InvalidEscape,
        Self::UnexpectedCloseComment,
        Self::ExpectedModule,
        Self::ExpectedKeyword,
        Self::ExpectedBrace,
        Self::MissingArgument,
        Self::UnexpectedArgument,
        Self::InvalidArgument,
        Self::InvalidIdentifier,
        Self::UnknownKeyword,
        Self::MissingTerminator,
        Self::MissingClosingBrace,
        Self::TrailingTokens,
        Self::StatementNotAllowed,
        Self::DuplicateSubstatement,
        Self::MissingSubstatement,
        Self::YangVersionNotFirst,
        Self::KeyLeafRestriction,
        Self::UnquotedConcat,
        Self::UnterminatedConcat,
        Self::ExpectedString,
        Self::UnexpectedToken,
        Self::UnexpectedBody,
        Self::StatementDepth,
        Self::StatementCount,
        Self::TooManyErrors,
        Self::LegacyYangVersion,
        Self::ImportNotFound,
        Self::RevisionNotFound,
        Self::ModuleConflict,
        Self::DuplicateNamespace,
        Self::DuplicatePrefix,
        Self::UnknownPrefix,
        Self::ImportCycle,
        Self::SubmoduleNotFound,
        Self::SubmoduleCycle,
        Self::BelongsToMismatch,
        Self::FilenameMismatch,
        Self::DuplicateDefinition,
        Self::GroupingCycle,
        Self::GroupingDepth,
        Self::GroupingNotFound,
        Self::TypedefCycle,
        Self::TypedefDepth,
        Self::TypedefNotFound,
        Self::IdentityCycle,
        Self::IdentityDepth,
        Self::IdentityNotFound,
        Self::LeafrefCycle,
        Self::LeafrefDepth,
        Self::LeafrefTargetMissing,
        Self::LeafrefTargetKind,
        Self::LeafrefUnsupported,
        Self::AugmentLateTarget,
        Self::AugmentTargetMissing,
        Self::DeviationTargetMissing,
        Self::AugmentTargetDisabled,
        Self::AugmentDepth,
        Self::DuplicateChild,
        Self::RefineTargetMissing,
        Self::RangeOutOfBase,
        Self::LengthOutOfBase,
        Self::EnumValueDuplicate,
        Self::EnumNameDuplicate,
        Self::BitPositionDuplicate,
        Self::BitNameDuplicate,
        Self::DefaultInvalid,
        Self::KeyDefault,
        Self::ConfigUnderState,
        Self::PatternUnsupported,
        Self::XPathUnsupported,
        Self::IfFeatureDepth,
        Self::UnknownFeature,
        Self::SchemaTooLarge,
        Self::LimitExceeded,
        Self::UnsupportedStatement,
        Self::InternalInvariant,
    ];

    /// Stable lower-case name used by fixtures and reports.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bom => "bom",
            Self::InvalidUtf8 => "invalid_utf8",
            Self::InputTooLarge => "input_too_large",
            Self::ArgumentTooLong => "argument_too_long",
            Self::InvalidCharacter => "invalid_character",
            Self::UnterminatedString => "unterminated_string",
            Self::UnterminatedComment => "unterminated_comment",
            Self::InvalidEscape => "invalid_escape",
            Self::UnexpectedCloseComment => "unexpected_close_comment",
            Self::ExpectedModule => "expected_module",
            Self::ExpectedKeyword => "expected_keyword",
            Self::ExpectedBrace => "expected_brace",
            Self::MissingArgument => "missing_argument",
            Self::UnexpectedArgument => "unexpected_argument",
            Self::InvalidArgument => "invalid_argument",
            Self::InvalidIdentifier => "invalid_identifier",
            Self::UnknownKeyword => "unknown_keyword",
            Self::MissingTerminator => "missing_terminator",
            Self::MissingClosingBrace => "missing_closing_brace",
            Self::TrailingTokens => "trailing_tokens",
            Self::StatementNotAllowed => "statement_not_allowed",
            Self::DuplicateSubstatement => "duplicate_substatement",
            Self::MissingSubstatement => "missing_substatement",
            Self::YangVersionNotFirst => "yang_version_not_first",
            Self::KeyLeafRestriction => "key_leaf_restriction",
            Self::UnquotedConcat => "unquoted_concat",
            Self::UnterminatedConcat => "unterminated_concat",
            Self::ExpectedString => "expected_string",
            Self::UnexpectedToken => "unexpected_token",
            Self::UnexpectedBody => "unexpected_body",
            Self::StatementDepth => "statement_depth",
            Self::StatementCount => "statement_count",
            Self::TooManyErrors => "too_many_errors",
            Self::LegacyYangVersion => "legacy_yang_version",
            Self::ImportNotFound => "import_not_found",
            Self::RevisionNotFound => "revision_not_found",
            Self::ModuleConflict => "module_conflict",
            Self::DuplicateNamespace => "duplicate_namespace",
            Self::DuplicatePrefix => "duplicate_prefix",
            Self::UnknownPrefix => "unknown_prefix",
            Self::ImportCycle => "import_cycle",
            Self::SubmoduleNotFound => "submodule_not_found",
            Self::SubmoduleCycle => "submodule_cycle",
            Self::BelongsToMismatch => "belongs_to_mismatch",
            Self::FilenameMismatch => "filename_mismatch",
            Self::DuplicateDefinition => "duplicate_definition",
            Self::GroupingCycle => "grouping_cycle",
            Self::GroupingDepth => "grouping_depth",
            Self::GroupingNotFound => "grouping_not_found",
            Self::TypedefCycle => "typedef_cycle",
            Self::TypedefDepth => "typedef_depth",
            Self::TypedefNotFound => "typedef_not_found",
            Self::IdentityCycle => "identity_cycle",
            Self::IdentityDepth => "identity_depth",
            Self::IdentityNotFound => "identity_not_found",
            Self::LeafrefCycle => "leafref_cycle",
            Self::LeafrefDepth => "leafref_depth",
            Self::LeafrefTargetMissing => "leafref_target_missing",
            Self::LeafrefTargetKind => "leafref_target_kind",
            Self::LeafrefUnsupported => "leafref_unsupported",
            Self::AugmentLateTarget => "augment_late_target",
            Self::AugmentTargetMissing => "augment_target_missing",
            Self::DeviationTargetMissing => "deviation_target_missing",
            Self::AugmentTargetDisabled => "augment_target_disabled",
            Self::AugmentDepth => "augment_depth",
            Self::DuplicateChild => "duplicate_child",
            Self::RefineTargetMissing => "refine_target_missing",
            Self::RangeOutOfBase => "range_out_of_base",
            Self::LengthOutOfBase => "length_out_of_base",
            Self::EnumValueDuplicate => "enum_value_duplicate",
            Self::EnumNameDuplicate => "enum_name_duplicate",
            Self::BitPositionDuplicate => "bit_position_duplicate",
            Self::BitNameDuplicate => "bit_name_duplicate",
            Self::DefaultInvalid => "default_invalid",
            Self::KeyDefault => "key_default",
            Self::ConfigUnderState => "config_under_state",
            Self::PatternUnsupported => "pattern_unsupported",
            Self::XPathUnsupported => "xpath_unsupported",
            Self::IfFeatureDepth => "if_feature_depth",
            Self::UnknownFeature => "unknown_feature",
            Self::SchemaTooLarge => "schema_too_large",
            Self::LimitExceeded => "limit_exceeded",
            Self::UnsupportedStatement => "unsupported_statement",
            Self::InternalInvariant => "internal_invariant",
        }
    }

    /// Parses a stable name back to a code.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|code| code.as_str() == name)
    }
}

impl fmt::Display for DiagCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// One diagnostic with its source and exact location.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// Stable class.
    pub code: DiagCode,
    /// How the module is affected.
    pub severity: Severity,
    /// Human-readable explanation.
    pub message: String,
    /// Module name or source label supplied by the caller.
    pub source: String,
    /// Location of the primary span.
    pub span: Span,
    /// Optional second location: the first duplicate or the parent.
    pub related: Option<Span>,
}

impl Diagnostic {
    /// Builds an error diagnostic.
    pub fn error(code: DiagCode, source: &str, span: Span, message: impl Into<String>) -> Self {
        Self {
            code,
            severity: Severity::Error,
            message: message.into(),
            source: source.to_string(),
            span,
            related: None,
        }
    }

    /// Builds an informational diagnostic.
    pub fn info(code: DiagCode, source: &str, span: Span, message: impl Into<String>) -> Self {
        Self {
            code,
            severity: Severity::Info,
            message: message.into(),
            source: source.to_string(),
            span,
            related: None,
        }
    }

    /// Attaches a second location.
    pub fn with_related(mut self, span: Span) -> Self {
        self.related = Some(span);
        self
    }

    /// Whether this diagnostic rejects the module.
    pub const fn is_error(&self) -> bool {
        matches!(self.severity, Severity::Error)
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}:{}:{}: {}: {} [{}]",
            self.source, self.span.line, self.span.column, self.severity, self.message, self.code
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{DiagCode, Diagnostic, Severity};
    use crate::span::Span;

    #[test]
    fn every_code_round_trips_through_its_name() {
        for code in DiagCode::ALL {
            assert_eq!(DiagCode::from_name(code.as_str()), Some(*code));
        }
        assert_eq!(DiagCode::from_name("not_a_code"), None);
    }

    #[test]
    fn diagnostic_renders_source_line_and_column() {
        let diagnostic = Diagnostic::error(
            DiagCode::UnknownKeyword,
            "m.yang",
            Span::new(10, 13, 2, 3),
            "unknown keyword 'typ'",
        );
        assert_eq!(
            diagnostic.to_string(),
            "m.yang:2:3: error: unknown keyword 'typ' [unknown_keyword]"
        );
        assert!(diagnostic.is_error());
    }

    #[test]
    fn info_is_not_an_error() {
        let diagnostic = Diagnostic::info(
            DiagCode::LegacyYangVersion,
            "m.yang",
            Span::new(0, 1, 1, 1),
            "YANG 1 loads with 1.1 semantics",
        );
        assert_eq!(diagnostic.severity, Severity::Info);
        assert!(!diagnostic.is_error());
    }
}
