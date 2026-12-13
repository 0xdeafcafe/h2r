//! Extend a campaign rider's animation lookup without copying any clips.
//! The graph builder sorts the resulting modes after interning their names.

use std::collections::BTreeMap;

use tags::repo::{Node, Tree, Value};

const MODES: u32 = 0x34;
const STRIDE: u32 = 0x14;

/// The scenario's script syntax nodes carry string-ID fixups on their
/// literal arguments. A campaign graph built for another mission may
/// omit passenger poses altogether when its scripts never ask for them.
pub(super) fn requested(
    scenario: &Tree,
    aliases: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    const SYNTAX: u32 = 0x238;
    let Some(nodes) = super::sheets::child(scenario, 0, SYNTAX).and_then(|i| scenario.nodes.get(i))
    else {
        return BTreeMap::new();
    };
    nodes
        .fields
        .iter()
        .filter_map(|(_, value)| match value {
            Value::String(name) => aliases.get(name).map(|mode| (name.clone(), mode.clone())),
            _ => None,
        })
        .collect()
}

pub(super) fn add(tree: &mut Tree, aliases: &BTreeMap<String, String>) -> Result<(), String> {
    let (root, children) = tree.nodes.split_first_mut().ok_or("empty graph")?;
    let index = root
        .fields
        .iter()
        .find_map(|(at, value)| match value {
            Value::Block(n) if *at == MODES => n.checked_sub(1),
            _ => None,
        })
        .ok_or("missing animation modes")?;
    let modes = children
        .get_mut(index as usize)
        .ok_or("invalid mode block")?;
    let count = root
        .bytes
        .get_mut(MODES as usize..MODES as usize + 4)
        .ok_or("short graph root")?;
    extend(modes, aliases)?;
    count.copy_from_slice(&modes.count.to_le_bytes());
    Ok(())
}

fn extend(modes: &mut Node, aliases: &BTreeMap<String, String>) -> Result<(), String> {
    if modes.size != STRIDE
        || modes.count.checked_mul(STRIDE).map(|n| n as usize) != Some(modes.bytes.len())
    {
        return Err("invalid animation mode layout".into());
    }
    // Only original names can supply a pose. The result cannot depend
    // on the order in which the sandbox declares its aliases.
    let originals: BTreeMap<_, _> = modes
        .fields
        .iter()
        .filter_map(|(at, value)| match value {
            Value::String(name) if at % STRIDE == 0 => Some((name.clone(), *at)),
            _ => None,
        })
        .collect();
    for (seat, source) in aliases {
        if originals.contains_key(seat) {
            continue;
        }
        let &start = originals
            .get(source)
            .ok_or_else(|| format!("seat {seat:?} needs missing rider mode {source:?}"))?;
        let end = start.checked_add(STRIDE).ok_or("bad mode offset")?;
        let next = modes.count.checked_mul(STRIDE).ok_or("too many modes")?;
        if end > next {
            return Err("mode name outside its block".into());
        }
        // Reuse the child block indices for classes and transitions.
        let fields: Vec<_> = modes
            .fields
            .iter()
            .filter(|(at, _)| *at > start && *at < end)
            .map(|(at, value)| (next + (at - start), value.clone()))
            .collect();
        modes.bytes.extend_from_within(start as usize..end as usize);
        modes.fields.push((next, Value::String(seat.clone())));
        modes.fields.extend(fields);
        modes.count += 1;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn campaign_seat_modes_only_require_the_passenger_poses_the_script_names() {
        let aliases = BTreeMap::from([
            ("front_left".into(), "rear_left".into()),
            ("front_right".into(), "rear_right".into()),
        ]);
        let mut scenario = Tree::default();
        assert!(requested(&scenario, &aliases).is_empty());
        scenario.nodes.push(Node {
            fields: vec![
                (0x238, Value::Block(1)),
                (0x14, Value::String("front_right".into())),
            ],
            ..Default::default()
        });
        scenario.nodes.push(Node {
            fields: vec![
                (0x10, Value::String("front_left".into())),
                (0x24, Value::String("marker".into())),
            ],
            ..Default::default()
        });
        assert_eq!(
            requested(&scenario, &aliases),
            BTreeMap::from([("front_left".into(), "rear_left".into())])
        );
    }

    #[test]
    fn campaign_seat_modes_share_the_matching_side_and_keep_native_seats() {
        let mut modes = Node {
            count: 2,
            size: STRIDE,
            align: 4,
            bytes: vec![0; 40],
            fields: vec![
                (0, Value::String("left".into())),
                (4, Value::Block(3)),
                (20, Value::String("right".into())),
                (24, Value::Block(6)),
            ],
        };
        let aliases = BTreeMap::from([
            ("front".into(), "right".into()),
            ("left".into(), "right".into()),
        ]);
        extend(&mut modes, &aliases).unwrap();
        assert_eq!(modes.count, 3);
        assert_eq!(modes.bytes.len(), 60);
        assert_eq!(modes.fields[1], (4, Value::Block(3)));
        assert_eq!(
            &modes.fields[4..],
            &[(40, Value::String("front".into())), (44, Value::Block(6))]
        );
        let bad = BTreeMap::from([("rear".into(), "absent".into())]);
        assert!(extend(&mut modes, &bad).unwrap_err().contains("absent"));
    }
}
