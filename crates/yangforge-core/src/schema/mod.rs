//! The compiled schema: node slab, modules, types, identities, and lookups.

pub mod build;
pub mod digest;
pub mod node;
pub mod path;
pub mod pattern;
pub mod types;
pub mod xpath;

use crate::schema::node::{NO_NODE, Node, NodeKind, flags};
use crate::schema::types::TypeDef;
use crate::span::Span;
use std::collections::BTreeMap;

/// One loaded module's metadata and retained source.
#[derive(Debug, Clone)]
pub struct ModuleInfo {
    /// Module name.
    pub name: String,
    /// Namespace URI.
    pub namespace: String,
    /// Declared prefix.
    pub prefix: String,
    /// Newest revision date, when declared.
    pub revision: Option<String>,
    /// Retained source text for finding excerpts.
    pub source: String,
}

/// One identity definition.
#[derive(Debug, Clone)]
pub struct IdentityDef {
    /// Defining module index.
    pub module: u16,
    /// Identity name.
    pub name: String,
    /// Direct bases as `(module, name)`.
    pub bases: Vec<(u16, String)>,
    /// Span of the `identity` statement.
    pub span: Span,
}

impl IdentityDef {
    /// Canonical `module:name` key.
    pub fn key(&self, modules: &[ModuleInfo]) -> String {
        let name = modules
            .get(usize::from(self.module))
            .map_or("", |module| module.name.as_str());
        format!("{name}:{}", self.name)
    }
}

/// One feature definition.
#[derive(Debug, Clone)]
pub struct FeatureDef {
    /// Defining module index.
    pub module: u16,
    /// Feature name.
    pub name: String,
    /// Span of the `feature` statement.
    pub span: Span,
}

/// One path excluded by a disabled `if-feature`.
#[derive(Debug, Clone)]
pub struct ExcludedPath {
    /// Display path of the excluded subtree.
    pub path: String,
    /// Feature expression that excluded it.
    pub expression: String,
    /// Span of the `if-feature` statement.
    pub span: Span,
}

/// One deviation that was indexed but never applied.
#[derive(Debug, Clone)]
pub struct DeviationRecord {
    /// Module that declares the deviation.
    pub module: u16,
    /// Absolute schema node identifier as written.
    pub target: String,
    /// Span of the `deviation` statement.
    pub span: Span,
    /// Whether the target was found and marked.
    pub applied: bool,
}

/// A constraint that cannot be evaluated.
#[derive(Debug, Clone)]
pub struct Unverifiable {
    /// Node the constraint applies to.
    pub node: u32,
    /// Stable reason.
    pub reason: String,
    /// Span of the statement that introduced it.
    pub span: Span,
}

/// Which constraint statement introduced an expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConstraintKind {
    /// `must`
    Must,
    /// `when`
    When,
}

/// One `must` or `when` expression with its support status.
#[derive(Debug, Clone)]
pub struct Constraint {
    /// Statement kind.
    pub kind: ConstraintKind,
    /// Expression as written.
    pub expression: String,
    /// Span of the constraint statement.
    pub span: Span,
    /// Whether the expression is in the evaluated subset.
    pub support: crate::schema::xpath::XPathSupport,
}

/// A failure from a schema path lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LookupError {
    /// No node matches the path.
    NotFound,
    /// The first segment matches more than one module.
    Ambiguous(Vec<u32>),
    /// A segment names an unknown prefix.
    UnknownPrefix(String),
}

