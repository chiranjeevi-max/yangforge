//! The type slab: built-in types, restrictions, and value parsing.
//!
//! Ranges and lengths are unions of inclusive `i128` intervals, so a decimal64
//! comparison is exact at its declared fraction digits and a string length is
//! counted in characters. Anything outside the documented pattern or XPath
//! subset is retained as an unsupported reason, never as a pass.

use crate::schema::pattern::{Match, Pattern};
use crate::span::Span;

/// Inclusive interval.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Interval {
    /// Lower bound.
    pub min: i128,
    /// Upper bound.
    pub max: i128,
}

impl Interval {
    /// Builds an interval.
    pub const fn new(min: i128, max: i128) -> Self {
        Self { min, max }
    }

    /// Whether `value` lies inside.
    pub const fn contains(self, value: i128) -> bool {
        value >= self.min && value <= self.max
    }

    /// Whether `other` lies entirely inside this interval.
    pub const fn contains_interval(self, other: Self) -> bool {
        other.min >= self.min && other.max <= self.max
    }
}

/// The nineteen built-in types of RFC 7950 section 9.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BaseType {
    /// `int8`
    Int8,
    /// `int16`
    Int16,
    /// `int32`
    Int32,
    /// `int64`
    Int64,
    /// `uint8`
    Uint8,
    /// `uint16`
    Uint16,
    /// `uint32`
    Uint32,
    /// `uint64`
    Uint64,
    /// `decimal64`
    Decimal64,
    /// `string`
    String,
    /// `boolean`
    Boolean,
    /// `enumeration`
    Enumeration,
    /// `bits`
    Bits,
    /// `binary`
    Binary,
    /// `empty`
    Empty,
    /// `identityref`
    Identityref,
    /// `instance-identifier`
    InstanceIdentifier,
    /// `leafref`
    Leafref,
    /// `union`
    Union,
}

impl BaseType {
    /// Maps a built-in spelling to its type.
    pub fn from_name(name: &str) -> Option<Self> {
        let value = match name {
            "int8" => Self::Int8,
            "int16" => Self::Int16,
            "int32" => Self::Int32,
            "int64" => Self::Int64,
            "uint8" => Self::Uint8,
            "uint16" => Self::Uint16,
            "uint32" => Self::Uint32,
            "uint64" => Self::Uint64,
            "decimal64" => Self::Decimal64,
            "string" => Self::String,
            "boolean" => Self::Boolean,
            "enumeration" => Self::Enumeration,
            "bits" => Self::Bits,
            "binary" => Self::Binary,
            "empty" => Self::Empty,
            "identityref" => Self::Identityref,
            "instance-identifier" => Self::InstanceIdentifier,
            "leafref" => Self::Leafref,
            "union" => Self::Union,
            _ => return None,
        };
        Some(value)
    }

    /// The inclusive numeric bounds, when the type has a numeric value space.
    pub const fn bounds(self) -> Option<Interval> {
        let value = match self {
            Self::Int8 => Interval::new(-128, 127),
            Self::Int16 => Interval::new(-32_768, 32_767),
            Self::Int32 => Interval::new(-2_147_483_648, 2_147_483_647),
            Self::Int64 => Interval::new(-9_223_372_036_854_775_808, 9_223_372_036_854_775_807),
            Self::Uint8 => Interval::new(0, 255),
            Self::Uint16 => Interval::new(0, 65_535),
            Self::Uint32 => Interval::new(0, 4_294_967_295),
            Self::Uint64 => Interval::new(0, 18_446_744_073_709_551_615),
            Self::Decimal64 => Interval::new(-9_223_372_036_854_775_808, 9_223_372_036_854_775_807),
            _ => return None,
        };
        Some(value)
    }

    /// Whether the type accepts a `range` restriction.
    pub const fn is_numeric(self) -> bool {
        self.bounds().is_some()
    }

    /// Whether the type accepts a `length` restriction.
    pub const fn has_length(self) -> bool {
        matches!(self, Self::String | Self::Binary)
    }

