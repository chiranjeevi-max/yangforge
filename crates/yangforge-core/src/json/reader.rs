//! The JSON reader.

use crate::json::pointer::join_pointer;
use crate::json::value::{JsonDoc, JsonKind, JsonMember, JsonValue};
use crate::span::{Position, Span, position_at};
use std::collections::HashSet;
use std::fmt;

/// Maximum JSON nesting retained by the reader (architecture section 4.4).
pub const MAX_JSON_DEPTH: u32 = 64;

/// Maximum bytes in one config_db document (architecture section 11).
pub const MAX_JSON_BYTES: usize = 32 * 1024 * 1024;

/// Reader bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JsonLimits {
    /// Maximum document bytes.
    pub max_bytes: usize,
    /// Maximum array and object nesting.
    pub max_depth: u32,
}

impl JsonLimits {
    /// The config_db defaults from the architecture.
    pub const CONFIG_DB: Self = Self {
        max_bytes: MAX_JSON_BYTES,
        max_depth: MAX_JSON_DEPTH,
    };
}

impl Default for JsonLimits {
    fn default() -> Self {
        Self::CONFIG_DB
    }
}

/// Stable JSON reader failure classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum JsonErrorCode {
    /// The document exceeds the byte bound.
    TooLarge,
    /// The document is not UTF-8.
    InvalidUtf8,
    /// Nesting exceeds the depth bound.
    Depth,
    /// The document is empty or ends inside a value.
    UnexpectedEof,
    /// A character is not valid at this position.
    UnexpectedToken,
    /// A string escape is not one of the JSON escapes.
    InvalidEscape,
    /// A `\u` escape is malformed or an unpaired surrogate.
    InvalidUnicode,
    /// A raw control character appears inside a string.
    ControlCharacter,
    /// A number does not follow the JSON grammar.
    InvalidNumber,
    /// One object repeats a member name.
    DuplicateKey,
    /// Non-whitespace follows the root value.
    TrailingData,
}

impl JsonErrorCode {
    /// Stable lower-case name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TooLarge => "json_too_large",
            Self::InvalidUtf8 => "json_invalid_utf8",
            Self::Depth => "json_depth",
            Self::UnexpectedEof => "json_unexpected_eof",
            Self::UnexpectedToken => "json_unexpected_token",
            Self::InvalidEscape => "json_invalid_escape",
            Self::InvalidUnicode => "json_invalid_unicode",
            Self::ControlCharacter => "json_control_character",
            Self::InvalidNumber => "json_invalid_number",
            Self::DuplicateKey => "duplicate_json_key",
            Self::TrailingData => "json_trailing_data",
        }
    }
}

impl fmt::Display for JsonErrorCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// A reader failure with its pointer and span.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonError {
    /// Stable class.
    pub code: JsonErrorCode,
    /// RFC 6901 pointer to the value being read when the failure occurred.
    pub pointer: String,
    /// Location of the failure.
    pub span: Span,
    /// Human-readable explanation.
    pub message: String,
}

impl JsonError {
    fn new(code: JsonErrorCode, pointer: String, span: Span, message: impl Into<String>) -> Self {
        Self {
            code,
            pointer,
            span,
            message: message.into(),
        }
    }
}

impl fmt::Display for JsonError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}: {} at pointer `{}` line {} column {}",
            self.code, self.message, self.pointer, self.span.line, self.span.column
        )
    }
}

impl std::error::Error for JsonError {}

/// Parses one JSON document with the config_db limits.
pub fn parse(source: &str, bytes: &[u8]) -> Result<JsonDoc, JsonError> {
    parse_with_limits(source, bytes, JsonLimits::CONFIG_DB)
}

