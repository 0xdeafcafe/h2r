//! Source skeleton markers, with explicit policies for host-only semantics.
//! The marker's node index belongs to the source Blam rig. No donor marker
//! or donor skeleton is substituted. Source scale and node-relative direction
//! are preserved here even when the host marker transform cannot express them.

use std::collections::{BTreeMap, BTreeSet};

use campaign_evolved_tags::{Struct, Tag, Value};
use map::build::Block;

/// Source marker groups and the exact rig their node indices belong to.
#[derive(Clone, Debug, PartialEq)]
pub struct SourceMarkers {
    /// Full source Blam node names/order; never a donor skeleton.
    pub node_names: Vec<String>,
    /// Source groups and instances.
    pub groups: Vec<Group>,
}

/// A named source marker group.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    /// Exact source name before canonical ASCII case folding.
    pub name: String,
    /// Instances in source order.
    pub instances: Vec<Marker>,
}

/// One marker in source Blam node order and world-unit convention.
#[derive(Clone, Debug, PartialEq)]
pub struct Marker {
    /// Source region, absent for an unrestricted instance.
    pub region: Option<u8>,
    /// Source permutation, absent for an unrestricted instance.
    pub permutation: Option<u8>,
    /// Source Blam node index, absent for a model-relative marker.
    pub node: Option<u8>,
    /// Bit zero means the direction field is relative to the named node.
    pub flags: u8,
    /// Source node-local translation, already in Blam world units.
    pub translation: [f32; 3],
    /// Source node-local quaternion.
    pub rotation: [f32; 4],
    /// Exact source scale value; not assumed to be a host effect multiplier.
    pub scale: f32,
    /// Source direction, retained even when its presence flag is clear.
    pub direction: [f32; 3],
}

/// Handling of source direction or scale that the host does not implement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UnsupportedPolicy {
    /// Refuse rather than claim equivalent host behavior.
    #[default]
    Refuse,
    /// Write source node/position/quaternion and report the unsupported part.
    ReportOnly,
}

/// Source-to-target region and permutation binding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegionBinding {
    /// Source region/permutation pair.
    pub source: (u8, u8),
    /// Actual canonical region/permutation pair, both below 255.
    pub target: (u8, u8),
}

/// Explicit policies for writing source markers into a canonical render model.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Source node-relative direction has no canonical marker flag.
    pub direction: UnsupportedPolicy,
    /// Non-unit source scale has no verified equivalent host effect meaning.
    pub scale: UnsupportedPolicy,
    /// Bind source variant filters to actual canonical model filters.
    /// Unrestricted source markers need no entry. Missing bindings refuse.
    pub regions: Vec<RegionBinding>,
}

/// Marker installation counts and semantic gaps, named by source group.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Source groups installed.
    pub groups: usize,
    /// Source marker instances installed.
    pub instances: usize,
    /// Explicit source direction/scale behavior not represented in the host.
    pub gaps: Vec<String>,
}