    /// Stable lower-case name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Int8 => "int8",
            Self::Int16 => "int16",
            Self::Int32 => "int32",
            Self::Int64 => "int64",
            Self::Uint8 => "uint8",
            Self::Uint16 => "uint16",
            Self::Uint32 => "uint32",
            Self::Uint64 => "uint64",
            Self::Decimal64 => "decimal64",
            Self::String => "string",
            Self::Boolean => "boolean",
            Self::Enumeration => "enumeration",
            Self::Bits => "bits",
            Self::Binary => "binary",
            Self::Empty => "empty",
            Self::Identityref => "identityref",
            Self::InstanceIdentifier => "instance-identifier",
            Self::Leafref => "leafref",
            Self::Union => "union",
        }
    }
}

/// One enumeration item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumItem {
    /// Name as written.
    pub name: String,
    /// Assigned value.
    pub value: i32,
    /// Span of the `enum` statement.
    pub span: Span,
}

/// One bit item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BitItem {
    /// Name as written.
    pub name: String,
    /// Assigned position.
    pub position: u32,
    /// Span of the `bit` statement.
    pub span: Span,
}

/// Why a type or one of its members is outside the modelled subset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsupportedKind {
    /// A leafref cannot be checked against its target.
    Leafref,
    /// A pattern or another restriction is outside the subset.
    Pattern,
}

/// One unsupported type reason with its stable class.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeUnsupported {
    /// Stable class of the limitation.
    pub kind: UnsupportedKind,
    /// Human-readable reason.
    pub reason: String,
}

/// Why a value is not in a type's value space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypeError {
    /// The lexical form is not the base type's form.
    InvalidLexical {
        /// Expected form, shown to the operator.
        expected: &'static str,
    },
    /// A numeric value lies outside every interval.
    Range {
        /// Intervals that apply.
        intervals: Vec<Interval>,
    },
    /// A string or binary length lies outside every interval.
    Length {
        /// Intervals that apply.
        intervals: Vec<Interval>,
        /// Measured length in characters or octets.
        length: u128,
    },
    /// A supported pattern did not match the whole value.
    Pattern {
        /// Pattern index in the restriction list.
        index: usize,
        /// Source expression.
        expression: String,
        /// First byte offset where no completion is possible.
        offset: Option<usize>,
    },
    /// The type or one of its members is outside the documented subset.
    Unsupported {
        /// Stable class of the limitation.
        kind: UnsupportedKind,
        /// Why the value cannot be decided.
        reason: String,
    },
}

impl TypeError {
    /// Stable finding class.
    pub const fn class(&self) -> &'static str {
        match self {
            Self::InvalidLexical { .. } => "invalid_type",
            Self::Range { .. } => "range_violation",
            Self::Length { .. } => "range_violation",
            Self::Pattern { .. } => "pattern_mismatch",
            Self::Unsupported {
                kind: UnsupportedKind::Leafref,
                ..
            } => "leafref_unverifiable",
            Self::Unsupported { .. } => "pattern_unsupported",
        }
    }
}

impl std::fmt::Display for TypeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidLexical { expected } => write!(formatter, "expected {expected}"),
            Self::Range { intervals } => {
                write!(
                    formatter,
                    "value is outside {}",
                    render_intervals(intervals)
                )
            }
            Self::Length { intervals, length } => write!(
                formatter,
                "length {length} is outside {}",
                render_intervals(intervals)
            ),
            Self::Pattern {
                expression, offset, ..
            } => {
                write!(formatter, "value does not match `{expression}`")?;
                if let Some(offset) = offset {
                    write!(formatter, " at offset {offset}")?;
                }
                Ok(())
            }
            Self::Unsupported { reason, .. } => formatter.write_str(reason),
        }
    }
}

fn render_intervals(intervals: &[Interval]) -> String {
    intervals
        .iter()
        .map(|interval| format!("{}..{}", interval.min, interval.max))
        .collect::<Vec<_>>()
        .join(" | ")
}

