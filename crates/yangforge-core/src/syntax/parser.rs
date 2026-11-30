//! Recursive-descent parser for YANG 1.1.
//!
//! The parser reads one module, checks every statement against the keyword
//! table in [`crate::syntax::statement`], enforces the statement and nesting
//! bounds, and returns either a [`Module`] or the diagnostics that rejected it.
//! Every recursion has the 64-level statement cap; the AST walk and digest are
//! iterative.

use crate::error::{DiagCode, Diagnostic};
use crate::limits::{
    MAX_ARGUMENT_BYTES, MAX_DIAGNOSTICS_PER_MODULE, MAX_MODULE_BYTES, MAX_STATEMENT_DEPTH,
    MAX_STATEMENTS_PER_MODULE,
};
use crate::span::{Position, Span, position_at};
use crate::syntax::ast::{
    Definition, Import, Include, Module, ModuleKind, Revision, Statement, ast_digest,
};
use crate::syntax::diag::{Diagnostics, ParseReport};
use crate::syntax::lexer::Lexer;
use crate::syntax::statement::{
    self, ArgRule, BodyRule, Context, Keyword, MaxOccurs, child_context, deviate_allows,
    is_identifier, is_identifier_ref, spec, type_allows,
};
use crate::syntax::token::{Token, TokenKind};

/// Parses a module from UTF-8 text.
pub fn parse_module(source_name: &str, text: &str) -> ParseReport {
    let mut parser = Parser::new(source_name, text);
    parser.parse()
}

