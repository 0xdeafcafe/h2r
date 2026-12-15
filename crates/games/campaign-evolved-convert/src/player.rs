//! Player numbers in the canonical biped form, with borrowed body facets.
//!
//! This is a build-time fill, not a Campaign Evolved simulation step. The
//! caller must retain the donor's homes for movement, animation, health,
//! grenades and HUD. The source supplies the compatible camera and movement
//! numbers listed in `applied`; `gaps` names everything not converted.
//! Canonical offsets are defined in `tag-defs-data/defs/unit.txt`.

use std::collections::{BTreeMap, BTreeSet};

use campaign_evolved_tags::{Struct, Tag, Value};
use map::build::Block;

/// A facet whose behavior still comes from the donor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FacetRoute {
    /// Capability or facet word, suitable for an import report.
    pub facet: &'static str,
    /// Why the donor's home must be retained for this facet.
    pub note: &'static str,
}

/// Filled canonical data and the provenance required to use it honestly.
#[derive(Clone, Debug, PartialEq)]
pub struct Converted {
    /// A clone of the donor with compatible player numbers filled.
    pub block: Block,
    /// Source field paths whose values were written.
    pub applied: Vec<String>,
    /// Source fields and behaviors that the fill does not implement.
    pub gaps: Vec<String>,
    /// Facets that retain their donor's model, rather than a new source step.
    pub routes: Vec<FacetRoute>,
}

