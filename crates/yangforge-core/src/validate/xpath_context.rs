//! A validation-time instance tree for evaluating `must` and `when`.
//!
//! The projected config_db tree holds rows and fields, not schema nodes. This
//! adapter materialises the bound list entries as an XPath data tree so a
//! supported expression can be evaluated at the instance that carries the
//! constraint. A path that leaves the bound tables is undecidable and is
//! reported unverifiable rather than evaluated against a partial tree.

use crate::binding::BindingSet;
use crate::binding::references::BoundLists;
use crate::instance::tree::Instance;
use crate::instance::value::FieldValue;
use crate::schema::Schema;
use crate::schema::node::{NO_NODE, NodeKind};
use crate::schema::xpath::{Context, Expr, PathExpr, PredicateValue, Step, XNode};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) struct ValidationXPath<'a> {
    schema: &'a Schema,
    nodes: Vec<InstanceNode>,
    root: XNode,
    values: BTreeMap<(String, String, u32), Vec<usize>>,
    covered: BTreeSet<u32>,
}

struct InstanceNode {
    schema: u32,
    parent: Option<usize>,
    children: Vec<usize>,
    value: Option<String>,
}

impl<'a> ValidationXPath<'a> {
    pub(crate) fn new(
        schema: &'a Schema,
        bindings: &BindingSet,
        instance: &Instance,
        lists: &BoundLists<'_>,
    ) -> Self {
        let mut tree = Self {
            schema,
            nodes: vec![InstanceNode {
                schema: NO_NODE,
                parent: None,
                children: Vec::new(),
                value: None,
            }],
            root: XNode(0),
            values: BTreeMap::new(),
            covered: covered_nodes(schema, bindings),
        };
        tree.build(bindings, instance, lists);
        tree
    }

    fn build(&mut self, bindings: &BindingSet, instance: &Instance, lists: &BoundLists<'_>) {
        for binding in bindings.iter() {
            let Ok(list) = self.schema.find_display(&binding.schema_path) else {
                continue;
            };
            let Some(table) = instance.table(&binding.table) else {
                continue;
            };
            let mut ancestors = Vec::new();
            let mut current = data_parent(self.schema, list);
            while let Some(id) = current {
                ancestors.push(id);
                current = data_parent(self.schema, id);
            }
            ancestors.reverse();
            for row in table.rows.values() {
                let mut container = self.root.0;
                for id in &ancestors {
                    container = self.ensure_container(container, *id);
                    self.record(&binding.table, &row.key_text, *id, container);
                }
                let entry = self.push(container, list, None);
                self.record(&binding.table, &row.key_text, list, entry);
                for leaf_name in &binding.key.leaves {
                    let (Some(value), Some(leaf)) = (
                        row.normalized.get(leaf_name),
                        self.schema.child(list, leaf_name),
                    ) else {
                        continue;
                    };
                    let node = self.push(entry, leaf, Some(value.clone()));
                    self.record(&binding.table, &row.key_text, leaf, node);
                }
                for field in binding.fields.keys() {
                    let Some(leaf) = lists.field(&binding.table, field) else {
                        continue;
                    };
                    let Some(chain) = chain_under(self.schema, leaf, list) else {
                        continue;
                    };
                    let Some(field_value) = row.fields.get(field) else {
                        continue;
                    };
                    if matches!(field_value, FieldValue::Array(values) if values.is_empty()) {
                        continue;
                    }
                    let mut parent = entry;
                    for id in chain {
                        parent = self.ensure_container(parent, id);
                        self.record(&binding.table, &row.key_text, id, parent);
                    }
                    match field_value {
                        FieldValue::Scalar(value) => {
                            let node = self.push(parent, leaf, Some(value.clone()));
                            self.record(&binding.table, &row.key_text, leaf, node);
                        }
                        FieldValue::Array(values) => {
                            for value in values {
                                let node = self.push(parent, leaf, Some(value.clone()));
                                self.record(&binding.table, &row.key_text, leaf, node);
                            }
                        }
                    }
                }
            }
        }
    }

    fn ensure_container(&mut self, parent: usize, schema: u32) -> usize {
        if let Some(node) = self
            .nodes
            .get(parent)
            .and_then(|node| {
                node.children.iter().find(|child| {
                    self.nodes
                        .get(**child)
                        .is_some_and(|node| node.schema == schema)
                })
            })
            .copied()
        {
            return node;
        }
        self.push(parent, schema, None)
    }

