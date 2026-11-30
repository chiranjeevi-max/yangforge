//! YANG 1.1 lexer.
//!
//! The lexer follows the lexical table in `ARCHITECTURE.md` section 3.1:
//! line and block comments (no nesting), single- and double-quoted strings,
//! quoted `+` concatenation as separate tokens, unquoted words, and the three
//! punctuation characters. Every token carries a byte span and the 1-based
//! line and column of its first byte. A tab advances the column to the next
//! multiple of eight.

use crate::error::{DiagCode, Diagnostic};
use crate::limits::{MAX_ARGUMENT_BYTES, MAX_MODULE_BYTES};
use crate::span::{Position, Span, position_at};
use crate::syntax::string::{normalize_double, normalize_single, validate_double_escapes};
use crate::syntax::token::{QuoteStyle, Quoted, Token, TokenKind};
use std::borrow::Cow;

/// A lexical failure with its exact location.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LexError {
    /// Stable diagnostic class.
    pub code: DiagCode,
    /// Location of the failure.
    pub span: Span,
    /// Human-readable explanation.
    pub message: String,
}

impl LexError {
    fn new(code: DiagCode, span: Span, message: impl Into<String>) -> Self {
        Self {
            code,
            span,
            message: message.into(),
        }
    }

    /// Converts the failure into a diagnostic bound to `source`.
    pub fn into_diagnostic(self, source: &str) -> Diagnostic {
        Diagnostic::error(self.code, source, self.span, self.message)
    }
}

/// A streaming lexer over one module's UTF-8 text.
#[derive(Debug, Clone)]
pub struct Lexer<'a> {
    source: &'a str,
    position: Position,
    previous_quoted: bool,
}

impl<'a> Lexer<'a> {
    /// Creates a lexer at the first byte of `source`.
    pub const fn new(source: &'a str) -> Self {
        Self {
            source,
            position: Position::START,
            previous_quoted: false,
        }
    }

