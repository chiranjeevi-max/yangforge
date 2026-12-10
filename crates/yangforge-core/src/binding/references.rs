//! Reference values projected through binding manifests.

use super::manifest::leaves_under;
use super::{Binding, BindingSet, RefKind};
use crate::instance::tree::Row;
use crate::instance::value::FieldValue;
use crate::schema::Schema;
use crate::schema::node::NodeKind;
use crate::schema::path::{LeafrefScope, ResolvedLeafref};
use crate::schema::types::BaseType;
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
pub(crate) enum ReferenceValues<'a> {
    Key(&'a String),
    Scalar(&'a String),
    Members(&'a [String]),
}

impl<'a> ReferenceValues<'a> {
    pub(crate) fn values(self) -> &'a [String] {
        match self {
            Self::Key(value) | Self::Scalar(value) => std::slice::from_ref(value),
            Self::Members(values) => values,
        }
    }
}

pub(crate) fn reference_values<'a>(
    binding: &Binding,
    row: &'a Row,
    leaf: &str,
    kind: RefKind,
) -> Option<ReferenceValues<'a>> {
    if binding.key.leaves.iter().any(|key| key == leaf) {
        return row.normalized.get(leaf).map(ReferenceValues::Key);
    }
    match (kind, row.fields.get(leaf)?) {
        (_, FieldValue::Scalar(value)) => Some(ReferenceValues::Scalar(value)),
        (RefKind::Member, FieldValue::Array(values)) => Some(ReferenceValues::Members(values)),
        (RefKind::Identity, FieldValue::Array(_)) => None,
    }
}

pub(crate) struct BoundLists<'a> {
    unique_tables: BTreeMap<u32, &'a str>,
    tables: BTreeMap<&'a str, BoundList<'a>>,
}

struct BoundList<'a> {
    node: u32,
    table: &'a str,
    fields: BTreeMap<&'a str, u32>,
    targets: BTreeMap<u32, Option<BoundValue<'a>>>,
}

impl<'a> BoundLists<'a> {
    pub(crate) fn new(schema: &Schema, bindings: &'a BindingSet) -> Self {
        let mut lists: BTreeMap<u32, Vec<&Binding>> = BTreeMap::new();
        for binding in bindings.iter() {
            if let Ok(list) = schema.find_display(&binding.schema_path) {
                lists.entry(list).or_default().push(binding);
            }
        }
        let mut unique_tables = BTreeMap::new();
        let mut tables = BTreeMap::new();
        for (node, bindings) in lists {
            if let [binding] = bindings.as_slice() {
                unique_tables.insert(node, binding.table.as_str());
            }
            let mut leaves: BTreeMap<&str, Option<u32>> = bindings
                .iter()
                .flat_map(|binding| binding.fields.values())
                .map(|name| (name.as_str(), None))
                .collect();
            let mut remaining = leaves.len();
            let mut candidates = leaves_under(schema, node);
            while remaining > 0
                && let Some(id) = candidates.next()
            {
                if let Some(slot) = schema.name(id).and_then(|name| leaves.get_mut(name))
                    && slot.is_none()
                {
                    *slot = Some(id);
                    remaining -= 1;
                }
            }
            for binding in bindings {
                let bound = BoundList::new(schema, node, binding, &leaves);
                tables.insert(bound.table, bound);
            }
        }
        Self {
            unique_tables,
            tables,
        }
    }

    pub(crate) fn source_leaf(
        &self,
        schema: &Schema,
        binding: &Binding,
        field: &str,
    ) -> Option<u32> {
        let list = self.tables.get(binding.table.as_str())?;
        if binding.key.leaves.iter().any(|key| key == field) {
            schema.child(list.node, field)
        } else {
            list.fields.get(field).copied()
        }
    }

    pub(crate) fn field(&self, table: &str, field: &str) -> Option<u32> {
        self.tables.get(table)?.fields.get(field).copied()
    }

