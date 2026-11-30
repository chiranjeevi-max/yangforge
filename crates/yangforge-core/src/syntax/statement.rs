//! The YANG 1.1 keyword table.
//!
//! Each keyword records the argument form, whether it may appear once or many
//! times under one parent, whether it may carry a body, and the parent
//! contexts that accept it. The parser consults this table for every statement;
//! the table is the single place where RFC 7950 section 14 cardinality is
//! encoded.

use crate::limits::MAX_IDENTIFIER_BYTES;

/// Every YANG 1.1 statement keyword, plus prefixed extension statements.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Keyword {
    /// `module`
    Module,
    /// `submodule`
    Submodule,
    /// `yang-version`
    YangVersion,
    /// `namespace`
    Namespace,
    /// `prefix`
    Prefix,
    /// `belongs-to`
    BelongsTo,
    /// `import`
    Import,
    /// `include`
    Include,
    /// `revision`
    Revision,
    /// `revision-date`
    RevisionDate,
    /// `organization`
    Organization,
    /// `contact`
    Contact,
    /// `description`
    Description,
    /// `reference`
    Reference,
    /// `extension`
    Extension,
    /// `argument`
    Argument,
    /// `yin-element`
    YinElement,
    /// `feature`
    Feature,
    /// `if-feature`
    IfFeature,
    /// `identity`
    Identity,
    /// `base`
    Base,
    /// `typedef`
    Typedef,
    /// `type`
    Type,
    /// `units`
    Units,
    /// `default`
    Default,
    /// `status`
    Status,
    /// `grouping`
    Grouping,
    /// `uses`
    Uses,
    /// `refine`
    Refine,
    /// `augment`
    Augment,
    /// `container`
    Container,
    /// `presence`
    Presence,
    /// `leaf`
    Leaf,
    /// `leaf-list`
    LeafList,
    /// `list`
    List,
    /// `key`
    Key,
    /// `unique`
    Unique,
    /// `min-elements`
    MinElements,
    /// `max-elements`
    MaxElements,
    /// `ordered-by`
    OrderedBy,
    /// `choice`
    Choice,
    /// `case`
    Case,
    /// `anydata`
    Anydata,
    /// `anyxml`
    Anyxml,
    /// `config`
    Config,
    /// `mandatory`
    Mandatory,
    /// `must`
    Must,
    /// `when`
    When,
    /// `error-message`
    ErrorMessage,
    /// `error-appender`
    ErrorAppender,
    /// `range`
    Range,
    /// `length`
    Length,
    /// `pattern`
    Pattern,
    /// `modifier`
    Modifier,
    /// `fraction-digits`
    FractionDigits,
    /// `enum`
    Enum,
    /// `value`
    Value,
    /// `bit`
    Bit,
    /// `position`
    Position,
    /// `path`
    Path,
    /// `require-instance`
    RequireInstance,
    /// `rpc`
    Rpc,
    /// `action`
    Action,
    /// `input`
    Input,
    /// `output`
    Output,
    /// `notification`
    Notification,
    /// `deviation`
    Deviation,
    /// `deviate`
    Deviate,
    /// A `prefix:identifier` extension statement.
    Prefixed,
}

