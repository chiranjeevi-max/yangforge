//! Reference values projected through binding manifests.

use super::{Binding, BindingSet, RefKind, find_leaf_under};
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

pub(crate) fn source_leaf(
    schema: &Schema,
    list: u32,
    binding: &Binding,
    field: &str,
) -> Option<u32> {
    if binding.key.leaves.iter().any(|key| key == field) {
        schema.child(list, field)
    } else {
        find_leaf_under(schema, list, binding.fields.get(field)?)
    }
}

pub(crate) struct BoundLists<'a>(BTreeMap<u32, Option<&'a Binding>>);

impl<'a> BoundLists<'a> {
    pub(crate) fn new(schema: &Schema, bindings: &'a BindingSet) -> Self {
        let mut lists = BTreeMap::new();
        for binding in bindings.iter() {
            if let Ok(list) = schema.find_display(&binding.schema_path)
                && schema.kind(list) == Some(NodeKind::List)
            {
                // Two tables mapped onto one list supply no unique row identity.
                lists
                    .entry(list)
                    .and_modify(|slot| *slot = None)
                    .or_insert(Some(binding));
            }
        }
        Self(lists)
    }

    pub(crate) fn target(
        &self,
        schema: &Schema,
        reference: ResolvedLeafref,
    ) -> Option<BoundLeaf<'a>> {
        let list = schema.enclosing_list(reference.target)?;
        match reference.scope {
            LeafrefScope::Global => {}
            LeafrefScope::WithinList(context) if context == list => {}
            _ => return None,
        }
        if schema
            .data_parent(list)
            .and_then(|parent| schema.enclosing_list(parent))
            .is_some()
        {
            return None;
        }
        let binding = (*self.0.get(&list)?)?;
        let comparison = match schema.type_of(reference.target)?.base {
            BaseType::Decimal64
            | BaseType::Bits
            | BaseType::Binary
            | BaseType::Empty
            | BaseType::Union => ValueComparison::Typed,
            BaseType::Identityref | BaseType::InstanceIdentifier => return None,
            _ => ValueComparison::Text,
        };
        let key = binding
            .key
            .leaves
            .iter()
            .find(|name| schema.child(list, name) == Some(reference.target));
        let value = if let Some(key) = key {
            BoundValue::Key {
                name: key,
                whole_row: binding.key.leaves.len() == 1,
            }
        } else {
            // The flattened snapshot cannot decide whether an omitted default
            // is active inside its YANG instance context.
            if schema.defaults.contains_key(&reference.target) {
                return None;
            }
            let mut fields = binding
                .fields
                .iter()
                .filter(|(_, leaf)| find_leaf_under(schema, list, leaf) == Some(reference.target));
            let (field, _) = fields.next()?;
            if fields.next().is_some() {
                return None;
            }
            BoundValue::Field {
                name: field,
                multiple: schema.kind(reference.target) == Some(NodeKind::LeafList),
            }
        };
        Some(BoundLeaf {
            table: &binding.table,
            value,
            scope: reference.scope,
            comparison,
        })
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
    Key { name: &'a str, whole_row: bool },
    Field { name: &'a str, multiple: bool },
}

impl<'a> BoundLeaf<'a> {
    pub(crate) fn global_row_key(self) -> Option<&'a str> {
        (self.scope == LeafrefScope::Global
            && self.comparison == ValueComparison::Text
            && matches!(
                self.value,
                BoundValue::Key {
                    whole_row: true,
                    ..
                }
            ))
        .then_some(self.table)
    }

    pub(crate) fn values(self, row: &Row) -> &[String] {
        match self.value {
            BoundValue::Key { name, .. } => {
                row.normalized.get(name).map_or(&[], std::slice::from_ref)
            }
            BoundValue::Field { name, multiple } => match row.fields.get(name) {
                Some(FieldValue::Scalar(value)) => std::slice::from_ref(value),
                Some(FieldValue::Array(values)) if multiple => values,
                _ => &[],
            },
        }
    }
}
