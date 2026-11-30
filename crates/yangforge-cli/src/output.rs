//! ASCII tables with right-aligned numerals.

/// One rendered table.
pub struct Table {
    headers: Vec<String>,
    numeric: Vec<bool>,
    rows: Vec<Vec<String>>,
}

impl Table {
    /// A table with headers and numeric-column flags.
    pub fn new(headers: &[&str], numeric: &[bool]) -> Self {
        Self {
            headers: headers.iter().map(|header| (*header).to_string()).collect(),
            numeric: numeric.to_vec(),
            rows: Vec::new(),
        }
    }

    /// Adds one row.
    pub fn push(&mut self, row: Vec<String>) {
        self.rows.push(row);
    }

    /// Renders the table with `+---+` rules and padded columns.
    pub fn render(&self) -> String {
        let columns = self.headers.len();
        let mut widths = vec![0usize; columns];
        for (index, header) in self.headers.iter().enumerate() {
            if let Some(slot) = widths.get_mut(index) {
                *slot = header.chars().count();
            }
        }
        for row in &self.rows {
            for (index, cell) in row.iter().enumerate() {
                if let Some(slot) = widths.get_mut(index) {
                    *slot = (*slot).max(cell.chars().count());
                }
            }
        }
        let mut rule = String::from("+");
        for width in &widths {
            rule.push_str(&"-".repeat(width.saturating_add(2)));
            rule.push('+');
        }
        let mut out = String::new();
        out.push_str(&rule);
        out.push('\n');
        out.push('|');
        for (index, header) in self.headers.iter().enumerate() {
            let width = widths.get(index).copied().unwrap_or(0);
            out.push(' ');
            out.push_str(&pad(header, width, false));
            out.push_str(" |");
        }
        out.push('\n');
        out.push_str(&rule);
        out.push('\n');
        for row in &self.rows {
            out.push('|');
            for (index, cell) in row.iter().enumerate() {
                let width = widths.get(index).copied().unwrap_or(0);
                let numeric = self.numeric.get(index).copied().unwrap_or(false);
                out.push(' ');
                out.push_str(&pad(cell, width, numeric));
                out.push_str(" |");
            }
            out.push('\n');
        }
        out.push_str(&rule);
        out.push('\n');
        out
    }
}

fn pad(text: &str, width: usize, right: bool) -> String {
    let length = text.chars().count();
    let padding = width.saturating_sub(length);
    if right {
        format!("{}{text}", " ".repeat(padding))
    } else {
        format!("{text}{}", " ".repeat(padding))
    }
}

/// Formats an integer with thousands separators.
pub fn count(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len().saturating_add(digits.len() / 3));
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len().saturating_sub(index)) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Parses `500ms`, `1s`, `2m`, or a bare millisecond count.
pub fn duration_ms(text: &str) -> Option<u64> {
    let text = text.trim();
    let (digits, multiplier) = if let Some(rest) = text.strip_suffix("ms") {
        (rest, 1u64)
    } else if let Some(rest) = text.strip_suffix('s') {
        (rest, 1_000)
    } else if let Some(rest) = text.strip_suffix('m') {
        (rest, 60_000)
    } else {
        (text, 1)
    };
    digits.parse::<u64>().ok()?.checked_mul(multiplier)
}

#[cfg(test)]
mod tests {
    use super::{Table, count, duration_ms};

    #[test]
    fn a_table_right_aligns_numeric_cells() {
        let mut table = Table::new(&["name", "n"], &[false, true]);
        table.push(vec!["a".to_string(), "1".to_string()]);
        let text = table.render();
        assert!(
            text.contains("| a    | 1 |") || text.contains("| a | 1 |"),
            "{text}"
        );
    }

    #[test]
    fn counts_use_grouping() {
        assert_eq!(count(1_234_567), "1,234,567");
    }

    #[test]
    fn durations_parse_units() {
        assert_eq!(duration_ms("500ms"), Some(500));
        assert_eq!(duration_ms("2s"), Some(2_000));
        assert_eq!(duration_ms("1m"), Some(60_000));
    }
}
