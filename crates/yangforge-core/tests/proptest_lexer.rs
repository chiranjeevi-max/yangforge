//! Proptest corpus: arbitrary bytes, token streams, and quoted round-trips.

#![cfg(feature = "proptest-corpus")]

use proptest::prelude::*;
use proptest::test_runner::TestCaseError;
use yangforge_core::{Keyword, escape_argument, parse_module, parse_module_bytes};

const WORDS: &[&str] = &[
    "module",
    "m",
    "container",
    "c",
    "leaf",
    "x",
    "type",
    "string",
    "namespace",
    "prefix",
    "u",
    "description",
    "true",
    "1",
    "a:b",
];

const QUOTED: &[&str] = &["\"a\"", "\"\"", "\"x y\"", "'b'"];

fn safe_char() -> impl Strategy<Value = char> {
    any::<char>().prop_filter("printable or newline/tab", |ch| {
        *ch == '\n' || *ch == '\t' || (!ch.is_control() && *ch != '\r' && *ch != '\u{feff}')
    })
}

fn text() -> impl Strategy<Value = String> {
    prop::collection::vec(safe_char(), 0..64).prop_map(|chars| chars.into_iter().collect())
}

#[derive(Debug, Clone, Copy)]
enum Piece {
    Word(&'static str),
    Quoted(&'static str),
    LBrace,
    RBrace,
    Semicolon,
    Plus,
    Space,
}

impl Piece {
    fn text(self) -> &'static str {
        match self {
            Self::Word(word) => word,
            Self::Quoted(value) => value,
            Self::LBrace => "{",
            Self::RBrace => "}",
            Self::Semicolon => ";",
            Self::Plus => "+",
            Self::Space => " ",
        }
    }
}

fn piece() -> impl Strategy<Value = Piece> {
    prop_oneof![
        prop::sample::select(WORDS).prop_map(Piece::Word),
        prop::sample::select(QUOTED).prop_map(Piece::Quoted),
        Just(Piece::LBrace),
        Just(Piece::RBrace),
        Just(Piece::Semicolon),
        Just(Piece::Plus),
        Just(Piece::Space),
    ]
}

proptest! {
    #[test]
    fn arbitrary_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..2048)) {
        let report = parse_module_bytes("fuzz.yang", &bytes);
        prop_assert!(report.diagnostics().len() <= 200);
    }

    #[test]
    fn arbitrary_text_never_panics(text in any::<String>()) {
        let report = parse_module("fuzz.yang", &text);
        let has_error = report.diagnostics().iter().any(|diagnostic| diagnostic.is_error());
        prop_assert_eq!(report.is_ok(), !has_error);
    }

    #[test]
    fn quoted_concat_round_trips(value in text()) {
        let chars: Vec<char> = value.chars().collect();
        let split = chars.len() / 2;
        let mid = value
            .char_indices()
            .nth(split)
            .map_or(value.len(), |(index, _)| index);
        let (left, right) = value.split_at(mid);
        let source = format!(
            "module m {{ yang-version 1.1; namespace \"u\"; prefix m; description {} + {}; }}",
            escape_argument(left),
            escape_argument(right)
        );
        let report = parse_module("p.yang", &source);
        prop_assert!(
            report.is_ok(),
            "source did not parse: {:?}",
            report.diagnostics()
        );
        let Some(module) = report.module() else {
            return Err(TestCaseError::fail("no module"));
        };
        let Some(statement) = module.root.child(Keyword::Description) else {
            return Err(TestCaseError::fail("no description"));
        };
        prop_assert_eq!(statement.argument(), Some(value.as_str()));
    }

    #[test]
    fn arbitrary_token_streams_terminate(pieces in prop::collection::vec(piece(), 0..64)) {
        let source: String = pieces.iter().map(|piece| piece.text()).collect();
        let report = parse_module("stream.yang", &source);
        prop_assert!(report.diagnostics().len() <= 200);
    }
}