/// Rebuild rig-dependent biped identity after installing an actual source
/// model/graph. This is separate from [`player`], whose donor-body tuning
/// behavior remains unchanged.
///
/// Source `runtime ... node index` fields are cooked caches, observed as zero
/// on the source player. They are never copied. Node roles resolve by exact
/// semantic names or declared source marker nodes. `root_m` is deliberately
/// not treated as a pelvis without a declared source binding.
pub fn source_rig_identity(
    source: &Tag,
    canonical: &Block,
    skeleton: &Tag,
    source_bone_names: &[String],
) -> Result<Converted, String> {
    if source.group != "bipd" || canonical.bytes.len() < 0x314 {
        return Err("source rig identity requires bipd and a complete canonical biped root".into());
    }
    let markers = crate::markers::read(skeleton)?;
    if source_bone_names.len() != markers.node_names.len()
        || source_bone_names
            .iter()
            .zip(&markers.node_names)
            .any(|(target, source)| !target.eq_ignore_ascii_case(source))
    {
        return Err("biped source rig names/order differ from the source skeleton".into());
    }
    let names = source_bone_names
        .iter()
        .enumerate()
        .map(|(index, name)| (name.to_ascii_lowercase(), index))
        .collect::<BTreeMap<_, _>>();
    if names.len() != source_bone_names.len() {
        return Err("biped source rig has ambiguous node names".into());
    }
    let group_names: BTreeSet<_> = markers
        .groups
        .iter()
        .map(|group| group.name.to_ascii_lowercase())
        .collect();
    let role = |node_names: &[&str], marker_names: &[&str]| -> Result<Option<i16>, String> {
        let mut found = BTreeSet::new();
        for name in node_names {
            if let Some(&node) = names.get(*name) {
                found.insert(node);
            }
        }
        for name in marker_names {
            for group in markers
                .groups
                .iter()
                .filter(|group| group.name.eq_ignore_ascii_case(name))
            {
                for marker in &group.instances {
                    if let Some(node) = marker.node {
                        found.insert(usize::from(node));
                    }
                }
            }
        }
        if found.len() > 1 {
            return Err(format!(
                "ambiguous source biped node role {node_names:?}/{marker_names:?}"
            ));
        }
        found
            .into_iter()
            .next()
            .map(|node| {
                i16::try_from(node).map_err(|_| "source biped node exceeds signed index".into())
            })
            .transpose()
    };
    let pelvis = role(&["pelvis", "pelvis_m"], &["pelvis"])?;
    let physics = role(
        &["physics_control", "physics_control_m"],
        &["physics_control"],
    )?
    .or(pelvis);
    let head = role(&["head", "head_m"], &["head"])?;
    let mut block = canonical.clone();
    block.share = None;
    let mut applied = Vec::new();
    let mut gaps = Vec::new();
    for (name, offset, node) in [
        ("physics control", 0x248, physics),
        ("pelvis", 0x254, pelvis),
        ("head", 0x256, head),
    ] {
        clear_fixup(&mut block, offset);
        block.put_u16(offset as usize, node.unwrap_or(-1) as u16);
        if let Some(node) = node {
            applied.push(format!(
                "{name} node cache rebuilt from source rig node {:?} at {node}",
                source_bone_names[node as usize]
            ));
        } else {
            gaps.push(format!("{name} node cache cleared to -1: no unique source semantic node or declared marker; cooked runtime zero and donor node indices are not used"));
        }
    }
    let unit = source
        .root
        .structure("unit")
        .ok_or("source biped has no unit structure")?;
    let camera = unit
        .structure("unit camera")
        .ok_or("source biped has no unit camera structure")?;
    let source_camera = id_text(camera, "camera marker name")?;
    let camera_marker = if source_camera.is_empty() && group_names.contains("head") {
        "head"
    } else {
        source_camera
    };
    for (field, offset, value) in [
        ("camera marker", 0xd4, camera_marker),
        (
            "right hand marker",
            0x158,
            id_text(unit, "right_hand_node")?,
        ),
        ("left hand marker", 0x15c, id_text(unit, "left_hand_node")?),
    ] {
        if !value.is_empty() && !group_names.contains(&value.to_ascii_lowercase()) {
            return Err(format!(
                "source biped {field} {value:?} is absent from the source skeleton marker groups"
            ));
        }
        put_name(&mut block, offset, value);
        if value.is_empty() {
            gaps.push(format!(
                "{field}: empty source binding; donor marker removed"
            ));
        } else {
            applied.push(format!("{field} bound to source marker {value:?}"));
        }
    }
    // The preferred gun node names a marker on the held weapon, not on this
    // biped. Preserve the source name and leave cross-object validation to
    // the selected source weapon's marker installer.
    let extra = unit
        .structure("additional nodes")
        .ok_or("source biped has no additional node names")?;
    let grip = id_text(extra, "preferred_gun_node")?;
    put_name(&mut block, 0x160, grip);
    if !grip.is_empty() {
        applied.push(format!(
            "preferred gun marker bound to source weapon marker name {grip:?}"
        ));
        gaps.push(format!("selected weapons must provide source grip marker {grip:?}; the biped helper does not bind it to a donor weapon"));
    }
    let grenade = id_text(extra, "preferred_grenade_marker")?;
    if !grenade.is_empty() {
        gaps.push(format!("source preferred grenade marker {grenade:?} has no corresponding canonical unit field; grenade release behavior still requires its capability route"));
    }
    // The source has no submerged-camera marker field in this camera record.
    // Xbox stores this field as a raw numeric ID, with no string relocation.
    clear_fixup(&mut block, 0xd8);
    block.put_u32(0xd8, 0);
    let mut contacts = Vec::new();
    for contact in source
        .root
        .block("contact points")
        .ok_or("source biped has no contact points block")?
    {
        let name = id_text(contact, "marker name")?;
        if name.is_empty() || !group_names.contains(&name.to_ascii_lowercase()) {
            return Err(format!(
                "source contact point marker {name:?} is absent from the source skeleton"
            ));
        }
        let mut row = Block::zeroed(4);
        row.string_id(0, &name.to_ascii_lowercase());
        contacts.push(row);
    }
    let mut contact_block = Block::zeroed(contacts.len() * 4);
    for (index, row) in contacts.into_iter().enumerate() {
        for mut fixup in row.fixups {
            fixup.offset += (index * 4) as u32;
            contact_block.fixups.push(fixup);
        }
    }
    clear_fixup(&mut block, 0x2f8);
    block.block(0x2f8, (contact_block.bytes.len() / 4) as u32, contact_block);
    applied.push("ground contact points rebuilt from validated source marker names".into());
    // Rig-bound donor attachments and geometry predictions cannot refer to
    // the new node/region table. The caller adds the actual source mode to
    // predicted resources after it has a store datum.
    for (offset, name) in [
        (0x94, "attachments"),
        (0xb4, "predicted resources"),
        (0x1c8, "seats"),
    ] {
        clear_fixup(&mut block, offset);
        block.bytes[offset as usize..offset as usize + 8].fill(0);
        gaps.push(format!(
            "donor {name} removed from the source rig; source dependencies need explicit conversion"
        ));
    }
    put_name(&mut block, 0x30, "");
    let flags = u32::from_le_bytes(block.bytes[0x1f0..0x1f4].try_into().unwrap());
    block.put_u32(0x1f0, flags & !((1 << 4) | (1 << 11)));
    gaps.extend([
        "host inline capsule dimensions, shapes and postures remain borrowed; this helper does not claim source character physics".into(),
        "donor limp/dead-physics flags disabled: source collision/phmo/ragdoll node maps are not converted; model collision/physics links must remain absent".into(),
        "source render model, source animation graph and matching hlmt node table must be installed together; donor hlmt damage targets/region/node maps cannot be copied blindly".into(),
        "caller must install the source render-model predicted resource and selected source model variant after clearing donor identities".into(),
    ]);
    Ok(Converted {
        block,
        applied,
        gaps,
        routes: vec![
            FacetRoute {
                facet: "unit.body",
                note: "source rig marker/node identity with an explicitly borrowed host inline capsule; source collision and ragdoll are owed",
            },
            FacetRoute {
                facet: "unit.animation",
                note: "source model and graph require the same validated source Blam rig; this helper does not attach a donor graph",
            },
        ],
    })
}