/// The compiled schema.
#[derive(Debug, Clone)]
pub struct Schema {
    /// Node slab.
    pub nodes: Vec<Node>,
    /// Interned local names.
    pub names: Vec<String>,
    /// Loaded modules in compile order.
    pub modules: Vec<ModuleInfo>,
    /// Type slab.
    pub types: Vec<TypeDef>,
    /// Key node ids, contiguous per list.
    pub keys: Vec<u32>,
    /// Source span of each node's defining statement.
    pub spans: Vec<Span>,
    /// Expanded-tree node that produced each schema node.
    pub expanded: Vec<u32>,
    /// Top-level data and operation nodes in compile order.
    pub roots: Vec<u32>,
    /// Identity definitions.
    pub identities: Vec<IdentityDef>,
    /// Feature definitions.
    pub features: Vec<FeatureDef>,
    /// Subtrees excluded by disabled features.
    pub excluded: Vec<ExcludedPath>,
    /// Deviations that were indexed and never applied.
    pub deviations: Vec<DeviationRecord>,
    /// Constraints outside the subset.
    pub unverifiable: Vec<Unverifiable>,
    /// Leaf and leaf-list defaults by node.
    pub defaults: BTreeMap<u32, Vec<String>>,
    /// `must` and `when` expressions by node.
    pub constraints: BTreeMap<u32, Vec<Constraint>>,
    /// `min-elements` by node.
    pub min_elements: BTreeMap<u32, u32>,
    /// `max-elements` by node; `None` is `unbounded`.
    pub max_elements: BTreeMap<u32, Option<u32>>,
    /// Nodes that are mandatory, directly or through a mandatory descendant.
    pub mandatory_effective: std::collections::BTreeSet<u32>,
    /// Digest over sorted, length-prefixed module bytes.
    pub digest: u64,
    /// `(module, local name)` to node for every node.
    by_module_name: BTreeMap<(u16, String), u32>,
    /// `(parent, local name)` to node for every non-root node.
    by_child: BTreeMap<(u32, String), u32>,
}

impl Schema {
    /// An empty schema, used while building.
    pub(crate) fn new() -> Self {
        Self {
            nodes: Vec::new(),
            names: Vec::new(),
            modules: Vec::new(),
            types: Vec::new(),
            keys: Vec::new(),
            spans: Vec::new(),
            expanded: Vec::new(),
            roots: Vec::new(),
            identities: Vec::new(),
            features: Vec::new(),
            excluded: Vec::new(),
            deviations: Vec::new(),
            unverifiable: Vec::new(),
            defaults: BTreeMap::new(),
            constraints: BTreeMap::new(),
            min_elements: BTreeMap::new(),
            max_elements: BTreeMap::new(),
            mandatory_effective: std::collections::BTreeSet::new(),
            digest: 0,
            by_module_name: BTreeMap::new(),
            by_child: BTreeMap::new(),
        }
    }

    /// Indexes names after the slab is complete.
    pub(crate) fn index(&mut self) {
        for (index, node) in self.nodes.iter().enumerate() {
            let Ok(id) = u32::try_from(index) else {
                continue;
            };
            let Some(name) = self
                .names
                .get(usize::try_from(node.name).unwrap_or(usize::MAX))
            else {
                continue;
            };
            if node.parent == NO_NODE {
                self.by_module_name.insert((node.module, name.clone()), id);
            } else {
                self.by_child.insert((node.parent, name.clone()), id);
            }
        }
    }

    /// An empty schema with no modules.
    pub fn empty() -> Self {
        Self::new()
    }

    /// One node.
    pub fn node(&self, id: u32) -> Option<&Node> {
        self.nodes.get(usize::try_from(id).unwrap_or(usize::MAX))
    }

    /// The nearest ancestor that is a data node, skipping choice and case.
    pub fn data_parent(&self, id: u32) -> Option<u32> {
        let mut current = self.node(id)?.parent;
        while current != NO_NODE {
            if !matches!(self.kind(current), Some(NodeKind::Choice | NodeKind::Case)) {
                return Some(current);
            }
            current = self.node(current)?.parent;
        }
        None
    }

    /// A data child by local name, looking through choice and case.
    pub fn data_child(&self, parent: Option<u32>, name: &str) -> Option<u32> {
        let candidates: Vec<u32> = match parent {
            Some(parent) => self.children(parent).collect(),
            None => self.roots.clone(),
        };
        for id in candidates {
            if matches!(self.kind(id), Some(NodeKind::Choice | NodeKind::Case)) {
                if let Some(found) = self.data_child(Some(id), name) {
                    return Some(found);
                }
            } else if self.name(id) == Some(name) {
                return Some(id);
            }
        }
        None
    }

