//! Iterative Tarjan strongly connected components.

/// One strongly connected component: node indices in discovery order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Components {
    /// Components in reverse topological order.
    pub items: Vec<Vec<usize>>,
    /// Component index for every node.
    pub of: Vec<usize>,
}

/// Computes strongly connected components of an adjacency list.
pub fn tarjan(adjacency: &[Vec<usize>]) -> Components {
    let count = adjacency.len();
    let mut indices: Vec<Option<usize>> = vec![None; count];
    let mut lowlink: Vec<usize> = vec![0; count];
    let mut on_stack: Vec<bool> = vec![false; count];
    let mut stack: Vec<usize> = Vec::new();
    let mut items: Vec<Vec<usize>> = Vec::new();
    let mut next_index = 0usize;

    struct Frame {
        node: usize,
        next: usize,
        entered: bool,
    }

    for start in 0..count {
        if indices[start].is_some() {
            continue;
        }
        let mut frames: Vec<Frame> = vec![Frame {
            node: start,
            next: 0,
            entered: false,
        }];
        while let Some(frame) = frames.last_mut() {
            let node = frame.node;
            if !frame.entered {
                frame.entered = true;
                indices[node] = Some(next_index);
                lowlink[node] = next_index;
                next_index = next_index.saturating_add(1);
                stack.push(node);
                if let Some(slot) = on_stack.get_mut(node) {
                    *slot = true;
                }
            }
            let next_edge = frame.next;
            let edge = adjacency
                .get(node)
                .and_then(|edges| edges.get(next_edge))
                .copied();
            if let Some(target) = edge {
                frame.next = frame.next.saturating_add(1);
                if indices.get(target).copied().flatten().is_none() {
                    frames.push(Frame {
                        node: target,
                        next: 0,
                        entered: false,
                    });
                } else if on_stack.get(target).copied().unwrap_or(false) {
                    let target_index = indices.get(target).copied().flatten().unwrap_or(0);
                    if let Some(low) = lowlink.get_mut(node) {
                        *low = (*low).min(target_index);
                    }
                }
                continue;
            }
            frames.pop();
            if let Some(parent) = frames.last().map(|frame| frame.node) {
                let child_low = lowlink.get(node).copied().unwrap_or(0);
                if let Some(low) = lowlink.get_mut(parent) {
                    *low = (*low).min(child_low);
                }
            }
            if indices.get(node).copied().flatten() == lowlink.get(node).copied() {
                let mut component = Vec::new();
                while let Some(member) = stack.pop() {
                    if let Some(slot) = on_stack.get_mut(member) {
                        *slot = false;
                    }
                    component.push(member);
                    if member == node {
                        break;
                    }
                }
                items.push(component);
            }
        }
    }
    let mut of = vec![0usize; count];
    for (index, component) in items.iter().enumerate() {
        for node in component {
            if let Some(slot) = of.get_mut(*node) {
                *slot = index;
            }
        }
    }
    Components { items, of }
}

#[cfg(test)]
mod tests {
    use super::tarjan;

    #[test]
    fn a_dag_has_singletons() {
        let components = tarjan(&[vec![1], vec![2], Vec::new()]);
        assert_eq!(components.items.len(), 3);
        assert!(
            components
                .items
                .iter()
                .all(|component| component.len() == 1)
        );
    }

    #[test]
    fn a_cycle_is_one_component() {
        let components = tarjan(&[vec![1], vec![2], vec![0]]);
        assert_eq!(components.items.len(), 1);
        assert_eq!(components.items.first().map(Vec::len), Some(3));
    }

    #[test]
    fn a_self_loop_is_a_component_of_one() {
        let components = tarjan(&[vec![0]]);
        assert_eq!(components.items.len(), 1);
    }
}
