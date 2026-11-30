//! The documented XSD regular-expression subset, compiled to a bounded NFA.
//!
//! Supported: literals, `.` (any character except LF and CR), character
//! classes with ranges and leading `^` negation, groups, alternation, and the
//! quantifiers `? * + {m} {m,} {m,n}`. Matching is implicitly anchored at both
//! ends (RFC 7950 section 10.2.1) and runs a Thompson simulation, so it never
//! backtracks. Class subtraction, `\p{...}`, `\P{...}`, and multi-character
//! escapes are outside the subset and are refused rather than approximated.

use std::fmt;

/// Maximum NFA states for one pattern.
pub const MAX_PATTERN_STATES: usize = 4096;

/// Maximum repeat count in one quantifier.
pub const MAX_REPEAT: u32 = 1024;

/// Maximum pattern nesting.
pub const MAX_PATTERN_DEPTH: u32 = 64;

/// Maximum state visits during one match.
pub const MAX_MATCH_STEPS: u64 = 16_000_000;

/// Why a pattern is outside the subset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatternUnsupported {
    /// Byte offset in the pattern source.
    pub offset: usize,
    /// Reason shown in the report.
    pub reason: String,
}

impl fmt::Display for PatternUnsupported {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} at offset {}", self.reason, self.offset)
    }
}

/// The result of one anchored match.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Match {
    /// The whole value matches.
    Yes,
    /// The whole value does not match.
    No,
    /// The evaluation budget was exhausted; the result is not a pass.
    Exceeded,
}

/// One character matcher.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Matcher {
    /// Any character except LF and CR.
    Any,
    /// One character from a set of inclusive ranges.
    Set(Vec<(char, char)>),
}

impl Matcher {
    fn matches(&self, ch: char) -> bool {
        match self {
            Self::Any => !matches!(ch, '\n' | '\r'),
            Self::Set(ranges) => ranges.iter().any(|(low, high)| ch >= *low && ch <= *high),
        }
    }
}

#[derive(Debug, Clone)]
struct State {
    eps: Vec<usize>,
    trans: Vec<(Matcher, usize)>,
}

/// A compiled, anchored pattern.
#[derive(Debug, Clone)]
pub struct Nfa {
    states: Vec<State>,
    start: usize,
    accept: usize,
}

impl Nfa {
    /// Matches the whole input against the anchored pattern.
    pub fn is_match(&self, text: &str) -> Match {
        let mut current = vec![self.start];
        self.closure(&mut current);
        let mut steps = 0u64;
        for ch in text.chars() {
            let mut next = Vec::new();
            for state in &current {
                for (matcher, target) in &self.states[*state].trans {
                    if matcher.matches(ch) {
                        next.push(*target);
                    }
                }
            }
            if next.is_empty() {
                return Match::No;
            }
            self.closure(&mut next);
            current = next;
            steps = steps.saturating_add(current.len() as u64);
            if steps > MAX_MATCH_STEPS {
                return Match::Exceeded;
            }
        }
        if current.contains(&self.accept) {
            Match::Yes
        } else {
            Match::No
        }
    }

    fn closure(&self, states: &mut Vec<usize>) {
        let mut index = 0usize;
        while index < states.len() {
            let state = states[index];
            for target in &self.states[state].eps {
                if !states.contains(target) {
                    states.push(*target);
                }
            }
            index = index.saturating_add(1);
        }
    }
}

/// A pattern with its support status.
#[derive(Debug, Clone)]
pub struct Pattern {
    /// The source expression as written.
    pub source: String,
    /// Whether `modifier invert-match` applies.
    pub invert: bool,
    /// The compiled automaton, when the pattern is supported.
    pub nfa: Option<Nfa>,
    /// Why the pattern is unsupported, when it is.
    pub unsupported: Option<PatternUnsupported>,
}

impl Pattern {
    /// Compiles one pattern.
    pub fn compile(source: &str, invert: bool) -> Self {
        match compile_nfa(source) {
            Ok(nfa) => Self {
                source: source.to_string(),
                invert,
                nfa: Some(nfa),
                unsupported: None,
            },
            Err(error) => Self {
                source: source.to_string(),
                invert,
                nfa: None,
                unsupported: Some(error),
            },
        }
    }