impl Keyword {
    /// The standard spelling, or the empty string for a prefixed statement.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Module => "module",
            Self::Submodule => "submodule",
            Self::YangVersion => "yang-version",
            Self::Namespace => "namespace",
            Self::Prefix => "prefix",
            Self::BelongsTo => "belongs-to",
            Self::Import => "import",
            Self::Include => "include",
            Self::Revision => "revision",
            Self::RevisionDate => "revision-date",
            Self::Organization => "organization",
            Self::Contact => "contact",
            Self::Description => "description",
            Self::Reference => "reference",
            Self::Extension => "extension",
            Self::Argument => "argument",
            Self::YinElement => "yin-element",
            Self::Feature => "feature",
            Self::IfFeature => "if-feature",
            Self::Identity => "identity",
            Self::Base => "base",
            Self::Typedef => "typedef",
            Self::Type => "type",
            Self::Units => "units",
            Self::Default => "default",
            Self::Status => "status",
            Self::Grouping => "grouping",
            Self::Uses => "uses",
            Self::Refine => "refine",
            Self::Augment => "augment",
            Self::Container => "container",
            Self::Presence => "presence",
            Self::Leaf => "leaf",
            Self::LeafList => "leaf-list",
            Self::List => "list",
            Self::Key => "key",
            Self::Unique => "unique",
            Self::MinElements => "min-elements",
            Self::MaxElements => "max-elements",
            Self::OrderedBy => "ordered-by",
            Self::Choice => "choice",
            Self::Case => "case",
            Self::Anydata => "anydata",
            Self::Anyxml => "anyxml",
            Self::Config => "config",
            Self::Mandatory => "mandatory",
            Self::Must => "must",
            Self::When => "when",
            Self::ErrorMessage => "error-message",
            Self::ErrorAppender => "error-appender",
            Self::Range => "range",
            Self::Length => "length",
            Self::Pattern => "pattern",
            Self::Modifier => "modifier",
            Self::FractionDigits => "fraction-digits",
            Self::Enum => "enum",
            Self::Value => "value",
            Self::Bit => "bit",
            Self::Position => "position",
            Self::Path => "path",
            Self::RequireInstance => "require-instance",
            Self::Rpc => "rpc",
            Self::Action => "action",
            Self::Input => "input",
            Self::Output => "output",
            Self::Notification => "notification",
            Self::Deviation => "deviation",
            Self::Deviate => "deviate",
            Self::Prefixed => "",
        }
    }

    /// Maps an unprefixed keyword spelling to its enum value.
    pub fn from_text(text: &str) -> Option<Self> {
        let keyword = match text {
            "module" => Self::Module,
            "submodule" => Self::Submodule,
            "yang-version" => Self::YangVersion,
            "namespace" => Self::Namespace,
            "prefix" => Self::Prefix,
            "belongs-to" => Self::BelongsTo,
            "import" => Self::Import,
            "include" => Self::Include,
            "revision" => Self::Revision,
            "revision-date" => Self::RevisionDate,
            "organization" => Self::Organization,
            "contact" => Self::Contact,
            "description" => Self::Description,
            "reference" => Self::Reference,
            "extension" => Self::Extension,
            "argument" => Self::Argument,
            "yin-element" => Self::YinElement,
            "feature" => Self::Feature,
            "if-feature" => Self::IfFeature,
            "identity" => Self::Identity,
            "base" => Self::Base,
            "typedef" => Self::Typedef,
            "type" => Self::Type,
            "units" => Self::Units,
            "default" => Self::Default,
            "status" => Self::Status,
            "grouping" => Self::Grouping,
            "uses" => Self::Uses,
            "refine" => Self::Refine,
            "augment" => Self::Augment,
            "container" => Self::Container,
            "presence" => Self::Presence,
            "leaf" => Self::Leaf,
            "leaf-list" => Self::LeafList,
            "list" => Self::List,
            "key" => Self::Key,
            "unique" => Self::Unique,
            "min-elements" => Self::MinElements,
            "max-elements" => Self::MaxElements,
            "ordered-by" => Self::OrderedBy,
            "choice" => Self::Choice,
            "case" => Self::Case,
            "anydata" => Self::Anydata,
            "anyxml" => Self::Anyxml,
            "config" => Self::Config,
            "mandatory" => Self::Mandatory,
            "must" => Self::Must,
            "when" => Self::When,
            "error-message" => Self::ErrorMessage,
            "error-appender" => Self::ErrorAppender,
            "range" => Self::Range,
            "length" => Self::Length,
            "pattern" => Self::Pattern,
            "modifier" => Self::Modifier,
            "fraction-digits" => Self::FractionDigits,
            "enum" => Self::Enum,
            "value" => Self::Value,
            "bit" => Self::Bit,
            "position" => Self::Position,
            "path" => Self::Path,
            "require-instance" => Self::RequireInstance,
            "rpc" => Self::Rpc,
            "action" => Self::Action,
            "input" => Self::Input,
            "output" => Self::Output,
            "notification" => Self::Notification,
            "deviation" => Self::Deviation,
            "deviate" => Self::Deviate,
            _ => return None,
        };
        Some(keyword)
    }

    /// Whether this is a prefixed extension statement.
    pub const fn is_prefixed(self) -> bool {
        matches!(self, Self::Prefixed)
    }

    /// Every standard keyword, in declaration order; `Prefixed` is excluded.
    pub const STANDARD: &'static [Self] = &[
        Self::Module,
        Self::Submodule,
        Self::YangVersion,
        Self::Namespace,
        Self::Prefix,
        Self::BelongsTo,
        Self::Import,
        Self::Include,
        Self::Revision,
        Self::RevisionDate,
        Self::Organization,
        Self::Contact,
        Self::Description,
        Self::Reference,
        Self::Extension,
        Self::Argument,
        Self::YinElement,
        Self::Feature,
        Self::IfFeature,
        Self::Identity,
        Self::Base,
        Self::Typedef,
        Self::Type,
        Self::Units,
        Self::Default,
        Self::Status,
        Self::Grouping,
        Self::Uses,
        Self::Refine,
        Self::Augment,
        Self::Container,
        Self::Presence,
        Self::Leaf,
        Self::LeafList,
        Self::List,
        Self::Key,
        Self::Unique,
        Self::MinElements,
        Self::MaxElements,
        Self::OrderedBy,
        Self::Choice,
        Self::Case,
        Self::Anydata,
        Self::Anyxml,
        Self::Config,
        Self::Mandatory,
        Self::Must,
        Self::When,
        Self::ErrorMessage,
        Self::ErrorAppender,
        Self::Range,
        Self::Length,
        Self::Pattern,
        Self::Modifier,
        Self::FractionDigits,
        Self::Enum,
        Self::Value,
        Self::Bit,
        Self::Position,
        Self::Path,
        Self::RequireInstance,
        Self::Rpc,
        Self::Action,
        Self::Input,
        Self::Output,
        Self::Notification,
        Self::Deviation,
        Self::Deviate,
    ];
}

/// Parent-body context used by the keyword table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Context {
    /// `module` or `submodule` body.
    Root,
    /// `import` body.
    Import,
    /// `belongs-to` body.
    BelongsTo,
    /// `include` body.
    Include,
    /// `revision` body.
    Revision,
    /// `extension` body.
    Extension,
    /// `argument` body.
    Argument,
    /// `feature` body.
    Feature,
    /// `identity` body.
    Identity,
    /// `typedef` body.
    Typedef,
    /// `grouping` body.
    Grouping,
    /// `uses` body.
    Uses,
    /// `augment` body.
    Augment,
    /// `container` body.
    Container,
    /// `leaf` body.
    Leaf,
    /// `leaf-list` body.
    LeafList,
    /// `list` body.
    List,
    /// `choice` body.
    Choice,
    /// `case` body.
    Case,
    /// `anydata` body.
    Anydata,
    /// `anyxml` body.
    Anyxml,
    /// `type` body.
    Type,
    /// `pattern` body.
    Pattern,
    /// `enum` body.
    Enum,
    /// `bit` body.
    Bit,
    /// `rpc` body.
    Rpc,
    /// `action` body.
    Action,
    /// `input` body.
    Input,
    /// `output` body.
    Output,
    /// `notification` body.
    Notification,
    /// `deviation` body.
    Deviation,
    /// `refine` body.
    Refine,
    /// `deviate` body.
    Deviate,
    /// `must` body.
    Must,
    /// `when` body.
    When,
    /// `range` body.
    Range,
    /// `length` body.
    Length,
    /// A statement that cannot have children.
    Nowhere,
}