fn id_text<'a>(source: &'a Struct, name: &str) -> Result<&'a str, String> {
    source
        .string_id_text(name)
        .filter(|name| !name.contains('\0'))
        .ok_or_else(|| {
            format!("source biped field {name:?} has no valid serialized string ID text")
        })
}

/// Source-rig identity with authoritative animation graph node-usage roles.
/// The graph must use this exact source rig. Its declared `physics control`
/// and `pelvis` usages rebuild the caches even when those nodes have no
/// self-describing name; a node named `root_m` is never guessed to be either.
pub fn source_rig_identity_with_graph(
    source: &Tag,
    canonical: &Block,
    skeleton: &Tag,
    source_bone_names: &[String],
    graph: &Tag,
) -> Result<Converted, String> {
    let mut result = source_rig_identity(source, canonical, skeleton, source_bone_names)?;
    if graph.group != "jmad" {
        return Err("source biped rig roles require an animation graph".into());
    }
    let definitions = graph
        .root
        .structure("definitions")
        .ok_or("source graph has no definitions")?;
    let graph_nodes = definitions
        .block("skeleton nodes")
        .ok_or("source graph has no skeleton nodes")?;
    if graph_nodes.len() != source_bone_names.len()
        || graph_nodes
            .iter()
            .zip(source_bone_names)
            .any(|(node, name)| {
                node.string_id_text("name")
                    .is_none_or(|source| !source.eq_ignore_ascii_case(name))
            })
    {
        return Err("source biped graph node names/order differ from the installed rig".into());
    }
    let usage = definitions
        .block("node usage")
        .ok_or("source graph has no node usage block")?;
    let mut resolved = BTreeMap::new();
    for row in usage {
        let role = row
            .integer("usage")
            .ok_or("source graph node usage has no role")?;
        if !matches!(role, 0 | 8) {
            continue;
        }
        let node =
            row.integer("node to use")
                .filter(|&node| node >= -1 && node < source_bone_names.len() as i64)
                .ok_or("source graph node usage is outside the installed rig")? as i16;
        if resolved
            .insert(role, node)
            .is_some_and(|previous| previous != node)
        {
            return Err("source graph declares conflicting biped node usage roles".into());
        }
    }
    // Schema animation_usage_enumeration: 0 physics control, 8 pelvis.
    for (usage, label, offset) in [(0, "physics control", 0x248), (8, "pelvis", 0x254)] {
        if let Some(&node) = resolved.get(&usage) {
            clear_fixup(&mut result.block, offset);
            result.block.put_u16(offset as usize, node as u16);
            result
                .gaps
                .retain(|gap| !gap.starts_with(&format!("{label} node cache cleared")));
            if node >= 0 {
                result.applied.push(format!(
                    "{label} node cache rebuilt from declared source graph usage: {:?} at {node}",
                    source_bone_names[node as usize]
                ));
            } else {
                result.gaps.push(format!(
                    "{label} source graph usage is explicitly unbound; node cache is -1"
                ));
            }
        }
    }
    Ok(result)
}

fn clear_fixup(block: &mut Block, offset: u32) {
    block.fixups.retain(|fixup| fixup.offset != offset);
}

