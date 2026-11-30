//! Quoted-string decoding tests over the public API.

use yangforge_core::{
    Keyword, escape_argument, normalize_double, normalize_single, parse_module,
    validate_double_escapes,
};

#[test]
fn continuation_lines_align_with_the_opening_quote() {
    let raw = "first line\n             second line";
    assert_eq!(normalize_double(raw, 13), "first line\nsecond line");
}

#[test]
fn a_blank_line_stays_blank() {
    let raw = "one\n  \n  two";
    assert_eq!(normalize_double(raw, 3), "one\n\ntwo");
}

#[test]
fn trailing_whitespace_before_a_break_is_removed() {
    let raw = "one  \n  two\t\n  three  ";
    assert_eq!(normalize_double(raw, 3), "one\ntwo\nthree  ");
}

#[test]
fn tabs_in_the_indent_expand_to_eight_columns() {
    let raw = "\n\tone\n\t\ttwo";
    assert_eq!(normalize_double(raw, 1), "\n       one\n       \ttwo");
}

#[test]
fn a_tab_in_the_examined_indent_counts_as_eight_spaces() {
    assert_eq!(normalize_double("a\n  \t  b", 9), "a\n   b");
    let source = "module m {\n  yang-version 1.1;\n  namespace \"u\";\n  prefix m;\n  contact \"a\n  \t  b\";\n}\n";
    let report = parse_module("m.yang", source);
    assert!(report.is_ok(), "{:?}", report.diagnostics());
    let Some(module) = report.module() else {
        return;
    };
    assert_eq!(
        module
            .root
            .child(Keyword::Contact)
            .and_then(|statement| statement.argument()),
        Some("a\n b")
    );
}

#[test]
fn all_four_escapes_are_substituted() {
    assert_eq!(normalize_double(r#"a\tb\nc\"d\\e"#, 1), "a\tb\nc\"d\\e");
}

#[test]
fn single_quotes_are_literal() {
    assert_eq!(normalize_single(r#"a\tb\"c"#), r#"a\tb\"c"#);
}

#[test]
fn invalid_escape_detection_names_the_offset() {
    assert_eq!(validate_double_escapes(r#"\n\t\"\\"#), None);
    assert_eq!(validate_double_escapes(r#"a\qb"#), Some(1));
    assert_eq!(validate_double_escapes("a\\"), Some(1));
}

#[test]
fn the_printer_escapes_a_value_that_reparses_identically() {
    let value = "line one\nline two\twith a tab \"quote\" and a \\ backslash";
    let quoted = escape_argument(value);
    let source = format!(
        "module m {{ yang-version 1.1; namespace \"u\"; prefix m; description {quoted}; }}"
    );
    let report = parse_module("m.yang", &source);
    assert!(report.is_ok(), "{:?}", report.diagnostics());
    let Some(module) = report.module() else {
        return;
    };
    let Some(statement) = module.root.child(Keyword::Description) else {
        return;
    };
    assert_eq!(statement.argument(), Some(value));
}

#[test]
fn a_multiline_description_strips_to_the_quote_column() {
    let source = "module m {\n  yang-version 1.1;\n  namespace \"u\";\n  prefix m;\n  description \"first\n               second\";\n}\n";
    let report = parse_module("m.yang", source);
    assert!(report.is_ok(), "{:?}", report.diagnostics());
    let Some(module) = report.module() else {
        return;
    };
    let Some(statement) = module.root.child(Keyword::Description) else {
        return;
    };
    assert_eq!(statement.argument(), Some("first\nsecond"));
}

#[test]
fn concatenation_across_comments_produces_one_value() {
    let source = "module m {\n  yang-version 1.1;\n  namespace \"u\";\n  prefix m;\n  description \"a \" // comment\n    + /* block */ \"b\";\n}\n";
    let report = parse_module("m.yang", source);
    assert!(report.is_ok(), "{:?}", report.diagnostics());
    let Some(module) = report.module() else {
        return;
    };
    let Some(statement) = module.root.child(Keyword::Description) else {
        return;
    };
    assert_eq!(statement.argument(), Some("a b"));
}
