//! Lexical tokens.
//!
//! The lexer emits braces, semicolons, a standalone plus, unquoted words, and
//! decoded quoted strings, each with a byte span. Numbers, `true`, `false`, and
//! prefixed names are words; the parser gives them meaning by position.

use crate::span::Span;
use std::borrow::Cow;

/// Which quote introduced a string literal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QuoteStyle {
    /// `'...'`; backslashes and whitespace are literal.
    Single,
    /// `"..."`; four escapes and RFC 7950 indentation stripping apply.
    Double,
}

/// A decoded quoted string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quoted<'a> {
    /// Quote style used in the source.
    pub style: QuoteStyle,
    /// Decoded value.
    pub value: Cow<'a, str>,
}

/// The kind of one token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenKind<'a> {
    /// `{`
    LBrace,
    /// `}`
    RBrace,
    /// `;`
    Semicolon,
    /// A plus that stands alone or follows a quoted string.
    Plus,
    /// An unquoted word, borrowed from the source.
    Word(&'a str),
    /// A quoted string with its decoded value.
    Quoted(Quoted<'a>),
    /// End of input.
    Eof,
}

impl TokenKind<'_> {
    /// Human-readable name used in parser diagnostics.
    pub const fn describe(&self) -> &'static str {
        match self {
            Self::LBrace => "`{`",
            Self::RBrace => "`}`",
            Self::Semicolon => "`;`",
            Self::Plus => "`+`",
            Self::Word(_) => "a word",
            Self::Quoted(_) => "a quoted string",
            Self::Eof => "end of file",
        }
    }
}

/// One token and its span.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token<'a> {
    /// Token kind and payload.
    pub kind: TokenKind<'a>,
    /// Byte span of the token in the source.
    pub span: Span,
}

impl<'a> Token<'a> {
    /// Builds a token.
    pub const fn new(kind: TokenKind<'a>, span: Span) -> Self {
        Self { kind, span }
    }

    /// Whether this is the end-of-input token.
    pub const fn is_eof(&self) -> bool {
        matches!(self.kind, TokenKind::Eof)
    }

    /// The unquoted word, when this is a word token.
    pub const fn word(&self) -> Option<&'a str> {
        match self.kind {
            TokenKind::Word(text) => Some(text),
            _ => None,
        }
    }

    /// The decoded string, when this is a quoted token.
    pub fn quoted(&self) -> Option<&Quoted<'a>> {
        match &self.kind {
            TokenKind::Quoted(quoted) => Some(quoted),
            _ => None,
        }
    }

    /// Human-readable description for a diagnostic.
    pub const fn describe(&self) -> &'static str {
        self.kind.describe()
    }
}

#[cfg(test)]
mod tests {
    use super::{QuoteStyle, Quoted, Token, TokenKind};
    use crate::span::Span;
    use std::borrow::Cow;

    #[test]
    fn word_accessor_returns_the_source_slice() {
        let token = Token::new(TokenKind::Word("leaf"), Span::new(0, 4, 1, 1));
        assert_eq!(token.word(), Some("leaf"));
        assert!(token.quoted().is_none());
    }

    #[test]
    fn quoted_accessor_returns_the_decoded_value() {
        let quoted = Quoted {
            style: QuoteStyle::Double,
            value: Cow::Borrowed("text"),
        };
        let token = Token::new(TokenKind::Quoted(quoted), Span::new(0, 6, 1, 1));
        assert_eq!(
            token.quoted().map(|value| value.value.as_ref()),
            Some("text")
        );
        assert!(token.word().is_none());
    }

    #[test]
    fn descriptions_are_stable() {
        assert_eq!(TokenKind::LBrace.describe(), "`{`");
        assert_eq!(TokenKind::Eof.describe(), "end of file");
        assert_eq!(TokenKind::Word("x").describe(), "a word");
    }
}
