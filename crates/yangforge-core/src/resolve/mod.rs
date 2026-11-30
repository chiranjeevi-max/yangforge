//! Module resolution and compilation.
//!
//! The resolver indexes a set of module texts, selects revisions, checks the
//! import and include graphs, builds lexical definition scopes, expands
//! `uses`, applies `augment` and `refine`, resolves types and leafrefs, and
//! emits a [`Schema`]. Every failure is a [`Diagnostic`] naming the module and
//! the statement span; a cycle is detected on the stack, so the message names
//! the real chain.

pub mod augment;
pub mod feature;
pub mod identity;
pub mod imports;
pub mod leafref;
pub mod refine;
pub mod scope;
pub mod typedef;
pub mod uses;

use crate::error::{DiagCode, Diagnostic};
use crate::limits::{
    MAX_DIAGNOSTICS_PER_COMPILE, MAX_LOAD_BYTES, MAX_MODULES_PER_LOAD, MAX_SCHEMA_NODES,
    MAX_STATEMENTS_PER_COMPILE, MAX_STATEMENTS_PER_MODULE,
};
use crate::schema::Schema;
use crate::schema::node::NodeKind;
use crate::span::Span;
use crate::syntax::{Module, Statement, parse_module_bytes};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Sentinel for an absent scope.
pub(crate) const NO_SCOPE: u32 = u32::MAX;

/// One module text supplied to a compile.
#[derive(Debug, Clone)]
pub struct LoadUnit {
    /// File name, such as `sonic-port@2021-06-01.yang`.
    pub filename: String,
    /// UTF-8 module text.
    pub text: String,
}

/// Compile options.
#[derive(Debug, Clone, Default)]
pub struct CompileOptions {
    /// Enabled features as `module:name`; every feature defaults to disabled.
    pub features: BTreeSet<String>,
}

/// A rejected compile with its diagnostics.
#[derive(Debug, Clone)]
pub struct CompileError {
    /// Retained diagnostics in emission order.
    pub diagnostics: Vec<Diagnostic>,
    /// Every diagnostic produced, including any past the retention cap.
    pub total: u64,
    /// Whether the compile exceeded the 1,000-diagnostic cap.
    pub truncated: bool,
}

impl CompileError {
    /// Builds an error, retaining at most `MAX_DIAGNOSTICS_PER_COMPILE`.
    pub(crate) fn from_diagnostics(diagnostics: Vec<Diagnostic>) -> Self {
        let total = u64::try_from(diagnostics.len()).unwrap_or(u64::MAX);
        Self::with_total(diagnostics, total)
    }

    /// Builds an error with an exact total that may exceed the retained list.
    pub(crate) fn with_total(mut diagnostics: Vec<Diagnostic>, total: u64) -> Self {
        let truncated = total > MAX_DIAGNOSTICS_PER_COMPILE as u64;
        if diagnostics.len() > MAX_DIAGNOSTICS_PER_COMPILE {
            diagnostics.truncate(MAX_DIAGNOSTICS_PER_COMPILE);
        }
        Self {
            diagnostics,
            total,
            truncated,
        }
    }

    /// The first error diagnostic.
    pub fn first_error(&self) -> Option<&Diagnostic> {
        self.diagnostics
            .iter()
            .find(|diagnostic| diagnostic.is_error())
    }
}

impl fmt::Display for CompileError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.first_error() {
            Some(diagnostic) => write!(formatter, "{diagnostic}"),
            None => formatter.write_str("compile rejected without a retained error"),
        }
    }
}

impl std::error::Error for CompileError {}

/// A successful compile.
#[derive(Debug, Clone)]
pub struct Compiled {
    /// The compiled schema.
    pub schema: Schema,
    /// Informational diagnostics, such as legacy YANG versions.
    pub diagnostics: Vec<Diagnostic>,
}

/// A parsed module text.
#[derive(Debug, Clone)]
pub(crate) struct Unit {
    /// File name used in diagnostics.
    pub filename: String,
    /// Retained source text.
    pub text: String,
    /// Parsed module or submodule.
    pub ast: Module,
}

/// The kind of a lexical definition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum DefKind {
    /// `typedef`
    Typedef,
    /// `grouping`
    Grouping,
    /// `identity`
    Identity,
    /// `feature`
    Feature,
}