/// A parsed value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// An integer or decimal64 value, scaled for decimal64.
    Number(i128),
    /// A string.
    String(String),
    /// A boolean.
    Boolean(bool),
    /// An enumeration name.
    Enumeration(String),
    /// A set of bit names in position order.
    Bits(Vec<String>),
    /// Binary octets.
    Binary(Vec<u8>),
    /// The empty type.
    Empty,
    /// An identity QName.
    Identity(String),
    /// A schema path.
    Path(String),
    /// The first union member that accepted the value.
    Union {
        /// Zero-based member index.
        member: usize,
        /// The member's value.
        value: Box<Value>,
    },
}

/// A resolved type definition.
#[derive(Debug, Clone)]
pub struct TypeDef {
    /// Name as written at the leaf or typedef.
    pub name: String,
    /// Base type.
    pub base: BaseType,
    /// Numeric intervals, empty for the base bounds.
    pub ranges: Vec<Interval>,
    /// Length intervals, empty for the base bounds.
    pub lengths: Vec<Interval>,
    /// Conjunctive patterns.
    pub patterns: Vec<Pattern>,
    /// Enumeration items in source order.
    pub enums: Vec<EnumItem>,
    /// Bit items in source order.
    pub bits: Vec<BitItem>,
    /// decimal64 fraction digits, zero for other types.
    pub fraction_digits: u8,
    /// `identityref` base names, resolved by the compiler.
    pub bases: Vec<String>,
    /// `leafref` path, resolved by the compiler.
    pub leafref_path: Option<String>,
    /// Resolved leaf or leaf-list a leafref targets.
    pub leafref_target: Option<u32>,
    /// Unit whose import scope applies to the leafref path.
    pub path_unit: u16,
    /// `leafref` or `instance-identifier` require-instance flag.
    pub require_instance: bool,
    /// Union members.
    pub members: Vec<u32>,
    /// Default value inherited from a typedef.
    pub default: Option<String>,
    /// Reasons this type is outside the documented subset.
    pub unsupported: Vec<TypeUnsupported>,
    /// Span of the defining `type` statement.
    pub span: Span,
}

impl TypeDef {
    /// Builds a built-in type with its base bounds.
    pub fn builtin(base: BaseType, span: Span) -> Self {
        let mut value = Self {
            name: base.as_str().to_string(),
            base,
            ranges: Vec::new(),
            lengths: Vec::new(),
            patterns: Vec::new(),
            enums: Vec::new(),
            bits: Vec::new(),
            fraction_digits: 0,
            bases: Vec::new(),
            leafref_path: None,
            leafref_target: None,
            path_unit: 0,
            require_instance: false,
            members: Vec::new(),
            default: None,
            unsupported: Vec::new(),
            span,
        };
        if let Some(bounds) = base.bounds() {
            value.ranges.push(bounds);
        }
        if base.has_length() {
            value.lengths.push(Interval::new(0, i128::from(u64::MAX)));
        }
        if matches!(base, BaseType::Leafref | BaseType::InstanceIdentifier) {
            value.require_instance = true;
        }
        value
    }

    /// Effective numeric intervals, falling back to the base bounds.
    pub fn numeric_intervals(&self) -> Vec<Interval> {
        if self.ranges.is_empty() {
            self.base.bounds().into_iter().collect()
        } else {
            self.ranges.clone()
        }
    }

    /// Effective length intervals, falling back to the base bounds.
    pub fn length_intervals(&self) -> Vec<Interval> {
        if self.lengths.is_empty() {
            vec![Interval::new(0, i128::from(u64::MAX))]
        } else {
            self.lengths.clone()
        }
    }

    /// The first reason a value cannot be decided at all.
    pub fn is_unverifiable(&self) -> Option<&TypeUnsupported> {
        self.unsupported.first()
    }

