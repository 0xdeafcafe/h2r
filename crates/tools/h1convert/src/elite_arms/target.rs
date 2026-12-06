//! Read the bind pose by the same names a built map will give the weapon graph.

use h1_assets::models::h1::Node;
use tags::records::ModeNode;
use tags::repo::{LooseTag, Value};
use tags::wire::BinaryRecord;

/// Nodes of the converted cyborg render model, in palette order.
pub fn read(target: &LooseTag) -> Result<Vec<Node>, String> {
    let bad = |why: &str| format!("{}: {why}", target.key);
    if target.key.group != map::FourCC(*b"mode") {
        return Err(bad("expected a render model"));
    }
    let tree = target.tree().ok_or_else(|| bad("missing model tree"))?;
    let array = tree
        .nodes
        .first()
        .and_then(|root| {
            root.fields.iter().find_map(|(at, v)| match (at, v) {
                (0x48, Value::Block(i)) => tree.nodes.get(*i as usize),
                _ => None,
            })
        })
        .ok_or_else(|| bad("missing model node block"))?;
    if array.count == 0
        || array.count > 64
        || array.size as usize != ModeNode::SIZE
        || array.bytes.len() != array.count as usize * ModeNode::SIZE
    {
        return Err(bad("invalid first-person node block"));
    }
    array
        .bytes
        .chunks_exact(ModeNode::SIZE)
        .enumerate()
        .map(|(i, bytes)| {
            let wire = ModeNode::decode(bytes).map_err(|e| bad(&e.to_string()))?;
            let offset = (i * ModeNode::SIZE) as u32;
            let name = array
                .fields
                .iter()
                .find_map(|(at, v)| match v {
                    Value::String(name) if *at == offset && !name.is_empty() => Some(name.clone()),
                    _ => None,
                })
                .ok_or_else(|| bad(&format!("model node {i} has no name")))?;
            if wire.unknown_028[0] != 1.0 {
                return Err(bad(&format!("node {name} has a non-unit bind scale")));
            }
            Ok(Node {
                name,
                parent: wire.parent_index,
                first_child: wire.first_child_index,
                next_sibling: wire.next_sibling_index,
                translation: wire.translation,
                rotation: wire.orientation,
                // mode::default_pose writes the H1 distance in the last word.
                distance_from_parent: wire.unknown_028[13],
            })
        })
        .collect()
}