/// One lexical definition.
#[derive(Debug, Clone)]
pub(crate) struct Def<'a> {
    /// Declaring unit.
    pub unit: u16,
    /// Defining statement.
    pub stmt: &'a Statement,
    /// Scope introduced by the definition's body.
    pub body_scope: u32,
    /// Span of the defining statement.
    pub span: Span,
}

/// One lexical scope.
#[derive(Debug, Clone)]
pub(crate) struct Scope<'a> {
    /// Enclosing scope.
    pub parent: Option<u32>,
    /// Definitions by kind and name.
    pub defs: BTreeMap<(DefKind, String), Def<'a>>,
}

/// A statement referenced by an overlay or constraint.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StmtRef<'a> {
    /// The statement.
    pub stmt: &'a Statement,
}

/// One expanded schema statement.
#[derive(Debug, Clone)]
pub(crate) struct ExpandedNode<'a> {
    /// Main module unit.
    pub module: u16,
    /// Declaring unit (module or submodule).
    pub unit: u16,
    /// Defining statement.
    pub stmt: &'a Statement,
    /// Lexical scope of the statement.
    pub scope: u32,
    /// Node kind.
    pub kind: NodeKind,
    /// Local name.
    pub name: String,
    /// Property overlays from `refine`.
    pub overrides: Vec<StmtRef<'a>>,
    /// Inherited and local `when` statements.
    pub whens: Vec<StmtRef<'a>>,
    /// Children in display order.
    pub children: Vec<u32>,
    /// Parent, when this is not a root.
    pub parent: Option<u32>,
    /// Span of the defining statement.
    pub span: Span,
}

/// The expanded tree.
#[derive(Debug, Default)]
pub(crate) struct Arena<'a> {
    /// Nodes in creation order.
    pub nodes: Vec<ExpandedNode<'a>>,
    /// Top-level nodes.
    pub roots: Vec<u32>,
    /// Whether a node was refused by the section 5.4 node bound.
    pub overflow: bool,
}

impl<'a> Arena<'a> {
    /// Adds one expanded node unless the section 5.4 node bound is reached.
    pub(crate) fn push_node(&mut self, node: ExpandedNode<'a>) -> Option<u32> {
        if self.nodes.len() >= MAX_SCHEMA_NODES {
            self.overflow = true;
            return None;
        }
        let index = u32::try_from(self.nodes.len()).ok()?;
        self.nodes.push(node);
        Some(index)
    }
}

/// One augment waiting to be applied.
#[derive(Debug, Clone)]
pub(crate) struct AugmentRecord<'a> {
    /// Main module unit.
    pub module: u16,
    /// Declaring unit.
    pub unit: u16,
    /// The `augment` statement.
    pub stmt: &'a Statement,
    /// Scope at the augment.
    pub scope: u32,
}

/// One deviation.
#[derive(Debug, Clone)]
pub(crate) struct DeviationDecl<'a> {
    /// Main module unit.
    pub module: u16,
    /// Declaring unit.
    pub unit: u16,
    /// The `deviation` statement.
    pub stmt: &'a Statement,
}

/// The resolver program.
pub(crate) struct Program<'a> {
    /// Parsed units.
    pub units: &'a [Unit],
    /// Main module units in compile order.
    pub main_modules: Vec<u16>,
    /// Selected module by name.
    pub selected_modules: BTreeMap<String, u16>,
    /// Selected submodule by name.
    pub selected_submodules: BTreeMap<String, u16>,
    /// Merged unit lists per main module.
    pub merged: BTreeMap<u16, Vec<u16>>,
    /// Prefix map per unit.
    pub imports: Vec<BTreeMap<String, u16>>,
    /// Main module unit for every unit.
    pub module_of: Vec<u16>,
    /// Namespace per main module unit.
    pub namespace: Vec<Option<String>>,
    /// Top scope per unit.
    pub top_scope: Vec<u32>,
    /// Body scope per unit and statement id.
    pub body_scope_of: Vec<Vec<u32>>,
    /// Scope arena.
    pub scopes: Vec<Scope<'a>>,
    /// Feature definitions by `(module, name)`.
    pub features: BTreeMap<(u16, String), crate::schema::FeatureDef>,
    /// Identity definitions by `(module, name)`.
    pub identities: BTreeMap<(u16, String), crate::schema::IdentityDef>,
    /// Enabled features.
    pub enabled: BTreeSet<(u16, String)>,
    /// Disabled paths.
    pub excluded: Vec<crate::schema::ExcludedPath>,
    /// Deviations.
    pub deviations: Vec<DeviationDecl<'a>>,
    /// Augments in application order.
    pub augments: Vec<AugmentRecord<'a>>,
    /// Diagnostics.
    pub diagnostics: Vec<Diagnostic>,
}

