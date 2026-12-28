//! Field paths in a decoded tag tree. Each offset is relative to one list
//! element, so corresponding fields match across different list indices.

use std::collections::HashMap;

/// A navigable fixup. Raw data and other fixups have no link to visit.
pub enum Link<'a, T> {
    Block(u32),
    Reference(&'a T),
}

/// Visit every reachable reference with its sequence of block offsets and
/// final datum offset. Keep shared arrays under each path that names them.
pub fn walk<'a, V: 'a, T: 'a>(
    node: impl Fn(u32) -> Option<(u32, &'a [(u32, V)])>,
    link: impl Fn(&'a V) -> Option<Link<'a, T>>,
    mut visit: impl FnMut(&[u32], &'a T),
) {
    fn descend<'a, V: 'a, T: 'a>(
        index: u32,
        node: &impl Fn(u32) -> Option<(u32, &'a [(u32, V)])>,
        link: &impl Fn(&'a V) -> Option<Link<'a, T>>,
        visit: &mut impl FnMut(&[u32], &'a T),
        path: &mut Vec<u32>,
        parents: &mut Vec<u32>,
    ) {
        // Decoded trees can share arrays. Bound malformed cycles and depth.
        if parents.len() == 64 || parents.contains(&index) {
            return;
        }
        let Some((size, fields)) = node(index).filter(|(size, _)| *size > 0) else {
            return;
        };
        parents.push(index);
        for (at, value) in fields {
            let Some(link_value) = link(value) else {
                continue;
            };
            path.push(at % size);
            match link_value {
                Link::Block(child) => descend(child, node, link, visit, path, parents),
                Link::Reference(tag) => visit(path, tag),
            }
            path.pop();
        }
        parents.pop();
    }
    descend(
        0,
        &node,
        &link,
        &mut visit,
        &mut Vec::new(),
        &mut Vec::new(),
    );
}

/// Reference edges by field path. The source and target ids belong to
/// the same tag catalogue. Count each source once across repeated
/// entries and variants.
#[derive(Debug, Default)]
pub struct FieldUses {
    paths: HashMap<Vec<u32>, Vec<(u32, u32)>>,
}

impl FieldUses {
    pub fn record(&mut self, path: &[u32], source: u32, target: u32) {
        let pair = (source, target);
        if let Some(uses) = self.paths.get_mut(path) {
            if uses.last() != Some(&pair) {
                uses.push(pair);
            }
        } else {
            self.paths.insert(path.to_vec(), vec![pair]);
        }
    }

    pub fn seal(&mut self) {
        for uses in self.paths.values_mut() {
            uses.sort_unstable();
            uses.dedup();
            uses.shrink_to_fit();
        }
    }

    pub fn likely(&self, path: &[u32], except: Option<u32>) -> Vec<(u32, usize)> {
        let Some(uses) = self.paths.get(path) else {
            return Vec::new();
        };
        let mut counts = HashMap::<_, usize>::new();
        for &(source, target) in uses {
            if Some(source) != except {
                *counts.entry(target).or_default() += 1;
            }
        }
        let mut counts: Vec<_> = counts.into_iter().collect();
        counts.sort_unstable_by_key(|&(key, count)| (std::cmp::Reverse(count), key));
        counts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy)]
    enum Value {
        Block(u32),
        Ref(u32),
    }

    #[test]
    fn paths_match_list_elements_but_keep_their_parent_fields() {
        let nodes: [(u32, &[(u32, Value)]); 2] = [
            (
                24,
                &[
                    (0, Value::Block(1)),
                    (8, Value::Block(1)),
                    (20, Value::Ref(3)),
                ],
            ),
            (
                12,
                &[
                    (4, Value::Ref(1)),
                    (16, Value::Ref(2)),
                    (24, Value::Block(0)),
                ],
            ),
        ];
        let mut found = Vec::new();
        walk(
            |i| nodes.get(i as usize).copied(),
            |v| {
                Some(match v {
                    Value::Block(child) => Link::Block(*child),
                    Value::Ref(target) => Link::Reference(target),
                })
            },
            |path, target| found.push((path.to_vec(), *target)),
        );
        assert_eq!(
            found,
            [
                (vec![0, 4], 1),
                (vec![0, 4], 2),
                (vec![8, 4], 1),
                (vec![8, 4], 2),
                (vec![20], 3),
            ],
        );
    }

    #[test]
    fn empty_tree_has_no_references() {
        walk::<(), ()>(|_| None, |_| None, |_, _| panic!("unexpected link"));
    }

    #[test]
    fn likely_counts_each_peer_once_and_uses_the_whole_path() {
        let mut links = FieldUses::default();
        let a = [0, 4, 12];
        let b = [0, 8, 12];
        for (path, from, to) in [
            (a, 1, 4),
            (a, 2, 3),
            (a, 2, 4),
            (a, 2, 3),
            (b, 2, 5),
            (a, 3, 3),
        ] {
            links.record(&path, from, to);
        }
        links.seal();
        assert_eq!(links.likely(&a, Some(1)), [(3, 2), (4, 1)]);
        assert_eq!(links.likely(&b, None), [(5, 1)]);
        assert!(links.likely(&[1, 4, 12], None).is_empty());
    }
}