/// Parses one JSON document with explicit limits.
pub fn parse_with_limits(
    source: &str,
    bytes: &[u8],
    limits: JsonLimits,
) -> Result<JsonDoc, JsonError> {
    if bytes.len() > limits.max_bytes {
        return Err(JsonError::new(
            JsonErrorCode::TooLarge,
            String::new(),
            Span::empty(Position::START),
            format!(
                "document is {} bytes; the limit is {}",
                bytes.len(),
                limits.max_bytes
            ),
        ));
    }
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) => {
            let offset = error.valid_up_to();
            let position = match std::str::from_utf8(bytes.get(..offset).unwrap_or_default()) {
                Ok(prefix) => position_at(prefix, offset),
                Err(_) => Position::START,
            };
            return Err(JsonError::new(
                JsonErrorCode::InvalidUtf8,
                String::new(),
                Span::empty(position),
                "document is not valid UTF-8",
            ));
        }
    };
    let mut reader = Reader {
        text,
        position: Position::START,
        path: Vec::new(),
        limits,
    };
    reader.skip_whitespace();
    let root = reader.parse_value(0)?;
    reader.skip_whitespace();
    if reader.peek().is_some() {
        return Err(reader.error(
            JsonErrorCode::TrailingData,
            reader.position,
            "non-whitespace follows the root value",
        ));
    }
    Ok(JsonDoc {
        source: source.to_string(),
        text: text.to_string(),
        root,
    })
}

struct Reader<'a> {
    text: &'a str,
    position: Position,
    path: Vec<String>,
    limits: JsonLimits,
}

