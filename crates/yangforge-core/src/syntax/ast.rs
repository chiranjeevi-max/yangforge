//! The typed syntax tree.
//!
//! A [`Statement`] keeps its keyword, optional argument, ordered children, and
//! span. A [`Module`] adds the header fields the resolver needs, the top-level
//! definition indexes, and a deterministic digest over the statement tree. The
//! tree preserves source order; nothing is sorted here.

use crate::span::Span;
use crate::syntax::statement::Keyword;

/// Whether a load unit is a module or a submodule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModuleKind {
    /// A `module` statement.
    Module,
    /// A `submodule` statement.
    Submodule,
}

impl ModuleKind {
    /// Stable lower-case name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Module => "module",
            Self::Submodule => "submodule",
        }
    }
}

/// One `import` statement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Import {
    /// Imported module name.
    pub module: String,
    /// Local prefix declared by the import.
    pub prefix: Option<String>,
    /// Requested revision date.
    pub revision: Option<String>,
    /// Span of the `import` statement.
    pub span: Span,
}

/// One `include` statement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Include {
    /// Included submodule name.
    pub submodule: String,
    /// Requested revision date.
    pub revision: Option<String>,
    /// Span of the `include` statement.
    pub span: Span,
}

/// One `revision` statement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revision {
    /// Revision date in `YYYY-MM-DD` form.
    pub date: String,
    /// Description text, when present.
    pub description: Option<String>,
    /// Reference text, when present.
    pub reference: Option<String>,
    /// Span of the `revision` statement.
    pub span: Span,
}

/// A top-level definition collected for the resolver.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Definition {
    /// Definition name.
    pub name: String,
    /// Span of the defining statement's keyword.
    pub span: Span,
}

/// One statement with its ordered substatements.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement {
    /// Stable index of this statement in its module's pre-order walk.
    ///
    /// The resolver keys scopes and definition tables by `(module, id)`; the
    /// id is not part of the canonical digest.
    pub id: u32,
    /// Standard keyword, or [`Keyword::Prefixed`] for an extension statement.
    pub keyword: Keyword,
    /// Full `prefix:identifier` spelling for a prefixed statement.
    pub extension_name: Option<Box<str>>,
    /// Decoded argument, when the statement has one.
    pub argument: Option<String>,
    /// Span of the argument, when present.
    pub argument_span: Option<Span>,
    /// Subststements in source order.
    pub children: Vec<Statement>,
    /// Span from the keyword through the closing `;` or `}`.
    pub span: Span,
}

impl Statement {
    /// The spelling used in the source.
    pub fn keyword_text(&self) -> &str {
        self.extension_name
            .as_deref()
            .map_or_else(|| self.keyword.as_str(), |name| name)
    }

    /// The decoded argument.
    pub fn argument(&self) -> Option<&str> {
        self.argument.as_deref()
    }

    /// The first direct child with `keyword`.
    pub fn child(&self, keyword: Keyword) -> Option<&Statement> {
        self.children.iter().find(|child| child.keyword == keyword)
    }

    /// Every direct child with `keyword`, in source order.
    pub fn children_of(&self, keyword: Keyword) -> impl Iterator<Item = &Statement> {
        self.children
            .iter()
            .filter(move |child| child.keyword == keyword)
    }

    /// Total statements in this subtree, including this one.
    pub fn statement_count(&self) -> u64 {
        self.walk().count() as u64
    }

    /// Pre-order walk over this subtree, yielding `(depth, statement)`.
    pub fn walk(&self) -> Walk<'_> {
        Walk::new(self)
    }
}

/// Iterative pre-order walk over a statement tree.
#[derive(Debug, Clone)]
pub struct Walk<'a> {
    stack: Vec<(&'a Statement, u32)>,
}

impl<'a> Walk<'a> {
    fn new(root: &'a Statement) -> Self {
        Self {
            stack: vec![(root, 0)],
        }
    }
}

impl<'a> Iterator for Walk<'a> {
    type Item = (u32, &'a Statement);

    fn next(&mut self) -> Option<Self::Item> {
        let (statement, depth) = self.stack.pop()?;
        for child in statement.children.iter().rev() {
            self.stack.push((child, depth.saturating_add(1)));
        }
        Some((depth, statement))
    }
}

/// One parsed module or submodule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Module {
    /// Module or submodule.
    pub kind: ModuleKind,
    /// Module name.
    pub name: String,
    /// `yang-version` argument, when present.
    pub yang_version: Option<String>,
    /// `namespace` argument, when present.
    pub namespace: Option<String>,
    /// Module-local `prefix`, when present.
    pub prefix: Option<String>,
    /// `belongs-to` argument of a submodule, when present.
    pub belongs_to: Option<String>,
    /// Imports in source order.
    pub imports: Vec<Import>,
    /// Includes in source order.
    pub includes: Vec<Include>,
    /// Revisions in source order.
    pub revisions: Vec<Revision>,
    /// Top-level features.
    pub features: Vec<Definition>,
    /// Top-level typedefs.
    pub typedefs: Vec<Definition>,
    /// Top-level groupings.
    pub groupings: Vec<Definition>,
    /// Top-level identities.
    pub identities: Vec<Definition>,
    /// The root `module` or `submodule` statement.
    pub root: Statement,
    /// Deterministic FNV-1a digest over the statement tree.
    pub digest: u64,
}