const fn bit(context: Context) -> u64 {
    1u64 << (context as u32)
}

const ROOT: u64 = bit(Context::Root);
const IMPORT: u64 = bit(Context::Import);
const BELONGS_TO: u64 = bit(Context::BelongsTo);
const INCLUDE: u64 = bit(Context::Include);
const REVISION: u64 = bit(Context::Revision);
const EXTENSION: u64 = bit(Context::Extension);
const ARGUMENT: u64 = bit(Context::Argument);
const FEATURE: u64 = bit(Context::Feature);
const IDENTITY: u64 = bit(Context::Identity);
const TYPEDEF: u64 = bit(Context::Typedef);
const GROUPING: u64 = bit(Context::Grouping);
const USES: u64 = bit(Context::Uses);
const AUGMENT: u64 = bit(Context::Augment);
const CONTAINER: u64 = bit(Context::Container);
const LEAF: u64 = bit(Context::Leaf);
const LEAF_LIST: u64 = bit(Context::LeafList);
const LIST: u64 = bit(Context::List);
const CHOICE: u64 = bit(Context::Choice);
const CASE: u64 = bit(Context::Case);
const ANYDATA: u64 = bit(Context::Anydata);
const ANYXML: u64 = bit(Context::Anyxml);
const TYPE: u64 = bit(Context::Type);
const PATTERN: u64 = bit(Context::Pattern);
const ENUM: u64 = bit(Context::Enum);
const BIT: u64 = bit(Context::Bit);
const RPC: u64 = bit(Context::Rpc);
const ACTION: u64 = bit(Context::Action);
const INPUT: u64 = bit(Context::Input);
const OUTPUT: u64 = bit(Context::Output);
const NOTIFICATION: u64 = bit(Context::Notification);
const DEVIATION: u64 = bit(Context::Deviation);
const REFINE: u64 = bit(Context::Refine);
const DEVIATE: u64 = bit(Context::Deviate);
const MUST: u64 = bit(Context::Must);
const WHEN: u64 = bit(Context::When);
const RANGE: u64 = bit(Context::Range);
const LENGTH: u64 = bit(Context::Length);

const DATA_DEF: u64 =
    ROOT | CONTAINER | LIST | CHOICE | CASE | GROUPING | AUGMENT | INPUT | OUTPUT | NOTIFICATION;

const TYPEDEF_BODY: u64 =
    ROOT | CONTAINER | LIST | GROUPING | RPC | ACTION | INPUT | OUTPUT | NOTIFICATION;

const ACTION_BODY: u64 = CONTAINER | LIST | GROUPING | AUGMENT;
const NOTIFICATION_BODY: u64 = ROOT | CONTAINER | LIST | GROUPING | AUGMENT;

const DESCRIPTION_BODY: u64 = ROOT
    | EXTENSION
    | FEATURE
    | IDENTITY
    | TYPEDEF
    | GROUPING
    | CONTAINER
    | LEAF
    | LEAF_LIST
    | LIST
    | CHOICE
    | CASE
    | ANYDATA
    | ANYXML
    | USES
    | AUGMENT
    | RPC
    | ACTION
    | NOTIFICATION
    | DEVIATION
    | REFINE
    | IMPORT
    | INCLUDE
    | REVISION
    | PATTERN
    | ENUM
    | BIT
    | MUST
    | WHEN
    | RANGE
    | LENGTH;

const STATUS_BODY: u64 = EXTENSION
    | FEATURE
    | IDENTITY
    | TYPEDEF
    | GROUPING
    | CONTAINER
    | LEAF
    | LEAF_LIST
    | LIST
    | CHOICE
    | CASE
    | ANYDATA
    | ANYXML
    | USES
    | AUGMENT
    | RPC
    | ACTION
    | NOTIFICATION
    | ENUM
    | BIT;

const IF_FEATURE_BODY: u64 = FEATURE
    | IDENTITY
    | CONTAINER
    | LEAF
    | LEAF_LIST
    | LIST
    | CHOICE
    | CASE
    | ANYDATA
    | ANYXML
    | USES
    | AUGMENT
    | RPC
    | ACTION
    | NOTIFICATION
    | ENUM
    | BIT
    | REFINE;

const CONFIG_BODY: u64 =
    CONTAINER | LEAF | LEAF_LIST | LIST | CHOICE | ANYDATA | ANYXML | REFINE | DEVIATE;
const MANDATORY_BODY: u64 = LEAF | CHOICE | ANYDATA | ANYXML | REFINE | DEVIATE;
const MUST_BODY: u64 = CONTAINER
    | LEAF
    | LEAF_LIST
    | LIST
    | ANYDATA
    | ANYXML
    | INPUT
    | OUTPUT
    | NOTIFICATION
    | REFINE
    | DEVIATE;
const WHEN_BODY: u64 =
    CONTAINER | LEAF | LEAF_LIST | LIST | CHOICE | CASE | ANYDATA | ANYXML | USES | AUGMENT;
