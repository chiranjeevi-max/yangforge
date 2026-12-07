//! The documented XPath subset: parse, classify, and evaluate the core.
//!
//! The evaluator covers location paths with at most four `..` steps, one
//! predicate per step of the form `[leaf = literal]` or
//! `[leaf = current()/../leaf]`, the six comparison operators, `and`, `or`,
//! `not()`, and `count()`. YANG's identity and bits functions are parsed but
//! not evaluated; a `must` or `when` that uses one is `xpath_unsupported`, so
//! it can never read as a pass.

/// Maximum expression nesting.
pub const MAX_XPATH_DEPTH: u32 = 32;

/// Maximum `..` steps in one relative path.
pub const MAX_PARENT_STEPS: u32 = 4;

/// Why an expression is outside the evaluated subset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XPathUnsupported {
    /// Byte offset in the source.
    pub offset: usize,
    /// Reason shown in the report.
    pub reason: String,
}

impl std::fmt::Display for XPathUnsupported {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{} at offset {}", self.reason, self.offset)
    }
}

/// The support status of one expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XPathSupport {
    /// The expression is parsed and evaluated.
    Supported,
    /// The expression cannot be evaluated.
    Unsupported(XPathUnsupported),
}

/// One comparison operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompareOp {
    /// `=`
    Eq,
    /// `!=`
    Ne,
    /// `<`
    Lt,
    /// `<=`
    Le,
    /// `>`
    Gt,
    /// `>=`
    Ge,
}

/// One predicate value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PredicateValue {
    /// A quoted or numeric literal.
    Literal(String),
    /// `current()/...`.
    Current(Vec<Step>),
}

/// One path step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// `..`
    Parent,
    /// `.`
    SelfStep,
    /// A named child with optional predicates.
    Child {
        /// Prefix as written.
        prefix: Option<String>,
        /// Local name.
        name: String,
        /// At most one predicate.
        predicate: Option<(String, PredicateValue)>,
    },
}

/// A location path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathExpr {
    /// Whether the path starts at the root.
    pub absolute: bool,
    /// Whether the path starts at `current()`.
    pub from_current: bool,
    /// Steps in order.
    pub steps: Vec<Step>,
}

/// A parsed expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expr {
    /// `or`
    Or(Box<Expr>, Box<Expr>),
    /// `and`
    And(Box<Expr>, Box<Expr>),
    /// `not(...)`
    Not(Box<Expr>),
    /// `count(...)`
    Count(Box<Expr>),
    /// A comparison.
    Compare {
        /// Operator.
        op: CompareOp,
        /// Left operand.
        left: Box<Expr>,
        /// Right operand.
        right: Box<Expr>,
    },
    /// A location path.
    Path(PathExpr),
    /// A quoted string.
    String(String),
    /// A number.
    Number(i64),
    /// `true` or `false`.
    Boolean(bool),
}

/// Parses and classifies an expression.
pub fn support(text: &str) -> XPathSupport {
    match parse(text) {
        Ok(_) => XPathSupport::Supported,
        Err(error) => XPathSupport::Unsupported(error),
    }
}

/// Parses an expression.
pub fn parse(text: &str) -> Result<Expr, XPathUnsupported> {
    let (tokens, offsets) = tokenize(text)?;
    let mut parser = Parser {
        tokens,
        offsets,
        text_len: text.len(),
        index: 0,
    };
    let expression = parser.parse_or(0)?;
    if parser.peek().is_some() {
        return Err(parser.unsupported("unexpected trailing token"));
    }
    Ok(expression)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Ident(String),
    String(String),
    Number(i64),
    Slash,
    DoubleSlash,
    DoubleDot,
    Dot,
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Default)]
struct TokenBuf {
    tokens: Vec<Token>,
    offsets: Vec<usize>,
}

impl TokenBuf {
    fn push(&mut self, offset: usize, token: Token) {
        self.tokens.push(token);
        self.offsets.push(offset);
    }
}