/// Decode and validate source `skel` marker groups without losing fields.
pub fn read(source: &Tag) -> Result<SourceMarkers, String> {
    if source.group != "skel" {
        return Err("source markers require a skeleton_model tag".into());
    }
    let nodes = source
        .root
        .block("nodes")
        .ok_or("source marker skeleton has no nodes")?;
    if nodes.len() > 255 {
        return Err("source marker skeleton exceeds canonical node byte".into());
    }
    let regions = source
        .root
        .block("regions")
        .ok_or("source marker skeleton has no regions")?;
    let groups = source
        .root
        .block("marker groups")
        .ok_or("source skeleton has no marker groups block")?;
    if groups.len() > 65_535 {
        return Err("source marker group count exceeds budget".into());
    }
    let mut names = BTreeSet::new();
    let node_names = nodes
        .iter()
        .map(|node| {
            node.string_id_text("name")
                .filter(|name| !name.is_empty() && !name.contains('\0'))
                .map(str::to_owned)
                .ok_or_else(|| "source marker rig has an unnamed node".to_owned())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let unique: BTreeSet<_> = node_names
        .iter()
        .map(|name| name.to_ascii_lowercase())
        .collect();
    if unique.len() != node_names.len() {
        return Err("source marker rig has ambiguous node names".into());
    }
    let mut result = Vec::with_capacity(groups.len());
    for group in groups {
        let name = group
            .string_id_text("name")
            .filter(|name| !name.is_empty() && !name.contains('\0'))
            .ok_or("source marker group has no valid serialized name")?;
        if !names.insert(name.to_ascii_lowercase()) {
            return Err(format!("ambiguous source marker group {name:?}"));
        }
        let markers = group
            .block("markers")
            .ok_or_else(|| format!("source marker group {name:?} has no markers block"))?;
        if markers.len() > 65_535 {
            return Err("source marker instance count exceeds budget".into());
        }
        let mut instances = Vec::with_capacity(markers.len());
        for row in markers {
            let region = index(row, "region index", regions.len())?;
            let permutation = match region {
                Some(region) => index(
                    row,
                    "permutation index",
                    regions[usize::from(region)]
                        .block("permutations")
                        .ok_or("source marker region has no permutations")?
                        .len(),
                )?,
                None => {
                    if row.integer("permutation index") != Some(-1) {
                        return Err("source marker without a region has a permutation".into());
                    }
                    None
                }
            };
            let node = index(row, "node index", nodes.len())?;
            let flags = row.flags("flags").ok_or("source marker has no flags")?;
            if flags & !1 != 0 {
                return Err(format!(
                    "source marker {name:?} has unsupported flags {flags:#x}"
                ));
            }
            let translation = row
                .point3("translation")
                .ok_or("source marker has no translation")?;
            let rotation = match row.get("rotation") {
                Some(Value::Quaternion(value)) => *value,
                _ => return Err("source marker has no quaternion".into()),
            };
            let scale = row.real("scale").ok_or("source marker has no scale")?;
            let direction = row
                .point3("direction")
                .ok_or("source marker has no direction")?;
            if translation
                .iter()
                .chain(rotation.iter())
                .chain(direction.iter())
                .any(|v| !v.is_finite())
                || !scale.is_finite()
                || scale < 0.
            {
                return Err(format!(
                    "source marker {name:?} has invalid transform values"
                ));
            }
            let norm = rotation.iter().map(|v| v * v).sum::<f32>();
            if (norm - 1.).abs() > 1e-3 {
                return Err(format!(
                    "source marker {name:?} quaternion is not normalized"
                ));
            }
            if flags & 1 != 0
                && (node.is_none() || direction.iter().map(|v| v * v).sum::<f32>() < 1e-12)
            {
                return Err(format!(
                    "source marker {name:?} node-relative direction has no node or direction"
                ));
            }
            instances.push(Marker {
                region,
                permutation,
                node,
                flags: flags as u8,
                translation,
                rotation,
                scale,
                direction,
            });
        }
        result.push(Group {
            name: name.into(),
            instances,
        });
    }
    Ok(SourceMarkers {
        node_names,
        groups: result,
    })
}

fn index(row: &Struct, field: &str, count: usize) -> Result<Option<u8>, String> {
    match row.integer(field) {
        Some(-1) => Ok(None),
        Some(value) if value >= 0 && (value as usize) < count && value < 255 => {
            Ok(Some(value as u8))
        }
        _ => Err(format!("source marker {field} is outside its source table")),
    }
}

/// Replace `mode +0x58` marker groups atomically after checking every instance.
/// `node_names` must be the source Blam rig used by the render model and graph.
/// Positions/rotations are copied in that rig's convention; no UE unit/axis
/// conversion is applied a second time.
///
/// Host `sim_anim::markers` composes the marker local matrix at scale one and
/// carries `+0x20` as a trailing value, not that matrix's scale. This writer
/// leaves the trailing value zero rather than pretend source `.01` scales a
/// borrowed host muzzle effect by the same amount.
pub fn install(
    mode: &mut Block,
    source: &SourceMarkers,
    node_names: &[String],
    options: &Options,
) -> Result<Report, String> {
    if mode.bytes.len() < 0x60 {
        return Err("canonical render model is shorter than its marker group field".into());
    }
    if node_names.len() > 255 {
        return Err("canonical marker rig exceeds node byte".into());
    }
    if node_names.len() != source.node_names.len()
        || node_names
            .iter()
            .zip(&source.node_names)
            .any(|(target, source)| !target.eq_ignore_ascii_case(source))
    {
        return Err("canonical marker rig does not match the source Blam node names/order".into());
    }
    let mut bindings = BTreeMap::new();
    for binding in &options.regions {
        if binding.target.0 == 255
            || binding.target.1 == 255
            || bindings.insert(binding.source, binding.target).is_some()
        {
            return Err("invalid or duplicate canonical marker region binding".into());
        }
    }
    let mut report = Report::default();
    let mut names = BTreeSet::new();
    let mut rows = Vec::new();
    for group in &source.groups {
        if group.name.is_empty()
            || group.name.contains('\0')
            || !names.insert(group.name.to_ascii_lowercase())
        {
            return Err("ambiguous canonical source marker name".into());
        }
        let mut instances = Vec::new();
        for marker in &group.instances {
            if marker.flags & !1 != 0 {
                return Err("unsupported source marker flags".into());
            }
            if marker
                .translation
                .iter()
                .chain(marker.rotation.iter())
                .chain(marker.direction.iter())
                .any(|v| !v.is_finite())
                || !marker.scale.is_finite()
                || marker.scale < 0.
                || (marker.rotation.iter().map(|v| v * v).sum::<f32>() - 1.).abs() > 1e-3
            {
                return Err("source marker has an invalid transform".into());
            }
            if marker
                .node
                .is_some_and(|node| usize::from(node) >= node_names.len())
            {
                return Err(format!(
                    "source marker {:?} does not name this source rig",
                    group.name
                ));
            }
            if marker.flags & 1 != 0 {
                if options.direction == UnsupportedPolicy::Refuse {
                    return Err(format!(
                        "source marker {:?} needs its node-relative direction behavior; choose ReportOnly explicitly to retain its quaternion/position",
                        group.name
                    ));
                }
                report.gaps.push(format!("marker {:?}: source node-relative direction {:?} is retained as source metadata; canonical attachment uses the source quaternion", group.name, marker.direction));
            }
            if marker.scale != 1. {
                if options.scale == UnsupportedPolicy::Refuse {
                    return Err(format!(
                        "source marker {:?} scale {} has no verified host effect-scale meaning",
                        group.name, marker.scale
                    ));
                }
                report.gaps.push(format!("marker {:?}: source scale {} is not applied to borrowed host effects; canonical trailing marker value is zero", group.name, marker.scale));
            }
            let (region, permutation) = match (marker.region, marker.permutation) {
                (None, None) => (255, 255),
                (Some(region), Some(permutation)) => *bindings.get(&(region, permutation)).ok_or_else(|| format!("source marker {:?} region/permutation ({region},{permutation}) has no canonical binding", group.name))?,
                _ => return Err("source marker region and permutation must be bound together".into()),
            };
            let mut row = Block::zeroed(0x24);
            row.bytes[0] = region;
            row.bytes[1] = permutation;
            row.bytes[2] = marker.node.unwrap_or(255);
            for (index, value) in marker.translation.iter().enumerate() {
                row.put_f32(4 + index * 4, *value);
            }
            for (index, value) in marker.rotation.iter().enumerate() {
                row.put_f32(0x10 + index * 4, *value);
            }
            instances.push(row);
            report.instances += 1;
        }
        let mut row = Block::zeroed(0xc);
        row.string_id(0, &group.name.to_ascii_lowercase());
        row.block(4, instances.len() as u32, array(instances, 0x24));
        rows.push(row);
        report.groups += 1;
    }
    let mut new_mode = mode.clone();
    new_mode.share = None;
    new_mode.fixups.retain(|fixup| fixup.offset != 0x58);
    new_mode.block(0x58, rows.len() as u32, array(rows, 0xc));
    *mode = new_mode;
    Ok(report)
}

fn array(rows: Vec<Block>, stride: usize) -> Block {
    let mut result = Block::zeroed(rows.len() * stride);
    for (index, row) in rows.into_iter().enumerate() {
        result.bytes[index * stride..(index + 1) * stride].copy_from_slice(&row.bytes);
        for mut fixup in row.fixups {
            fixup.offset += (index * stride) as u32;
            result.fixups.push(fixup);
        }
    }
    result
}

#[cfg(test)]
#[path = "markers_tests.rs"]
mod tests;