const DEFAULT_BODY: u64 = TYPEDEF | LEAF | LEAF_LIST | CHOICE | REFINE | DEVIATE;
const UNITS_BODY: u64 = TYPEDEF | LEAF | LEAF_LIST | DEVIATE;
const MIN_MAX_BODY: u64 = LIST | LEAF_LIST | REFINE | DEVIATE;
const BASE_BODY: u64 = IDENTITY | TYPE;
const TYPE_BODY: u64 = TYPEDEF | LEAF | LEAF_LIST | TYPE | DEVIATE;
const ERROR_BODY: u64 = MUST | PATTERN | RANGE | LENGTH;

/// Argument form required by a keyword.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArgRule {
    /// No argument is allowed.
    Forbidden,
    /// Any argument, or none; used by prefixed extension statements.
    Optional,
    /// `[A-Za-z_][A-Za-z0-9_.-]*`, at most 64 bytes.
    Identifier,
    /// `identifier` or `prefix:identifier`.
    IdentifierRef,
    /// One or more space-separated identifiers, each distinct.
    IdentifierList,
    /// Any string, including the empty string.
    String,
    /// Any non-empty string.
    NonEmpty,
    /// `true` or `false`.
    Boolean,
    /// `1` or `1.1`.
    YangVersion,
    /// `current`, `deprecated`, or `obsolete`.
    Status,
    /// `system` or `user`.
    OrderedBy,
    /// `invert-match`.
    Modifier,
    /// `not-supported`, `add`, `replace`, or `delete`.
    Deviate,
    /// An integer from 1 through 18.
    FractionDigits,
    /// A canonical non-negative 32-bit integer.
    Unsigned,
    /// A canonical non-negative 32-bit integer or `unbounded`.
    UnsignedOrUnbounded,
    /// A canonical signed 32-bit integer.
    Signed,
    /// A valid `YYYY-MM-DD` date.
    Date,
    /// A non-empty URI string.
    Uri,
    /// A schema node identifier with an optional leading slash.
    SchemaNodeId,
    /// A schema node identifier that must start with `/`.
    AbsoluteSchemaNodeId,
}

impl ArgRule {
    /// Validates an argument value, returning a human-readable expectation.
    pub fn validate(self, value: &str) -> Result<(), &'static str> {
        match self {
            Self::Forbidden => Ok(()),
            Self::Optional | Self::String => Ok(()),
            Self::NonEmpty => {
                if value.is_empty() {
                    Err("argument must not be empty")
                } else {
                    Ok(())
                }
            }
            Self::Uri => {
                if value.is_empty() || value.chars().any(char::is_whitespace) {
                    Err("expected a non-empty URI without whitespace")
                } else {
                    Ok(())
                }
            }
            Self::Identifier => {
                if is_identifier(value) {
                    Ok(())
                } else {
                    Err("expected an identifier of at most 64 characters")
                }
            }
            Self::IdentifierRef => {
                if is_identifier_ref(value) {
                    Ok(())
                } else {
                    Err("expected an identifier or prefix:identifier")
                }
            }
            Self::IdentifierList => {
                if is_identifier_list(value) {
                    Ok(())
                } else {
                    Err("expected distinct space-separated identifiers")
                }
            }
            Self::Boolean => {
                if matches!(value, "true" | "false") {
                    Ok(())
                } else {
                    Err("expected true or false")
                }
            }
            Self::YangVersion => {
                if matches!(value, "1" | "1.1") {
                    Ok(())
                } else {
                    Err("expected 1 or 1.1")
                }
            }
            Self::Status => {
                if matches!(value, "current" | "deprecated" | "obsolete") {
                    Ok(())
                } else {
                    Err("expected current, deprecated, or obsolete")
                }
            }
            Self::OrderedBy => {
                if matches!(value, "system" | "user") {
                    Ok(())
                } else {
                    Err("expected system or user")
                }
            }
            Self::Modifier => {
                if value == "invert-match" {
                    Ok(())
                } else {
                    Err("expected invert-match")
                }
            }
            Self::Deviate => {
                if matches!(value, "not-supported" | "add" | "replace" | "delete") {
                    Ok(())
                } else {
                    Err("expected not-supported, add, replace, or delete")
                }
            }
            Self::FractionDigits => match parse_unsigned(value) {
                Some(digits) if (1..=18).contains(&digits) => Ok(()),
                _ => Err("expected an integer from 1 to 18"),
            },
            Self::Unsigned => {
                if parse_unsigned(value).is_some() {
                    Ok(())
                } else {
                    Err("expected a canonical non-negative integer")
                }
            }
            Self::UnsignedOrUnbounded => {
                if value == "unbounded" || parse_unsigned(value).is_some() {
                    Ok(())
                } else {
                    Err("expected a canonical non-negative integer or unbounded")
                }
            }
            Self::Signed => {
                if parse_signed(value).is_some() {
                    Ok(())
                } else {
                    Err("expected a canonical signed 32-bit integer")
                }
            }
            Self::Date => {
                if is_date(value) {
                    Ok(())
                } else {
                    Err("expected a valid YYYY-MM-DD date")
                }
            }
            Self::SchemaNodeId => {
                if is_schema_node_id(value, false) {
                    Ok(())
                } else {
                    Err("expected a schema node identifier")
                }
            }
            Self::AbsoluteSchemaNodeId => {
                if is_schema_node_id(value, true) {
                    Ok(())
                } else {
                    Err("expected an absolute schema node identifier")
                }
            }
        }
    }
}