fn put_name(block: &mut Block, offset: u32, name: &str) {
    clear_fixup(block, offset);
    block.string_id(offset, &name.to_ascii_lowercase());
}

/// Fill a canonical player `bipd` from a decoded source `bipd`.
///
/// The donor must contain the complete retail biped root and its relocations.
/// Model, skeleton, collision shapes, node indices, health, HUD and weapons
/// stay attached to that donor. Changing collision dimensions without also
/// converting its Havok shapes would give the character two different bodies,
/// so this fill deliberately leaves those fields together.
pub fn player(source: &Tag, donor: &Block) -> Result<Converted, String> {
    if source.group != "bipd" {
        return Err(format!(
            "player conversion requires bipd, got {}",
            source.group
        ));
    }
    if donor.bytes.len() < 0x314 {
        return Err("player donor is shorter than the canonical retail bipd root (0x314)".into());
    }
    let mut block = donor.clone();
    // A changed root must not alias an unchanged donor with the same share key.
    block.share = None;
    let mut applied = BTreeSet::new();
    for (name, offset) in [
        ("moving turning speed", 0x1ec),
        ("stationary turning threshold", 0x1f4),
        ("jump velocity", 0x1f8),
        ("maximum soft landing time", 0x1fc),
        ("maximum hard landing time", 0x200),
        ("minimum soft landing velocity", 0x204),
        ("minimum hard landing velocity", 0x208),
        ("maximum hard landing velocity", 0x20c),
        ("stun duration", 0x214),
        ("standing camera height", 0x218),
        ("crouching camera height", 0x21c),
        ("camera interpolation start", 0x224),
        ("camera interpolation end", 0x228),
    ] {
        fill(&source.root, "", name, offset, &mut block, &mut applied)?;
    }
    if let Some(angle) = real(
        &source.root,
        "stationary turning threshold",
        "stationary turning threshold",
    )? {
        block.put_f32(0x24c, angle.cos());
    }
    // Keep the donor's transition duration and cached velocity together until
    // the source's transition function can be converted as a whole.
    if let Some(unit) = structure(&source.root, "unit", "unit")? {
        for (name, offset) in [
            ("aiming velocity maximum", 0x144),
            ("aiming acceleration maximum", 0x148),
            ("casual aiming modifier", 0x14c),
            ("looking velocity maximum", 0x150),
            ("looking acceleration maximum", 0x154),
        ] {
            if name != "casual aiming modifier"
                && let Some(rate) = real(unit, name, &format!("unit.{name}"))?
            {
                if rate < 0.0 {
                    return Err(format!("unit.{name} cannot be negative"));
                }
                // Zero in the source player selects its external camera
                // defaults. A zero host rate would stop aiming or looking.
                if rate == 0.0 {
                    continue;
                }
            }
            fill(unit, "unit.", name, offset, &mut block, &mut applied)?;
        }
        if let Some(camera) = structure(unit, "unit camera", "unit.unit camera")? {
            fill(
                camera,
                "unit.unit camera.",
                "pitch auto-level",
                0xdc,
                &mut block,
                &mut applied,
            )?;
            if let Some(value) = camera.get("pitch range") {
                let Value::Bounds([min, max]) = value else {
                    return Err("unit.unit camera.pitch range must be angle bounds".into());
                };
                if !min.is_finite() || !max.is_finite() || min > max {
                    return Err("unit.unit camera.pitch range must be finite and ordered".into());
                }
                // The source player leaves both bounds zero and takes its
                // Unreal camera defaults. In the host, zero locks looking up
                // and down; retain the donor range and name this as a gap.
                if *min != 0.0 || *max != 0.0 {
                    block.put_f32(0xe0, *min).put_f32(0xe4, *max);
                    applied.insert("unit.unit camera.pitch range".into());
                }
            }
            // A zero override means the source uses its global FOV. Retain the
            // donor FOV rather than writing zero into a non-optional host field.
            if let Some(fov) = real(camera, "override fov", "unit.unit camera.override fov")? {
                if fov < 0.0 || fov >= std::f32::consts::PI {
                    return Err("unit.unit camera.override fov must be in [0, pi) radians".into());
                }
                if fov > 0.0 {
                    block.put_f32(0xcc, fov);
                    applied.insert("unit.unit camera.override fov".into());
                }
            }
        }
    }
    if let Some(physics) = structure(&source.root, "physics", "physics")? {
        if let Some(ground) = structure(physics, "ground physics", "physics.ground physics")? {
            for (name, offset, derived, trig) in [
                ("maximum slope angle", 0x29c, Some(0x2b8), 0),
                ("downhill falloff angle", 0x2a0, Some(0x2bc), -1),
                ("downhill cutoff angle", 0x2a4, Some(0x2c0), -1),
                ("uphill falloff angle", 0x2a8, Some(0x2c4), 1),
                ("uphill cutoff angle", 0x2ac, Some(0x2c8), 1),
                ("downhill velocity scale", 0x2b0, None, 0),
                ("uphill velocity scale", 0x2b4, None, 0),
            ] {
                let path = format!("physics.ground physics.{name}");
                if let Some(value) = real(ground, name, &path)? {
                    block.put_f32(offset, value);
                    if let Some(offset) = derived {
                        block.put_f32(
                            offset,
                            match trig {
                                -1 => -value.sin(),
                                1 => value.sin(),
                                _ => value.cos(),
                            },
                        );
                    }
                    applied.insert(path);
                }
            }
        }
    }
    if applied.is_empty() {
        return Err("source bipd contains no supported player fields".into());
    }
    let mut gaps = vec![
        "unit.movement: source numbers use the donor's registered step; source sprint, clamber, slide and movement gates are not implemented".into(),
        "unit.animation and unit.dual_wield: donor skeleton, graph, modes and first-person hands remain borrowed".into(),
        "unit.health: donor model vitality and the match's registered health model remain; source model damage information is not read by this biped fill".into(),
        "unit.physics: donor dimensions, mass, flags, collision shapes, materials and node indices remain together".into(),
        "unit.hud and unit.grenades: donor interfaces, grenade data and starting weapons remain borrowed".into(),
    ];
    unfilled(&source.root, "", &applied, &mut gaps);
    Ok(Converted {
        block,
        applied: applied.into_iter().collect(),
        gaps,
        routes: vec![
            FacetRoute {
                facet: "unit.movement",
                note: "source scalar fill on the donor's registered movement step; retain donor home",
            },
            FacetRoute {
                facet: "unit.animation",
                note: "borrowed donor skeleton and animation graph; retain donor home",
            },
            FacetRoute {
                facet: "unit.dual_wield",
                note: "borrowed donor animation modes; resolve the match's weapon-set requirement at build",
            },
            FacetRoute {
                facet: "unit.health",
                note: "borrowed donor model vitality; the match selects the registered health model",
            },
            FacetRoute {
                facet: "hud",
                note: "borrowed donor HUD; retain donor home",
            },
            FacetRoute {
                facet: "unit.grenades",
                note: "borrowed donor grenade fields; retain donor home",
            },
        ],
    })
}