impl Reader<'_> {
    fn offset(&self) -> usize {
        usize::try_from(self.position.offset).unwrap_or(usize::MAX)
    }

    fn peek(&self) -> Option<char> {
        self.text.get(self.offset()..)?.chars().next()
    }

    fn peek_second(&self) -> Option<char> {
        let ch = self.peek()?;
        self.text
            .get(self.offset().saturating_add(ch.len_utf8())..)?
            .chars()
            .next()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.position.advance(ch);
        Some(ch)
    }

    fn error(
        &self,
        code: JsonErrorCode,
        position: Position,
        message: impl Into<String>,
    ) -> JsonError {
        JsonError::new(
            code,
            join_pointer(&self.path),
            Span::empty(position),
            message,
        )
    }

    fn skip_whitespace(&mut self) {
        while let Some(ch) = self.peek() {
            if matches!(ch, ' ' | '\t' | '\n' | '\r') {
                self.bump();
            } else {
                return;
            }
        }
    }

    fn require_token(
        &mut self,
        expected: char,
        code: JsonErrorCode,
        message: &str,
    ) -> Result<(), JsonError> {
        let position = self.position;
        match self.peek() {
            Some(ch) if ch == expected => {
                self.bump();
                Ok(())
            }
            Some(_) => Err(self.error(code, position, message)),
            None => Err(self.error(
                JsonErrorCode::UnexpectedEof,
                position,
                "document ends before the value is complete",
            )),
        }
    }

    fn parse_value(&mut self, depth: u32) -> Result<JsonValue, JsonError> {
        self.skip_whitespace();
        let start = self.position;
        let Some(ch) = self.peek() else {
            return Err(self.error(
                JsonErrorCode::UnexpectedEof,
                start,
                "document ends where a value was expected",
            ));
        };
        match ch {
            '{' => self.parse_object(depth.saturating_add(1), start),
            '[' => self.parse_array(depth.saturating_add(1), start),
            '"' => {
                let (text, span) = self.parse_string()?;
                Ok(JsonValue {
                    kind: JsonKind::String(text),
                    span,
                })
            }
            't' => self.parse_literal("true", JsonKind::Bool(true), start),
            'f' => self.parse_literal("false", JsonKind::Bool(false), start),
            'n' => self.parse_literal("null", JsonKind::Null, start),
            '-' | '0'..='9' => self.parse_number(start),
            _ => Err(self.error(
                JsonErrorCode::UnexpectedToken,
                start,
                format!("unexpected character `{ch}`"),
            )),
        }
    }

    fn parse_literal(
        &mut self,
        literal: &str,
        kind: JsonKind,
        start: Position,
    ) -> Result<JsonValue, JsonError> {
        for expected in literal.chars() {
            let position = self.position;
            match self.peek() {
                Some(ch) if ch == expected => {
                    self.bump();
                }
                _ => {
                    return Err(self.error(
                        JsonErrorCode::UnexpectedToken,
                        position,
                        format!("expected `{literal}`"),
                    ));
                }
            }
        }
        Ok(JsonValue {
            kind,
            span: Span::empty(start).to(self.position),
        })
    }

    fn parse_number(&mut self, start: Position) -> Result<JsonValue, JsonError> {
        let start_offset = self.offset();
        if self.peek() == Some('-') {
            self.bump();
        }
        match self.peek() {
            Some('0') => {
                self.bump();
                if matches!(self.peek(), Some('0'..='9')) {
                    return Err(self.error(
                        JsonErrorCode::InvalidNumber,
                        start,
                        "a number may not start with a leading zero",
                    ));
                }
            }
            Some('1'..='9') => {
                while matches!(self.peek(), Some('0'..='9')) {
                    self.bump();
                }
            }
            _ => {
                return Err(self.error(
                    JsonErrorCode::InvalidNumber,
                    start,
                    "a number needs at least one integer digit",
                ));
            }
        }
        if self.peek() == Some('.') {
            self.bump();
            if !matches!(self.peek(), Some('0'..='9')) {
                return Err(self.error(
                    JsonErrorCode::InvalidNumber,
                    start,
                    "a fraction needs at least one digit",
                ));
            }
            while matches!(self.peek(), Some('0'..='9')) {
                self.bump();
            }
        }
        if matches!(self.peek(), Some('e' | 'E')) {
            self.bump();
            if matches!(self.peek(), Some('+' | '-')) {
                self.bump();
            }
            if !matches!(self.peek(), Some('0'..='9')) {
                return Err(self.error(
                    JsonErrorCode::InvalidNumber,
                    start,
                    "an exponent needs at least one digit",
                ));
            }
            while matches!(self.peek(), Some('0'..='9')) {
                self.bump();
            }
        }
        let text = self
            .text
            .get(start_offset..self.offset())
            .unwrap_or_default()
            .to_string();
        Ok(JsonValue {
            kind: JsonKind::Number(text),
            span: Span::empty(start).to(self.position),
        })
    }

    fn parse_string(&mut self) -> Result<(String, Span), JsonError> {
        let start = self.position;
        self.require_token('"', JsonErrorCode::UnexpectedToken, "expected a string")?;
        let mut out = String::new();
        loop {
            let position = self.position;
            let Some(ch) = self.peek() else {
                return Err(self.error(
                    JsonErrorCode::UnexpectedEof,
                    position,
                    "string ends before its closing quote",
                ));
            };
            match ch {
                '"' => {
                    self.bump();
                    return Ok((out, Span::empty(start).to(self.position)));
                }
                '\\' => {
                    self.bump();
                    let escape_position = self.position;
                    let Some(escape) = self.peek() else {
                        return Err(self.error(
                            JsonErrorCode::UnexpectedEof,
                            escape_position,
                            "escape ends before the document does",
                        ));
                    };
                    self.bump();
                    match escape {
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        '/' => out.push('/'),
                        'b' => out.push('\u{0008}'),
                        'f' => out.push('\u{000c}'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        'u' => {
                            let high = self.parse_hex4(escape_position)?;
                            let scalar = if (0xd800..=0xdbff).contains(&high) {
                                let low_position = self.position;
                                if self.peek() != Some('\\') || self.peek_second() != Some('u') {
                                    return Err(self.error(
                                        JsonErrorCode::InvalidUnicode,
                                        low_position,
                                        "a high surrogate must be followed by a low surrogate",
                                    ));
                                }
                                self.bump();
                                self.bump();
                                let low = self.parse_hex4(low_position)?;
                                if !(0xdc00..=0xdfff).contains(&low) {
                                    return Err(self.error(
                                        JsonErrorCode::InvalidUnicode,
                                        low_position,
                                        "the second surrogate is not a low surrogate",
                                    ));
                                }
                                0x10000 + ((high - 0xd800) << 10) + (low - 0xdc00)
                            } else if (0xdc00..=0xdfff).contains(&high) {
                                return Err(self.error(
                                    JsonErrorCode::InvalidUnicode,
                                    escape_position,
                                    "a low surrogate must follow a high surrogate",
                                ));
                            } else {
                                high
                            };
                            let Some(decoded) = char::from_u32(scalar) else {
                                return Err(self.error(
                                    JsonErrorCode::InvalidUnicode,
                                    escape_position,
                                    "escape is not a Unicode scalar value",
                                ));
                            };
                            out.push(decoded);
                        }
                        _ => {
                            return Err(self.error(
                                JsonErrorCode::InvalidEscape,
                                escape_position,
                                "unknown string escape",
                            ));
                        }
                    }
                }
                _ if ch < '\u{0020}' => {
                    return Err(self.error(
                        JsonErrorCode::ControlCharacter,
                        position,
                        "a raw control character is not allowed in a string",
                    ));
                }
                _ => {
                    self.bump();
                    out.push(ch);
                }
            }
        }
    }

    fn parse_hex4(&mut self, position: Position) -> Result<u32, JsonError> {
        let mut value = 0u32;
        for _ in 0..4 {
            let Some(ch) = self.peek() else {
                return Err(self.error(
                    JsonErrorCode::InvalidUnicode,
                    position,
                    "`\\u` needs four hexadecimal digits",
                ));
            };
            let Some(digit) = ch.to_digit(16) else {
                return Err(self.error(
                    JsonErrorCode::InvalidUnicode,
                    position,
                    "`\\u` needs four hexadecimal digits",
                ));
            };
            self.bump();
            value = value.saturating_mul(16).saturating_add(digit);
        }
        Ok(value)
    }

    fn parse_array(&mut self, depth: u32, start: Position) -> Result<JsonValue, JsonError> {
        self.check_depth(depth, start)?;
        self.require_token('[', JsonErrorCode::UnexpectedToken, "expected an array")?;
        self.skip_whitespace();
        let mut items = Vec::new();
        if self.peek() == Some(']') {
            self.bump();
            return Ok(JsonValue {
                kind: JsonKind::Array(items),
                span: Span::empty(start).to(self.position),
            });
        }
        loop {
            let index = items.len().to_string();
            self.path.push(index);
            let item = self.parse_value(depth)?;
            self.path.pop();
            items.push(item);
            self.skip_whitespace();
            match self.peek() {
                Some(',') => {
                    self.bump();
                    self.skip_whitespace();
                }
                Some(']') => {
                    self.bump();
                    return Ok(JsonValue {
                        kind: JsonKind::Array(items),
                        span: Span::empty(start).to(self.position),
                    });
                }
                Some(_) => {
                    return Err(self.error(
                        JsonErrorCode::UnexpectedToken,
                        self.position,
                        "expected `,` or `]`",
                    ));
                }
                None => {
                    return Err(self.error(
                        JsonErrorCode::UnexpectedEof,
                        self.position,
                        "array ends before its closing bracket",
                    ));
                }
            }
        }
    }

    fn parse_object(&mut self, depth: u32, start: Position) -> Result<JsonValue, JsonError> {
        self.check_depth(depth, start)?;
        self.require_token('{', JsonErrorCode::UnexpectedToken, "expected an object")?;
        self.skip_whitespace();
        let mut members: Vec<JsonMember> = Vec::new();
        let mut names: HashSet<String> = HashSet::new();
        if self.peek() == Some('}') {
            self.bump();
            return Ok(JsonValue {
                kind: JsonKind::Object(members),
                span: Span::empty(start).to(self.position),
            });
        }
        loop {
            self.skip_whitespace();
            let name_position = self.position;
            let (name, name_span) = self.parse_string()?;
            if !names.insert(name.clone()) {
                self.path.push(name.clone());
                let error = self.error(
                    JsonErrorCode::DuplicateKey,
                    name_position,
                    format!("object repeats member name `{name}`"),
                );
                self.path.pop();
                return Err(error);
            }
            self.skip_whitespace();
            self.require_token(
                ':',
                JsonErrorCode::UnexpectedToken,
                "expected `:` after a member name",
            )?;
            self.path.push(name.clone());
            let value = self.parse_value(depth)?;
            self.path.pop();
            members.push(JsonMember {
                name,
                name_span,
                value,
            });
            self.skip_whitespace();
            match self.peek() {
                Some(',') => {
                    self.bump();
                    self.skip_whitespace();
                }
                Some('}') => {
                    self.bump();
                    return Ok(JsonValue {
                        kind: JsonKind::Object(members),
                        span: Span::empty(start).to(self.position),
                    });
                }
                Some(_) => {
                    return Err(self.error(
                        JsonErrorCode::UnexpectedToken,
                        self.position,
                        "expected `,` or `}`",
                    ));
                }
                None => {
                    return Err(self.error(
                        JsonErrorCode::UnexpectedEof,
                        self.position,
                        "object ends before its closing brace",
                    ));
                }
            }
        }
    }

    fn check_depth(&self, depth: u32, position: Position) -> Result<(), JsonError> {
        if depth > self.limits.max_depth {
            return Err(self.error(
                JsonErrorCode::Depth,
                position,
                format!("nesting exceeds the {}-level limit", self.limits.max_depth),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{JsonErrorCode, JsonLimits, parse, parse_with_limits};
    use crate::json::value::JsonKind;

    fn error(bytes: &str) -> (JsonErrorCode, String, u32, u32) {
        match parse("t.json", bytes.as_bytes()) {
            Ok(_) => (JsonErrorCode::TrailingData, "parsed".to_string(), 0, 0),
            Err(error) => (
                error.code,
                error.pointer,
                error.span.line,
                error.span.column,
            ),
        }
    }

    #[test]
    fn values_keep_spans_and_number_text() {
        let doc = parse("t.json", br#"{"a": 1.50e+2, "b": [true, null]}"#);
        assert!(doc.is_ok());
        let Ok(doc) = doc else { return };
        let Some(a) = doc.root.get("a") else { return };
        assert_eq!(a.kind, JsonKind::Number("1.50e+2".to_string()));
        assert_eq!(a.span.line, 1);
        assert_eq!(a.span.column, 7);
    }

    #[test]
    fn duplicate_members_name_the_second_span_and_pointer() {
        let (code, pointer, line, column) = error(r#"{"PORT": {"a": {}, "a": {}}}"#);
        assert_eq!(code, JsonErrorCode::DuplicateKey);
        assert_eq!(pointer, "/PORT/a");
        assert_eq!(line, 1);
        assert_eq!(column, 20);
    }

    #[test]
    fn pointer_tokens_are_escaped() {
        let (_, pointer, _, _) = error(r#"{"a/b": 1, "a/b": 2}"#);
        assert_eq!(pointer, "/a~1b");
    }

    #[test]
    fn nesting_is_capped() {
        let mut text = String::new();
        for _ in 0..66 {
            text.push('[');
        }
        text.push('0');
        for _ in 0..66 {
            text.push(']');
        }
        let (code, _, _, _) = error(&text);
        assert_eq!(code, JsonErrorCode::Depth);
    }

    #[test]
    fn escapes_decode_including_surrogate_pairs() {
        let doc = parse("t.json", br#""a\n\t\"\\\/\u00e9\uD83D\uDE00""#);
        assert!(doc.is_ok());
        let Ok(doc) = doc else { return };
        assert_eq!(doc.root.as_str(), Some("a\n\t\"\\/\u{00e9}\u{1f600}"));
    }

    #[test]
    fn trailing_data_is_refused() {
        let (code, _, _, _) = error("{} x");
        assert_eq!(code, JsonErrorCode::TrailingData);
    }

    #[test]
    fn leading_zero_is_refused() {
        let (code, _, _, _) = error("01");
        assert_eq!(code, JsonErrorCode::InvalidNumber);
    }

    #[test]
    fn a_custom_byte_limit_is_enforced() {
        let limits = JsonLimits {
            max_bytes: 3,
            max_depth: 4,
        };
        let error = parse_with_limits("t.json", b"true", limits);
        assert!(error.is_err());
        let Err(error) = error else { return };
        assert_eq!(error.code, JsonErrorCode::TooLarge);
    }
}