impl<'a> Program<'a> {
    fn new(units: &'a [Unit]) -> Self {
        Self {
            units,
            main_modules: Vec::new(),
            selected_modules: BTreeMap::new(),
            selected_submodules: BTreeMap::new(),
            merged: BTreeMap::new(),
            imports: Vec::new(),
            module_of: Vec::new(),
            namespace: Vec::new(),
            top_scope: Vec::new(),
            body_scope_of: Vec::new(),
            scopes: Vec::new(),
            features: BTreeMap::new(),
            identities: BTreeMap::new(),
            enabled: BTreeSet::new(),
            excluded: Vec::new(),
            deviations: Vec::new(),
            augments: Vec::new(),
            diagnostics: Vec::new(),
        }
    }

    /// The file name of a unit.
    pub fn filename(&self, unit: u16) -> &str {
        self.units
            .get(usize::from(unit))
            .map_or("", |unit| unit.filename.as_str())
    }

    /// The AST of a unit.
    pub fn ast(&self, unit: u16) -> Option<&'a Module> {
        self.units.get(usize::from(unit)).map(|unit| &unit.ast)
    }

    /// The main module unit of a unit.
    pub fn module_of(&self, unit: u16) -> u16 {
        self.module_of
            .get(usize::from(unit))
            .copied()
            .unwrap_or(unit)
    }

    /// The module name of a unit.
    pub fn module_name(&self, unit: u16) -> &str {
        self.ast(self.module_of(unit))
            .map_or("", |module| module.name.as_str())
    }

    /// Resolves a prefix in a unit's import map.
    pub fn resolve_prefix(&self, unit: u16, prefix: &str) -> Option<u16> {
        self.imports
            .get(usize::from(unit))
            .and_then(|imports| imports.get(prefix))
            .copied()
    }

    /// Looks up a definition by walking the scope chain.
    pub fn lookup(&self, scope: u32, kind: DefKind, name: &str) -> Option<&Def<'a>> {
        let mut current = Some(scope);
        let mut guard = 0u32;
        while let Some(scope_id) = current {
            if guard > 4096 {
                return None;
            }
            guard = guard.saturating_add(1);
            let scope = self.scopes.get(usize::try_from(scope_id).ok()?)?;
            if let Some(def) = scope.defs.get(&(kind, name.to_string())) {
                return Some(def);
            }
            current = scope.parent;
        }
        None
    }

    /// Looks up a prefixed or unprefixed definition.
    pub fn lookup_qualified(
        &self,
        scope: u32,
        unit: u16,
        kind: DefKind,
        name: &str,
    ) -> Result<Option<&Def<'a>>, Diagnostic> {
        match name.split_once(':') {
            Some((prefix, local)) => {
                let Some(target) = self.resolve_prefix(unit, prefix) else {
                    return Err(self.diagnostic(
                        DiagCode::UnknownPrefix,
                        unit,
                        self.statement_span(unit, 0),
                        format!("unknown prefix `{prefix}`"),
                    ));
                };
                let target_scope = self
                    .top_scope
                    .get(usize::from(self.module_of(target)))
                    .copied()
                    .unwrap_or(NO_SCOPE);
                Ok(self.lookup(target_scope, kind, local))
            }
            None => Ok(self.lookup(scope, kind, name)),
        }
    }

    fn statement_span(&self, unit: u16, _id: u32) -> Span {
        self.ast(unit)
            .map_or(Span::new(0, 0, 1, 1), |module| module.root.span)
    }

    /// Adds an error diagnostic.
    pub fn error(&mut self, code: DiagCode, unit: u16, span: Span, message: impl Into<String>) {
        self.diagnostics
            .push(Diagnostic::error(code, self.filename(unit), span, message));
    }

    /// Adds an error with a related span.
    pub fn error_with_related(
        &mut self,
        code: DiagCode,
        unit: u16,
        span: Span,
        message: impl Into<String>,
        related: Span,
    ) {
        self.diagnostics.push(
            Diagnostic::error(code, self.filename(unit), span, message).with_related(related),
        );
    }

    fn diagnostic(
        &self,
        code: DiagCode,
        unit: u16,
        span: Span,
        message: impl Into<String>,
    ) -> Diagnostic {
        Diagnostic::error(code, self.filename(unit), span, message)
    }

    fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(Diagnostic::is_error)
    }
}