    /// The source text.
    pub const fn source(&self) -> &'a str {
        self.source
    }

    /// The position of the next byte to read.
    pub const fn position(&self) -> Position {
        self.position
    }

    /// Reads the next token, or reports the first lexical failure.
    pub fn next_token(&mut self) -> Result<Token<'a>, LexError> {
        self.check_prefix()?;
        self.skip_trivia()?;
        let start = self.position;
        let Some(ch) = self.peek() else {
            self.previous_quoted = false;
            return Ok(Token::new(TokenKind::Eof, Span::empty(start)));
        };
        let token = match ch {
            '{' => {
                self.bump();
                Token::new(TokenKind::LBrace, Span::empty(start).to(self.position))
            }
            '}' => {
                self.bump();
                Token::new(TokenKind::RBrace, Span::empty(start).to(self.position))
            }
            ';' => {
                self.bump();
                Token::new(TokenKind::Semicolon, Span::empty(start).to(self.position))
            }
            '"' | '\'' => {
                let quoted = self.scan_quoted(ch)?;
                Token::new(
                    TokenKind::Quoted(quoted),
                    Span::empty(start).to(self.position),
                )
            }
            '+' => {
                if self.previous_quoted || self.plus_stands_alone() {
                    self.bump();
                    Token::new(TokenKind::Plus, Span::empty(start).to(self.position))
                } else {
                    let word = self.scan_word()?;
                    Token::new(TokenKind::Word(word), Span::empty(start).to(self.position))
                }
            }
            '*' if self.peek_second() == Some('/') => {
                let mut end = self.position;
                end.advance('*');
                end.advance('/');
                return Err(LexError::new(
                    DiagCode::UnexpectedCloseComment,
                    Span::empty(start).to(end),
                    "`*/` outside a block comment",
                ));
            }
            _ => {
                let word = self.scan_word()?;
                Token::new(TokenKind::Word(word), Span::empty(start).to(self.position))
            }
        };
        self.previous_quoted = matches!(token.kind, TokenKind::Quoted(_));
        Ok(token)
    }

    fn check_prefix(&self) -> Result<(), LexError> {
        if self.position.offset != 0 {
            return Ok(());
        }
        if self.source.len() > MAX_MODULE_BYTES {
            return Err(LexError::new(
                DiagCode::InputTooLarge,
                Span::empty(Position::START),
                format!(
                    "module is {} bytes; the limit is {MAX_MODULE_BYTES}",
                    self.source.len()
                ),
            ));
        }
        if self.peek() == Some('\u{feff}') {
            return Err(LexError::new(
                DiagCode::Bom,
                Span::empty(Position::START),
                "a module must not start with a UTF-8 byte-order mark",
            ));
        }
        Ok(())
    }

    fn skip_trivia(&mut self) -> Result<(), LexError> {
        loop {
            let Some(ch) = self.peek() else {
                return Ok(());
            };
            match ch {
                ' ' | '\t' | '\n' => {
                    self.bump();
                }
                '\r' => {
                    if self.peek_second() == Some('\n') {
                        self.position.offset = self.position.offset.saturating_add(1);
                    } else {
                        return Err(self.invalid_character(
                            ch,
                            "a carriage return must be followed by a line feed",
                        ));
                    }
                }
                '/' if self.peek_second() == Some('/') => self.skip_line_comment()?,
                '/' if self.peek_second() == Some('*') => self.skip_block_comment()?,
                _ => return Ok(()),
            }
        }
    }

    fn skip_line_comment(&mut self) -> Result<(), LexError> {
        self.bump();
        self.bump();
        loop {
            let Some(ch) = self.peek() else {
                return Ok(());
            };
            match ch {
                '\n' => return Ok(()),
                '\r' => {
                    if self.peek_second() == Some('\n') {
                        return Ok(());
                    }
                    return Err(self.invalid_character(
                        ch,
                        "a carriage return must be followed by a line feed",
                    ));
                }
                _ if is_forbidden_control(ch) => {
                    return Err(self.invalid_character(ch, "control character in comment"));
                }
                _ => {
                    self.bump();
                }
            }
        }
    }

    fn skip_block_comment(&mut self) -> Result<(), LexError> {
        let start = self.position;
        self.bump();
        self.bump();
        loop {
            let Some(ch) = self.peek() else {
                return Err(LexError::new(
                    DiagCode::UnterminatedComment,
                    Span::empty(self.position),
                    format!(
                        "unterminated block comment opened at line {} column {}",
                        start.line, start.column
                    ),
                ));
            };
            if ch == '*' && self.peek_second() == Some('/') {
                self.bump();
                self.bump();
                return Ok(());
            }
            match ch {
                '\r' => {
                    if self.peek_second() == Some('\n') {
                        self.position.offset = self.position.offset.saturating_add(1);
                    } else {
                        return Err(self.invalid_character(
                            ch,
                            "a carriage return must be followed by a line feed",
                        ));
                    }
                }
                _ if is_forbidden_control(ch) => {
                    return Err(self.invalid_character(ch, "control character in comment"));
                }
                _ => {
                    self.bump();
                }
            }
        }
    }

    fn scan_word(&mut self) -> Result<&'a str, LexError> {
        let start = self.position;
        let start_offset = self.offset();
        while let Some(ch) = self.peek() {
            // RFC 7950 section 6.1.3: an unquoted string cannot contain a
            // single or double quote. Ending the word here keeps the quoted
            // text a separate token, so the parser rejects the statement
            // instead of accepting a word the grammar forbids.
            if matches!(ch, ' ' | '\t' | '\n' | '\r' | ';' | '{' | '}' | '\'' | '"') {
                break;
            }
            if self.at_delimiter_sequence() {
                break;
            }
            if is_forbidden_control(ch) {
                return Err(self.invalid_character(ch, "control character in an unquoted word"));
            }
            self.bump();
            if self.offset().saturating_sub(start_offset) > MAX_ARGUMENT_BYTES {
                return Err(LexError::new(
                    DiagCode::ArgumentTooLong,
                    Span::empty(start).to(self.position),
                    format!("word exceeds the {MAX_ARGUMENT_BYTES}-byte argument limit"),
                ));
            }
        }
        let end = self.position;
        if end.offset == start.offset {
            return Err(LexError::new(
                DiagCode::InternalInvariant,
                Span::empty(start),
                "word scanner made no progress",
            ));
        }
        let Some(text) = self.source.get(start_offset..self.offset()) else {
            return Err(LexError::new(
                DiagCode::InternalInvariant,
                Span::empty(start).to(end),
                "word span is not on a character boundary",
            ));
        };
        Ok(text)
    }

    fn scan_quoted(&mut self, quote: char) -> Result<Quoted<'a>, LexError> {
        let start = self.position;
        let quote_column = start.column;
        let quote_name = if quote == '"' {
            "double-quoted"
        } else {
            "single-quoted"
        };
        self.bump();
        let content_start = self.offset();
        loop {
            let Some(ch) = self.peek() else {
                return Err(LexError::new(
                    DiagCode::UnterminatedString,
                    Span::empty(self.position),
                    format!(
                        "unterminated {quote_name} string opened at line {} column {}",
                        start.line, start.column
                    ),
                ));
            };
            if ch == quote {
                let content_end = self.offset();
                self.bump();
                let Some(raw) = self.source.get(content_start..content_end) else {
                    return Err(LexError::new(
                        DiagCode::InternalInvariant,
                        Span::empty(start).to(self.position),
                        "string span is not on a character boundary",
                    ));
                };
                if raw.len() > MAX_ARGUMENT_BYTES {
                    return Err(LexError::new(
                        DiagCode::ArgumentTooLong,
                        Span::empty(start).to(self.position),
                        format!("string exceeds the {MAX_ARGUMENT_BYTES}-byte argument limit"),
                    ));
                }
                let (style, value) = if quote == '"' {
                    if let Some(index) = validate_double_escapes(raw) {
                        let offset = content_start.saturating_add(index);
                        let position = position_at(self.source, offset);
                        let span = Span::new(
                            position.offset,
                            position.offset.saturating_add(1),
                            position.line,
                            position.column,
                        );
                        return Err(LexError::new(
                            DiagCode::InvalidEscape,
                            span,
                            "invalid escape; only \\n, \\t, \\\", and \\\\ are allowed",
                        ));
                    }
                    (QuoteStyle::Double, normalize_double(raw, quote_column))
                } else {
                    (QuoteStyle::Single, normalize_single(raw))
                };
                return Ok(Quoted {
                    style,
                    value: Cow::Owned(value),
                });
            }
            if ch == '\r' {
                if self.peek_second() == Some('\n') {
                    self.position.offset = self.position.offset.saturating_add(1);
                    continue;
                }
                return Err(
                    self.invalid_character(ch, "a carriage return must be followed by a line feed")
                );
            }
            if is_forbidden_control(ch) {
                return Err(self.invalid_character(ch, "control character in a string"));
            }
            if quote == '"' && ch == '\\' {
                self.bump();
                let Some(escaped) = self.peek() else {
                    return Err(LexError::new(
                        DiagCode::UnterminatedString,
                        Span::empty(self.position),
                        format!(
                            "unterminated {quote_name} string opened at line {} column {}",
                            start.line, start.column
                        ),
                    ));
                };
                if escaped == '\r' && self.peek_second() == Some('\n') {
                    self.position.offset = self.position.offset.saturating_add(1);
                    continue;
                }
                self.bump();
                continue;
            }
            self.bump();
        }
    }

    fn at_delimiter_sequence(&self) -> bool {
        let Some(rest) = self.source.get(self.offset()..) else {
            return false;
        };
        rest.starts_with("//") || rest.starts_with("/*") || rest.starts_with("*/")
    }

    fn plus_stands_alone(&self) -> bool {
        let Some(rest) = self.source.get(self.offset().saturating_add(1)..) else {
            return true;
        };
        let Some(next) = rest.chars().next() else {
            return true;
        };
        if matches!(next, ' ' | '\t' | '\n' | '\r' | ';' | '{' | '}') {
            return true;
        }
        rest.starts_with("//") || rest.starts_with("/*") || rest.starts_with("*/")
    }

    fn invalid_character(&self, ch: char, message: &str) -> LexError {
        LexError::new(
            DiagCode::InvalidCharacter,
            Span::new(
                self.position.offset,
                self.position
                    .offset
                    .saturating_add(u32::try_from(ch.len_utf8()).unwrap_or(1)),
                self.position.line,
                self.position.column,
            ),
            message,
        )
    }

    fn offset(&self) -> usize {
        usize::try_from(self.position.offset).unwrap_or(usize::MAX)
    }

    fn peek(&self) -> Option<char> {
        self.source.get(self.offset()..)?.chars().next()
    }

    fn peek_second(&self) -> Option<char> {
        let ch = self.peek()?;
        let offset = self.offset().saturating_add(ch.len_utf8());
        self.source.get(offset..)?.chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.position.advance(ch);
        Some(ch)
    }
}