/// Whether a keyword may appear once or many times under one parent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaxOccurs {
    /// At most one occurrence.
    Once,
    /// Any number of occurrences.
    Many,
}

/// Whether a keyword may carry a body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyRule {
    /// A body is a syntax error.
    Never,
    /// A body may follow.
    Optional,
}

/// Argument form, cardinality, body rule, and parent contexts for a keyword.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spec {
    /// Required argument form.
    pub argument: ArgRule,
    /// Occurrence bound under one parent.
    pub max_occurs: MaxOccurs,
    /// Whether a `{ ... }` body is accepted.
    pub body: BodyRule,
    /// Parent contexts that accept the keyword.
    pub contexts: u64,
}

const fn leaf(argument: ArgRule, contexts: u64) -> Spec {
    Spec {
        argument,
        max_occurs: MaxOccurs::Once,
        body: BodyRule::Never,
        contexts,
    }
}

const fn body(argument: ArgRule, contexts: u64) -> Spec {
    Spec {
        argument,
        max_occurs: MaxOccurs::Once,
        body: BodyRule::Optional,
        contexts,
    }
}

const fn many_leaf(argument: ArgRule, contexts: u64) -> Spec {
    Spec {
        argument,
        max_occurs: MaxOccurs::Many,
        body: BodyRule::Never,
        contexts,
    }
}

const fn many_body(argument: ArgRule, contexts: u64) -> Spec {
    Spec {
        argument,
        max_occurs: MaxOccurs::Many,
        body: BodyRule::Optional,
        contexts,
    }
}

/// Returns the table entry for a keyword.
pub const fn spec(keyword: Keyword) -> Spec {
    match keyword {
        Keyword::Module | Keyword::Submodule => leaf(ArgRule::Identifier, 0),
        Keyword::YangVersion => leaf(ArgRule::YangVersion, ROOT),
        Keyword::Namespace => leaf(ArgRule::Uri, ROOT),
        Keyword::Prefix => leaf(ArgRule::Identifier, ROOT | IMPORT | BELONGS_TO),
        Keyword::BelongsTo => body(ArgRule::Identifier, ROOT),
        Keyword::Import => many_body(ArgRule::Identifier, ROOT),
        Keyword::Include => many_body(ArgRule::Identifier, ROOT),
        Keyword::Revision => many_body(ArgRule::Date, ROOT),
        Keyword::RevisionDate => leaf(ArgRule::Date, IMPORT | INCLUDE),
        Keyword::Organization => leaf(ArgRule::String, ROOT),
        Keyword::Contact => leaf(ArgRule::String, ROOT),
        Keyword::Description => leaf(ArgRule::String, DESCRIPTION_BODY),
        Keyword::Reference => leaf(ArgRule::String, DESCRIPTION_BODY),
        Keyword::Extension => many_body(ArgRule::Identifier, ROOT),
        Keyword::Argument => body(ArgRule::Identifier, EXTENSION),
        Keyword::YinElement => leaf(ArgRule::Boolean, ARGUMENT),
        Keyword::Feature => many_body(ArgRule::Identifier, ROOT),
        Keyword::IfFeature => many_leaf(ArgRule::NonEmpty, IF_FEATURE_BODY),
        Keyword::Identity => many_body(ArgRule::Identifier, ROOT),
        Keyword::Base => many_leaf(ArgRule::IdentifierRef, BASE_BODY),
        Keyword::Typedef => many_body(ArgRule::Identifier, TYPEDEF_BODY),
        Keyword::Type => body(ArgRule::IdentifierRef, TYPE_BODY),
        Keyword::Units => leaf(ArgRule::String, UNITS_BODY),
        Keyword::Default => leaf(ArgRule::String, DEFAULT_BODY),
        Keyword::Status => leaf(ArgRule::Status, STATUS_BODY),
        Keyword::Grouping => many_body(ArgRule::Identifier, TYPEDEF_BODY),
        Keyword::Uses => many_body(ArgRule::IdentifierRef, DATA_DEF),
        Keyword::Refine => many_body(ArgRule::SchemaNodeId, USES),
        Keyword::Augment => many_body(ArgRule::SchemaNodeId, ROOT | USES),
        Keyword::Container => many_body(ArgRule::Identifier, DATA_DEF),
        Keyword::Presence => leaf(ArgRule::String, CONTAINER | REFINE),
        Keyword::Leaf => many_body(ArgRule::Identifier, DATA_DEF),
        Keyword::LeafList => many_body(ArgRule::Identifier, DATA_DEF),
        Keyword::List => many_body(ArgRule::Identifier, DATA_DEF),
        Keyword::Key => leaf(ArgRule::IdentifierList, LIST),
        Keyword::Unique => many_leaf(ArgRule::NonEmpty, LIST | DEVIATE),
        Keyword::MinElements => leaf(ArgRule::Unsigned, MIN_MAX_BODY),
        Keyword::MaxElements => leaf(ArgRule::UnsignedOrUnbounded, MIN_MAX_BODY),
        Keyword::OrderedBy => leaf(ArgRule::OrderedBy, LIST | LEAF_LIST),
        Keyword::Choice => many_body(ArgRule::Identifier, DATA_DEF),
        Keyword::Case => many_body(ArgRule::Identifier, CHOICE | AUGMENT),
        Keyword::Anydata => many_body(ArgRule::Identifier, DATA_DEF),
        Keyword::Anyxml => many_body(ArgRule::Identifier, DATA_DEF),
        Keyword::Config => leaf(ArgRule::Boolean, CONFIG_BODY),
        Keyword::Mandatory => leaf(ArgRule::Boolean, MANDATORY_BODY),
        Keyword::Must => many_body(ArgRule::NonEmpty, MUST_BODY),
        Keyword::When => leaf(ArgRule::NonEmpty, WHEN_BODY),
        Keyword::ErrorMessage => leaf(ArgRule::String, ERROR_BODY),
        Keyword::ErrorAppender => leaf(ArgRule::NonEmpty, ERROR_BODY),
        Keyword::Range => body(ArgRule::NonEmpty, TYPE),
        Keyword::Length => body(ArgRule::NonEmpty, TYPE),
        Keyword::Pattern => many_body(ArgRule::String, TYPE),
        Keyword::Modifier => leaf(ArgRule::Modifier, PATTERN),
        Keyword::FractionDigits => leaf(ArgRule::FractionDigits, TYPE),
        Keyword::Enum => many_body(ArgRule::NonEmpty, TYPE),
        Keyword::Value => leaf(ArgRule::Signed, ENUM),
        Keyword::Bit => many_body(ArgRule::Identifier, TYPE),
        Keyword::Position => leaf(ArgRule::Unsigned, BIT),
        Keyword::Path => leaf(ArgRule::NonEmpty, TYPE),
        Keyword::RequireInstance => leaf(ArgRule::Boolean, TYPE),
        Keyword::Rpc => many_body(ArgRule::Identifier, ROOT),
        Keyword::Action => many_body(ArgRule::Identifier, ACTION_BODY),
        Keyword::Input => body(ArgRule::Forbidden, RPC | ACTION),
        Keyword::Output => body(ArgRule::Forbidden, RPC | ACTION),
        Keyword::Notification => many_body(ArgRule::Identifier, NOTIFICATION_BODY),
        Keyword::Deviation => many_body(ArgRule::AbsoluteSchemaNodeId, ROOT),
        Keyword::Deviate => many_body(ArgRule::Deviate, DEVIATION),
        Keyword::Prefixed => Spec {
            argument: ArgRule::Optional,
            max_occurs: MaxOccurs::Many,
            body: BodyRule::Optional,
            contexts: u64::MAX,
        },
    }
}