/// Parses, resolves, and compiles a set of module texts.
pub fn compile(units: &[LoadUnit], options: &CompileOptions) -> Result<Compiled, CompileError> {
    if units.len() > MAX_MODULES_PER_LOAD {
        return Err(CompileError::from_diagnostics(vec![Diagnostic::error(
            DiagCode::LimitExceeded,
            "load",
            Span::new(0, 0, 1, 1),
            format!(
                "{} modules exceed the {MAX_MODULES_PER_LOAD}-module limit",
                units.len()
            ),
        )]));
    }
    let total_bytes: usize = units.iter().map(|unit| unit.text.len()).sum();
    if total_bytes > MAX_LOAD_BYTES {
        return Err(CompileError::from_diagnostics(vec![Diagnostic::error(
            DiagCode::LimitExceeded,
            "load",
            Span::new(0, 0, 1, 1),
            format!("{total_bytes} source bytes exceed the {MAX_LOAD_BYTES}-byte limit"),
        )]));
    }
    let mut parsed = Vec::with_capacity(units.len());
    let mut diagnostics = Vec::new();
    let mut diagnostic_total = 0u64;
    let mut statement_total = 0u64;
    for unit in units {
        let report = parse_module_bytes(&unit.filename, unit.text.as_bytes());
        diagnostic_total = diagnostic_total.saturating_add(report.diagnostics_report().total());
        diagnostics.extend(report.diagnostics().iter().cloned());
        if let Some(ast) = report.module() {
            statement_total = statement_total.saturating_add(ast.statement_count());
            if ast.statement_count() > MAX_STATEMENTS_PER_MODULE {
                diagnostics.push(Diagnostic::error(
                    DiagCode::StatementCount,
                    &unit.filename,
                    ast.root.span,
                    format!(
                        "module has {} statements; the limit is {MAX_STATEMENTS_PER_MODULE}",
                        ast.statement_count()
                    ),
                ));
            }
            parsed.push(Unit {
                filename: unit.filename.clone(),
                text: unit.text.clone(),
                ast: ast.clone(),
            });
        }
    }
    if diagnostics.iter().any(Diagnostic::is_error) {
        return Err(CompileError::with_total(diagnostics, diagnostic_total));
    }
    if let Some(diagnostic) = statement_limit_diagnostic(statement_total) {
        return Err(CompileError::from_diagnostics(vec![diagnostic]));
    }
    let mut program = Program::new(&parsed);
    program.build_graph()?;
    if program.has_errors() {
        return Err(CompileError::from_diagnostics(std::mem::take(
            &mut program.diagnostics,
        )));
    }
    program.build_scopes();
    program.collect_definitions();
    program.enable_features(options);
    program.check_identities();
    if program.has_errors() {
        return Err(CompileError::from_diagnostics(std::mem::take(
            &mut program.diagnostics,
        )));
    }
    let mut arena = uses::expand(&mut program);
    augment::apply(&mut program, &mut arena);
    if program.has_errors() {
        return Err(CompileError::from_diagnostics(std::mem::take(
            &mut program.diagnostics,
        )));
    }
    let node_count = if arena.overflow {
        arena.nodes.len().saturating_add(1)
    } else {
        arena.nodes.len()
    };
    if let Some(diagnostic) = schema_size_diagnostic(node_count) {
        return Err(CompileError::from_diagnostics(vec![diagnostic]));
    }
    let mut schema = crate::schema::build::build(&mut program, &arena);
    leafref::resolve(&mut program, &mut schema, &arena);
    augment::apply_deviations(&mut program, &mut schema);
    if program.has_errors() {
        return Err(CompileError::from_diagnostics(std::mem::take(
            &mut program.diagnostics,
        )));
    }
    let modules: Vec<crate::schema::digest::DigestModule<'_>> = program
        .main_modules
        .iter()
        .filter_map(|unit| {
            let ast = program.ast(*unit)?;
            Some(crate::schema::digest::DigestModule {
                name: ast.name.as_str(),
                revision: ast.revisions.first().map(|revision| revision.date.as_str()),
                source: program.units.get(usize::from(*unit))?.text.as_bytes(),
            })
        })
        .collect();
    schema.digest = crate::schema::digest::schema_digest(&modules);
    Ok(Compiled {
        schema,
        diagnostics: program.diagnostics,
    })
}