fn tokenize(text: &str) -> Result<(Vec<Token>, Vec<usize>), XPathUnsupported> {
    let mut tokens = TokenBuf::default();
    let mut chars = text.char_indices().peekable();
    while let Some((offset, ch)) = chars.next() {
        match ch {
            ' ' | '\t' | '\n' | '\r' => {}
            '/' => {
                if chars.peek().map(|(_, next)| *next) == Some('/') {
                    chars.next();
                    tokens.push(offset, Token::DoubleSlash);
                } else {
                    tokens.push(offset, Token::Slash);
                }
            }
            '.' => {
                if chars.peek().map(|(_, next)| *next) == Some('.') {
                    chars.next();
                    tokens.push(offset, Token::DoubleDot);
                } else {
                    tokens.push(offset, Token::Dot);
                }
            }
            '(' => tokens.push(offset, Token::LParen),
            ')' => tokens.push(offset, Token::RParen),
            '[' => tokens.push(offset, Token::LBracket),
            ']' => tokens.push(offset, Token::RBracket),
            ',' => tokens.push(offset, Token::Comma),
            '=' => tokens.push(offset, Token::Eq),
            '!' => {
                if chars.peek().map(|(_, next)| *next) == Some('=') {
                    chars.next();
                    tokens.push(offset, Token::Ne);
                } else {
                    return Err(XPathUnsupported {
                        offset,
                        reason: "unexpected `!`".to_string(),
                    });
                }
            }
            '<' => {
                if chars.peek().map(|(_, next)| *next) == Some('=') {
                    chars.next();
                    tokens.push(offset, Token::Le);
                } else {
                    tokens.push(offset, Token::Lt);
                }
            }
            '>' => {
                if chars.peek().map(|(_, next)| *next) == Some('=') {
                    chars.next();
                    tokens.push(offset, Token::Ge);
                } else {
                    tokens.push(offset, Token::Gt);
                }
            }
            '\'' | '"' => {
                let mut value = String::new();
                let mut closed = false;
                for (_, next) in chars.by_ref() {
                    if next == ch {
                        closed = true;
                        break;
                    }
                    value.push(next);
                }
                if !closed {
                    return Err(XPathUnsupported {
                        offset,
                        reason: "unterminated string literal".to_string(),
                    });
                }
                tokens.push(offset, Token::String(value));
            }
            '-' | '0'..='9' => {
                let mut value = String::new();
                value.push(ch);
                while let Some((_, next)) = chars.peek() {
                    if next.is_ascii_digit() {
                        value.push(*next);
                        chars.next();
                    } else {
                        break;
                    }
                }
                let Ok(number) = value.parse::<i64>() else {
                    return Err(XPathUnsupported {
                        offset,
                        reason: "invalid number".to_string(),
                    });
                };
                tokens.push(offset, Token::Number(number));
            }
            _ if is_name_start(ch) => {
                let mut value = String::new();
                value.push(ch);
                while let Some((_, next)) = chars.peek() {
                    if is_name_char(*next) {
                        value.push(*next);
                        chars.next();
                    } else {
                        break;
                    }
                }
                tokens.push(offset, Token::Ident(value));
            }
            _ => {
                return Err(XPathUnsupported {
                    offset,
                    reason: format!("unexpected character `{ch}`"),
                });
            }
        }
    }
    Ok((tokens.tokens, tokens.offsets))
}

fn is_name_start(ch: char) -> bool {
    ch.is_ascii_alphabetic() || ch == '_'
}

fn is_name_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.' | ':')
}