    fn push(&mut self, parent: usize, schema: u32, value: Option<String>) -> usize {
        let index = self.nodes.len();
        self.nodes.push(InstanceNode {
            schema,
            parent: Some(parent),
            children: Vec::new(),
            value,
        });
        if let Some(node) = self.nodes.get_mut(parent) {
            node.children.push(index);
        }
        index
    }

    fn record(&mut self, table: &str, key: &str, schema: u32, node: usize) {
        self.values
            .entry((table.to_string(), key.to_string(), schema))
            .or_default()
            .push(node);
    }

    /// The instance node for a constrained schema node.
    ///
    /// A choice or case is not a data node, so its constraint is evaluated at
    /// its nearest data ancestor. Every other node must have an instance
    /// recorded for the row: walking past an absent container would evaluate
    /// its constraint at the parent row, which RFC 7950 §8.1 does not require.
    pub(crate) fn node_for(
        &self,
        table: &str,
        key: &str,
        schema_node: u32,
        value: Option<&str>,
    ) -> Option<XNode> {
        let mut current = schema_node;
        loop {
            if matches!(
                self.schema.kind(current),
                Some(NodeKind::Choice | NodeKind::Case)
            ) {
                current = data_parent(self.schema, current)?;
                continue;
            }
            let nodes = self
                .values
                .get(&(table.to_string(), key.to_string(), current))?;
            let found = value
                .and_then(|value| {
                    nodes.iter().copied().find(|node| {
                        self.nodes.get(*node).and_then(|node| node.value.as_deref()) == Some(value)
                    })
                })
                .or_else(|| nodes.first().copied())?;
            return Some(XNode(found));
        }
    }

    /// Whether every path step in an expression resolves through a bound
    /// table. A false answer is the reason the expression is unverifiable.
    pub(crate) fn decidable(&self, expr: &Expr, from: u32) -> Result<(), String> {
        walk_expr(self.schema, &self.covered, expr, from)
    }
}

impl Context for ValidationXPath<'_> {
    fn root(&self) -> XNode {
        self.root
    }

    fn children(&self, node: XNode) -> Vec<XNode> {
        self.nodes
            .get(node.0)
            .map(|node| node.children.iter().map(|child| XNode(*child)).collect())
            .unwrap_or_default()
    }

    fn parent(&self, node: XNode) -> Option<XNode> {
        self.nodes
            .get(node.0)
            .and_then(|node| node.parent)
            .map(XNode)
    }

    fn name(&self, node: XNode) -> &str {
        self.nodes
            .get(node.0)
            .filter(|node| node.schema != NO_NODE)
            .and_then(|node| self.schema.name(node.schema))
            .unwrap_or("")
    }

    fn value(&self, node: XNode) -> Option<&str> {
        self.nodes
            .get(node.0)
            .and_then(|node| node.value.as_deref())
    }

    fn prefix(&self, node: XNode) -> Option<&str> {
        self.nodes
            .get(node.0)
            .filter(|node| node.schema != NO_NODE)
            .and_then(|node| self.schema.module(node.schema))
            .map(|module| module.prefix.as_str())
    }
}

fn covered_nodes(schema: &Schema, bindings: &BindingSet) -> BTreeSet<u32> {
    let mut covered = BTreeSet::new();
    for binding in bindings.iter() {
        let Ok(list) = schema.find_display(&binding.schema_path) else {
            continue;
        };
        let mut stack = vec![list];
        while let Some(id) = stack.pop() {
            if !covered.insert(id) {
                continue;
            }
            stack.extend(schema.children(id));
        }
        let mut current = Some(list);
        while let Some(id) = current {
            covered.insert(id);
            current = data_parent(schema, id);
        }
    }
    covered
}

fn walk_expr(
    schema: &Schema,
    covered: &BTreeSet<u32>,
    expr: &Expr,
    from: u32,
) -> Result<(), String> {
    match expr {
        Expr::Or(left, right) | Expr::And(left, right) => {
            walk_expr(schema, covered, left, from)?;
            walk_expr(schema, covered, right, from)
        }
        Expr::Not(inner) | Expr::Count(inner) => walk_expr(schema, covered, inner, from),
        Expr::Compare { left, right, .. } => {
            walk_expr(schema, covered, left, from)?;
            walk_expr(schema, covered, right, from)
        }
        Expr::Path(path) => walk_path(schema, covered, path, from),
        Expr::String(_) | Expr::Number(_) | Expr::Boolean(_) => Ok(()),
    }
}