    /// Evaluates the pattern, applying `invert-match`.
    pub fn evaluate(&self, text: &str) -> Match {
        let Some(nfa) = &self.nfa else {
            return Match::Exceeded;
        };
        match nfa.is_match(text) {
            Match::Exceeded => Match::Exceeded,
            Match::Yes => {
                if self.invert {
                    Match::No
                } else {
                    Match::Yes
                }
            }
            Match::No => {
                if self.invert {
                    Match::Yes
                } else {
                    Match::No
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
enum Ast {
    Empty,
    Char(char),
    Any,
    Class {
        negated: bool,
        ranges: Vec<(char, char)>,
    },
    Concat(Vec<Ast>),
    Alt(Vec<Ast>),
    Repeat {
        node: Box<Ast>,
        min: u32,
        max: Option<u32>,
    },
}

/// Compiles a pattern source into an anchored NFA.
pub fn compile_nfa(source: &str) -> Result<Nfa, PatternUnsupported> {
    let mut parser = Parser {
        chars: source.char_indices().collect(),
        index: 0,
    };
    let ast = parser.parse_alt(0)?;
    if parser.index < parser.chars.len() {
        return Err(parser.unsupported("unexpected character"));
    }
    let mut compiler = Compiler {
        states: Vec::new(),
        count: 0,
    };
    let start = compiler.add_state();
    let accept = compiler.add_state();
    compiler.build(&ast, start, accept)?;
    Ok(Nfa {
        states: compiler.states,
        start,
        accept,
    })
}

struct Parser {
    chars: Vec<(usize, char)>,
    index: usize,
}

impl Parser {
    fn peek(&self) -> Option<(usize, char)> {
        self.chars.get(self.index).copied()
    }

    fn bump(&mut self) -> Option<(usize, char)> {
        let item = self.peek()?;
        self.index = self.index.saturating_add(1);
        Some(item)
    }

    fn offset(&self) -> usize {
        self.peek().map_or(0, |(offset, _)| offset)
    }

    fn unsupported(&self, reason: &str) -> PatternUnsupported {
        PatternUnsupported {
            offset: self.offset(),
            reason: reason.to_string(),
        }
    }

    fn parse_alt(&mut self, depth: u32) -> Result<Ast, PatternUnsupported> {
        if depth > MAX_PATTERN_DEPTH {
            return Err(self.unsupported("pattern nesting exceeds the 64-level limit"));
        }
        let mut branches = vec![self.parse_concat(depth)?];
        while self.peek().map(|(_, ch)| ch) == Some('|') {
            self.bump();
            branches.push(self.parse_concat(depth)?);
        }
        if branches.len() == 1 {
            Ok(branches.pop().unwrap_or(Ast::Empty))
        } else {
            Ok(Ast::Alt(branches))
        }
    }

    fn parse_concat(&mut self, depth: u32) -> Result<Ast, PatternUnsupported> {
        let mut items = Vec::new();
        loop {
            match self.peek().map(|(_, ch)| ch) {
                None | Some('|') | Some(')') => break,
                _ => items.push(self.parse_repeat(depth)?),
            }
        }
        match items.len() {
            0 => Ok(Ast::Empty),
            1 => Ok(items.pop().unwrap_or(Ast::Empty)),
            _ => Ok(Ast::Concat(items)),
        }
    }

    fn parse_repeat(&mut self, depth: u32) -> Result<Ast, PatternUnsupported> {
        let atom = self.parse_atom(depth)?;
        let Some((_, quantifier)) = self.peek() else {
            return Ok(atom);
        };
        let (min, max) = match quantifier {
            '?' => {
                self.bump();
                (0, Some(1))
            }
            '*' => {
                self.bump();
                (0, None)
            }
            '+' => {
                self.bump();
                (1, None)
            }
            '{' => {
                self.bump();
                let min = self.parse_bound()?;
                let max = if self.peek().map(|(_, ch)| ch) == Some(',') {
                    self.bump();
                    if self.peek().map(|(_, ch)| ch) == Some('}') {
                        None
                    } else {
                        Some(self.parse_bound()?)
                    }
                } else {
                    Some(min)
                };
                if self.peek().map(|(_, ch)| ch) != Some('}') {
                    return Err(self.unsupported("unterminated repeat bound"));
                }
                self.bump();
                if let Some(max) = max
                    && max < min
                {
                    return Err(self.unsupported("repeat bound is empty"));
                }
                (min, max)
            }
            _ => return Ok(atom),
        };
        if min > MAX_REPEAT || max.is_some_and(|max| max > MAX_REPEAT) {
            return Err(self.unsupported("repeat bound exceeds 1024"));
        }
        Ok(Ast::Repeat {
            node: Box::new(atom),
            min,
            max,
        })
    }

    fn parse_bound(&mut self) -> Result<u32, PatternUnsupported> {
        let mut value = 0u32;
        let mut digits = 0usize;
        while let Some((_, ch)) = self.peek() {
            let Some(digit) = ch.to_digit(10) else {
                break;
            };
            self.bump();
            digits = digits.saturating_add(1);
            value = value.saturating_mul(10).saturating_add(digit);
        }
        if digits == 0 {
            return Err(self.unsupported("repeat bound needs a number"));
        }
        Ok(value)
    }

    fn parse_atom(&mut self, depth: u32) -> Result<Ast, PatternUnsupported> {
        let Some((offset, ch)) = self.bump() else {
            return Err(PatternUnsupported {
                offset: 0,
                reason: "pattern ends where an atom was expected".to_string(),
            });
        };
        match ch {
            '(' => {
                let inner = self.parse_alt(depth.saturating_add(1))?;
                if self.peek().map(|(_, ch)| ch) != Some(')') {
                    return Err(PatternUnsupported {
                        offset,
                        reason: "unclosed group".to_string(),
                    });
                }
                self.bump();
                Ok(inner)
            }
            '[' => self.parse_class(offset),
            '.' => Ok(Ast::Any),
            '\\' => {
                let Some((escape_offset, escaped)) = self.bump() else {
                    return Err(PatternUnsupported {
                        offset,
                        reason: "trailing backslash".to_string(),
                    });
                };
                match escaped {
                    'n' => Ok(Ast::Char('\n')),
                    'r' => Ok(Ast::Char('\r')),
                    't' => Ok(Ast::Char('\t')),
                    '.' | '\\' | '?' | '*' | '+' | '{' | '}' | '(' | ')' | '[' | ']' | '|'
                    | '^' | '$' | '-' => Ok(Ast::Char(escaped)),
                    'p' | 'P' | 'd' | 'D' | 'w' | 'W' | 's' | 'S' | 'i' | 'I' | 'c' | 'C' => {
                        Err(PatternUnsupported {
                            offset: escape_offset,
                            reason: "multi-character escape is outside the subset".to_string(),
                        })
                    }
                    _ => Err(PatternUnsupported {
                        offset: escape_offset,
                        reason: "unknown escape".to_string(),
                    }),
                }
            }
            '?' | '*' | '+' | '{' | '}' | ']' | '|' => Err(PatternUnsupported {
                offset,
                reason: format!("unexpected `{ch}`"),
            }),
            _ => Ok(Ast::Char(ch)),
        }
    }

    fn parse_class(&mut self, offset: usize) -> Result<Ast, PatternUnsupported> {
        let mut negated = false;
        if self.peek().map(|(_, ch)| ch) == Some('^') {
            self.bump();
            negated = true;
        }
        let mut ranges: Vec<(char, char)> = Vec::new();
        let mut first = true;
        loop {
            let Some((item_offset, ch)) = self.peek() else {
                return Err(PatternUnsupported {
                    offset,
                    reason: "unclosed character class".to_string(),
                });
            };
            if ch == ']' && !first {
                self.bump();
                break;
            }
            if ch == '-'
                && self
                    .chars
                    .get(self.index.saturating_add(1))
                    .map(|(_, next)| *next)
                    == Some('[')
            {
                return Err(PatternUnsupported {
                    offset: item_offset,
                    reason: "class subtraction is outside the subset".to_string(),
                });
            }
            first = false;
            let low = self.parse_class_char(item_offset)?;
            if self.peek().map(|(_, ch)| ch) == Some('-')
                && self
                    .chars
                    .get(self.index.saturating_add(1))
                    .map(|(_, ch)| *ch)
                    != Some(']')
                && self.chars.get(self.index.saturating_add(1)).is_some()
            {
                self.bump();
                let Some((high_offset, _)) = self.peek() else {
                    return Err(PatternUnsupported {
                        offset: item_offset,
                        reason: "character range has no upper bound".to_string(),
                    });
                };
                let high = self.parse_class_char(high_offset)?;
                if high < low {
                    return Err(PatternUnsupported {
                        offset: item_offset,
                        reason: "character range is reversed".to_string(),
                    });
                }
                ranges.push((low, high));
            } else {
                ranges.push((low, low));
            }
        }
        Ok(Ast::Class { negated, ranges })
    }

    fn parse_class_char(&mut self, offset: usize) -> Result<char, PatternUnsupported> {
        let Some((_, ch)) = self.bump() else {
            return Err(PatternUnsupported {
                offset,
                reason: "unclosed character class".to_string(),
            });
        };
        if ch != '\\' {
            return Ok(ch);
        }
        let Some((escape_offset, escaped)) = self.bump() else {
            return Err(PatternUnsupported {
                offset,
                reason: "trailing backslash".to_string(),
            });
        };
        match escaped {
            'n' => Ok('\n'),
            'r' => Ok('\r'),
            't' => Ok('\t'),
            '.' | '\\' | '?' | '*' | '+' | '{' | '}' | '(' | ')' | '[' | ']' | '|' | '^' | '$'
            | '-' => Ok(escaped),
            'p' | 'P' | 'd' | 'D' | 'w' | 'W' | 's' | 'S' | 'i' | 'I' | 'c' | 'C' => {
                Err(PatternUnsupported {
                    offset: escape_offset,
                    reason: "multi-character escape is outside the subset".to_string(),
                })
            }
            _ => Err(PatternUnsupported {
                offset: escape_offset,
                reason: "unknown escape".to_string(),
            }),
        }
    }
}

struct Compiler {
    states: Vec<State>,
    count: usize,
}

impl Compiler {
    fn add_state(&mut self) -> usize {
        let id = self.states.len();
        self.states.push(State {
            eps: Vec::new(),
            trans: Vec::new(),
        });
        id
    }

    fn check_bound(&mut self) -> Result<(), PatternUnsupported> {
        self.count = self.count.saturating_add(1);
        if self.states.len() > MAX_PATTERN_STATES || self.count > MAX_PATTERN_STATES {
            return Err(PatternUnsupported {
                offset: 0,
                reason: format!("compiled pattern exceeds {MAX_PATTERN_STATES} states"),
            });
        }
        Ok(())
    }

    fn build(&mut self, ast: &Ast, start: usize, end: usize) -> Result<(), PatternUnsupported> {
        self.check_bound()?;
        match ast {
            Ast::Empty => {
                self.states[start].eps.push(end);
            }
            Ast::Char(ch) => {
                self.states[start]
                    .trans
                    .push((Matcher::Set(vec![(*ch, *ch)]), end));
            }
            Ast::Any => {
                self.states[start].trans.push((Matcher::Any, end));
            }
            Ast::Class { negated, ranges } => {
                let matcher = if *negated {
                    Matcher::Set(negate_ranges(ranges))
                } else {
                    Matcher::Set(ranges.clone())
                };
                self.states[start].trans.push((matcher, end));
            }
            Ast::Concat(items) => {
                let mut current = start;
                for (index, item) in items.iter().enumerate() {
                    if index.saturating_add(1) == items.len() {
                        self.build(item, current, end)?;
                    } else {
                        let next = self.add_state();
                        self.build(item, current, next)?;
                        current = next;
                    }
                }
            }
            Ast::Alt(branches) => {
                for branch in branches {
                    let branch_start = self.add_state();
                    let branch_end = self.add_state();
                    self.states[start].eps.push(branch_start);
                    self.build(branch, branch_start, branch_end)?;
                    self.states[branch_end].eps.push(end);
                }
            }
            Ast::Repeat { node, min, max } => {
                let mut current = start;
                for _ in 0..*min {
                    let next = self.add_state();
                    self.build(node, current, next)?;
                    current = next;
                }
                match max {
                    None => {
                        let loop_state = self.add_state();
                        self.states[current].eps.push(loop_state);
                        self.states[loop_state].eps.push(end);
                        let body_start = self.add_state();
                        let body_end = self.add_state();
                        self.states[loop_state].eps.push(body_start);
                        self.build(node, body_start, body_end)?;
                        self.states[body_end].eps.push(loop_state);
                    }
                    Some(max) => {
                        for _ in *min..*max {
                            self.states[current].eps.push(end);
                            let next = self.add_state();
                            self.build(node, current, next)?;
                            current = next;
                        }
                        self.states[current].eps.push(end);
                    }
                }
            }
        }
        Ok(())
    }
}

fn negate_ranges(ranges: &[(char, char)]) -> Vec<(char, char)> {
    let mut sorted = ranges.to_vec();
    sorted.sort();
    let mut out = Vec::new();
    let mut next = '\u{0000}';
    for (low, high) in sorted {
        if low > next {
            let previous = char::from_u32(u32::from(next).saturating_sub(1));
            if let Some(previous) = previous {
                out.push((next, previous));
            }
        }
        if high >= next {
            next = match char::from_u32(u32::from(high).saturating_add(1)) {
                Some(value) => value,
                None => return out,
            };
        }
    }
    if next <= '\u{10ffff}' {
        out.push((next, '\u{10ffff}'));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{Match, Pattern, compile_nfa};

    fn matches(pattern: &str, text: &str) -> bool {
        let compiled = Pattern::compile(pattern, false);
        assert!(compiled.nfa.is_some(), "pattern `{pattern}` should compile");
        compiled.evaluate(text) == Match::Yes
    }

    #[test]
    fn anchoring_is_implicit_at_both_ends() {
        assert!(matches("abc", "abc"));
        assert!(!matches("abc", "xabc"));
        assert!(!matches("abc", "abcx"));
        assert!(matches("a|bc", "bc"));
    }

    #[test]
    fn quantifiers_and_groups_match() {
        assert!(matches("(ab)+c?", "ababc"));
        assert!(matches("a{2,3}", "aaa"));
        assert!(!matches("a{2,3}", "aaaa"));
        assert!(matches("a{2,}", "aaaaa"));
        assert!(matches("a{2}", "aa"));
        assert!(!matches("a{2}", "a"));
    }

    #[test]
    fn classes_support_ranges_and_negation() {
        assert!(matches("[a-c]+", "abcabc"));
        assert!(!matches("[a-c]+", "abd"));
        assert!(matches("[^0-9]+", "abc"));
        assert!(!matches("[^0-9]+", "a1c"));
        assert!(matches("[-a]+", "-a-"));
    }

    #[test]
    fn dot_excludes_line_breaks() {
        assert!(matches("a.c", "abc"));
        assert!(!matches("a.c", "a\nc"));
        assert!(!matches("a.c", "a\rc"));
    }

    #[test]
    fn invert_match_inverts_the_whole_result() {
        let pattern = Pattern::compile("[0-9]+", true);
        assert_eq!(pattern.evaluate("123"), Match::No);
        assert_eq!(pattern.evaluate("abc"), Match::Yes);
    }

    #[test]
    fn unsupported_constructs_are_refused() {
        for source in [r"\p{L}+", r"[a-z-[aeiou]]", r"\d+", "a**"] {
            let pattern = Pattern::compile(source, false);
            assert!(pattern.nfa.is_none(), "`{source}` must be unsupported");
            assert!(pattern.unsupported.is_some());
        }
    }

    #[test]
    fn a_large_repeat_bound_is_refused() {
        assert!(compile_nfa("a{1,2000}").is_err());
    }

    #[test]
    fn the_nfa_never_backtracks() {
        // A pathological backtracking pattern completes quickly under the
        // Thompson simulation.
        let pattern = Pattern::compile("(a+)+b", false);
        let text = "a".repeat(4096);
        assert_eq!(pattern.evaluate(&text), Match::No);
    }
}