    /// Parses and checks one lexical value.
    pub fn parse(&self, text: &str, types: &[TypeDef]) -> Result<Value, TypeError> {
        if let Some(unsupported) = self.is_unverifiable() {
            return Err(TypeError::Unsupported {
                kind: unsupported.kind,
                reason: unsupported.reason.clone(),
            });
        }
        match self.base {
            BaseType::Int8
            | BaseType::Int16
            | BaseType::Int32
            | BaseType::Int64
            | BaseType::Uint8
            | BaseType::Uint16
            | BaseType::Uint32
            | BaseType::Uint64 => {
                let value = parse_integer(text).ok_or(TypeError::InvalidLexical {
                    expected: "a canonical decimal integer",
                })?;
                self.check_number(value)?;
                Ok(Value::Number(value))
            }
            BaseType::Decimal64 => {
                let scaled =
                    parse_decimal(text, self.fraction_digits).ok_or(TypeError::InvalidLexical {
                        expected: "a decimal with at most fraction-digits digits",
                    })?;
                self.check_number(scaled)?;
                Ok(Value::Number(scaled))
            }
            BaseType::String => {
                let length = u128::try_from(text.chars().count()).unwrap_or(u128::MAX);
                self.check_length(length)?;
                self.check_patterns(text)?;
                Ok(Value::String(text.to_string()))
            }
            BaseType::Boolean => match text {
                "true" => Ok(Value::Boolean(true)),
                "false" => Ok(Value::Boolean(false)),
                _ => Err(TypeError::InvalidLexical {
                    expected: "true or false",
                }),
            },
            BaseType::Enumeration => {
                if self.enums.iter().any(|item| item.name == text) {
                    Ok(Value::Enumeration(text.to_string()))
                } else {
                    Err(TypeError::InvalidLexical {
                        expected: "a declared enumeration name",
                    })
                }
            }
            BaseType::Bits => {
                let mut names: Vec<&str> = Vec::new();
                for name in text.split_whitespace() {
                    if !self.bits.iter().any(|bit| bit.name == name) {
                        return Err(TypeError::InvalidLexical {
                            expected: "declared bit names separated by spaces",
                        });
                    }
                    if names.contains(&name) {
                        return Err(TypeError::InvalidLexical {
                            expected: "distinct bit names",
                        });
                    }
                    names.push(name);
                }
                let mut ordered: Vec<String> = self
                    .bits
                    .iter()
                    .filter(|bit| names.contains(&bit.name.as_str()))
                    .map(|bit| bit.name.clone())
                    .collect();
                ordered.shrink_to_fit();
                Ok(Value::Bits(ordered))
            }
            BaseType::Binary => {
                let bytes = decode_base64(text).ok_or(TypeError::InvalidLexical {
                    expected: "base64 text",
                })?;
                let length = u128::try_from(bytes.len()).unwrap_or(u128::MAX);
                self.check_length(length)?;
                Ok(Value::Binary(bytes))
            }
            BaseType::Empty => match text {
                "" | "true" => Ok(Value::Empty),
                _ => Err(TypeError::InvalidLexical {
                    expected: "an empty value",
                }),
            },
            BaseType::Identityref => {
                if valid_qname(text) {
                    Ok(Value::Identity(text.to_string()))
                } else {
                    Err(TypeError::InvalidLexical {
                        expected: "an identity name or prefix:name",
                    })
                }
            }
            BaseType::InstanceIdentifier => {
                if valid_instance_identifier(text) {
                    Ok(Value::Path(text.to_string()))
                } else {
                    Err(TypeError::InvalidLexical {
                        expected: "a schema path with optional key predicates",
                    })
                }
            }
            BaseType::Leafref => Err(TypeError::Unsupported {
                kind: UnsupportedKind::Leafref,
                reason: "a leafref is checked against its target type".to_string(),
            }),
            BaseType::Union => {
                let mut unsupported = None;
                for (index, member) in self.members.iter().enumerate() {
                    let Some(member) = types.get(usize::try_from(*member).unwrap_or(usize::MAX))
                    else {
                        continue;
                    };
                    match member.parse(text, types) {
                        Ok(value) => {
                            return Ok(Value::Union {
                                member: index,
                                value: Box::new(value),
                            });
                        }
                        Err(TypeError::Unsupported { kind, reason }) => {
                            unsupported.get_or_insert(TypeUnsupported { kind, reason });
                        }
                        Err(_) => {}
                    }
                }
                match unsupported {
                    Some(unsupported) => Err(TypeError::Unsupported {
                        kind: unsupported.kind,
                        reason: unsupported.reason,
                    }),
                    None => Err(TypeError::InvalidLexical {
                        expected: "a value accepted by one union member",
                    }),
                }
            }
        }
    }