fn walk_path(
    schema: &Schema,
    covered: &BTreeSet<u32>,
    path: &PathExpr,
    from: u32,
) -> Result<(), String> {
    let mut current = if path.absolute {
        None
    } else {
        Some(data_self(schema, from))
    };
    for step in &path.steps {
        match step {
            Step::Parent => {
                let Some(parent) = current.and_then(|id| data_parent(schema, id)) else {
                    return Err("path climbs above the schema root".to_string());
                };
                current = Some(parent);
            }
            Step::SelfStep => {}
            Step::Child {
                prefix,
                name,
                predicate,
            } => {
                check_prefix(schema, prefix.as_deref())?;
                let found = find_data_child(schema, current, name, prefix.as_deref())
                    .ok_or_else(|| format!("path step `{name}` is not a bound schema node"))?;
                if !covered.contains(&found) {
                    return Err(format!("path step `{name}` leaves the bound tables"));
                }
                if let Some((key, value)) = predicate {
                    let key_node = find_data_child(schema, Some(found), key, None)
                        .ok_or_else(|| format!("predicate key `{key}` is not a schema node"))?;
                    if !covered.contains(&key_node) {
                        return Err(format!("predicate key `{key}` leaves the bound tables"));
                    }
                    if let PredicateValue::Current(steps) = value {
                        walk_steps(schema, covered, steps, from)?;
                    }
                }
                current = Some(found);
            }
        }
    }
    Ok(())
}

fn walk_steps(
    schema: &Schema,
    covered: &BTreeSet<u32>,
    steps: &[Step],
    from: u32,
) -> Result<(), String> {
    let mut current = Some(data_self(schema, from));
    for step in steps {
        match step {
            Step::Parent => {
                let Some(parent) = current.and_then(|id| data_parent(schema, id)) else {
                    return Err("predicate path climbs above the schema root".to_string());
                };
                current = Some(parent);
            }
            Step::SelfStep => {}
            Step::Child { prefix, name, .. } => {
                check_prefix(schema, prefix.as_deref())?;
                let found = find_data_child(schema, current, name, prefix.as_deref())
                    .ok_or_else(|| format!("predicate step `{name}` is not a schema node"))?;
                if !covered.contains(&found) {
                    return Err(format!("predicate step `{name}` leaves the bound tables"));
                }
                current = Some(found);
            }
        }
    }
    Ok(())
}

fn check_prefix(schema: &Schema, prefix: Option<&str>) -> Result<(), String> {
    let Some(prefix) = prefix else {
        return Ok(());
    };
    if schema
        .modules
        .iter()
        .any(|module| module.prefix == prefix || module.name == prefix)
    {
        Ok(())
    } else {
        Err(format!("prefix `{prefix}` is not a bound module"))
    }
}

fn data_self(schema: &Schema, node: u32) -> u32 {
    if matches!(schema.kind(node), Some(NodeKind::Choice | NodeKind::Case)) {
        data_parent(schema, node).unwrap_or(node)
    } else {
        node
    }
}

fn data_parent(schema: &Schema, node: u32) -> Option<u32> {
    let mut current = schema.node(node)?.parent;
    while current != NO_NODE {
        let kind = schema.kind(current);
        if !matches!(kind, Some(NodeKind::Choice | NodeKind::Case)) {
            return Some(current);
        }
        current = schema.node(current)?.parent;
    }
    None
}

fn chain_under(schema: &Schema, leaf: u32, list: u32) -> Option<Vec<u32>> {
    let mut chain = Vec::new();
    let mut current = data_parent(schema, leaf);
    while let Some(id) = current {
        if id == list {
            chain.reverse();
            return Some(chain);
        }
        chain.push(id);
        current = data_parent(schema, id);
    }
    None
}

fn find_data_child(
    schema: &Schema,
    parent: Option<u32>,
    name: &str,
    prefix: Option<&str>,
) -> Option<u32> {
    let candidates: Vec<u32> = match parent {
        Some(parent) => schema.children(parent).collect(),
        None => schema.roots.clone(),
    };
    for id in candidates {
        match schema.kind(id) {
            Some(NodeKind::Choice | NodeKind::Case) => {
                if let Some(found) = find_data_child(schema, Some(id), name, prefix) {
                    return Some(found);
                }
            }
            _ => {
                if schema.name(id) == Some(name) && prefix_matches(schema, id, prefix) {
                    return Some(id);
                }
            }
        }
    }
    None
}

fn prefix_matches(schema: &Schema, id: u32, prefix: Option<&str>) -> bool {
    let Some(prefix) = prefix else {
        return true;
    };
    schema
        .module(id)
        .is_some_and(|module| module.prefix == prefix || module.name == prefix)
}