/// Maximum occurrences of `keyword` under a parent in `context`.
pub fn max_occurs(keyword: Keyword, context: Context) -> MaxOccurs {
    match (keyword, context) {
        (Keyword::Type, Context::Type) => MaxOccurs::Many,
        (Keyword::Default, Context::LeafList) => MaxOccurs::Many,
        _ => spec(keyword).max_occurs,
    }
}

/// Body context introduced by a keyword's `{ ... }`.
pub const fn child_context(keyword: Keyword) -> Context {
    match keyword {
        Keyword::Module | Keyword::Submodule => Context::Root,
        Keyword::Import => Context::Import,
        Keyword::BelongsTo => Context::BelongsTo,
        Keyword::Include => Context::Include,
        Keyword::Revision => Context::Revision,
        Keyword::Extension => Context::Extension,
        Keyword::Argument => Context::Argument,
        Keyword::Feature => Context::Feature,
        Keyword::Identity => Context::Identity,
        Keyword::Typedef => Context::Typedef,
        Keyword::Grouping => Context::Grouping,
        Keyword::Uses => Context::Uses,
        Keyword::Augment => Context::Augment,
        Keyword::Container => Context::Container,
        Keyword::Leaf => Context::Leaf,
        Keyword::LeafList => Context::LeafList,
        Keyword::List => Context::List,
        Keyword::Choice => Context::Choice,
        Keyword::Case => Context::Case,
        Keyword::Anydata => Context::Anydata,
        Keyword::Anyxml => Context::Anyxml,
        Keyword::Type => Context::Type,
        Keyword::Pattern => Context::Pattern,
        Keyword::Enum => Context::Enum,
        Keyword::Bit => Context::Bit,
        Keyword::Rpc => Context::Rpc,
        Keyword::Action => Context::Action,
        Keyword::Input => Context::Input,
        Keyword::Output => Context::Output,
        Keyword::Notification => Context::Notification,
        Keyword::Deviation => Context::Deviation,
        Keyword::Refine => Context::Refine,
        Keyword::Deviate => Context::Deviate,
        Keyword::Must => Context::Must,
        Keyword::When => Context::When,
        Keyword::Range => Context::Range,
        Keyword::Length => Context::Length,
        _ => Context::Nowhere,
    }
}

/// Whether a child keyword is valid under a `type` with this argument.
pub fn type_allows(type_argument: Option<&str>, child: Keyword) -> bool {
    let Some(argument) = type_argument else {
        return false;
    };
    match child {
        Keyword::FractionDigits => argument == "decimal64",
        Keyword::Path => argument == "leafref",
        Keyword::RequireInstance => {
            matches!(argument, "leafref" | "instance-identifier")
        }
        Keyword::Enum => argument == "enumeration",
        Keyword::Bit => argument == "bits",
        Keyword::Base => argument == "identityref",
        Keyword::Type => argument == "union",
        Keyword::Range => is_numeric_or_typedef(argument),
        Keyword::Length => is_length_or_typedef(argument),
        Keyword::Pattern => is_string_or_typedef(argument),
        _ => false,
    }
}