    pub(crate) fn target(
        &self,
        schema: &Schema,
        reference: ResolvedLeafref,
        source_table: Option<&str>,
    ) -> Option<BoundLeaf<'a>> {
        let list = schema.enclosing_list(reference.target)?;
        let binding = match reference.scope {
            LeafrefScope::Global => {
                if schema
                    .data_parent(list)
                    .and_then(|parent| schema.enclosing_list(parent))
                    .is_some()
                {
                    return None;
                }
                self.tables.get(self.unique_tables.get(&list)?)?
            }
            LeafrefScope::WithinList(context) if context == list => {
                let binding = self.tables.get(source_table?)?;
                if binding.node != list {
                    return None;
                }
                binding
            }
            _ => return None,
        };
        let value = (*binding.targets.get(&reference.target)?)?;
        let comparison = match schema.type_of(reference.target)?.base {
            BaseType::Decimal64
            | BaseType::Bits
            | BaseType::Binary
            | BaseType::Empty
            | BaseType::Union => ValueComparison::Typed,
            BaseType::Identityref | BaseType::InstanceIdentifier => return None,
            _ => ValueComparison::Text,
        };
        Some(BoundLeaf {
            table: binding.table,
            value,
            scope: reference.scope,
            comparison,
        })
    }
}

impl<'a> BoundList<'a> {
    fn new(
        schema: &Schema,
        node: u32,
        binding: &'a Binding,
        leaves: &BTreeMap<&str, Option<u32>>,
    ) -> Self {
        let mut fields = BTreeMap::new();
        let mut targets = BTreeMap::new();
        for (field, name) in &binding.fields {
            let Some(id) = leaves.get(name.as_str()).copied().flatten() else {
                continue;
            };
            fields.insert(field.as_str(), id);
            // Multiple config fields mapped to one leaf leave its value ambiguous.
            targets
                .entry(id)
                .and_modify(|value| *value = None)
                .or_insert(Some(BoundValue::Field {
                    name: field,
                    multiple: schema.kind(id) == Some(NodeKind::LeafList),
                    defaulted: schema.defaults.contains_key(&id),
                }));
        }
        for key in &binding.key.leaves {
            if let Some(id) = schema.child(node, key) {
                targets.insert(
                    id,
                    Some(BoundValue::Key {
                        name: key,
                        whole_row: binding.key.leaves.len() == 1,
                    }),
                );
            }
        }
        Self {
            node,
            table: &binding.table,
            fields,
            targets,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct BoundLeaf<'a> {
    pub table: &'a str,
    value: BoundValue<'a>,
    pub scope: LeafrefScope,
    pub comparison: ValueComparison,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ValueComparison {
    Text,
    Typed,
}

#[derive(Clone, Copy)]
enum BoundValue<'a> {
    Key {
        name: &'a str,
        whole_row: bool,
    },
    Field {
        name: &'a str,
        multiple: bool,
        defaulted: bool,
    },
}

impl<'a> BoundLeaf<'a> {
    pub(crate) fn global_row_key(self) -> Option<&'a str> {
        (self.scope == LeafrefScope::Global
            && matches!(
                self.value,
                BoundValue::Key {
                    whole_row: true,
                    ..
                }
            ))
        .then_some(self.table)
    }

    pub(crate) fn omitted_default(self, row: &Row) -> bool {
        let BoundValue::Field {
            name,
            multiple,
            defaulted: true,
        } = self.value
        else {
            return false;
        };
        row.fields.get(name).is_none_or(
            |value| matches!(value, FieldValue::Array(values) if multiple && values.is_empty()),
        )
    }

    pub(crate) fn values(self, row: &Row) -> &[String] {
        match self.value {
            BoundValue::Key { name, .. } => {
                row.normalized.get(name).map_or(&[], std::slice::from_ref)
            }
            BoundValue::Field { name, multiple, .. } => match row.fields.get(name) {
                Some(FieldValue::Scalar(value)) => std::slice::from_ref(value),
                Some(FieldValue::Array(values)) if multiple => values,
                _ => &[],
            },
        }
    }
}
