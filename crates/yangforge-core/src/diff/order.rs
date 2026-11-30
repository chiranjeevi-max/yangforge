//! Deterministic topological ordering of components.

use super::graph::Components;
use super::model::Operation;
use std::collections::BTreeSet;

/// Orders operations by component and by `(phase, rank, key, field)`.
pub fn order(
    components: &Components,
    adjacency: &[Vec<usize>],
    operations: &[Operation],
) -> Option<Vec<usize>> {
    let count = components.items.len();
    let mut component_edges: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); count];
    let mut indegree: Vec<usize> = vec![0; count];
    for (from, targets) in adjacency.iter().enumerate() {
        let from_component = components.of.get(from).copied().unwrap_or(0);
        for target in targets {
            let target_component = components.of.get(*target).copied().unwrap_or(0);
            if from_component != target_component
                && component_edges
                    .get_mut(from_component)
                    .is_some_and(|edges| edges.insert(target_component))
                && let Some(slot) = indegree.get_mut(target_component)
            {
                *slot = slot.saturating_add(1);
            }
        }
    }
    let mut ready: BTreeSet<((u8, u32, String, String), usize)> = BTreeSet::new();
    for component in 0..count {
        if indegree.get(component).copied().unwrap_or(0) == 0 {
            let key = components
                .items
                .get(component)
                .and_then(|nodes| {
                    nodes
                        .iter()
                        .filter_map(|node| operations.get(*node))
                        .map(Operation::sort_key)
                        .min()
                })
                .unwrap_or((u8::MAX, u32::MAX, String::new(), String::new()));
            ready.insert((key, component));
        }
    }
    let mut order = Vec::new();
    while let Some((_, component)) = ready.pop_first() {
        let mut nodes = components.items.get(component).cloned().unwrap_or_default();
        nodes.sort_by_key(|node| {
            operations.get(*node).map_or(
                (u8::MAX, u32::MAX, String::new(), String::new()),
                Operation::sort_key,
            )
        });
        order.extend(nodes);
        if let Some(targets) = component_edges.get(component) {
            for target in targets {
                if let Some(slot) = indegree.get_mut(*target) {
                    *slot = slot.saturating_sub(1);
                    if *slot == 0 {
                        let key = components
                            .items
                            .get(*target)
                            .and_then(|nodes| {
                                nodes
                                    .iter()
                                    .filter_map(|node| operations.get(*node))
                                    .map(Operation::sort_key)
                                    .min()
                            })
                            .unwrap_or((u8::MAX, u32::MAX, String::new(), String::new()));
                        ready.insert((key, *target));
                    }
                }
            }
        }
    }
    if order.len() == operations.len() {
        Some(order)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::order;
    use crate::diff::graph::tarjan;
    use crate::diff::model::{OpKind, Operation};

    fn operation(id: &str, phase: u8, key: &str) -> Operation {
        Operation {
            id: id.to_string(),
            kind: OpKind::Create,
            phase,
            table: "T".to_string(),
            key: key.to_string(),
            rank: 10,
            before: None,
            after: None,
            delta: Vec::new(),
            reason: None,
        }
    }

    #[test]
    fn components_order_by_their_smallest_key() {
        let operations = vec![operation("a", 1, "b"), operation("b", 1, "a")];
        let components = tarjan(&[Vec::new(), Vec::new()]);
        let ordered = order(&components, &[Vec::new(), Vec::new()], &operations);
        assert_eq!(ordered, Some(vec![1, 0]));
    }
}