/// Whether a child keyword is valid under a `deviate` with this argument.
pub fn deviate_allows(argument: Option<&str>, child: Keyword) -> bool {
    match argument {
        Some("not-supported") => false,
        Some("add") => matches!(
            child,
            Keyword::Units
                | Keyword::Must
                | Keyword::Unique
                | Keyword::Default
                | Keyword::Config
                | Keyword::Mandatory
                | Keyword::MinElements
                | Keyword::MaxElements
        ),
        Some("replace") => matches!(
            child,
            Keyword::Type
                | Keyword::Units
                | Keyword::Default
                | Keyword::Config
                | Keyword::Mandatory
                | Keyword::MinElements
                | Keyword::MaxElements
        ),
        Some("delete") => matches!(
            child,
            Keyword::Units | Keyword::Must | Keyword::Unique | Keyword::Default
        ),
        _ => false,
    }
}

/// Whether `text` is a YANG identifier of at most 64 ASCII characters.
pub fn is_identifier(text: &str) -> bool {
    let bytes = text.as_bytes();
    let Some(first) = bytes.first() else {
        return false;
    };
    if bytes.len() > MAX_IDENTIFIER_BYTES {
        return false;
    }
    if !(first.is_ascii_alphabetic() || *first == b'_') {
        return false;
    }
    bytes
        .iter()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-'))
}

/// Whether `text` is `identifier` or `prefix:identifier`.
pub fn is_identifier_ref(text: &str) -> bool {
    let mut parts = text.split(':');
    let Some(first) = parts.next() else {
        return false;
    };
    let Some(second) = parts.next() else {
        return is_identifier(first);
    };
    parts.next().is_none() && is_identifier(first) && is_identifier(second)
}

// A key argument is a list of identifiers; 1,024 is far above any published
// list and keeps the duplicate check from allocating on a 1 MiB argument.
const MAX_IDENTIFIERS_IN_LIST: usize = 1024;

fn is_identifier_list(text: &str) -> bool {
    let mut seen: Vec<&str> = Vec::new();
    for part in text.split_whitespace() {
        if seen.len() >= MAX_IDENTIFIERS_IN_LIST {
            return false;
        }
        if !is_identifier(part) {
            return false;
        }
        if seen.contains(&part) {
            return false;
        }
        seen.push(part);
    }
    !seen.is_empty()
}

fn is_numeric_or_typedef(argument: &str) -> bool {
    match argument {
        "int8" | "int16" | "int32" | "int64" | "uint8" | "uint16" | "uint32" | "uint64"
        | "decimal64" => true,
        "string"
        | "boolean"
        | "binary"
        | "empty"
        | "enumeration"
        | "bits"
        | "identityref"
        | "instance-identifier"
        | "leafref"
        | "union" => false,
        _ => true,
    }
}

fn is_length_or_typedef(argument: &str) -> bool {
    match argument {
        "string" | "binary" => true,
        "int8"
        | "int16"
        | "int32"
        | "int64"
        | "uint8"
        | "uint16"
        | "uint32"
        | "uint64"
        | "decimal64"
        | "boolean"
        | "empty"
        | "enumeration"
        | "bits"
        | "identityref"
        | "instance-identifier"
        | "leafref"
        | "union" => false,
        _ => true,
    }
}

fn is_string_or_typedef(argument: &str) -> bool {
    match argument {
        "string" => true,
        "binary"
        | "int8"
        | "int16"
        | "int32"
        | "int64"
        | "uint8"
        | "uint16"
        | "uint32"
        | "uint64"
        | "decimal64"
        | "boolean"
        | "empty"
        | "enumeration"
        | "bits"
        | "identityref"
        | "instance-identifier"
        | "leafref"
        | "union" => false,
        _ => true,
    }
}

fn is_schema_node_id(text: &str, absolute: bool) -> bool {
    let body = if absolute {
        let Some(rest) = text.strip_prefix('/') else {
            return false;
        };
        rest
    } else {
        text.strip_prefix('/').unwrap_or(text)
    };
    if body.is_empty() {
        return false;
    }
    body.split('/')
        .all(|segment| !segment.is_empty() && is_identifier_ref(segment))
}

fn parse_unsigned(text: &str) -> Option<u32> {
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    if bytes.len() > 1 && bytes.first() == Some(&b'0') {
        return None;
    }
    let mut value = 0u32;
    for byte in bytes {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value
            .checked_mul(10)?
            .checked_add(u32::from(byte.saturating_sub(b'0')))?;
    }
    Some(value)
}

fn parse_signed(text: &str) -> Option<i32> {
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let value = parse_unsigned(digits)?;
    if negative && value == 0 {
        return None;
    }
    let magnitude = i64::from(value);
    let signed = if negative { -magnitude } else { magnitude };
    i32::try_from(signed).ok()
}

fn is_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() != 10 || bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
        return false;
    }
    let Some(year) = parse_digits(bytes.get(0..4), 4) else {
        return false;
    };
    let Some(month) = parse_digits(bytes.get(5..7), 2) else {
        return false;
    };
    let Some(day) = parse_digits(bytes.get(8..10), 2) else {
        return false;
    };
    if year == 0 || !(1..=12).contains(&month) || day == 0 {
        return false;
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    day <= days
}