impl Module {
    /// Pre-order walk over the whole module, including the root statement.
    pub fn walk(&self) -> Walk<'_> {
        self.root.walk()
    }

    /// Total statements including the root.
    pub fn statement_count(&self) -> u64 {
        self.root.statement_count()
    }

    /// Recomputes the digest from the tree.
    pub fn compute_digest(&self) -> u64 {
        ast_digest(&self.root)
    }

    /// The `namespace` argument for a module.
    pub fn namespace(&self) -> Option<&str> {
        self.namespace.as_deref()
    }

    /// The module-local `prefix` for a module.
    pub fn prefix(&self) -> Option<&str> {
        self.prefix.as_deref()
    }
}

/// FNV-1a offset basis.
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
/// FNV-1a prime.
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Deterministic digest over keyword spelling, argument, and tree shape.
///
/// Spans are excluded so a module printed in canonical form and parsed again
/// produces the same digest.
pub fn ast_digest(root: &Statement) -> u64 {
    let mut state = FNV_OFFSET;
    for (depth, statement) in root.walk() {
        hash_u32(&mut state, depth);
        hash_bytes(&mut state, statement.keyword_text().as_bytes());
        hash_byte(&mut state, 0);
        match &statement.argument {
            Some(argument) => {
                hash_byte(&mut state, 1);
                hash_u32(
                    &mut state,
                    u32::try_from(argument.len()).unwrap_or(u32::MAX),
                );
                hash_bytes(&mut state, argument.as_bytes());
            }
            None => hash_byte(&mut state, 0),
        }
    }
    state
}

fn hash_byte(state: &mut u64, byte: u8) {
    *state ^= u64::from(byte);
    *state = state.wrapping_mul(FNV_PRIME);
}

fn hash_u32(state: &mut u64, value: u32) {
    for byte in value.to_le_bytes() {
        hash_byte(state, byte);
    }
}

fn hash_bytes(state: &mut u64, bytes: &[u8]) {
    for byte in bytes {
        hash_byte(state, *byte);
    }
}

#[cfg(test)]
mod tests {
    use super::{ModuleKind, Statement, ast_digest};
    use crate::span::Span;
    use crate::syntax::statement::Keyword;

    fn leaf(name: &str) -> Statement {
        Statement {
            id: 0,
            keyword: Keyword::Leaf,
            extension_name: None,
            argument: Some(name.to_string()),
            argument_span: Some(Span::new(0, 1, 1, 1)),
            children: Vec::new(),
            span: Span::new(0, 1, 1, 1),
        }
    }

    fn container(name: &str, children: Vec<Statement>) -> Statement {
        Statement {
            id: 0,
            keyword: Keyword::Container,
            extension_name: None,
            argument: Some(name.to_string()),
            argument_span: Some(Span::new(0, 1, 1, 1)),
            children,
            span: Span::new(0, 1, 1, 1),
        }
    }

    #[test]
    fn walk_visits_in_preorder_with_depths() {
        let tree = container("top", vec![leaf("a"), container("inner", vec![leaf("b")])]);
        let visits: Vec<(u32, &str)> = tree
            .walk()
            .map(|(depth, statement)| (depth, statement.argument().unwrap_or("")))
            .collect();
        assert_eq!(visits, vec![(0, "top"), (1, "a"), (1, "inner"), (2, "b")]);
        assert_eq!(tree.statement_count(), 4);
    }

    #[test]
    fn digest_ignores_spans_and_changes_with_shape() {
        let first = container("top", vec![leaf("a"), leaf("b")]);
        let mut second = first.clone();
        second.span = Span::new(100, 200, 9, 9);
        assert_eq!(ast_digest(&first), ast_digest(&second));

        let third = container("top", vec![leaf("b"), leaf("a")]);
        assert_ne!(ast_digest(&first), ast_digest(&third));
    }

    #[test]
    fn module_kind_names_are_stable() {
        assert_eq!(ModuleKind::Module.as_str(), "module");
        assert_eq!(ModuleKind::Submodule.as_str(), "submodule");
    }
}