fn real(source: &Struct, name: &str, path: &str) -> Result<Option<f32>, String> {
    match source.get(name) {
        None => Ok(None),
        Some(Value::Real(value)) if value.is_finite() => Ok(Some(*value)),
        Some(Value::Real(_)) => Err(format!("{path} must be finite")),
        Some(_) => Err(format!("{path} must be a real or angle")),
    }
}

fn structure<'a>(source: &'a Struct, name: &str, path: &str) -> Result<Option<&'a Struct>, String> {
    match source.get(name) {
        None => Ok(None),
        Some(Value::Struct(value)) => Ok(Some(value)),
        Some(_) => Err(format!("{path} must be an inline struct")),
    }
}

fn fill(
    source: &Struct,
    prefix: &str,
    name: &str,
    offset: usize,
    target: &mut Block,
    applied: &mut BTreeSet<String>,
) -> Result<(), String> {
    let path = format!("{prefix}{name}");
    if let Some(value) = real(source, name, &path)? {
        target.put_f32(offset, value);
        applied.insert(path);
    }
    Ok(())
}

fn unfilled(source: &Struct, prefix: &str, applied: &BTreeSet<String>, gaps: &mut Vec<String>) {
    for field in &source.fields {
        let path = format!("{prefix}{}", field.name);
        match &field.value {
            Value::Struct(child) => unfilled(child, &format!("{path}."), applied, gaps),
            _ if !applied.contains(&path) => {
                gaps.push(format!("source field not converted: {path}"))
            }
            _ => {}
        }
    }
}

#[cfg(test)]
#[path = "player_tests.rs"]
mod tests;