struct Parser {
    tokens: Vec<Token>,
    offsets: Vec<usize>,
    text_len: usize,
    index: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.index)
    }

    fn bump(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.index).cloned()?;
        self.index = self.index.saturating_add(1);
        Some(token)
    }

    fn unsupported(&self, reason: &str) -> XPathUnsupported {
        XPathUnsupported {
            offset: self
                .offsets
                .get(self.index)
                .copied()
                .unwrap_or(self.text_len),
            reason: reason.to_string(),
        }
    }

    fn parse_or(&mut self, depth: u32) -> Result<Expr, XPathUnsupported> {
        self.check_depth(depth)?;
        let mut left = self.parse_and(depth)?;
        while self.keyword("or") {
            self.bump();
            let right = self.parse_and(depth)?;
            left = Expr::Or(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_and(&mut self, depth: u32) -> Result<Expr, XPathUnsupported> {
        self.check_depth(depth)?;
        let mut left = self.parse_comparison(depth)?;
        while self.keyword("and") {
            self.bump();
            let right = self.parse_comparison(depth)?;
            left = Expr::And(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_comparison(&mut self, depth: u32) -> Result<Expr, XPathUnsupported> {
        self.check_depth(depth)?;
        let left = self.parse_primary(depth)?;
        let op = match self.peek() {
            Some(Token::Eq) => CompareOp::Eq,
            Some(Token::Ne) => CompareOp::Ne,
            Some(Token::Lt) => CompareOp::Lt,
            Some(Token::Le) => CompareOp::Le,
            Some(Token::Gt) => CompareOp::Gt,
            Some(Token::Ge) => CompareOp::Ge,
            _ => return Ok(left),
        };
        self.bump();
        let right = self.parse_primary(depth)?;
        Ok(Expr::Compare {
            op,
            left: Box::new(left),
            right: Box::new(right),
        })
    }

    fn parse_primary(&mut self, depth: u32) -> Result<Expr, XPathUnsupported> {
        self.check_depth(depth)?;
        match self.bump() {
            Some(Token::String(value)) => Ok(Expr::String(value)),
            Some(Token::Number(value)) => Ok(Expr::Number(value)),
            Some(Token::Ident(name)) if name == "true" => Ok(Expr::Boolean(true)),
            Some(Token::Ident(name)) if name == "false" => Ok(Expr::Boolean(false)),
            Some(Token::Ident(name)) if name == "not" => {
                self.require_token(Token::LParen)?;
                let inner = self.parse_or(depth.saturating_add(1))?;
                self.require_token(Token::RParen)?;
                Ok(Expr::Not(Box::new(inner)))
            }
            Some(Token::Ident(name)) if name == "count" => {
                self.require_token(Token::LParen)?;
                let inner = self.parse_or(depth.saturating_add(1))?;
                self.require_token(Token::RParen)?;
                Ok(Expr::Count(Box::new(inner)))
            }
            Some(Token::Ident(name)) if name == "current" => {
                self.require_token(Token::LParen)?;
                self.require_token(Token::RParen)?;
                if self.peek() == Some(&Token::Slash) {
                    self.bump();
                    let path = self.parse_path(false, true)?;
                    Ok(Expr::Path(path))
                } else {
                    Ok(Expr::Path(PathExpr {
                        absolute: false,
                        from_current: true,
                        steps: vec![Step::SelfStep],
                    }))
                }
            }
            Some(Token::Ident(name))
                if matches!(
                    name.as_str(),
                    "deref" | "derived-from" | "derived-from-or-self" | "enum-value" | "bit-is-set"
                ) =>
            {
                Err(self.unsupported(&format!("`{name}()` is outside the evaluated subset")))
            }
            Some(Token::LParen) => {
                let inner = self.parse_or(depth.saturating_add(1))?;
                self.require_token(Token::RParen)?;
                Ok(inner)
            }
            Some(Token::Slash) => {
                let path = self.parse_path(true, false)?;
                Ok(Expr::Path(path))
            }
            Some(Token::DoubleSlash) => Err(self.unsupported("`//` is outside the subset")),
            Some(Token::DoubleDot) => {
                self.index = self.index.saturating_sub(1);
                let path = self.parse_path(false, false)?;
                Ok(Expr::Path(path))
            }
            Some(Token::Dot) => {
                self.index = self.index.saturating_sub(1);
                let path = self.parse_path(false, false)?;
                Ok(Expr::Path(path))
            }
            Some(Token::Ident(name)) => {
                let path = self.parse_path_from(name, false)?;
                Ok(Expr::Path(path))
            }
            _ => Err(self.unsupported("expected an expression")),
        }
    }

    fn parse_path(
        &mut self,
        absolute: bool,
        from_current: bool,
    ) -> Result<PathExpr, XPathUnsupported> {
        let mut steps = Vec::new();
        let mut parents = 0u32;
        loop {
            match self.peek() {
                Some(Token::DoubleDot) => {
                    self.bump();
                    parents = parents.saturating_add(1);
                    if parents > MAX_PARENT_STEPS {
                        return Err(self.unsupported("more than four `..` steps"));
                    }
                    steps.push(Step::Parent);
                }
                Some(Token::Dot) => {
                    self.bump();
                    steps.push(Step::SelfStep);
                }
                Some(Token::Ident(name)) => {
                    let name = name.clone();
                    self.bump();
                    let (prefix, local) = match name.split_once(':') {
                        Some((prefix, local)) => (Some(prefix.to_string()), local.to_string()),
                        None => (None, name),
                    };
                    let predicate = if self.peek() == Some(&Token::LBracket) {
                        self.bump();
                        let Some(Token::Ident(key)) = self.bump() else {
                            return Err(self.unsupported("predicate key must be a name"));
                        };
                        self.require_token(Token::Eq)?;
                        let value = match self.bump() {
                            Some(Token::String(value)) => PredicateValue::Literal(value),
                            Some(Token::Number(value)) => {
                                PredicateValue::Literal(value.to_string())
                            }
                            Some(Token::Ident(name)) if name == "current" => {
                                self.require_token(Token::LParen)?;
                                self.require_token(Token::RParen)?;
                                let path = self.parse_current_predicate()?;
                                PredicateValue::Current(path)
                            }
                            _ => return Err(self.unsupported("unsupported predicate value")),
                        };
                        self.require_token(Token::RBracket)?;
                        Some((key, value))
                    } else {
                        None
                    };
                    steps.push(Step::Child {
                        prefix,
                        name: local,
                        predicate,
                    });
                }
                _ => break,
            }
            if self.peek() == Some(&Token::Slash) {
                self.bump();
                continue;
            }
            break;
        }
        if steps.is_empty() {
            return Err(self.unsupported("empty location path"));
        }
        Ok(PathExpr {
            absolute,
            from_current,
            steps,
        })
    }

    fn parse_path_from(
        &mut self,
        first: String,
        from_current: bool,
    ) -> Result<PathExpr, XPathUnsupported> {
        let mut steps = Vec::new();
        let (prefix, local) = match first.split_once(':') {
            Some((prefix, local)) => (Some(prefix.to_string()), local.to_string()),
            None => (None, first),
        };
        let predicate = if self.peek() == Some(&Token::LBracket) {
            self.bump();
            let Some(Token::Ident(key)) = self.bump() else {
                return Err(self.unsupported("predicate key must be a name"));
            };
            self.require_token(Token::Eq)?;
            let value = match self.bump() {
                Some(Token::String(value)) => PredicateValue::Literal(value),
                Some(Token::Number(value)) => PredicateValue::Literal(value.to_string()),
                _ => return Err(self.unsupported("unsupported predicate value")),
            };
            self.require_token(Token::RBracket)?;
            Some((key, value))
        } else {
            None
        };
        steps.push(Step::Child {
            prefix,
            name: local,
            predicate,
        });
        while self.peek() == Some(&Token::Slash) {
            self.bump();
            match self.bump() {
                Some(Token::DoubleDot) => steps.push(Step::Parent),
                Some(Token::Dot) => steps.push(Step::SelfStep),
                Some(Token::Ident(name)) => {
                    let (prefix, local) = match name.split_once(':') {
                        Some((prefix, local)) => (Some(prefix.to_string()), local.to_string()),
                        None => (None, name),
                    };
                    steps.push(Step::Child {
                        prefix,
                        name: local,
                        predicate: None,
                    });
                }
                _ => return Err(self.unsupported("expected a path step")),
            }
        }
        Ok(PathExpr {
            absolute: false,
            from_current,
            steps,
        })
    }

    fn parse_current_predicate(&mut self) -> Result<Vec<Step>, XPathUnsupported> {
        self.require_token(Token::Slash)?;
        let mut steps = Vec::new();
        loop {
            match self.bump() {
                Some(Token::DoubleDot) => steps.push(Step::Parent),
                Some(Token::Ident(name)) => {
                    let (prefix, local) = match name.split_once(':') {
                        Some((prefix, local)) => (Some(prefix.to_string()), local.to_string()),
                        None => (None, name),
                    };
                    steps.push(Step::Child {
                        prefix,
                        name: local,
                        predicate: None,
                    });
                }
                _ => return Err(self.unsupported("expected a predicate path step")),
            }
            if self.peek() == Some(&Token::Slash) {
                self.bump();
                continue;
            }
            break;
        }
        Ok(steps)
    }

    fn keyword(&self, keyword: &str) -> bool {
        matches!(self.peek(), Some(Token::Ident(name)) if name == keyword)
    }

    fn require_token(&mut self, token: Token) -> Result<(), XPathUnsupported> {
        if self.peek() == Some(&token) {
            self.bump();
            Ok(())
        } else {
            Err(self.unsupported("unexpected token"))
        }
    }

    fn check_depth(&self, depth: u32) -> Result<(), XPathUnsupported> {
        if depth > MAX_XPATH_DEPTH {
            Err(self.unsupported("expression nesting exceeds the 32-level limit"))
        } else {
            Ok(())
        }
    }
}

/// One instance node for evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct XNode(pub usize);

/// A minimal instance tree the evaluator can walk.
pub trait Context {
    /// The document root.
    fn root(&self) -> XNode;
    /// Children of a node.
    fn children(&self, node: XNode) -> Vec<XNode>;
    /// Parent of a node.
    fn parent(&self, node: XNode) -> Option<XNode>;
    /// Local name of a node.
    fn name(&self, node: XNode) -> &str;
    /// String value of a leaf, when it has one.
    fn value(&self, node: XNode) -> Option<&str>;
    /// Declared module prefix of a node, when the tree keeps one.
    fn prefix(&self, _node: XNode) -> Option<&str> {
        None
    }
}

/// Evaluates an expression as a boolean.
pub fn evaluate(expr: &Expr, context: &dyn Context) -> Result<bool, XPathUnsupported> {
    evaluate_at(expr, context, context.root())
}

/// Evaluates an expression with an explicit context node.
pub fn evaluate_at(
    expr: &Expr,
    context: &dyn Context,
    current: XNode,
) -> Result<bool, XPathUnsupported> {
    match evaluate_value(expr, context, current)? {
        Value::Bool(value) => Ok(value),
        Value::Number(value) => Ok(value != 0),
        Value::String(value) => Ok(!value.is_empty()),
        Value::Nodes(nodes) => Ok(!nodes.is_empty()),
    }
}

#[derive(Debug, Clone)]
enum Value {
    Bool(bool),
    Number(i64),
    String(String),
    Nodes(Vec<XNode>),
}

fn evaluate_value(
    expr: &Expr,
    context: &dyn Context,
    current: XNode,
) -> Result<Value, XPathUnsupported> {
    match expr {
        Expr::Or(left, right) => {
            let left = truthy(evaluate_value(left, context, current)?);
            if left {
                return Ok(Value::Bool(true));
            }
            Ok(Value::Bool(truthy(evaluate_value(
                right, context, current,
            )?)))
        }
        Expr::And(left, right) => {
            let left = truthy(evaluate_value(left, context, current)?);
            if !left {
                return Ok(Value::Bool(false));
            }
            Ok(Value::Bool(truthy(evaluate_value(
                right, context, current,
            )?)))
        }
        Expr::Not(inner) => Ok(Value::Bool(!truthy(evaluate_value(
            inner, context, current,
        )?))),
        Expr::Count(inner) => match evaluate_value(inner, context, current)? {
            Value::Nodes(nodes) => Ok(Value::Number(
                i64::try_from(nodes.len()).unwrap_or(i64::MAX),
            )),
            _ => Err(XPathUnsupported {
                offset: 0,
                reason: "count() needs a node set".to_string(),
            }),
        },
        Expr::Compare { op, left, right } => {
            let left = evaluate_value(left, context, current)?;
            let right = evaluate_value(right, context, current)?;
            Ok(Value::Bool(compare(*op, &left, &right, context)))
        }
        Expr::Path(path) => Ok(Value::Nodes(evaluate_path(
            path, context, current, current,
        )?)),
        Expr::String(value) => Ok(Value::String(value.clone())),
        Expr::Number(value) => Ok(Value::Number(*value)),
        Expr::Boolean(value) => Ok(Value::Bool(*value)),
    }
}

fn evaluate_path(
    path: &PathExpr,
    context: &dyn Context,
    current: XNode,
    outer: XNode,
) -> Result<Vec<XNode>, XPathUnsupported> {
    let mut nodes = if path.absolute {
        vec![context.root()]
    } else {
        vec![current]
    };
    for step in &path.steps {
        let mut next = Vec::new();
        for node in &nodes {
            match step {
                Step::Parent => {
                    if let Some(parent) = context.parent(*node) {
                        next.push(parent);
                    }
                }
                Step::SelfStep => next.push(*node),
                Step::Child {
                    prefix,
                    name,
                    predicate,
                } => {
                    for child in context.children(*node) {
                        if context.name(child) != name {
                            continue;
                        }
                        if prefix
                            .as_deref()
                            .is_some_and(|prefix| context.prefix(child) != Some(prefix))
                        {
                            continue;
                        }
                        if let Some((key, value)) = predicate {
                            let mut matches = false;
                            for grandchild in context.children(child) {
                                if context.name(grandchild) != key {
                                    continue;
                                }
                                let Some(actual) = context.value(grandchild) else {
                                    continue;
                                };
                                match value {
                                    PredicateValue::Literal(expected) => {
                                        if actual == expected {
                                            matches = true;
                                        }
                                    }
                                    PredicateValue::Current(steps) => {
                                        let target = evaluate_steps(steps, context, outer)?;
                                        for target_node in target {
                                            if context.value(target_node) == Some(actual) {
                                                matches = true;
                                            }
                                        }
                                    }
                                }
                            }
                            if !matches {
                                continue;
                            }
                        }
                        next.push(child);
                    }
                }
            }
        }
        nodes = next;
    }
    Ok(nodes)
}

fn evaluate_steps(
    steps: &[Step],
    context: &dyn Context,
    current: XNode,
) -> Result<Vec<XNode>, XPathUnsupported> {
    let mut nodes = vec![current];
    for step in steps {
        let mut next = Vec::new();
        for node in &nodes {
            match step {
                Step::Parent => {
                    if let Some(parent) = context.parent(*node) {
                        next.push(parent);
                    }
                }
                Step::SelfStep => next.push(*node),
                Step::Child { name, .. } => {
                    for child in context.children(*node) {
                        if context.name(child) == name {
                            next.push(child);
                        }
                    }
                }
            }
        }
        nodes = next;
    }
    Ok(nodes)
}

fn truthy(value: Value) -> bool {
    match value {
        Value::Bool(value) => value,
        Value::Number(value) => value != 0,
        Value::String(value) => !value.is_empty(),
        Value::Nodes(nodes) => !nodes.is_empty(),
    }
}

fn compare(op: CompareOp, left: &Value, right: &Value, context: &dyn Context) -> bool {
    match (left, right) {
        (Value::Nodes(nodes), other) => nodes.iter().any(|node| {
            let value = context.value(*node).unwrap_or("");
            compare_scalar(op, &Value::String(value.to_string()), other)
        }),
        (other, Value::Nodes(nodes)) => nodes.iter().any(|node| {
            let value = context.value(*node).unwrap_or("");
            compare_scalar(op, other, &Value::String(value.to_string()))
        }),
        _ => compare_scalar(op, left, right),
    }
}

fn compare_scalar(op: CompareOp, left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(left), Value::Number(right)) => compare_numbers(op, *left, *right),
        (Value::Number(left), Value::String(right)) => right
            .parse::<i64>()
            .is_ok_and(|right| compare_numbers(op, *left, right)),
        (Value::String(left), Value::Number(right)) => left
            .parse::<i64>()
            .is_ok_and(|left| compare_numbers(op, left, *right)),
        (Value::String(left), Value::String(right)) => compare_strings(op, left, right),
        (Value::Bool(left), Value::Bool(right)) => compare_bools(op, *left, *right),
        _ => false,
    }
}

fn compare_numbers(op: CompareOp, left: i64, right: i64) -> bool {
    match op {
        CompareOp::Eq => left == right,
        CompareOp::Ne => left != right,
        CompareOp::Lt => left < right,
        CompareOp::Le => left <= right,
        CompareOp::Gt => left > right,
        CompareOp::Ge => left >= right,
    }
}

fn compare_strings(op: CompareOp, left: &str, right: &str) -> bool {
    match op {
        CompareOp::Eq => left == right,
        CompareOp::Ne => left != right,
        CompareOp::Lt => left < right,
        CompareOp::Le => left <= right,
        CompareOp::Gt => left > right,
        CompareOp::Ge => left >= right,
    }
}

fn compare_bools(op: CompareOp, left: bool, right: bool) -> bool {
    match op {
        CompareOp::Eq => left == right,
        CompareOp::Ne => left != right,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{XPathSupport, support};

    #[test]
    fn location_paths_and_boolean_operators_are_supported() {
        for expression in [
            "../config/enabled = 'true'",
            "not(../name)",
            "count(../interface) > 0",
            "a/b/c and (d or e)",
            "/if:interfaces/interface[name = 'eth0']",
            "../../x != 5",
            "current()",
        ] {
            assert_eq!(support(expression), XPathSupport::Supported, "{expression}");
        }
    }

    #[test]
    fn functions_outside_the_evaluator_are_unsupported() {
        for expression in [
            "derived-from(../type, 'x')",
            "deref(../a)/../b",
            "enum-value(../mode) = 1",
            "bit-is-set(../flags, 'up')",
        ] {
            assert!(
                matches!(support(expression), XPathSupport::Unsupported(_)),
                "{expression}"
            );
        }
    }

    #[test]
    fn an_unsupported_token_reports_its_byte_offset() {
        let support = support("../a & ../b");
        assert!(matches!(&support, XPathSupport::Unsupported(_)));
        let XPathSupport::Unsupported(error) = support else {
            return;
        };
        assert_eq!(error.offset, 5);
    }

    #[test]
    fn more_than_four_parent_steps_are_unsupported() {
        assert!(matches!(
            support("../../../../../x"),
            XPathSupport::Unsupported(_)
        ));
        assert_eq!(support("../../../../x"), XPathSupport::Supported);
    }

    #[test]
    fn predicates_are_limited_to_equality_with_a_literal_or_current() {
        assert_eq!(
            support("../a[k = 'v']/b[k = current()/../c]"),
            XPathSupport::Supported
        );
        assert!(matches!(
            support("../a[k > 'v']"),
            XPathSupport::Unsupported(_)
        ));
        assert!(matches!(
            support("../a[k = 'v'][j = 'w']"),
            XPathSupport::Unsupported(_)
        ));
    }
}
