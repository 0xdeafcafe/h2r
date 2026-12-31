//! Fewer node slots for scripts that would not fit. The interpreter only
//! reads a node, and everything it goes on to is in the node, so nodes that
//! say the same and go on to the same are one node.

use std::collections::HashMap;

use super::New;

/// The arena with each repeated node once, the roots in it.
pub(super) fn shared(arena: &[New], roots: &[usize]) -> (Vec<New>, Vec<usize>) {
    let mut place: Vec<Option<usize>> = vec![None; arena.len()];
    let mut known = HashMap::default();
    let mut out = Vec::new();
    let mut stack = Vec::new();
    for &root in roots {
        stack.push(root);
        while let Some(&at) = stack.last() {
            if place[at].is_some() {
                stack.pop();
                continue;
            }
            let node = &arena[at];
            let waits = stack.len();
            stack.extend([node.child, node.next].into_iter().flatten().filter(|&i| place[i].is_none()));
            if stack.len() > waits {
                continue;
            }
            stack.pop();
            let node = New {
                child: node.child.and_then(|i| place[i]),
                next: node.next.and_then(|i| place[i]),
                ..*node
            };
            place[at] = Some(*known.entry(node).or_insert_with(|| {
                out.push(node);
                out.len() - 1
            }));
        }
    }
    let roots = roots.iter().filter_map(|&r| place[r]).collect();
    (out, roots)
}