/// Parses a module from bytes, validating UTF-8 and the byte-order mark first.
pub fn parse_module_bytes(source_name: &str, bytes: &[u8]) -> ParseReport {
    if bytes.len() > MAX_MODULE_BYTES {
        let mut diagnostics = Diagnostics::new(MAX_DIAGNOSTICS_PER_MODULE);
        diagnostics.push(Diagnostic::error(
            DiagCode::InputTooLarge,
            source_name,
            Span::empty(Position::START),
            format!(
                "module is {} bytes; the limit is {MAX_MODULE_BYTES}",
                bytes.len()
            ),
        ));
        return ParseReport::new(None, diagnostics);
    }
    if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
        let mut diagnostics = Diagnostics::new(MAX_DIAGNOSTICS_PER_MODULE);
        diagnostics.push(Diagnostic::error(
            DiagCode::Bom,
            source_name,
            Span::empty(Position::START),
            "a module must not start with a UTF-8 byte-order mark",
        ));
        return ParseReport::new(None, diagnostics);
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => parse_module(source_name, text),
        Err(error) => {
            let offset = error.valid_up_to();
            let position = match std::str::from_utf8(bytes.get(..offset).unwrap_or_default()) {
                Ok(prefix) => position_at(prefix, offset),
                Err(_) => Position::START,
            };
            let invalid_len = error.error_len().unwrap_or(1);
            let end = offset.saturating_add(invalid_len);
            let span = Span::new(
                position.offset,
                u32::try_from(end).unwrap_or(u32::MAX),
                position.line,
                position.column,
            );
            let mut diagnostics = Diagnostics::new(MAX_DIAGNOSTICS_PER_MODULE);
            diagnostics.push(Diagnostic::error(
                DiagCode::InvalidUtf8,
                source_name,
                span,
                "module text is not valid UTF-8",
            ));
            ParseReport::new(None, diagnostics)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BodyEnd {
    Closed(Span),
    Eof,
}

struct ArgumentValue {
    value: String,
    span: Span,
}

struct Parser<'a> {
    source_name: String,
    lexer: Lexer<'a>,
    current: Token<'a>,
    diagnostics: Diagnostics,
    statements: u64,
    next_id: u32,
    fatal: bool,
}

impl<'a> Parser<'a> {
    fn new(source_name: &str, source: &'a str) -> Self {
        let mut lexer = Lexer::new(source);
        let mut diagnostics = Diagnostics::new(MAX_DIAGNOSTICS_PER_MODULE);
        let current = match lexer.next_token() {
            Ok(token) => token,
            Err(error) => {
                diagnostics.push(error.into_diagnostic(source_name));
                Token::new(TokenKind::Eof, Span::empty(Position::START))
            }
        };
        let fatal = diagnostics.has_errors();
        Self {
            source_name: source_name.to_string(),
            lexer,
            current,
            diagnostics,
            statements: 0,
            next_id: 1,
            fatal,
        }
    }

    fn parse(&mut self) -> ParseReport {
        if self.fatal {
            return ParseReport::new(None, self.diagnostics.clone());
        }
        let Some(root_word) = self.current.word() else {
            self.error(
                DiagCode::ExpectedModule,
                self.current.span,
                format!(
                    "expected `module` or `submodule`, found {}",
                    self.current.describe()
                ),
            );
            return self.report(None);
        };
        let kind = match root_word {
            "module" => ModuleKind::Module,
            "submodule" => ModuleKind::Submodule,
            _ => {
                self.error(
                    DiagCode::ExpectedModule,
                    self.current.span,
                    format!("expected `module` or `submodule`, found `{root_word}`"),
                );
                return self.report(None);
            }
        };
        let root_keyword = if matches!(kind, ModuleKind::Module) {
            Keyword::Module
        } else {
            Keyword::Submodule
        };
        let root_span = self.current.span;
        self.advance();
        let argument = self.parse_argument(root_keyword, ArgRule::Identifier);
        if self.fatal {
            return self.report(None);
        }
        let Some(argument) = argument else {
            return self.report(None);
        };
        if !matches!(self.current.kind, TokenKind::LBrace) {
            self.error(
                DiagCode::ExpectedBrace,
                self.current.span,
                format!(
                    "expected `{{` after the module name, found {}",
                    self.current.describe()
                ),
            );
            return self.report(None);
        }
        self.advance();
        let (children, end) =
            self.parse_body(1, Context::Root, root_keyword, root_span, None, true);
        if self.fatal {
            return self.report(None);
        }
        let BodyEnd::Closed(close_span) = end else {
            return self.report(None);
        };
        if !self.current.is_eof() {
            self.error(
                DiagCode::TrailingTokens,
                self.current.span,
                format!(
                    "tokens after the module's closing `}}`, starting with {}",
                    self.current.describe()
                ),
            );
            while !self.current.is_eof() {
                self.advance();
                if self.fatal {
                    break;
                }
            }
        }
        self.check_required(root_keyword, &children, root_span);
        let root = Statement {
            id: 0,
            keyword: root_keyword,
            extension_name: None,
            argument: Some(argument.value.clone()),
            argument_span: Some(argument.span),
            children,
            span: root_span.join(close_span),
        };
        let module = build_module(kind, argument.value, root);
        if self.diagnostics.has_errors() {
            return self.report(None);
        }
        let yang_version = module.yang_version.clone();
        let version_span = match yang_version.as_deref() {
            Some("1") => module
                .root
                .child(Keyword::YangVersion)
                .map_or(root_span, |statement| statement.span),
            _ => root_span,
        };
        match yang_version.as_deref() {
            Some("1") => self.info(
                DiagCode::LegacyYangVersion,
                version_span,
                "`yang-version 1` loads with YANG 1.1 semantics",
            ),
            None => self.info(
                DiagCode::LegacyYangVersion,
                version_span,
                "no `yang-version` statement; YANG 1.1 semantics apply",
            ),
            Some(_) => {}
        }
        self.report(Some(module))
    }

    fn report(&mut self, module: Option<Module>) -> ParseReport {
        let diagnostics = std::mem::replace(
            &mut self.diagnostics,
            Diagnostics::new(MAX_DIAGNOSTICS_PER_MODULE),
        );
        ParseReport::new(module, diagnostics)
    }

    fn parse_body(
        &mut self,
        depth: u32,
        context: Context,
        parent: Keyword,
        parent_span: Span,
        parent_argument: Option<&str>,
        root_body: bool,
    ) -> (Vec<Statement>, BodyEnd) {
        let mut children: Vec<Statement> = Vec::new();
        let mut seen: Vec<(Keyword, Span)> = Vec::new();
        let mut index = 0u64;
        loop {
            if self.fatal {
                return (children, BodyEnd::Eof);
            }
            match &self.current.kind {
                TokenKind::RBrace => {
                    let span = self.current.span;
                    self.advance();
                    return (children, BodyEnd::Closed(span));
                }
                TokenKind::Eof => {
                    self.error(
                        DiagCode::MissingClosingBrace,
                        self.current.span,
                        "end of file inside a statement body",
                    );
                    self.fatal = true;
                    return (children, BodyEnd::Eof);
                }
                _ => {}
            }
            let Some(statement) = self.parse_statement(
                depth,
                context,
                parent,
                parent_span,
                parent_argument,
                &mut seen,
            ) else {
                if self.fatal {
                    return (children, BodyEnd::Eof);
                }
                if matches!(self.current.kind, TokenKind::RBrace | TokenKind::Eof) {
                    continue;
                }
                continue;
            };
            if root_body
                && statement.keyword == Keyword::YangVersion
                && index > 0
                && let Some(first) = children.first()
            {
                self.error_with_related(
                    DiagCode::YangVersionNotFirst,
                    statement.span,
                    "`yang-version` must be the first statement in the module body",
                    first.span,
                );
            }
            children.push(statement);
            index = index.saturating_add(1);
        }
    }

    fn parse_statement(
        &mut self,
        depth: u32,
        context: Context,
        parent: Keyword,
        parent_span: Span,
        parent_argument: Option<&str>,
        seen: &mut Vec<(Keyword, Span)>,
    ) -> Option<Statement> {
        let keyword_span = self.current.span;
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let Some(text) = self.current.word() else {
            match &self.current.kind {
                TokenKind::RBrace | TokenKind::Eof => return None,
                _ => {
                    self.error(
                        DiagCode::ExpectedKeyword,
                        self.current.span,
                        format!(
                            "expected a statement keyword, found {}",
                            self.current.describe()
                        ),
                    );
                    self.advance();
                    return None;
                }
            }
        };
        let (keyword, extension_name, opaque) = classify_keyword(text, keyword_span, self);
        if self.fatal {
            return None;
        }
        self.statements = self.statements.saturating_add(1);
        if self.statements > MAX_STATEMENTS_PER_MODULE {
            self.error(
                DiagCode::StatementCount,
                keyword_span,
                format!("module exceeds the {MAX_STATEMENTS_PER_MODULE}-statement limit"),
            );
            self.fatal = true;
            return None;
        }
        let child_spec = spec(keyword);
        let opaque_parent = parent == Keyword::Prefixed;
        if !opaque && !opaque_parent {
            let context_bit = 1u64 << (context as u32);
            let mut allowed = child_spec.contexts & context_bit != 0;
            if parent == Keyword::Module && keyword == Keyword::BelongsTo {
                allowed = false;
            }
            if parent == Keyword::Submodule
                && matches!(keyword, Keyword::Namespace | Keyword::Prefix)
            {
                allowed = false;
            }
            if context == Context::Type && !type_allows(parent_argument, keyword) {
                allowed = false;
            }
            if context == Context::Deviate && !deviate_allows(parent_argument, keyword) {
                allowed = false;
            }
            if !allowed {
                self.error_with_related(
                    DiagCode::StatementNotAllowed,
                    keyword_span,
                    format!(
                        "`{}` is not allowed under `{}`",
                        keyword_text(keyword, extension_name.as_deref()),
                        keyword_text(parent, None)
                    ),
                    parent_span,
                );
            } else if statement::max_occurs(keyword, context) == MaxOccurs::Once {
                if let Some((_, first)) = seen
                    .iter()
                    .find(|(seen_keyword, _)| *seen_keyword == keyword)
                {
                    self.error_with_related(
                        DiagCode::DuplicateSubstatement,
                        keyword_span,
                        format!(
                            "`{}` may appear once under `{}`",
                            keyword.as_str(),
                            keyword_text(parent, None)
                        ),
                        *first,
                    );
                } else {
                    seen.push((keyword, keyword_span));
                }
            }
        }
        self.advance();
        if self.fatal {
            return None;
        }
        let argument = self.parse_argument(keyword, child_spec.argument);
        if self.fatal {
            return None;
        }
        let argument_value = argument.as_ref().map(|value| value.value.as_str());
        let argument_span = argument.as_ref().map(|value| value.span);
        let mut children: Vec<Statement> = Vec::new();
        let mut span = keyword_span;
        match &self.current.kind {
            TokenKind::Semicolon => {
                let end = self.current.span;
                self.advance();
                span = keyword_span.join(end);
            }
            TokenKind::LBrace => {
                let brace_span = self.current.span;
                if child_spec.body == BodyRule::Never && !opaque {
                    self.error(
                        DiagCode::UnexpectedBody,
                        brace_span,
                        format!(
                            "`{}` does not take a body",
                            keyword_text(keyword, extension_name.as_deref())
                        ),
                    );
                    if let Some(end) = self.skip_balanced_body() {
                        span = keyword_span.join(end);
                    }
                    return Some(Statement {
                        id,
                        keyword,
                        extension_name,
                        argument: argument.map(|value| value.value),
                        argument_span,
                        children,
                        span,
                    });
                }
                let next_depth = depth.saturating_add(1);
                if next_depth > MAX_STATEMENT_DEPTH {
                    self.error(
                        DiagCode::StatementDepth,
                        keyword_span,
                        format!("statement nesting exceeds the {MAX_STATEMENT_DEPTH}-level limit"),
                    );
                    self.fatal = true;
                    return None;
                }
                self.advance();
                if self.fatal {
                    return None;
                }
                let body_context = if opaque {
                    Context::Nowhere
                } else {
                    child_context(keyword)
                };
                let (parsed, end) = self.parse_body(
                    next_depth,
                    body_context,
                    keyword,
                    keyword_span,
                    argument_value,
                    false,
                );
                if self.fatal {
                    return None;
                }
                let BodyEnd::Closed(close_span) = end else {
                    return None;
                };
                children = parsed;
                span = keyword_span.join(close_span);
            }
            _ => {
                self.error(
                    DiagCode::MissingTerminator,
                    self.current.span,
                    format!(
                        "expected `;` or `{{` after `{}`, found {}",
                        keyword_text(keyword, extension_name.as_deref()),
                        self.current.describe()
                    ),
                );
                if let Some(end) = self.recover_terminator() {
                    span = keyword_span.join(end);
                }
            }
        }
        if !opaque {
            self.check_required(keyword, &children, keyword_span);
            self.check_type_required(
                keyword,
                argument_value.unwrap_or(""),
                &children,
                keyword_span,
            );
            self.check_key_leaves(keyword, &children);
        }
        Some(Statement {
            id,
            keyword,
            extension_name,
            argument: argument.map(|value| value.value),
            argument_span,
            children,
            span,
        })
    }

    fn recover_terminator(&mut self) -> Option<Span> {
        loop {
            match &self.current.kind {
                TokenKind::Semicolon => {
                    let span = self.current.span;
                    self.advance();
                    return Some(span);
                }
                TokenKind::RBrace | TokenKind::Eof => return None,
                TokenKind::LBrace => return self.skip_balanced_body(),
                _ => {
                    self.advance();
                    if self.fatal {
                        return None;
                    }
                }
            }
        }
    }

    fn skip_balanced_body(&mut self) -> Option<Span> {
        let mut depth = 0u32;
        loop {
            match &self.current.kind {
                TokenKind::LBrace => {
                    depth = depth.saturating_add(1);
                    self.advance();
                }
                TokenKind::RBrace => {
                    let span = self.current.span;
                    depth = depth.saturating_sub(1);
                    self.advance();
                    if depth == 0 {
                        return Some(span);
                    }
                }
                TokenKind::Eof => {
                    self.error(
                        DiagCode::MissingClosingBrace,
                        self.current.span,
                        "end of file inside a statement body",
                    );
                    self.fatal = true;
                    return None;
                }
                _ => {
                    self.advance();
                }
            }
            if self.fatal {
                return None;
            }
        }
    }

    fn parse_argument(&mut self, keyword: Keyword, rule: ArgRule) -> Option<ArgumentValue> {
        let start = self.current.span;
        let (value, span) = match &self.current.kind {
            TokenKind::Semicolon | TokenKind::LBrace => {
                if !matches!(rule, ArgRule::Forbidden | ArgRule::Optional) {
                    self.error(
                        DiagCode::MissingArgument,
                        start,
                        format!("`{}` requires an argument", keyword_text(keyword, None)),
                    );
                }
                return None;
            }
            TokenKind::Quoted(_) => {
                let quoted = self.current.quoted()?;
                let mut value = quoted.value.to_string();
                let mut span = self.current.span;
                self.advance();
                while matches!(&self.current.kind, TokenKind::Plus) {
                    let plus_span = self.current.span;
                    self.advance();
                    if matches!(&self.current.kind, TokenKind::Quoted(_)) {
                        let Some(quoted) = self.current.quoted() else {
                            break;
                        };
                        let text = quoted.value.to_string();
                        let token_span = self.current.span;
                        self.advance();
                        value.push_str(&text);
                        span = span.join(token_span);
                    } else if let Some(word) = self.current.word() {
                        let text = word.to_string();
                        let token_span = self.current.span;
                        self.error(
                            DiagCode::UnquotedConcat,
                            plus_span,
                            "concatenation operands must both be quoted strings",
                        );
                        self.advance();
                        value.push_str(&text);
                        span = span.join(token_span);
                    } else {
                        self.error(
                            DiagCode::UnterminatedConcat,
                            plus_span,
                            "`+` has no right-hand quoted operand",
                        );
                        break;
                    }
                    if self.fatal {
                        return None;
                    }
                }
                (value, span)
            }
            TokenKind::Word(_) => {
                let word = self.current.word()?;
                let mut value = word.to_string();
                let mut span = self.current.span;
                self.advance();
                if matches!(&self.current.kind, TokenKind::Plus) {
                    let plus_span = self.current.span;
                    self.error(
                        DiagCode::UnquotedConcat,
                        plus_span,
                        "concatenation operands must both be quoted strings",
                    );
                    self.advance();
                    if matches!(&self.current.kind, TokenKind::Quoted(_)) {
                        if let Some(quoted) = self.current.quoted() {
                            let text = quoted.value.to_string();
                            let token_span = self.current.span;
                            self.advance();
                            value.push_str(&text);
                            span = span.join(token_span);
                        }
                    } else if let Some(word) = self.current.word() {
                        let text = word.to_string();
                        let token_span = self.current.span;
                        self.advance();
                        value.push_str(&text);
                        span = span.join(token_span);
                    }
                }
                (value, span)
            }
            TokenKind::Plus => {
                self.error(
                    DiagCode::ExpectedString,
                    start,
                    "`+` cannot start an argument",
                );
                self.advance();
                if matches!(&self.current.kind, TokenKind::Quoted(_)) {
                    let quoted = self.current.quoted()?;
                    let value = quoted.value.to_string();
                    let span = self.current.span;
                    self.advance();
                    (value, span)
                } else {
                    return None;
                }
            }
            TokenKind::RBrace | TokenKind::Eof => {
                if !matches!(rule, ArgRule::Forbidden | ArgRule::Optional) {
                    self.error(
                        DiagCode::MissingArgument,
                        start,
                        format!("`{}` requires an argument", keyword_text(keyword, None)),
                    );
                }
                return None;
            }
        };
        if value.len() > MAX_ARGUMENT_BYTES {
            self.error(
                DiagCode::ArgumentTooLong,
                span,
                format!("argument exceeds the {MAX_ARGUMENT_BYTES}-byte limit"),
            );
        }
        if matches!(rule, ArgRule::Forbidden) {
            self.error(
                DiagCode::UnexpectedArgument,
                span,
                format!(
                    "`{}` does not take an argument",
                    keyword_text(keyword, None)
                ),
            );
        } else if !matches!(rule, ArgRule::Optional)
            && let Err(expectation) = rule.validate(&value)
        {
            self.error(
                DiagCode::InvalidArgument,
                span,
                format!(
                    "invalid argument for `{}`: {expectation}",
                    keyword_text(keyword, None)
                ),
            );
        }
        Some(ArgumentValue { value, span })
    }

    fn check_required(&mut self, keyword: Keyword, children: &[Statement], span: Span) {
        match keyword {
            Keyword::Leaf | Keyword::LeafList | Keyword::Typedef => {
                if !children.iter().any(|child| child.keyword == Keyword::Type) {
                    self.error(
                        DiagCode::MissingSubstatement,
                        span,
                        format!(
                            "`{}` requires exactly one `type` statement",
                            keyword.as_str()
                        ),
                    );
                }
            }
            Keyword::Import => {
                if !children
                    .iter()
                    .any(|child| child.keyword == Keyword::Prefix)
                {
                    self.error(
                        DiagCode::MissingSubstatement,
                        span,
                        "`import` requires a `prefix` statement",
                    );
                }
            }
            Keyword::Module => {
                for required in [Keyword::Namespace, Keyword::Prefix] {
                    if !children.iter().any(|child| child.keyword == required) {
                        self.error(
                            DiagCode::MissingSubstatement,
                            span,
                            format!("`module` requires a `{}` statement", required.as_str()),
                        );
                    }
                }
            }
            Keyword::Submodule => {
                if !children
                    .iter()
                    .any(|child| child.keyword == Keyword::BelongsTo)
                {
                    self.error(
                        DiagCode::MissingSubstatement,
                        span,
                        "`submodule` requires a `belongs-to` statement",
                    );
                }
            }
            Keyword::Deviation
                if !children
                    .iter()
                    .any(|child| child.keyword == Keyword::Deviate) =>
            {
                self.error(
                    DiagCode::MissingSubstatement,
                    span,
                    "`deviation` requires at least one `deviate` statement",
                );
            }
            _ => {}
        }
    }

    fn check_type_required(
        &mut self,
        keyword: Keyword,
        argument: &str,
        children: &[Statement],
        span: Span,
    ) {
        if keyword != Keyword::Type {
            return;
        }
        let required = match argument {
            "leafref" => Some((Keyword::Path, "`type leafref` requires a `path` statement")),
            "decimal64" => Some((
                Keyword::FractionDigits,
                "`type decimal64` requires a `fraction-digits` statement",
            )),
            "enumeration" => Some((
                Keyword::Enum,
                "`type enumeration` requires at least one `enum` statement",
            )),
            "bits" => Some((
                Keyword::Bit,
                "`type bits` requires at least one `bit` statement",
            )),
            "union" => Some((
                Keyword::Type,
                "`type union` requires at least one member `type` statement",
            )),
            "identityref" => Some((
                Keyword::Base,
                "`type identityref` requires at least one `base` statement",
            )),
            _ => None,
        };
        if let Some((required_keyword, message)) = required
            && !children
                .iter()
                .any(|child| child.keyword == required_keyword)
        {
            self.error(DiagCode::MissingSubstatement, span, message);
        }
    }

    fn check_key_leaves(&mut self, keyword: Keyword, children: &[Statement]) {
        if keyword != Keyword::List {
            return;
        }
        let Some(key) = children.iter().find(|child| child.keyword == Keyword::Key) else {
            return;
        };
        let Some(argument) = key.argument() else {
            return;
        };
        let key_names: Vec<&str> = argument.split_whitespace().collect();
        for child in children {
            if child.keyword != Keyword::Leaf {
                continue;
            }
            let Some(name) = child.argument() else {
                continue;
            };
            if !key_names.contains(&name) {
                continue;
            }
            for restriction in [Keyword::When, Keyword::IfFeature] {
                if let Some(found) = child.child(restriction) {
                    self.error_with_related(
                        DiagCode::KeyLeafRestriction,
                        found.span,
                        format!(
                            "key leaf `{name}` must not carry `{}`",
                            restriction.as_str()
                        ),
                        child.span,
                    );
                }
            }
        }
    }

    fn error(&mut self, code: DiagCode, span: Span, message: impl Into<String>) {
        let diagnostic = Diagnostic::error(code, &self.source_name, span, message);
        self.record(diagnostic);
    }

    fn error_with_related(
        &mut self,
        code: DiagCode,
        span: Span,
        message: impl Into<String>,
        related: Span,
    ) {
        let diagnostic =
            Diagnostic::error(code, &self.source_name, span, message).with_related(related);
        self.record(diagnostic);
    }

    fn info(&mut self, code: DiagCode, span: Span, message: impl Into<String>) {
        let diagnostic = Diagnostic::info(code, &self.source_name, span, message);
        let _ = self.diagnostics.push(diagnostic);
    }

    fn record(&mut self, diagnostic: Diagnostic) {
        if !self.diagnostics.push(diagnostic) {
            self.fatal = true;
        }
        if self.diagnostics.is_full() {
            self.fatal = true;
        }
    }

    fn advance(&mut self) {
        match self.lexer.next_token() {
            Ok(token) => self.current = token,
            Err(error) => {
                let diagnostic = error.into_diagnostic(&self.source_name);
                let _ = self.diagnostics.push(diagnostic);
                self.fatal = true;
                self.current = Token::new(TokenKind::Eof, Span::empty(self.lexer.position()));
            }
        }
    }
}

fn classify_keyword(
    text: &str,
    span: Span,
    parser: &mut Parser<'_>,
) -> (Keyword, Option<Box<str>>, bool) {
    if text.contains(':') {
        if is_identifier_ref(text) {
            return (Keyword::Prefixed, Some(text.into()), true);
        }
        parser.error(
            DiagCode::InvalidIdentifier,
            span,
            format!("invalid prefixed identifier `{text}`"),
        );
        return (Keyword::Prefixed, Some(text.into()), true);
    }
    if !is_identifier(text) {
        parser.error(
            DiagCode::InvalidIdentifier,
            span,
            format!("invalid identifier `{text}`"),
        );
        return (Keyword::Prefixed, Some(text.into()), true);
    }
    match Keyword::from_text(text) {
        Some(keyword) => (keyword, None, false),
        None => {
            parser.error(
                DiagCode::UnknownKeyword,
                span,
                format!("unknown keyword `{text}`"),
            );
            (Keyword::Prefixed, Some(text.into()), true)
        }
    }
}

fn keyword_text(keyword: Keyword, extension_name: Option<&str>) -> &str {
    extension_name.map_or_else(|| keyword.as_str(), |name| name)
}

fn build_module(kind: ModuleKind, name: String, root: Statement) -> Module {
    let mut yang_version = None;
    let mut namespace = None;
    let mut prefix = None;
    let mut belongs_to = None;
    let mut imports = Vec::new();
    let mut includes = Vec::new();
    let mut revisions = Vec::new();
    let mut features = Vec::new();
    let mut typedefs = Vec::new();
    let mut groupings = Vec::new();
    let mut identities = Vec::new();
    for statement in &root.children {
        match statement.keyword {
            Keyword::YangVersion => {
                if yang_version.is_none() {
                    yang_version = statement.argument().map(str::to_string);
                }
            }
            Keyword::Namespace => {
                if namespace.is_none() {
                    namespace = statement.argument().map(str::to_string);
                }
            }
            Keyword::Prefix => {
                if prefix.is_none() {
                    prefix = statement.argument().map(str::to_string);
                }
            }
            Keyword::BelongsTo => {
                if belongs_to.is_none() {
                    belongs_to = statement.argument().map(str::to_string);
                }
            }
            Keyword::Import => {
                if let Some(module) = statement.argument() {
                    imports.push(Import {
                        module: module.to_string(),
                        prefix: statement
                            .child(Keyword::Prefix)
                            .and_then(Statement::argument)
                            .map(str::to_string),
                        revision: statement
                            .child(Keyword::RevisionDate)
                            .and_then(Statement::argument)
                            .map(str::to_string),
                        span: statement.span,
                    });
                }
            }
            Keyword::Include => {
                if let Some(submodule) = statement.argument() {
                    includes.push(Include {
                        submodule: submodule.to_string(),
                        revision: statement
                            .child(Keyword::RevisionDate)
                            .and_then(Statement::argument)
                            .map(str::to_string),
                        span: statement.span,
                    });
                }
            }
            Keyword::Revision => {
                if let Some(date) = statement.argument() {
                    revisions.push(Revision {
                        date: date.to_string(),
                        description: statement
                            .child(Keyword::Description)
                            .and_then(Statement::argument)
                            .map(str::to_string),
                        reference: statement
                            .child(Keyword::Reference)
                            .and_then(Statement::argument)
                            .map(str::to_string),
                        span: statement.span,
                    });
                }
            }
            Keyword::Feature => {
                if let Some(name) = statement.argument() {
                    features.push(Definition {
                        name: name.to_string(),
                        span: statement.span,
                    });
                }
            }
            Keyword::Typedef => {
                if let Some(name) = statement.argument() {
                    typedefs.push(Definition {
                        name: name.to_string(),
                        span: statement.span,
                    });
                }
            }
            Keyword::Grouping => {
                if let Some(name) = statement.argument() {
                    groupings.push(Definition {
                        name: name.to_string(),
                        span: statement.span,
                    });
                }
            }
            Keyword::Identity => {
                if let Some(name) = statement.argument() {
                    identities.push(Definition {
                        name: name.to_string(),
                        span: statement.span,
                    });
                }
            }
            _ => {}
        }
    }
    let digest = ast_digest(&root);
    Module {
        kind,
        name,
        yang_version,
        namespace,
        prefix,
        belongs_to,
        imports,
        includes,
        revisions,
        features,
        typedefs,
        groupings,
        identities,
        root,
        digest,
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_module, parse_module_bytes};
    use crate::error::DiagCode;
    use crate::syntax::statement::Keyword;

    fn first_error(source: &str) -> Option<(DiagCode, u32, u32)> {
        let report = parse_module("t.yang", source);
        report
            .diagnostics()
            .iter()
            .find(|diagnostic| diagnostic.is_error())
            .map(|diagnostic| {
                (
                    diagnostic.code,
                    diagnostic.span.line,
                    diagnostic.span.column,
                )
            })
    }

    #[test]
    fn a_minimal_module_parses_with_header_fields() {
        let source = "module m {\n  yang-version 1.1;\n  namespace \"urn:m\";\n  prefix m;\n  container c { leaf x { type string; } }\n}\n";
        let report = parse_module("m.yang", source);
        assert!(report.is_ok());
        let Some(module) = report.module() else {
            return;
        };
        assert_eq!(module.name, "m");
        assert_eq!(module.yang_version.as_deref(), Some("1.1"));
        assert_eq!(module.namespace(), Some("urn:m"));
        assert_eq!(module.prefix(), Some("m"));
        assert_eq!(module.imports.len(), 0);
        assert_eq!(module.digest, module.compute_digest());
        let leaves: Vec<_> = module
            .walk()
            .filter(|(_, statement)| statement.keyword == Keyword::Leaf)
            .collect();
        assert_eq!(leaves.len(), 1);
    }

    #[test]
    fn a_submodule_requires_belongs_to() {
        let error = first_error("submodule s { }");
        assert_eq!(error, Some((DiagCode::MissingSubstatement, 1, 1)));
    }

    #[test]
    fn a_module_cannot_carry_belongs_to() {
        let error =
            first_error("module m { namespace \"u\"; prefix m; belongs-to x { prefix x; } }");
        assert_eq!(error, Some((DiagCode::StatementNotAllowed, 1, 37)));
    }

    #[test]
    fn a_submodule_cannot_carry_namespace_or_prefix() {
        let namespace = first_error("submodule s { namespace \"u\"; }");
        assert_eq!(namespace, Some((DiagCode::StatementNotAllowed, 1, 15)));
        let prefix = first_error("submodule s { prefix s; }");
        assert_eq!(prefix, Some((DiagCode::StatementNotAllowed, 1, 15)));
    }

    #[test]
    fn a_module_requires_namespace_and_prefix() {
        let error = first_error("module m { }");
        assert_eq!(error, Some((DiagCode::MissingSubstatement, 1, 1)));
    }

    #[test]
    fn a_leaf_requires_a_type() {
        let error = first_error("module m { namespace \"u\"; prefix m; leaf x; }");
        assert_eq!(error, Some((DiagCode::MissingSubstatement, 1, 37)));
    }

    #[test]
    fn a_duplicate_namespace_is_reported_at_the_second_copy() {
        let error =
            first_error("module m {\n  namespace \"u\";\n  namespace \"v\";\n  prefix m;\n}\n");
        assert_eq!(error, Some((DiagCode::DuplicateSubstatement, 3, 3)));
    }

    #[test]
    fn an_unknown_keyword_is_reported_at_its_span() {
        let error =
            first_error("module m { namespace \"u\"; prefix m; container c { typ string; } }");
        assert_eq!(error, Some((DiagCode::UnknownKeyword, 1, 51)));
    }

    #[test]
    fn a_key_leaf_cannot_carry_if_feature() {
        let error = first_error(
            "module m { namespace \"u\"; prefix m; feature f; list l { key \"k\"; leaf k { if-feature f; type string; } } }",
        );
        assert_eq!(error, Some((DiagCode::KeyLeafRestriction, 1, 75)));
    }

    #[test]
    fn a_type_restriction_must_match_the_type() {
        let error = first_error(
            "module m { namespace \"u\"; prefix m; leaf x { type string { fraction-digits 2; } } }",
        );
        assert_eq!(error, Some((DiagCode::StatementNotAllowed, 1, 60)));
    }

    #[test]
    fn invalid_utf8_is_rejected_before_lexing() {
        let report = parse_module_bytes("bad.yang", &[b'm', 0xff, b'x']);
        let Some(diagnostic) = report.diagnostics().first() else {
            return;
        };
        assert_eq!(diagnostic.code, DiagCode::InvalidUtf8);
        assert_eq!(diagnostic.span.offset, 1);
    }

    #[test]
    fn a_bom_is_rejected() {
        let report = parse_module_bytes("bom.yang", b"\xef\xbb\xbfmodule m {}");
        let Some(diagnostic) = report.diagnostics().first() else {
            return;
        };
        assert_eq!(diagnostic.code, DiagCode::Bom);
    }

    #[test]
    fn a_legacy_version_is_an_info_not_an_error() {
        let report = parse_module(
            "m.yang",
            "module m { yang-version 1; namespace \"u\"; prefix m; }",
        );
        assert!(report.is_ok());
        assert!(
            report
                .diagnostics()
                .iter()
                .any(|diagnostic| diagnostic.code == DiagCode::LegacyYangVersion)
        );
    }
}
