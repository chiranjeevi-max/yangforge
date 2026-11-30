//! Cycle inspection for the diff plan.

use super::graph::Components;
use super::model::Edge;

/// Returns the edges inside one component.
pub fn component_edges(
    component: &[usize],
    adjacency: &[Vec<usize>],
    edges: &[Edge],
    operations: &[String],
) -> Vec<Edge> {
    let mut out = Vec::new();
    for node in component {
        let Some(targets) = adjacency.get(*node) else {
            continue;
        };
        for target in targets {
            if component.contains(target)
                && let (Some(from), Some(to)) = (operations.get(*node), operations.get(*target))
                && let Some(edge) = edges
                    .iter()
                    .find(|edge| edge.from == *from && edge.to == *to)
            {
                out.push(edge.clone());
            }
        }
    }
    out.sort_by(|left, right| (&left.from, &left.to).cmp(&(&right.from, &right.to)));
    out
}

/// Whether any component is a cycle, including a self-loop.
pub fn has_cycle(components: &Components, adjacency: &[Vec<usize>]) -> bool {
    components.items.iter().any(|component| {
        component.len() > 1
            || component.first().is_some_and(|node| {
                adjacency
                    .get(*node)
                    .is_some_and(|edges| edges.contains(node))
            })
    })
}
