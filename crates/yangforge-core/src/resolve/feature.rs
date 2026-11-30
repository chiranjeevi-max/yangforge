//! `if-feature` evaluation. Features default to disabled.

use crate::error::{DiagCode, Diagnostic};
use crate::resolve::{CompileOptions, DefKind, Program};
use crate::span::Span;
use crate::syntax::Keyword;

/// Enables the requested features and refuses unknown names.
pub(crate) fn enable(program: &mut Program<'_>, options: &CompileOptions) {
    program.enabled.clear();
    for option in &options.features {
        let Some((module_name, feature_name)) = option.split_once(':') else {
            program.diagnostics.push(Diagnostic::error(
                DiagCode::UnknownFeature,
                "compile",
                Span::new(0, 0, 1, 1),
                format!("feature `{option}` must be `module:name`"),
            ));
            continue;
        };
        let Some(module) = program.selected_modules.get(module_name).copied() else {
            program.diagnostics.push(Diagnostic::error(
                DiagCode::UnknownFeature,
                "compile",
                Span::new(0, 0, 1, 1),
                format!("feature `{option}` names an unknown module"),
            ));
            continue;
        };
        let Some(scope_id) = program.top_scope.get(usize::from(module)).copied() else {
            continue;
        };
        let Some(scope) = program
            .scopes
            .get(usize::try_from(scope_id).unwrap_or(usize::MAX))
        else {
            continue;
        };
        if !scope
            .defs
            .contains_key(&(DefKind::Feature, feature_name.to_string()))
        {
            program.diagnostics.push(Diagnostic::error(
                DiagCode::UnknownFeature,
                "compile",
                Span::new(0, 0, 1, 1),
                format!("module `{module_name}` has no feature `{feature_name}`"),
            ));
            continue;
        }
        program.enabled.insert((module, feature_name.to_string()));
    }
}