fn is_forbidden_control(ch: char) -> bool {
    matches!(
        ch,
        '\u{0000}'..='\u{0008}' | '\u{000b}' | '\u{000c}' | '\u{000e}'..='\u{001f}'
    )
}

#[cfg(test)]
mod tests {
    use super::{LexError, Lexer};
    use crate::error::DiagCode;
    use crate::syntax::token::{QuoteStyle, TokenKind};

    fn kinds(source: &str) -> Vec<TokenKind<'_>> {
        let mut lexer = Lexer::new(source);
        let mut out = Vec::new();
        while let Ok(token) = lexer.next_token() {
            let done = token.is_eof();
            out.push(token.kind);
            if done {
                break;
            }
        }
        out
    }

    fn first_error(source: &str) -> Option<LexError> {
        let mut lexer = Lexer::new(source);
        loop {
            match lexer.next_token() {
                Ok(token) => {
                    if token.is_eof() {
                        return None;
                    }
                }
                Err(error) => return Some(error),
            }
        }
    }

    #[test]
    fn punctuation_and_words_lex_in_order() {
        let tokens = kinds("container c { leaf x; }");
        assert_eq!(tokens.len(), 8);
        assert_eq!(tokens[0], TokenKind::Word("container"));
        assert_eq!(tokens[1], TokenKind::Word("c"));
        assert_eq!(tokens[2], TokenKind::LBrace);
        assert_eq!(tokens[3], TokenKind::Word("leaf"));
        assert_eq!(tokens[4], TokenKind::Word("x"));
        assert_eq!(tokens[5], TokenKind::Semicolon);
        assert_eq!(tokens[6], TokenKind::RBrace);
        assert_eq!(tokens[7], TokenKind::Eof);
    }

    #[test]
    fn comments_are_trivia_and_do_not_nest() {
        let tokens = kinds("a /* outer /* inner */ b // tail\nc");
        assert_eq!(tokens[0], TokenKind::Word("a"));
        assert_eq!(tokens[1], TokenKind::Word("b"));
        assert_eq!(tokens[2], TokenKind::Word("c"));
        assert_eq!(tokens[3], TokenKind::Eof);
    }

    #[test]
    fn quoted_strings_decode_and_keep_their_style() {
        let tokens = kinds(r#""a\nb" 'c\d'"#);
        assert!(matches!(&tokens[0], TokenKind::Quoted(_)));
        let TokenKind::Quoted(first) = &tokens[0] else {
            return;
        };
        assert_eq!(first.style, QuoteStyle::Double);
        assert_eq!(first.value.as_ref(), "a\nb");
        assert!(matches!(&tokens[1], TokenKind::Quoted(_)));
        let TokenKind::Quoted(second) = &tokens[1] else {
            return;
        };
        assert_eq!(second.style, QuoteStyle::Single);
        assert_eq!(second.value.as_ref(), "c\\d");
    }

    #[test]
    fn a_plus_after_a_quoted_string_is_a_token() {
        let tokens = kinds(r#""a"+"b""#);
        assert!(matches!(&tokens[0], TokenKind::Quoted(_)));
        assert_eq!(tokens[1], TokenKind::Plus);
    }

    #[test]
    fn a_plus_inside_a_word_is_ordinary() {
        let tokens = kinds("a+b");
        assert_eq!(tokens[0], TokenKind::Word("a+b"));
    }

    #[test]
    fn a_standalone_plus_is_a_token() {
        let tokens = kinds("a + b");
        assert_eq!(tokens[1], TokenKind::Plus);
    }

    #[test]
    fn a_slash_inside_a_word_is_ordinary() {
        let tokens = kinds("/a/b c");
        assert_eq!(tokens[0], TokenKind::Word("/a/b"));
        assert_eq!(tokens[1], TokenKind::Word("c"));
    }

    #[test]
    fn an_unquoted_word_stops_at_either_quote() {
        let double = kinds("foo\"bar\"");
        assert_eq!(double[0], TokenKind::Word("foo"));
        assert!(matches!(&double[1], TokenKind::Quoted(_)));
        let single = kinds("foo'bar'");
        assert_eq!(single[0], TokenKind::Word("foo"));
        assert!(matches!(&single[1], TokenKind::Quoted(_)));
    }

    #[test]
    fn an_unterminated_string_points_at_eof() {
        let error = first_error("description \"oops");
        assert!(error.is_some());
        let Some(error) = error else {
            return;
        };
        assert_eq!(error.code, DiagCode::UnterminatedString);
        assert_eq!(error.span.line, 1);
        assert_eq!(error.span.column, 18);
        assert_eq!(error.span.offset, 17);
    }

    #[test]
    fn an_unterminated_comment_points_at_eof() {
        let error = first_error("module m { /* oops");
        assert!(error.is_some());
        let Some(error) = error else {
            return;
        };
        assert_eq!(error.code, DiagCode::UnterminatedComment);
        assert_eq!(error.span.offset, 18);
    }

    #[test]
    fn an_invalid_escape_points_at_the_backslash() {
        let error = first_error(r#"description "bad \q";"#);
        assert!(error.is_some());
        let Some(error) = error else {
            return;
        };
        assert_eq!(error.code, DiagCode::InvalidEscape);
        assert_eq!(error.span.line, 1);
        assert_eq!(error.span.column, 18);
    }

    #[test]
    fn a_close_comment_outside_a_comment_is_an_error() {
        let error = first_error("*/");
        assert!(error.is_some());
        let Some(error) = error else {
            return;
        };
        assert_eq!(error.code, DiagCode::UnexpectedCloseComment);
        assert_eq!(error.span.offset, 0);
    }

    #[test]
    fn a_bom_is_refused() {
        let error = first_error("\u{feff}module m {}");
        assert!(error.is_some());
        let Some(error) = error else {
            return;
        };
        assert_eq!(error.code, DiagCode::Bom);
        assert_eq!(error.span.offset, 0);
    }

    #[test]
    fn a_control_character_is_refused() {
        let error = first_error("module m {\u{0000}}");
        assert!(error.is_some());
        let Some(error) = error else {
            return;
        };
        assert_eq!(error.code, DiagCode::InvalidCharacter);
        assert_eq!(error.span.offset, 10);
    }

    #[test]
    fn spans_count_tabs_as_eight_columns() {
        let mut lexer = Lexer::new("\tleaf x;");
        let token = lexer.next_token();
        assert!(token.is_ok());
        let Ok(token) = token else {
            return;
        };
        assert_eq!(token.span.line, 1);
        assert_eq!(token.span.column, 9);
        assert_eq!(token.span.offset, 1);
    }

    #[test]
    fn crlf_line_endings_advance_one_line() {
        let mut lexer = Lexer::new("a\r\nb");
        let first = lexer.next_token();
        assert!(first.is_ok());
        let second = lexer.next_token();
        assert!(second.is_ok());
        let Ok(second) = second else {
            return;
        };
        assert_eq!(second.span.line, 2);
        assert_eq!(second.span.column, 1);
    }
}
