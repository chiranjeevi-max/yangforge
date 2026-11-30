//! Byte spans and 1-based source positions.
//!
//! Every token, statement, and diagnostic carries a [`Span`]. Offsets are byte
//! offsets into the UTF-8 module text; lines and columns are 1-based. A tab
//! advances the column to the next multiple of eight, the same width RFC 7950
//! section 6.1.3 uses when it strips the indentation of a multi-line string.

/// A position in a module: byte offset plus 1-based line and column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Position {
    /// Byte offset from the start of the module text.
    pub offset: u32,
    /// 1-based line number.
    pub line: u32,
    /// 1-based column; a tab advances to the next multiple of eight.
    pub column: u32,
}

impl Position {
    /// The first character of a module.
    pub const START: Self = Self {
        offset: 0,
        line: 1,
        column: 1,
    };

    /// Builds a position from its three fields.
    pub const fn new(offset: u32, line: u32, column: u32) -> Self {
        Self {
            offset,
            line,
            column,
        }
    }

    /// Advances over one character.
    pub fn advance(&mut self, ch: char) {
        self.offset = self
            .offset
            .saturating_add(u32::try_from(ch.len_utf8()).unwrap_or(u32::MAX));
        match ch {
            '\n' => {
                self.line = self.line.saturating_add(1);
                self.column = 1;
            }
            '\t' => {
                let zero_based = self.column.saturating_sub(1);
                let next_stop = zero_based
                    .saturating_div(8)
                    .saturating_mul(8)
                    .saturating_add(8);
                self.column = next_stop.saturating_add(1);
            }
            _ => {
                self.column = self.column.saturating_add(1);
            }
        }
    }

    /// Advances over every character of `text`.
    pub fn advance_str(&mut self, text: &str) {
        for ch in text.chars() {
            self.advance(ch);
        }
    }
}

/// Computes the position of a byte offset in `text`.
///
/// An offset past the end is clamped to the end. A carriage return that starts
/// a CRLF pair does not advance the column; the following line feed starts the
/// next line.
pub fn position_at(text: &str, offset: usize) -> Position {
    let limit = offset.min(text.len());
    let mut position = Position::START;
    for (index, ch) in text.char_indices() {
        if index >= limit {
            break;
        }
        if ch == '\r' && text.as_bytes().get(index.saturating_add(1)) == Some(&b'\n') {
            position.offset = position.offset.saturating_add(1);
            continue;
        }
        position.advance(ch);
    }
    position
}

/// A half-open byte range with the position of its first byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Span {
    /// Byte offset of the first byte.
    pub offset: u32,
    /// Byte offset one past the last byte.
    pub end_offset: u32,
    /// 1-based line of the first byte.
    pub line: u32,
    /// 1-based column of the first byte.
    pub column: u32,
}

impl Span {
    /// Builds a span from raw fields.
    pub const fn new(offset: u32, end_offset: u32, line: u32, column: u32) -> Self {
        Self {
            offset,
            end_offset,
            line,
            column,
        }
    }

    /// A zero-length span at `position`.
    pub const fn empty(position: Position) -> Self {
        Self {
            offset: position.offset,
            end_offset: position.offset,
            line: position.line,
            column: position.column,
        }
    }

    /// Extends this span to `end`, keeping the start position.
    pub const fn to(self, end: Position) -> Self {
        Self {
            offset: self.offset,
            end_offset: end.offset,
            line: self.line,
            column: self.column,
        }
    }

    /// Extends this span to the end of `other`.
    pub const fn join(self, other: Self) -> Self {
        Self {
            offset: self.offset,
            end_offset: other.end_offset,
            line: self.line,
            column: self.column,
        }
    }

    /// Length in bytes.
    pub const fn len(self) -> u32 {
        self.end_offset.saturating_sub(self.offset)
    }

    /// Whether the span contains no bytes.
    pub const fn is_empty(self) -> bool {
        self.offset >= self.end_offset
    }

    /// Position of the first byte.
    pub const fn start(self) -> Position {
        Position {
            offset: self.offset,
            line: self.line,
            column: self.column,
        }
    }

    /// Whether `offset` lies inside the half-open range.
    pub const fn contains_offset(self, offset: u32) -> bool {
        offset >= self.offset && offset < self.end_offset
    }
}

#[cfg(test)]
mod tests {
    use super::{Position, Span, position_at};

    #[test]
    fn tab_stops_are_eight_columns() {
        let mut position = Position::START;
        position.advance('\t');
        assert_eq!(position.column, 9);
        position.advance('x');
        assert_eq!(position.column, 10);
        position.advance('\t');
        assert_eq!(position.column, 17);
    }

    #[test]
    fn positions_track_lines_and_utf8_offsets() {
        let text = "a\n\tb\u{00e9}";
        assert_eq!(position_at(text, 0).line, 1);
        assert_eq!(position_at(text, 0).column, 1);
        assert_eq!(position_at(text, 2).line, 2);
        assert_eq!(position_at(text, 2).column, 1);
        assert_eq!(position_at(text, 3).column, 9);
        assert_eq!(position_at(text, 4).offset, 4);
        assert_eq!(position_at(text, 6).offset, 6);
        assert_eq!(position_at(text, 99).offset, 6);
    }

    #[test]
    fn crlf_counts_as_one_line_break() {
        let text = "a\r\nb";
        let position = position_at(text, 3);
        assert_eq!(position.line, 2);
        assert_eq!(position.column, 1);
        assert_eq!(position.offset, 3);
    }

    #[test]
    fn span_join_keeps_the_first_position() {
        let first = Span::new(4, 6, 2, 3);
        let second = Span::new(6, 10, 2, 5);
        let joined = first.join(second);
        assert_eq!(joined.offset, 4);
        assert_eq!(joined.end_offset, 10);
        assert_eq!(joined.line, 2);
        assert_eq!(joined.column, 3);
        assert_eq!(joined.len(), 6);
    }
}
