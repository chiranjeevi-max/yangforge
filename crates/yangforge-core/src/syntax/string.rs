//! Quoted-string decoding for YANG 1.1 (RFC 7950 section 6.1.3).
//!
//! A single-quoted string keeps every character between the quotes, including
//! backslashes. A double-quoted string strips trailing whitespace before each
//! line break and the indentation of every continuation line up to and
//! including the column of the opening quote, then substitutes the four
//! supported escapes. Concatenation is a parser rule; these functions decode
//! one literal at a time.

/// Returns the byte index of the first invalid escape in a double-quoted
/// string's raw contents, or `None` when every backslash is one of `\n`, `\t`,
/// `\"`, or `\\`.
pub fn validate_double_escapes(raw: &str) -> Option<usize> {
    let bytes = raw.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes.get(index) != Some(&b'\\') {
            index = index.saturating_add(1);
            continue;
        }
        let Some(next) = bytes.get(index.saturating_add(1)) else {
            return Some(index);
        };
        if !matches!(next, b'n' | b't' | b'"' | b'\\') {
            return Some(index);
        }
        index = index.saturating_add(2);
    }
    None
}

/// Decodes the raw contents of a double-quoted literal.
///
/// `quote_column` is the 1-based column of the opening quote in the module
/// source. The function assumes [`validate_double_escapes`] returned `None` and
/// that the lexer rejected a carriage return that is not part of CRLF.
pub fn normalize_double(raw: &str, quote_column: u32) -> String {
    let mut lines = raw.split('\n').peekable();
    let mut out = String::with_capacity(raw.len());
    let mut first = true;
    while let Some(line) = lines.next() {
        let has_line_break = lines.peek().is_some();
        let line = if has_line_break {
            line.strip_suffix('\r').unwrap_or(line)
        } else {
            line
        };
        let mut content = if first {
            String::from(line)
        } else {
            strip_indent(line, quote_column)
        };
        if has_line_break {
            while content.ends_with(' ') || content.ends_with('\t') {
                content.pop();
            }
        }
        if !first {
            out.push('\n');
        }
        out.push_str(&content);
        first = false;
    }
    substitute_escapes(&out)
}

/// Decodes the raw contents of a single-quoted literal.
///
/// No whitespace is stripped and no backslash is special. CRLF is normalized
/// to LF so a module written with either line ending produces the same value.
pub fn normalize_single(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' && chars.peek() == Some(&'\n') {
            continue;
        }
        out.push(ch);
    }
    out
}

/// Writes `value` as a double-quoted YANG string with the four escapes.
pub fn escape_argument(value: &str) -> String {
    let mut out = String::with_capacity(value.len().saturating_add(2));
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

fn strip_indent(line: &str, quote_column: u32) -> String {
    let mut out = String::with_capacity(line.len());
    let mut stripped = 0u32;
    let mut chars = line.chars();
    while let Some(ch) = chars.next() {
        if stripped >= quote_column {
            out.push(ch);
            out.extend(chars);
            return out;
        }
        match ch {
            ' ' => stripped = stripped.saturating_add(1),
            '\t' => {
                let width = 8u32;
                let remaining = quote_column.saturating_sub(stripped);
                if width <= remaining {
                    stripped = stripped.saturating_add(width);
                } else {
                    let keep = width.saturating_sub(remaining);
                    for _ in 0..keep {
                        out.push(' ');
                    }
                    out.extend(chars);
                    return out;
                }
            }
            _ => {
                out.push(ch);
                out.extend(chars);
                return out;
            }
        }
    }
    out
}

fn substitute_escapes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{escape_argument, normalize_double, normalize_single, validate_double_escapes};

    #[test]
    fn continuation_lines_strip_to_the_quote_column() {
        let raw = "This is a\n     multi-line\n     description";
        assert_eq!(
            normalize_double(raw, 5),
            "This is a\nmulti-line\ndescription"
        );
    }

    #[test]
    fn a_short_indent_strips_to_the_first_non_space() {
        let raw = "first\n  second\n      third";
        assert_eq!(normalize_double(raw, 5), "first\nsecond\n third");
    }

    #[test]
    fn trailing_whitespace_is_stripped_only_before_a_line_break() {
        let raw = "line one   \n  line two\t\n  last   ";
        assert_eq!(normalize_double(raw, 3), "line one\nline two\nlast   ");
    }

    #[test]
    fn a_tab_expands_to_eight_columns_before_stripping() {
        let raw = "\n\tindented";
        assert_eq!(normalize_double(raw, 1), "\n       indented");
    }

    #[test]
    fn a_tab_past_the_quote_column_keeps_its_remainder() {
        let raw = "\n\tindented";
        assert_eq!(normalize_double(raw, 5), "\n   indented");
    }

    #[test]
    fn a_tab_in_the_indent_counts_as_eight_spaces() {
        assert_eq!(normalize_double("a\n  \t  b", 9), "a\n   b");
    }

    #[test]
    fn escapes_are_substituted_after_stripping() {
        let raw = "a\\tb\\nc\\\"d\\\\e";
        assert_eq!(normalize_double(raw, 1), "a\tb\nc\"d\\e");
    }

    #[test]
    fn a_trailing_escape_sequence_is_not_whitespace() {
        let raw = "value \\t\n";
        assert_eq!(normalize_double(raw, 1), "value \t\n");
    }

    #[test]
    fn invalid_escapes_are_reported_at_the_backslash() {
        assert_eq!(validate_double_escapes("ok \\n \\t \\\" \\\\"), None);
        assert_eq!(validate_double_escapes("bad \\q"), Some(4));
        assert_eq!(validate_double_escapes("bad \\"), Some(4));
        assert_eq!(validate_double_escapes("bad \\\n"), Some(4));
    }

    #[test]
    fn single_quotes_keep_backslashes_and_strip_nothing() {
        assert_eq!(normalize_single("  \\d+  "), "  \\d+  ");
        assert_eq!(normalize_single("a\r\nb"), "a\nb");
    }

    #[test]
    fn printer_escapes_every_special_character() {
        assert_eq!(escape_argument("a\tb\nc\"d\\e"), "\"a\\tb\\nc\\\"d\\\\e\"");
        assert_eq!(escape_argument(""), "\"\"");
    }
}
