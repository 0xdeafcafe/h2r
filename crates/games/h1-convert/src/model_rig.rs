//! Bind a rebuilt mesh to an installed render model, retaining variant
//! order, attachment filters and inverse bind transforms.
use h1_assets::models::h1;
use std::io::{Error, ErrorKind, Result};
use tags::bytes::f32_at;
use tags::repo::{LooseTag, Node, Tree, Value};

fn invalid(reason: impl Into<String>) -> Error {
    Error::new(ErrorKind::InvalidData, reason.into())
}

fn has_markers(tree: &Tree) -> bool {
    tree.nodes
        .first()
        .is_some_and(|root| matches!(field(root, 0x58), Ok(Value::Block(_))))
}

pub fn field(n: &Node, offset: u32) -> Result<&Value> {
    n.fields
        .iter()
        .find(|(at, _)| *at == offset)
        .map(|(_, v)| v)
        .ok_or_else(|| invalid(format!("missing field at {offset:#x}")))
}

pub fn block(t: &Tree, parent: usize, at: u32, size: u32) -> Result<usize> {
    let n = t
        .nodes
        .get(parent)
        .ok_or_else(|| invalid("missing parent block"))?;
    let Value::Block(index) = field(n, at)? else {
        return Err(invalid(format!("expected block at {at:#x}")));
    };
    let index = *index as usize;
    let child = t
        .nodes
        .get(index)
        .ok_or_else(|| invalid("missing child block"))?;
    if !(child.count > 0
        && child.size == size
        && child.bytes.len() == child.count as usize * size as usize)
    {
        return Err(invalid(format!("invalid {size:#x}-byte block at {at:#x}")));
    }
    Ok(index)
}

pub fn name(n: &Node, i: u32) -> Result<&str> {
    match field(n, i * n.size)? {
        Value::String(s) if !s.is_empty() => Ok(s),
        _ => Err(invalid(format!("missing name in record {i}"))),
    }
}

// Variant and damage records in the model index these arrays by position.
// Keep their order when removing high-detail sections.
pub fn regions(t: &Tree) -> Result<Vec<h1::Region>> {
    let index = block(t, 0, 0x1c, 0x10)?;
    let groups = &t.nodes[index];
    let mut out = Vec::new();
    for i in 0..groups.count {
        let perms = &t.nodes[block(t, index, i * groups.size + 8, 0x10)?];
        let mut permutations = Vec::new();
        for j in 0..perms.count {
            permutations.push(h1::Permutation {
                name: name(perms, j)?.into(),
                flags: 0,
                lods: [-1; 5],
            });
        }
        out.push(h1::Region {
            name: name(groups, i)?.into(),
            permutations,
        });
    }
    Ok(out)
}

pub fn markers(t: &Tree) -> Result<Vec<h1::Marker>> {
    if !has_markers(t) {
        return Ok(Vec::new());
    }
    let index = block(t, 0, 0x58, 0xc)?;
    let groups = &t.nodes[index];
    let mut out = Vec::new();
    for i in 0..groups.count {
        let leaf = &t.nodes[block(t, index, i * groups.size + 4, 0x24)?];
        let instances = leaf
            .bytes
            .chunks_exact(0x24)
            .map(|b| h1::MarkerInstance {
                region: b[0] as i8,
                permutation: b[1] as i8,
                node: b[2] as i8,
                translation: std::array::from_fn(|k| f32_at(b, 4 + k * 4)),
                rotation: std::array::from_fn(|k| f32_at(b, 0x10 + k * 4)),
            })
            .collect();
        out.push(h1::Marker {
            name: name(groups, i)?.into(),
            instances,
        });
    }
    Ok(out)
}

// Preserve the original inverse bind matrices and marker filters, including
// the native (0,0) filter that CE conversion would turn into a wildcard.
// Copy the marker tree once. The normal CE import adds marker aliases,
// but these models already carry their installed names and filters.
pub fn preserve_rig(source: &Tree, target: &mut Tree) -> Result<()> {
    let src = block(source, 0, 0x48, 0x60)?;
    let dst = block(target, 0, 0x48, 0x60)?;
    if source.nodes[src].count != target.nodes[dst].count {
        return Err(invalid("changed skeleton size"));
    }
    target.nodes[dst] = source.nodes[src].clone();
    if has_markers(target) {
        return Err(invalid("expected an empty marker table before binding"));
    }
    if !has_markers(source) {
        return Ok(());
    }
    let index = block(source, 0, 0x58, 0xc)?;
    let mut groups = source.nodes[index].clone();
    for (offset, value) in &mut groups.fields {
        match value {
            Value::String(_) if *offset % 0xc == 0 => (),
            Value::Block(child) if *offset % 0xc == 4 => {
                let leaf = &source.nodes[block(source, index, *offset, 0x24)?];
                if !leaf.fields.is_empty() {
                    return Err(invalid("unexpected fields in marker instances"));
                }
                *child = u32::try_from(target.nodes.len()).map_err(Error::other)?;
                target.nodes.push(leaf.clone());
            }
            _ => return Err(invalid("unexpected field in marker groups")),
        }
    }
    let dest = u32::try_from(target.nodes.len()).map_err(Error::other)?;
    let root = &mut target.nodes[0];
    root.bytes
        .get_mut(0x58..0x5c)
        .ok_or_else(|| invalid("short model root"))?
        .copy_from_slice(&groups.count.to_le_bytes());
    let at = root.fields.partition_point(|(offset, _)| *offset < 0x58);
    root.fields.insert(at, (0x58, Value::Block(dest)));
    target.nodes.push(groups);
    Ok(())
}

/// Read the authored parts of a rig before fitting replacement geometry.
pub fn read(source: &LooseTag) -> Result<h1::Model> {
    let tree = source
        .tree()
        .ok_or_else(|| invalid("missing render model tree"))?;
    Ok(h1::Model {
        flags: 0,
        node_list_checksum: 0,
        lod_cutoffs: [0.; 5],
        base_map_scale: [1.; 2],
        // preserve_rig copies the complete source table after mesh conversion.
        markers: Vec::new(),
        nodes: crate::elite_arms::target::read(source).map_err(invalid)?,
        regions: regions(tree)?,
        geometries: vec![],
        shaders: vec![],
    })
}