/// Evaluates every `if-feature` directly under `statement`.
pub(crate) fn evaluate_all(
    program: &Program<'_>,
    unit: u16,
    statement: &crate::syntax::Statement,
) -> Result<bool, Diagnostic> {
    for child in statement.children_of(Keyword::IfFeature) {
        let Some(expression) = child.argument() else {
            continue;
        };
        if !evaluate(program, unit, expression, child.span)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Evaluates one `if-feature` expression.
pub(crate) fn evaluate(
    program: &Program<'_>,
    unit: u16,
    expression: &str,
    span: Span,
) -> Result<bool, Diagnostic> {
    let mut parser = Parser {
        tokens: tokenize(expression, span)?,
        index: 0,
        program,
        unit,
        span,
    };
    let value = parser.parse_or(0)?;
    if parser.peek().is_some() {
        return Err(parser.error("unexpected trailing token"));
    }
    Ok(value)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Name(String),
    And,
    Or,
    Not,
    LParen,
    RParen,
}

fn tokenize(expression: &str, span: Span) -> Result<Vec<Token>, Diagnostic> {
    let mut tokens = Vec::new();
    let mut chars = expression.char_indices().peekable();
    while let Some((_, ch)) = chars.next() {
        match ch {
            ' ' | '\t' | '\n' | '\r' => {}
            '(' => tokens.push(Token::LParen),
            ')' => tokens.push(Token::RParen),
            _ if ch.is_ascii_alphabetic() || ch == '_' => {
                let mut name = String::new();
                name.push(ch);
                while let Some((_, next)) = chars.peek() {
                    if next.is_ascii_alphanumeric() || matches!(next, '_' | '-' | '.' | ':') {
                        name.push(*next);
                        chars.next();
                    } else {
                        break;
                    }
                }
                match name.as_str() {
                    "and" => tokens.push(Token::And),
                    "or" => tokens.push(Token::Or),
                    "not" => tokens.push(Token::Not),
                    _ => tokens.push(Token::Name(name)),
                }
            }
            _ => {
                return Err(Diagnostic::error(
                    DiagCode::InvalidArgument,
                    "if-feature",
                    span,
                    format!("unexpected character `{ch}` in an if-feature expression"),
                ));
            }
        }
    }
    Ok(tokens)
}

struct Parser<'a, 'b> {
    tokens: Vec<Token>,
    index: usize,
    program: &'b Program<'a>,
    unit: u16,
    span: Span,
}

impl Parser<'_, '_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.index)
    }

    fn bump(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.index).cloned()?;
        self.index = self.index.saturating_add(1);
        Some(token)
    }

    fn error(&self, message: &str) -> Diagnostic {
        Diagnostic::error(
            DiagCode::InvalidArgument,
            self.program.filename(self.unit),
            self.span,
            message,
        )
    }

    fn parse_or(&mut self, depth: u32) -> Result<bool, Diagnostic> {
        self.check_depth(depth)?;
        let mut value = self.parse_and(depth)?;
        while self.peek() == Some(&Token::Or) {
            self.bump();
            let right = self.parse_and(depth)?;
            value = value || right;
        }
        Ok(value)
    }

    fn parse_and(&mut self, depth: u32) -> Result<bool, Diagnostic> {
        self.check_depth(depth)?;
        let mut value = self.parse_unary(depth)?;
        while self.peek() == Some(&Token::And) {
            self.bump();
            let right = self.parse_unary(depth)?;
            value = value && right;
        }
        Ok(value)
    }

    fn parse_unary(&mut self, depth: u32) -> Result<bool, Diagnostic> {
        self.check_depth(depth)?;
        match self.bump() {
            Some(Token::Not) => Ok(!self.parse_unary(depth.saturating_add(1))?),
            Some(Token::LParen) => {
                let value = self.parse_or(depth.saturating_add(1))?;
                if self.peek() != Some(&Token::RParen) {
                    return Err(self.error("unclosed if-feature group"));
                }
                self.bump();
                Ok(value)
            }
            Some(Token::Name(name)) => self.feature(&name),
            _ => Err(self.error("expected a feature name")),
        }
    }

    fn feature(&self, name: &str) -> Result<bool, Diagnostic> {
        let (module, local) = match name.split_once(':') {
            Some((prefix, local)) => {
                let Some(target) = self.program.resolve_prefix(self.unit, prefix) else {
                    return Err(Diagnostic::error(
                        DiagCode::UnknownPrefix,
                        self.program.filename(self.unit),
                        self.span,
                        format!("unknown prefix `{prefix}` in if-feature"),
                    ));
                };
                (self.program.module_of(target), local)
            }
            None => (self.program.module_of(self.unit), name),
        };
        let Some(scope_id) = self.program.top_scope.get(usize::from(module)).copied() else {
            return Err(self.unknown_feature(name));
        };
        let Some(scope) = self
            .program
            .scopes
            .get(usize::try_from(scope_id).unwrap_or(usize::MAX))
        else {
            return Err(self.unknown_feature(name));
        };
        if !scope
            .defs
            .contains_key(&(DefKind::Feature, local.to_string()))
        {
            return Err(self.unknown_feature(name));
        }
        Ok(self.program.enabled.contains(&(module, local.to_string())))
    }

    fn unknown_feature(&self, name: &str) -> Diagnostic {
        Diagnostic::error(
            DiagCode::UnknownFeature,
            self.program.filename(self.unit),
            self.span,
            format!("if-feature names unknown feature `{name}`"),
        )
    }

    fn check_depth(&self, depth: u32) -> Result<(), Diagnostic> {
        if depth > 32 {
            Err(Diagnostic::error(
                DiagCode::IfFeatureDepth,
                self.program.filename(self.unit),
                self.span,
                "if-feature expression exceeds the 32-level limit",
            ))
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Token, tokenize};
    use crate::span::Span;

    #[test]
    fn a_feature_expression_tokenizes_in_precedence_order() {
        let tokens = tokenize("a and not (b or c)", Span::new(0, 18, 1, 1)).expect("tokens");
        assert_eq!(
            tokens,
            vec![
                Token::Name("a".to_string()),
                Token::And,
                Token::Not,
                Token::LParen,
                Token::Name("b".to_string()),
                Token::Or,
                Token::Name("c".to_string()),
                Token::RParen,
            ]
        );
    }

    #[test]
    fn an_unsupported_operator_is_a_typed_error() {
        let error = tokenize("a && b", Span::new(0, 6, 1, 1)).expect_err("operator");
        assert_eq!(error.code, crate::error::DiagCode::InvalidArgument);
        assert!(error.message.contains('&'), "{}", error.message);
    }
}