    /// The local name of a node.
    pub fn name(&self, id: u32) -> Option<&str> {
        let node = self.node(id)?;
        self.names
            .get(usize::try_from(node.name).unwrap_or(usize::MAX))
            .map(String::as_str)
    }

    /// The module of a node.
    pub fn module(&self, id: u32) -> Option<&ModuleInfo> {
        let node = self.node(id)?;
        self.modules.get(usize::from(node.module))
    }

    /// The span of a node's defining statement.
    pub fn span(&self, id: u32) -> Option<Span> {
        self.spans
            .get(usize::try_from(id).unwrap_or(usize::MAX))
            .copied()
    }

    /// The type of a leaf or leaf-list.
    pub fn type_of(&self, id: u32) -> Option<&TypeDef> {
        let node = self.node(id)?;
        if node.type_id == crate::schema::node::NO_TYPE {
            return None;
        }
        self.types
            .get(usize::try_from(node.type_id).unwrap_or(usize::MAX))
    }

    /// Children in display order.
    pub fn children(&self, id: u32) -> Children<'_> {
        let first = self.node(id).map_or(NO_NODE, |node| node.first_child);
        Children {
            schema: self,
            next: first,
        }
    }

    /// Key leaves of a list.
    pub fn key_ids(&self, id: u32) -> Vec<u32> {
        let Some(node) = self.node(id) else {
            return Vec::new();
        };
        let start = usize::try_from(node.first_key).unwrap_or(usize::MAX);
        let count = usize::from(node.key_count);
        self.keys
            .get(start..start.saturating_add(count))
            .map(<[u32]>::to_vec)
            .unwrap_or_default()
    }

    /// A direct child by local name.
    pub fn child(&self, parent: u32, name: &str) -> Option<u32> {
        self.by_child.get(&(parent, name.to_string())).copied()
    }

    /// A node by module index and local name.
    pub fn find_by_name(&self, module: u16, name: &str) -> Option<u32> {
        self.by_module_name
            .get(&(module, name.to_string()))
            .copied()
    }

    /// The display path of a node: `/prefix:name/child`.
    pub fn display_path(&self, id: u32) -> String {
        let mut segments: Vec<String> = Vec::new();
        let mut current = Some(id);
        let mut guard = 0u32;
        while let Some(node_id) = current {
            if guard > 4096 {
                break;
            }
            guard = guard.saturating_add(1);
            let Some(node) = self.node(node_id) else {
                break;
            };
            let name = self.name(node_id).unwrap_or("");
            let module = self.modules.get(usize::from(node.module));
            let parent_module = if node.parent == NO_NODE {
                None
            } else {
                self.node(node.parent)
                    .and_then(|parent| self.modules.get(usize::from(parent.module)))
            };
            let segment = match module {
                Some(module)
                    if parent_module.is_none()
                        || parent_module.is_some_and(|parent| parent.name != module.name) =>
                {
                    format!("{}:{name}", module.prefix)
                }
                _ => name.to_string(),
            };
            segments.push(segment);
            current = if node.parent == NO_NODE {
                None
            } else {
                Some(node.parent)
            };
        }
        segments.reverse();
        let mut out = String::new();
        for segment in segments {
            out.push('/');
            out.push_str(&segment);
        }
        if out.is_empty() {
            out.push('/');
        }
        out
    }

    /// The stable identity string of a node.
    pub fn identity_path(&self, id: u32) -> String {
        let mut steps: Vec<String> = Vec::new();
        let mut current = Some(id);
        let mut guard = 0u32;
        while let Some(node_id) = current {
            if guard > 4096 {
                break;
            }
            guard = guard.saturating_add(1);
            let Some(node) = self.node(node_id) else {
                break;
            };
            let namespace = self
                .modules
                .get(usize::from(node.module))
                .map_or("", |module| module.namespace.as_str());
            let name = self.name(node_id).unwrap_or("");
            steps.push(format!("({namespace},{name})"));
            current = if node.parent == NO_NODE {
                None
            } else {
                Some(node.parent)
            };
        }
        steps.reverse();
        format!("{{{}}}", steps.join(","))
    }

    /// The gNMI schema path: `module:/step/step`.
    pub fn gnmi_path(&self, id: u32) -> String {
        let mut steps: Vec<String> = Vec::new();
        let mut current = Some(id);
        let mut guard = 0u32;
        while let Some(node_id) = current {
            if guard > 4096 {
                break;
            }
            guard = guard.saturating_add(1);
            let Some(node) = self.node(node_id) else {
                break;
            };
            steps.push(self.name(node_id).unwrap_or("").to_string());
            current = if node.parent == NO_NODE {
                None
            } else {
                Some(node.parent)
            };
        }
        steps.reverse();
        let origin = self
            .node(id)
            .and_then(|node| self.modules.get(usize::from(node.module)))
            .map_or("", |module| module.name.as_str());
        let mut out = format!("{origin}:");
        for step in steps {
            out.push('/');
            out.push_str(&step);
        }
        out
    }

    /// Resolves a display path.
    pub fn find_display(&self, path: &str) -> Result<u32, LookupError> {
        let mut current: Option<u32> = None;
        let mut segments = path
            .split('/')
            .filter(|segment| !segment.is_empty())
            .peekable();
        if segments.peek().is_none() {
            return Err(LookupError::NotFound);
        }
        for segment in segments {
            let (prefix, name) = match segment.split_once(':') {
                Some((prefix, name)) => (Some(prefix), name),
                None => (None, segment),
            };
            let matches_prefix = |id: u32| {
                prefix.is_none_or(|prefix| {
                    self.module(id)
                        .is_some_and(|module| module.prefix == prefix || module.name == prefix)
                })
            };
            match current {
                None => {
                    let candidates: Vec<u32> = self
                        .roots
                        .iter()
                        .copied()
                        .filter(|id| self.name(*id) == Some(name) && matches_prefix(*id))
                        .collect();
                    match candidates.as_slice() {
                        [] => return Err(LookupError::NotFound),
                        [only] => current = Some(*only),
                        many => return Err(LookupError::Ambiguous(many.to_vec())),
                    }
                }
                Some(parent) => {
                    // Duplicate child names are a compile error, so the
                    // `by_child` index has the only candidate below a parent.
                    let Some(child) = self.child(parent, name) else {
                        return Err(LookupError::NotFound);
                    };
                    if !matches_prefix(child) {
                        return Err(LookupError::NotFound);
                    }
                    current = Some(child);
                }
            }
        }
        current.ok_or(LookupError::NotFound)
    }

    /// Whether a node is a list key.
    pub fn is_key(&self, id: u32) -> bool {
        self.node(id).is_some_and(|node| node.has(flags::KEY))
    }

    /// Whether a node's subtree contains a constraint outside the subset.
    pub fn is_unverifiable(&self, id: u32) -> bool {
        self.node(id)
            .is_some_and(|node| node.has(flags::UNVERIFIABLE))
    }

    /// Every node in pre-order.
    pub fn iter(&self) -> impl Iterator<Item = (u32, &Node)> {
        self.nodes
            .iter()
            .enumerate()
            .filter_map(|(index, node)| u32::try_from(index).ok().map(|id| (id, node)))
    }

    /// The kind of a node.
    pub fn kind(&self, id: u32) -> Option<NodeKind> {
        self.node(id).and_then(Node::kind)
    }
}

/// Iterator over a node's children.
pub struct Children<'a> {
    schema: &'a Schema,
    next: u32,
}

impl Iterator for Children<'_> {
    type Item = u32;

    fn next(&mut self) -> Option<Self::Item> {
        if self.next == NO_NODE {
            return None;
        }
        let current = self.next;
        self.next = self
            .schema
            .node(current)
            .map_or(NO_NODE, |node| node.next_sibling);
        Some(current)
    }
}