    fn check_number(&self, value: i128) -> Result<(), TypeError> {
        let intervals = self.numeric_intervals();
        if intervals.iter().any(|interval| interval.contains(value)) {
            Ok(())
        } else {
            Err(TypeError::Range { intervals })
        }
    }

    fn check_length(&self, length: u128) -> Result<(), TypeError> {
        let intervals = self.length_intervals();
        let value = i128::try_from(length).unwrap_or(i128::MAX);
        if intervals.iter().any(|interval| interval.contains(value)) {
            Ok(())
        } else {
            Err(TypeError::Length { intervals, length })
        }
    }

    fn check_patterns(&self, text: &str) -> Result<(), TypeError> {
        for (index, pattern) in self.patterns.iter().enumerate() {
            match pattern.evaluate(text) {
                Match::Yes => {}
                Match::No => {
                    return Err(TypeError::Pattern {
                        index,
                        expression: pattern.source.clone(),
                        offset: None,
                    });
                }
                Match::Exceeded => {
                    return Err(TypeError::Unsupported {
                        kind: UnsupportedKind::Pattern,
                        reason: "pattern evaluation budget exhausted".to_string(),
                    });
                }
            }
        }
        Ok(())
    }
}

/// Parses a canonical decimal integer.
pub fn parse_integer(text: &str) -> Option<i128> {
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let (negative, digits) = match bytes.first() {
        Some(b'-') => (true, bytes.get(1..)?),
        _ => (false, bytes),
    };
    if digits.is_empty() || (digits.len() > 1 && digits.first() == Some(&b'0')) {
        return None;
    }
    let mut value: i128 = 0;
    for byte in digits {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value
            .checked_mul(10)?
            .checked_add(i128::from(byte.saturating_sub(b'0')))?;
    }
    if negative {
        if value == 0 {
            return None;
        }
        value.checked_neg()
    } else {
        Some(value)
    }
}

/// Parses a decimal64 lexical form into its scaled integer.
pub fn parse_decimal(text: &str, fraction_digits: u8) -> Option<i128> {
    let (negative, rest) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    if rest.is_empty() {
        return None;
    }
    let (whole, fraction) = match rest.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (rest, None),
    };
    if whole.is_empty() || (whole.len() > 1 && whole.starts_with('0')) {
        return None;
    }
    if !whole.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let fraction = fraction.unwrap_or("");
    if fraction.len() > usize::from(fraction_digits)
        || !fraction.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    if whole == "0" && fraction.is_empty() && negative {
        return None;
    }
    let scale = 10i128.checked_pow(u32::from(fraction_digits))?;
    let whole_value = parse_integer(whole)?;
    let mut value = whole_value.checked_mul(scale)?;
    if !fraction.is_empty() {
        let mut fraction_value: i128 = 0;
        for byte in fraction.bytes() {
            fraction_value = fraction_value
                .checked_mul(10)?
                .checked_add(i128::from(byte.saturating_sub(b'0')))?;
        }
        let missing = usize::from(fraction_digits).saturating_sub(fraction.len());
        let factor = 10i128.checked_pow(u32::try_from(missing).ok()?)?;
        value = value.checked_add(fraction_value.checked_mul(factor)?)?;
    }
    if negative {
        if value == 0 {
            return None;
        }
        value.checked_neg()
    } else {
        Some(value)
    }
}

