//! Span tests: byte offsets, 1-based lines and columns, tabs, CRLF, and UTF-8.

use yangforge_core::{DiagCode, Keyword, Lexer, Position, Span, parse_module, position_at};

#[test]
fn positions_count_tabs_as_eight_columns() {
    let mut position = Position::START;
    position.advance('\t');
    assert_eq!(position.column, 9);
    position.advance('x');
    assert_eq!(position.column, 10);
    position.advance('\t');
    assert_eq!(position.column, 17);
}

#[test]
fn positions_count_utf8_scalars_as_one_column() {
    let source = "é\tx";
    assert_eq!(position_at(source, 0).column, 1);
    assert_eq!(position_at(source, 2).column, 2);
    assert_eq!(position_at(source, 3).column, 9);
    assert_eq!(position_at(source, 4).column, 10);
    assert_eq!(position_at(source, 99).offset, 4);
}

#[test]
fn crlf_is_one_line_break() {
    let source = "a\r\nb";
    let position = position_at(source, 3);
    assert_eq!(position.line, 2);
    assert_eq!(position.column, 1);
    assert_eq!(position.offset, 3);
}

#[test]
fn a_word_span_uses_bytes_but_a_column_uses_scalars() {
    let mut lexer = Lexer::new("é\tleaf");
    let word = lexer.next_token();
    assert!(word.is_ok());
    let Ok(word) = word else {
        return;
    };
    assert_eq!(word.span.offset, 0);
    assert_eq!(word.span.end_offset, 2);
    assert_eq!(word.span.column, 1);
    let leaf = lexer.next_token();
    assert!(leaf.is_ok());
    let Ok(leaf) = leaf else {
        return;
    };
    assert_eq!(leaf.span.offset, 3);
    assert_eq!(leaf.span.column, 9);
}

#[test]
fn a_statement_span_covers_the_keyword_through_the_closing_brace() {
    let source = "module m {\n  yang-version 1.1;\n  namespace \"urn:m\";\n  prefix m;\n  description \"café\";\n  leaf x {\n    type string;\n  }\n}\n";
    let report = parse_module("m.yang", source);
    assert!(report.is_ok(), "{:?}", report.diagnostics());
    let Some(module) = report.module() else {
        return;
    };
    let leaf = module.walk().find(|(_, statement)| {
        statement.keyword == Keyword::Leaf && statement.argument() == Some("x")
    });
    assert!(leaf.is_some());
    let Some((_, leaf)) = leaf else {
        return;
    };
    let start = usize::try_from(leaf.span.offset).unwrap_or(usize::MAX);
    let end = usize::try_from(leaf.span.end_offset).unwrap_or(usize::MAX);
    assert_eq!(
        source.get(start..end),
        Some("leaf x {\n    type string;\n  }")
    );
    assert_eq!(leaf.span.line, 6);
    assert_eq!(leaf.span.column, 3);
}

#[test]
fn an_error_span_points_at_the_offending_keyword_after_a_tab() {
    let source = "\tmodule m { namespace \"u\"; prefix m; container c { typ string; } }";
    let report = parse_module("t.yang", source);
    let first = report
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.is_error());
    assert!(first.is_some());
    let Some(first) = first else {
        return;
    };
    assert_eq!(first.code, DiagCode::UnknownKeyword);
    assert_eq!(first.span.line, 1);
    assert_eq!(first.span.column, 59);
    assert_eq!(first.span.offset, 51);
}

#[test]
fn a_duplicate_carries_the_first_span_as_related() {
    let report = parse_module(
        "d.yang",
        "module m {\n  namespace \"a\";\n  namespace \"b\";\n  prefix m;\n}\n",
    );
    let first = report
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.is_error());
    assert!(first.is_some());
    let Some(first) = first else {
        return;
    };
    assert_eq!(first.code, DiagCode::DuplicateSubstatement);
    assert_eq!(first.span.line, 3);
    assert_eq!(first.span.column, 3);
    let Some(related) = first.related else {
        return;
    };
    assert_eq!(related.line, 2);
    assert_eq!(related.column, 3);
}

#[test]
fn span_join_keeps_the_start_and_extends_the_end() {
    let first = Span::new(4, 6, 2, 3);
    let second = Span::new(6, 10, 2, 5);
    let joined = first.join(second);
    assert_eq!(joined.offset, 4);
    assert_eq!(joined.end_offset, 10);
    assert_eq!(joined.line, 2);
    assert_eq!(joined.column, 3);
    assert_eq!(joined.len(), 6);
    assert!(joined.contains_offset(9));
    assert!(!joined.contains_offset(10));
}
