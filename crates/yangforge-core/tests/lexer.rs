//! Lexer integration tests over the public API.

use yangforge_core::{DiagCode, LexError, Lexer, QuoteStyle, TokenKind};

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
fn a_statement_splits_into_words_and_punctuation() {
    let tokens = kinds("container c { leaf x; }");
    assert_eq!(
        tokens,
        vec![
            TokenKind::Word("container"),
            TokenKind::Word("c"),
            TokenKind::LBrace,
            TokenKind::Word("leaf"),
            TokenKind::Word("x"),
            TokenKind::Semicolon,
            TokenKind::RBrace,
            TokenKind::Eof,
        ]
    );
}

#[test]
fn comments_are_trivia_in_every_position() {
    let tokens = kinds("a/* one */b// two\nc");
    assert_eq!(
        tokens,
        vec![
            TokenKind::Word("a"),
            TokenKind::Word("b"),
            TokenKind::Word("c"),
            TokenKind::Eof,
        ]
    );
}

#[test]
fn an_empty_block_comment_is_valid() {
    let tokens = kinds("/**/x");
    assert_eq!(tokens, vec![TokenKind::Word("x"), TokenKind::Eof]);
}

#[test]
fn a_nested_comment_opener_is_content() {
    let tokens = kinds("/* outer /* inner */ x");
    assert_eq!(tokens, vec![TokenKind::Word("x"), TokenKind::Eof]);
}

#[test]
fn quoted_values_decode_with_their_style() {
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
fn a_plus_is_a_token_only_after_a_quoted_string_or_alone() {
    let after_quote = kinds(r#""a"+"b""#);
    assert_eq!(after_quote[1], TokenKind::Plus);
    let alone = kinds("a + b");
    assert_eq!(alone[1], TokenKind::Plus);
    let inside = kinds("a+b");
    assert_eq!(inside[0], TokenKind::Word("a+b"));
    let leading = kinds("+x");
    assert_eq!(leading[0], TokenKind::Word("+x"));
}

#[test]
fn an_unquoted_word_stops_at_a_comment_opener() {
    let tokens = kinds("foo/*bar*/baz");
    assert_eq!(
        tokens,
        vec![
            TokenKind::Word("foo"),
            TokenKind::Word("baz"),
            TokenKind::Eof,
        ]
    );
}

#[test]
fn an_unquoted_word_stops_at_a_quote() {
    let tokens = kinds("foo\"bar\"");
    assert_eq!(tokens[0], TokenKind::Word("foo"));
    assert!(matches!(&tokens[1], TokenKind::Quoted(_)));
    let single = kinds("foo'bar'");
    assert_eq!(single[0], TokenKind::Word("foo"));
    assert!(matches!(&single[1], TokenKind::Quoted(_)));
}

#[test]
fn unterminated_strings_report_end_of_file() {
    let error = first_error("description \"oops");
    assert!(error.is_some());
    let Some(error) = error else {
        return;
    };
    assert_eq!(error.code, DiagCode::UnterminatedString);
    assert_eq!(error.span.offset, 17);
    assert_eq!(error.span.line, 1);
    assert_eq!(error.span.column, 18);
}

#[test]
fn unterminated_comments_report_end_of_file() {
    let error = first_error("module m { /* oops");
    assert!(error.is_some());
    let Some(error) = error else {
        return;
    };
    assert_eq!(error.code, DiagCode::UnterminatedComment);
    assert_eq!(error.span.offset, 18);
}

#[test]
fn an_invalid_escape_names_the_backslash() {
    let error = first_error(r#"description "bad \q";"#);
    assert!(error.is_some());
    let Some(error) = error else {
        return;
    };
    assert_eq!(error.code, DiagCode::InvalidEscape);
    assert_eq!(error.span.column, 18);
}

#[test]
fn a_close_comment_outside_a_comment_is_refused() {
    let error = first_error("module m { } */");
    assert!(error.is_some());
    let Some(error) = error else {
        return;
    };
    assert_eq!(error.code, DiagCode::UnexpectedCloseComment);
    assert_eq!(error.span.offset, 13);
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
fn tabs_advance_to_the_next_eight_column_stop() {
    let mut lexer = Lexer::new("\t\tleaf");
    let token = lexer.next_token();
    assert!(token.is_ok());
    let Ok(token) = token else {
        return;
    };
    assert_eq!(token.span.column, 17);
    assert_eq!(token.span.offset, 2);
}

#[test]
fn crlf_counts_as_one_line_break() {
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

#[test]
fn eof_has_a_zero_length_span() {
    let mut lexer = Lexer::new("a");
    let first = lexer.next_token();
    assert!(first.is_ok());
    let eof = lexer.next_token();
    assert!(eof.is_ok());
    let Ok(eof) = eof else {
        return;
    };
    assert!(eof.is_eof());
    assert_eq!(eof.span.offset, 1);
    assert_eq!(eof.span.end_offset, 1);
}
