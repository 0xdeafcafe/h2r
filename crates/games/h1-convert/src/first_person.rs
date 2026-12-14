//! Bind a foreign first-person graph to the cyborg skeleton used by both
//! Halo 1 hand models. The player and item bind independently by node name
//! (0x168083 and 0x1680eb call 0x1dd4c0).

use std::collections::{BTreeMap, BTreeSet};
use tags::repo::{Node, Value};

/// Halo 1's two wrist names and the left middle finger spelling come from
/// the cyborg hand model. Its root is called `frame bone24`.
fn joint(name: &str) -> Option<String> {
    Some(match name.strip_prefix("frame ")? {
        "bone24" => "base".into(),
        "l wriste" => "l_hand".into(),
        "r wriste" => "r_hand".into(),
        "l middlelow" => "l_middle_low".into(),
        joint => joint.replace(' ', "_"),
    })
}

fn skeleton(node: &Node, stride: u32, parent: usize) -> Result<Vec<(&str, i16)>, String> {
    if node.size != stride
        || node.count.checked_mul(stride).map(|n| n as usize) != Some(node.bytes.len())
    {
        return Err("invalid first-person node layout".into());
    }
    let mut bones = Vec::new();
    for (i, row) in node.bytes.chunks_exact(stride as usize).enumerate() {
        let Some((_, Value::String(name))) = node
            .fields
            .get(i)
            .filter(|(at, _)| *at == i as u32 * stride)
        else {
            return Err(format!("first-person node {i} has no name"));
        };
        bones.push((
            name.as_str(),
            i16::from_le_bytes([row[parent], row[parent + 1]]),
        ));
    }
    Ok(bones)
}

/// Rewrite just the primary-model names of a private copy of the graph's
/// nodes (jmad +0xc) against the selected hands (mode +0x48). An Elite
/// graph omits the two middle fingers, so match by joint and parent,
/// never by array index. Preserve the item, camera and all clip data.
/// Returns whether every joint the hand model needs has a graph row.
/// An incomplete graph can still own clips referenced by its companion.
pub fn bind_hands(hands: &Node, graph: &mut Node) -> Result<bool, String> {
    let target = skeleton(hands, 0x60, 4)?;
    let source = skeleton(graph, 0x20, 8)?;
    let mut joints = BTreeMap::new();
    for (i, &(name, parent)) in target.iter().enumerate() {
        let label = joint(name).ok_or_else(|| format!("unexpected hand node {name:?}"))?;
        if joints.insert(label, (name, i, parent)).is_some() {
            return Err(format!("duplicate hand node {name:?}"));
        }
    }
    let mut replacements = Vec::new();
    let mut bound = BTreeSet::new();
    for (i, &(name, parent)) in source.iter().enumerate() {
        if graph.bytes[i * 0x20 + 0xa] & 1 == 0 {
            continue;
        }
        let &(label, _, expected) = joints
            .get(name)
            .ok_or_else(|| format!("no hand node for {name:?}"))?;
        let actual = if parent == -1 {
            -1
        } else {
            let &(p, _) = source
                .get(parent as usize)
                .ok_or_else(|| format!("invalid parent of {name:?}"))?;
            let &(_, j, _) = joints
                .get(p)
                .ok_or_else(|| format!("no hand node for parent {p:?}"))?;
            i16::try_from(j).map_err(|_| "hand node index overflows i16")?
        };
        if expected != actual || !bound.insert(name) {
            return Err(format!("incompatible first-person hierarchy at {name:?}"));
        }
        replacements.push((i, label.to_owned()));
    }
    for anchor in ["base", "l_hand", "r_hand"] {
        if !bound.contains(anchor) {
            return Err(format!("first-person graph has no primary {anchor:?}"));
        }
    }
    let complete = bound.len() == target.len();
    for (i, label) in replacements {
        graph.fields[i].1 = Value::String(label);
    }
    Ok(complete)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nodes(stride: u32, bones: &[(&str, i16, u8)]) -> Node {
        let mut node = Node {
            count: bones.len() as u32,
            size: stride,
            bytes: vec![0; stride as usize * bones.len()],
            ..Default::default()
        };
        for (i, &(name, parent, flags)) in bones.iter().enumerate() {
            node.fields
                .push((i as u32 * stride, Value::String(name.into())));
            let at = i * stride as usize;
            let link = at + if stride == 0x60 { 4 } else { 8 };
            node.bytes[link..link + 2].copy_from_slice(&parent.to_le_bytes());
            node.bytes[at + 10] = flags;
        }
        node
    }

    #[test]
    fn ported_hands_follow_parents_and_leave_the_item_and_camera_alone() {
        let arms = nodes(
            0x60,
            &[
                ("frame bone24", -1, 0),
                ("frame l wriste", 0, 0),
                ("frame r wriste", 0, 0),
                ("frame l middlelow", 1, 0),
                ("frame l index low", 1, 0),
            ],
        );
        let mut graph = nodes(
            0x20,
            &[
                ("base", -1, 5),
                ("r_hand", 0, 17),
                ("l_hand", 0, 41),
                ("l_index_low", 2, 33),
                ("gun", 1, 6),
                ("camera_control", -1, 0),
            ],
        );
        let original = graph.clone();
        assert!(!bind_hands(&arms, &mut graph).unwrap());
        assert_eq!(graph.bytes, original.bytes);
        assert_eq!(&graph.fields[4..], &original.fields[4..]);
        for (i, j) in [0, 2, 1, 4].into_iter().enumerate() {
            assert_eq!(graph.fields[i].1, arms.fields[j].1);
        }
        let mut five = original;
        five.fields[3].1 = Value::String("l_middle_low".into());
        assert!(!bind_hands(&arms, &mut five).unwrap());
        let mut full = nodes(
            0x20,
            &[
                ("base", -1, 5),
                ("r_hand", 0, 17),
                ("l_hand", 0, 41),
                ("l_index_low", 2, 33),
                ("l_middle_low", 2, 33),
            ],
        );
        assert!(bind_hands(&arms, &mut full).unwrap());
        assert_eq!(five.fields[3].1, arms.fields[3].1);
    }

    #[test]
    fn incompatible_graph_cannot_leave_a_partial_binding() {
        let arms = nodes(
            0x60,
            &[
                ("frame bone24", -1, 0),
                ("frame l wriste", 0, 0),
                ("frame r wriste", 0, 0),
            ],
        );
        for bad in [
            ("r_hand", 1, 1),
            ("r_hand", 0, 2),
            ("r_hand", 10, 1),
            ("missing", 0, 1),
        ] {
            let mut graph = nodes(0x20, &[("base", -1, 5), ("l_hand", 0, 41), bad]);
            let original = graph.clone();
            assert!(bind_hands(&arms, &mut graph).is_err());
            assert_eq!(graph, original);
        }
    }
}