/// Renders a scaled decimal64 value in canonical form.
pub fn canonical_decimal(scaled: i128, fraction_digits: u8) -> String {
    let scale = 10i128.pow(u32::from(fraction_digits));
    let negative = scaled < 0;
    let magnitude = scaled.unsigned_abs();
    let whole = magnitude / u128::try_from(scale).unwrap_or(1);
    let fraction = magnitude % u128::try_from(scale).unwrap_or(1);
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    out.push_str(&whole.to_string());
    if fraction_digits > 0 {
        let mut digits = format!("{fraction:0width$}", width = usize::from(fraction_digits));
        while digits.ends_with('0') {
            digits.pop();
        }
        if !digits.is_empty() {
            out.push('.');
            out.push_str(&digits);
        }
    }
    out
}

/// Parses a `range` or `length` restriction into sorted, non-overlapping
/// intervals that lie inside `base`.
pub fn parse_intervals(
    text: &str,
    base: &[Interval],
    decimal_digits: Option<u8>,
) -> Result<Vec<Interval>, String> {
    let mut intervals = Vec::new();
    for part in text.split('|') {
        let part = part.trim();
        if part.is_empty() {
            return Err("empty interval".to_string());
        }
        let (low_text, high_text) = match part.split_once("..") {
            Some((low, high)) => (low.trim(), high.trim()),
            None => (part, part),
        };
        let low = parse_bound(low_text, base, decimal_digits, true)?;
        let high = parse_bound(high_text, base, decimal_digits, false)?;
        if low > high {
            return Err(format!("interval `{part}` is reversed"));
        }
        intervals.push(Interval::new(low, high));
    }
    intervals.sort_by_key(|interval| (interval.min, interval.max));
    for pair in intervals.windows(2) {
        let Some(first) = pair.first() else { continue };
        let Some(second) = pair.get(1) else { continue };
        if second.min <= first.max {
            return Err("intervals overlap".to_string());
        }
    }
    for interval in &intervals {
        if !base
            .iter()
            .any(|parent| parent.contains_interval(*interval))
        {
            return Err(format!(
                "interval {}..{} is outside the base type",
                interval.min, interval.max
            ));
        }
    }
    Ok(intervals)
}

fn parse_bound(
    text: &str,
    base: &[Interval],
    decimal_digits: Option<u8>,
    lower: bool,
) -> Result<i128, String> {
    match text {
        "min" => base
            .first()
            .map(|interval| interval.min)
            .ok_or_else(|| "base type has no bounds".to_string()),
        "max" => base
            .last()
            .map(|interval| interval.max)
            .ok_or_else(|| "base type has no bounds".to_string()),
        _ => {
            let value = match decimal_digits {
                Some(digits) => parse_decimal(text, digits),
                None => parse_integer(text),
            };
            let Some(value) = value else {
                return Err(format!("`{text}` is not a canonical number"));
            };
            if !lower && value < 0 {
                return Err("a length must not be negative".to_string());
            }
            Ok(value)
        }
    }
}

fn valid_qname(text: &str) -> bool {
    let mut parts = text.split(':');
    let Some(first) = parts.next() else {
        return false;
    };
    let Some(second) = parts.next() else {
        return is_identifier(first);
    };
    parts.next().is_none() && is_identifier(first) && is_identifier(second)
}

fn is_identifier(text: &str) -> bool {
    let bytes = text.as_bytes();
    let Some(first) = bytes.first() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || *first == b'_') {
        return false;
    }
    bytes
        .iter()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-'))
}

fn valid_instance_identifier(text: &str) -> bool {
    if !text.starts_with('/') || text.ends_with('/') {
        return false;
    }
    for segment in text.split('/').skip(1) {
        if segment.is_empty() {
            return false;
        }
        let name_end = segment.find('[').unwrap_or(segment.len());
        let name = segment.get(..name_end).unwrap_or("");
        if !valid_qname(name) {
            return false;
        }
        let mut rest = segment.get(name_end..).unwrap_or("");
        while let Some(stripped) = rest.strip_prefix('[') {
            let Some(close) = stripped.find(']') else {
                return false;
            };
            let predicate = stripped.get(..close).unwrap_or("");
            let Some((key, value)) = predicate.split_once('=') else {
                return false;
            };
            if !is_identifier(key.trim()) || value.trim().is_empty() {
                return false;
            }
            rest = stripped.get(close.saturating_add(1)..).unwrap_or("");
        }
        if !rest.is_empty() {
            return false;
        }
    }
    true
}

fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if !bytes.len().is_multiple_of(4) {
        return None;
    }
    let chunks = bytes.len() / 4;
    let mut out = Vec::with_capacity(chunks * 3);
    for (chunk_index, chunk) in bytes.chunks(4).enumerate() {
        if chunk.len() != 4 {
            return None;
        }
        let padding = match chunk.iter().position(|byte| *byte == b'=') {
            Some(position) => {
                if chunk.get(position..)?.iter().any(|byte| *byte != b'=') {
                    return None;
                }
                4usize.saturating_sub(position)
            }
            None => 0,
        };
        if padding > 2 || (padding > 0 && chunk_index.saturating_add(1) != chunks) {
            return None;
        }
        let mut values = [0u8; 4];
        for (index, byte) in chunk.iter().enumerate() {
            let value = match byte {
                b'A'..=b'Z' => byte.saturating_sub(b'A'),
                b'a'..=b'z' => byte.saturating_sub(b'a').saturating_add(26),
                b'0'..=b'9' => byte.saturating_sub(b'0').saturating_add(52),
                b'+' => 62,
                b'/' => 63,
                b'=' => 0,
                _ => return None,
            };
            if let Some(slot) = values.get_mut(index) {
                *slot = value;
            }
        }
        let (Some(first), Some(second), Some(third), Some(fourth)) = (
            values.first().copied(),
            values.get(1).copied(),
            values.get(2).copied(),
            values.get(3).copied(),
        ) else {
            return None;
        };
        out.push((first << 2) | (second >> 4));
        if padding < 2 {
            out.push((second << 4) | (third >> 2));
        }
        if padding == 0 {
            out.push((third << 6) | fourth);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::{
        BaseType, Interval, TypeDef, TypeError, canonical_decimal, parse_decimal, parse_integer,
        parse_intervals,
    };
    use crate::schema::pattern::Pattern;
    use crate::span::Span;

    fn span() -> Span {
        Span::new(0, 1, 1, 1)
    }

    fn string_type() -> TypeDef {
        TypeDef::builtin(BaseType::String, span())
    }

    #[test]
    fn integer_bounds_and_ranges_are_exact() {
        let mut value = TypeDef::builtin(BaseType::Uint8, span());
        assert!(value.parse("255", &[]).is_ok());
        assert!(value.parse("256", &[]).is_err());
        value.ranges = vec![Interval::new(10, 20), Interval::new(30, 40)];
        assert!(value.parse("15", &[]).is_ok());
        assert!(value.parse("25", &[]).is_err());
        assert!(matches!(
            value.parse("25", &[]),
            Err(TypeError::Range { .. })
        ));
    }

    #[test]
    fn decimals_scale_by_fraction_digits() {
        assert_eq!(parse_decimal("0.1", 2), Some(10));
        assert_eq!(parse_decimal("-1.25", 2), Some(-125));
        assert_eq!(parse_decimal("1.234", 2), None);
        assert_eq!(parse_decimal("01.0", 2), None);
        assert_eq!(canonical_decimal(10, 2), "0.1");
        assert_eq!(canonical_decimal(-125, 2), "-1.25");
        assert_eq!(canonical_decimal(100, 2), "1");
    }

    #[test]
    fn lengths_are_counted_in_characters() {
        let mut value = string_type();
        value.lengths = vec![Interval::new(2, 3)];
        assert!(value.parse("ab", &[]).is_ok());
        assert!(value.parse("abc", &[]).is_ok());
        assert!(value.parse("abcd", &[]).is_err());
        assert!(value.parse("\u{00e9}\u{00e9}", &[]).is_ok());
    }

    #[test]
    fn patterns_are_conjunctive_and_anchored() {
        let mut value = string_type();
        value.patterns = vec![
            Pattern::compile("[a-z]+", false),
            Pattern::compile("ab.*", false),
        ];
        assert!(value.parse("abc", &[]).is_ok());
        assert!(value.parse("zabc", &[]).is_err());
        assert!(matches!(
            value.parse("zabc", &[]),
            Err(TypeError::Pattern { .. })
        ));
    }

    #[test]
    fn enums_and_bits_are_declared_sets() {
        let mut value = TypeDef::builtin(BaseType::Enumeration, span());
        value.enums = vec![
            super::EnumItem {
                name: "red".to_string(),
                value: 0,
                span: span(),
            },
            super::EnumItem {
                name: "blue".to_string(),
                value: 1,
                span: span(),
            },
        ];
        assert!(value.parse("red", &[]).is_ok());
        assert!(value.parse("green", &[]).is_err());

        let mut bits = TypeDef::builtin(BaseType::Bits, span());
        bits.bits = vec![
            super::BitItem {
                name: "a".to_string(),
                position: 0,
                span: span(),
            },
            super::BitItem {
                name: "b".to_string(),
                position: 1,
                span: span(),
            },
        ];
        assert_eq!(
            bits.parse("b a", &[]),
            Ok(super::Value::Bits(vec!["a".to_string(), "b".to_string()]))
        );
        assert!(bits.parse("a a", &[]).is_err());
    }

    #[test]
    fn binary_length_counts_octets() {
        let mut value = TypeDef::builtin(BaseType::Binary, span());
        value.lengths = vec![Interval::new(2, 2)];
        assert!(value.parse("AAE=", &[]).is_ok());
        assert!(value.parse("AAEC", &[]).is_err());
        assert!(value.parse("not base64", &[]).is_err());
    }

    #[test]
    fn base64_padding_is_only_at_the_end() {
        let value = TypeDef::builtin(BaseType::Binary, span());
        assert!(value.parse("AA==", &[]).is_ok());
        assert!(value.parse("AA=A", &[]).is_err());
        assert!(value.parse("AAA=AA==", &[]).is_err());
        assert!(value.parse("A===", &[]).is_err());
        assert!(value.parse("=AAA", &[]).is_err());
    }

    #[test]
    fn intervals_must_be_subsets_and_ordered() {
        let base = [Interval::new(0, 100)];
        assert_eq!(
            parse_intervals("10..20 | 30..40", &base, None),
            Ok(vec![Interval::new(10, 20), Interval::new(30, 40)])
        );
        assert!(parse_intervals("20..10", &base, None).is_err());
        assert!(parse_intervals("0..50 | 40..60", &base, None).is_err());
        assert!(parse_intervals("0..101", &base, None).is_err());
        assert!(parse_intervals("min..max", &base, None).is_ok());
    }

    #[test]
    fn a_union_keeps_the_matching_member() {
        let int = TypeDef::builtin(BaseType::Int32, span());
        let string = TypeDef::builtin(BaseType::String, span());
        let mut union = TypeDef::builtin(BaseType::Union, span());
        union.members = vec![0, 1];
        let types = vec![int, string];
        assert_eq!(
            union.parse("42", &types),
            Ok(super::Value::Union {
                member: 0,
                value: Box::new(super::Value::Number(42))
            })
        );
        assert!(matches!(
            union.parse("abc", &types),
            Ok(super::Value::Union { member: 1, .. })
        ));
    }

    #[test]
    fn noncanonical_integers_are_refused() {
        assert_eq!(parse_integer("0"), Some(0));
        assert_eq!(parse_integer("-10"), Some(-10));
        assert_eq!(parse_integer("+10"), None);
        assert_eq!(parse_integer("010"), None);
        assert_eq!(parse_integer("-0"), None);
        assert_eq!(parse_integer("1.0"), None);
    }
}