fn parse_digits(bytes: Option<&[u8]>, width: usize) -> Option<u32> {
    let bytes = bytes?;
    if bytes.len() != width {
        return None;
    }
    let mut value = 0u32;
    for byte in bytes {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value
            .checked_mul(10)?
            .checked_add(u32::from(byte.saturating_sub(b'0')))?;
    }
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::{
        ArgRule, BodyRule, Context, Keyword, MaxOccurs, child_context, deviate_allows, is_date,
        is_identifier, is_identifier_ref, max_occurs, spec, type_allows,
    };

    #[test]
    fn identifiers_follow_the_architecture() {
        assert!(is_identifier("leaf"));
        assert!(is_identifier("_x"));
        assert!(is_identifier("a.b-c_1"));
        assert!(!is_identifier("1x"));
        assert!(!is_identifier(""));
        assert!(!is_identifier("a b"));
        assert!(!is_identifier("caf\u{00e9}"));
        let long = "a".repeat(65);
        assert!(!is_identifier(&long));
    }

    #[test]
    fn prefixed_identifiers_allow_one_colon() {
        assert!(is_identifier_ref("leaf"));
        assert!(is_identifier_ref("if:name"));
        assert!(!is_identifier_ref("a:b:c"));
        assert!(!is_identifier_ref(":name"));
        assert!(!is_identifier_ref("a:"));
    }

    #[test]
    fn every_standard_keyword_round_trips_through_its_spelling() {
        for keyword in Keyword::STANDARD {
            assert_eq!(Keyword::from_text(keyword.as_str()), Some(*keyword));
        }
    }

    #[test]
    fn every_keyword_round_trips_through_its_spelling() {
        for keyword in [
            Keyword::Module,
            Keyword::YangVersion,
            Keyword::LeafList,
            Keyword::FractionDigits,
            Keyword::RequireInstance,
            Keyword::Deviate,
        ] {
            assert_eq!(Keyword::from_text(keyword.as_str()), Some(keyword));
        }
        assert_eq!(Keyword::from_text("typ"), None);
    }

    #[test]
    fn a_leaf_body_accepts_exactly_one_type() {
        assert!(type_allows(Some("string"), Keyword::Length));
        assert!(type_allows(Some("string"), Keyword::Pattern));
        assert!(!type_allows(Some("int8"), Keyword::Pattern));
        assert!(type_allows(Some("decimal64"), Keyword::FractionDigits));
        assert!(!type_allows(Some("string"), Keyword::FractionDigits));
        assert!(type_allows(Some("leafref"), Keyword::Path));
        assert!(!type_allows(Some("string"), Keyword::Path));
        assert!(type_allows(Some("union"), Keyword::Type));
        assert!(!type_allows(Some("string"), Keyword::Type));
        assert!(type_allows(Some("mytypes:counter"), Keyword::Range));
    }

    #[test]
    fn deviate_children_depend_on_the_argument() {
        assert!(deviate_allows(Some("add"), Keyword::Must));
        assert!(!deviate_allows(Some("add"), Keyword::Type));
        assert!(deviate_allows(Some("replace"), Keyword::Type));
        assert!(!deviate_allows(Some("delete"), Keyword::Config));
        assert!(!deviate_allows(Some("not-supported"), Keyword::Config));
    }

    #[test]
    fn type_may_repeat_only_inside_a_union() {
        assert_eq!(max_occurs(Keyword::Type, Context::Type), MaxOccurs::Many);
        assert_eq!(max_occurs(Keyword::Type, Context::Leaf), MaxOccurs::Once);
        assert_eq!(
            max_occurs(Keyword::Default, Context::LeafList),
            MaxOccurs::Many
        );
        assert_eq!(max_occurs(Keyword::Default, Context::Leaf), MaxOccurs::Once);
    }

    #[test]
    fn contexts_are_derived_from_the_keyword() {
        assert_eq!(child_context(Keyword::Leaf), Context::Leaf);
        assert_eq!(child_context(Keyword::Type), Context::Type);
        assert_eq!(child_context(Keyword::Config), Context::Nowhere);
        assert_ne!(
            spec(Keyword::Case).contexts & (1 << Context::Augment as u32),
            0
        );
    }

    #[test]
    fn dates_are_validated_as_calendar_dates() {
        assert!(is_date("2026-11-30"));
        assert!(is_date("2024-02-29"));
        assert!(!is_date("2023-02-29"));
        assert!(!is_date("2026-13-01"));
        assert!(!is_date("2026-00-10"));
        assert!(!is_date("2026-1-1"));
        assert!(!is_date("0000-01-01"));
    }

    #[test]
    fn argument_rules_reject_noncanonical_numbers() {
        assert!(ArgRule::Unsigned.validate("0").is_ok());
        assert!(ArgRule::Unsigned.validate("10").is_ok());
        assert!(ArgRule::Unsigned.validate("010").is_err());
        assert!(ArgRule::Unsigned.validate("+1").is_err());
        assert!(ArgRule::Signed.validate("-1").is_ok());
        assert!(ArgRule::Signed.validate("-0").is_err());
        assert!(ArgRule::UnsignedOrUnbounded.validate("unbounded").is_ok());
        assert!(ArgRule::FractionDigits.validate("18").is_ok());
        assert!(ArgRule::FractionDigits.validate("19").is_err());
        assert!(ArgRule::Boolean.validate("true").is_ok());
        assert!(ArgRule::Boolean.validate("yes").is_err());
        assert!(ArgRule::Uri.validate("urn:example:test").is_ok());
        assert!(ArgRule::Uri.validate("").is_err());
        assert!(ArgRule::Uri.validate("not a uri").is_err());
    }

    #[test]
    fn leaf_only_keywords_have_no_body_and_are_parent_checked() {
        assert_eq!(spec(Keyword::Config).body, BodyRule::Never);
        assert_eq!(spec(Keyword::Leaf).body, BodyRule::Optional);
        assert_ne!(
            spec(Keyword::Config).contexts & (1 << Context::Leaf as u32),
            0
        );
        assert_eq!(spec(Keyword::Key).contexts & (1 << Context::Leaf as u32), 0);
    }
}
