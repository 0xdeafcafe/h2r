//! The bones as a tree.

use crate::Node;

/// A node's parent where the link names another node of the skeleton.
pub fn parent_of(nodes: &[Node], node: usize) -> Option<usize> {
    usize::try_from(nodes.get(node)?.parent)
        .ok()
        .filter(|&p| p < nodes.len() && p != node)
}

/// The skeleton depth first, children in index order, with each node's
/// depth. A node whose parent link is out of range is a root; nodes on a
/// parent cycle, which no root reaches, follow as roots of their own.
pub fn tree_order(nodes: &[Node]) -> Vec<(usize, usize)> {
    let n = nodes.len();
    let mut children = vec![Vec::new(); n];
    let mut roots = Vec::new();
    for i in 0..n {
        match parent_of(nodes, i) {
            Some(p) => children[p].push(i),
            None => roots.push(i),
        }
    }
    let mut out = Vec::with_capacity(n);
    let mut seen = vec![false; n];
    let visit = |root: usize, out: &mut Vec<(usize, usize)>, seen: &mut [bool]| {
        let mut stack = vec![(root, 0)];
        while let Some((i, depth)) = stack.pop() {
            if std::mem::replace(&mut seen[i], true) {
                continue;
            }
            out.push((i, depth));
            stack.extend(children[i].iter().rev().map(|&c| (c, depth + 1)));
        }
    };
    for root in roots {
        visit(root, &mut out, &mut seen[..]);
    }
    for i in 0..n {
        if !seen[i] {
            visit(i, &mut out, &mut seen[..]);
        }
    }
    out
}