fn schema_size_diagnostic(count: usize) -> Option<Diagnostic> {
    (count > MAX_SCHEMA_NODES).then(|| {
        Diagnostic::error(
            DiagCode::SchemaTooLarge,
            "compile",
            Span::new(0, 0, 1, 1),
            format!("compiled schema has {count} nodes; the limit is {MAX_SCHEMA_NODES}"),
        )
    })
}

fn statement_limit_diagnostic(total: u64) -> Option<Diagnostic> {
    (total > MAX_STATEMENTS_PER_COMPILE).then(|| {
        Diagnostic::error(
            DiagCode::LimitExceeded,
            "compile",
            Span::new(0, 0, 1, 1),
            format!(
                "{total} statements exceed the {MAX_STATEMENTS_PER_COMPILE}-statement compile limit"
            ),
        )
    })
}

impl<'a> Program<'a> {
    fn build_graph(&mut self) -> Result<(), CompileError> {
        imports::build(self)?;
        Ok(())
    }

    fn build_scopes(&mut self) {
        scope::build(self);
    }

    fn collect_definitions(&mut self) {
        identity::collect(self);
    }

    fn enable_features(&mut self, options: &CompileOptions) {
        feature::enable(self, options);
    }

    fn check_identities(&mut self) {
        identity::check(self);
    }
}

#[cfg(test)]
mod tests {
    use super::{schema_size_diagnostic, statement_limit_diagnostic};
    use crate::error::DiagCode;
    use crate::limits::{MAX_SCHEMA_NODES, MAX_STATEMENTS_PER_COMPILE};

    #[test]
    fn the_schema_node_budget_is_refused_with_the_exact_count() {
        assert!(schema_size_diagnostic(MAX_SCHEMA_NODES).is_none());
        let diagnostic = schema_size_diagnostic(MAX_SCHEMA_NODES + 4).expect("limit diagnostic");
        assert_eq!(diagnostic.code, DiagCode::SchemaTooLarge);
        assert!(
            diagnostic.message.contains("200004"),
            "{}",
            diagnostic.message
        );
    }

    #[test]
    fn the_compile_statement_budget_is_refused_with_the_exact_count() {
        assert!(statement_limit_diagnostic(MAX_STATEMENTS_PER_COMPILE).is_none());
        let diagnostic =
            statement_limit_diagnostic(MAX_STATEMENTS_PER_COMPILE + 7).expect("limit diagnostic");
        assert_eq!(diagnostic.code, DiagCode::LimitExceeded);
        assert!(
            diagnostic.message.contains("5000007"),
            "{}",
            diagnostic.message
        );
    }

    #[test]
    fn the_compile_diagnostic_cap_retains_one_thousand_and_counts_the_rest() {
        use crate::error::Diagnostic;
        use crate::limits::MAX_DIAGNOSTICS_PER_COMPILE;
        use crate::span::Span;

        let diagnostics = (0..(MAX_DIAGNOSTICS_PER_COMPILE + 23))
            .map(|index| {
                Diagnostic::error(
                    DiagCode::UnknownKeyword,
                    "m.yang",
                    Span::new(0, 1, 1, 1),
                    format!("error {index}"),
                )
            })
            .collect();
        let error = super::CompileError::with_total(diagnostics, 1_500);
        assert_eq!(error.diagnostics.len(), MAX_DIAGNOSTICS_PER_COMPILE);
        assert_eq!(error.total, 1_500);
        assert!(error.truncated);
    }
}
