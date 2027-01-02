//! The opening's direct, script-addressable object blocks.
use super::squad_starts::{RIDES, ride_name};
use super::*;
use map::limits::Limits;
use map::scenario_layout::{OBJECT_NAME_STRIDE, OBJECT_NAMES};

struct Layout {
    ty: u8,
    at: u32,
    stride: usize,
    palette: u32,
    limit: usize,
}

fn layout(group: &[u8; 4]) -> Option<Layout> {
    let kind = match group {
        // scnr.txt: the two blocks immediately before vehicles.
        b"bipd" => {
            return Some(Layout {
                ty: object_type::BIPED,
                at: 0x60,
                stride: 0x54,
                palette: 0x68,
                limit: Limits::ENGINE.placements_of(object_type::BIPED as usize),
            });
        }
        b"scen" => BlockKind::Scenery,
        b"bloc" => BlockKind::Crates,
        b"mach" => BlockKind::Machines,
        b"ssce" => BlockKind::SoundScenery,
        b"weap" => BlockKind::Weapons,
        b"eqip" => BlockKind::Equipment,
        b"vehi" => BlockKind::Vehicles,
        b"ctrl" => {
            return Some(Layout {
                ty: object_type::CONTROL,
                at: CONTROLS,
                stride: CONTROL_PLACEMENT,
                palette: CONTROL_PALETTE,
                limit: Limits::ENGINE.placements_of(object_type::CONTROL as usize),
            });
        }
        _ => return None,
    };
    let l = layout_of(kind);
    Some(Layout {
        ty: l.object_type? as u8,
        at: l.offset,
        stride: l.stride as usize,
        palette: l.palette.as_ref()?.offset,
        limit: l.max_count?,
    })
}

/// The biped tail after the placement and variant. Colours are packed
/// words in the source tag. Unit flag 1 (closed) has no target bit.
fn biped_fields(b: &mut Block, row: &Struct, losses: &mut Vec<String>) -> Result<()> {
    b.put_u32(0x38, int(row, "active_change_colors")? as u32);
    for (i, field) in [
        "primary_color",
        "secondary_color",
        "tertiary_color",
        "quaternary_color",
    ]
    .iter()
    .enumerate()
    {
        let raw = row
            .bytes(field)
            .and_then(|bytes| bytes.try_into().ok())
            .ok_or_else(|| invalid(format!("invalid biped {field}")))?;
        b.put_u32(0x3c + i * 4, u32::from_be_bytes(raw));
    }
    let flags = int(row, "unit_flags")? as u32;
    if flags & !5 != 0 {
        losses.push(format!("unsupported biped unit flags {:#x}", flags & !5));
    }
    b.put_f32(0x4c, float_named(row, "body_vitality_percentage")?)
        .put_u32(0x50, flags & 5);
    Ok(())
}

// Scenario ownership and placement eligibility differ. In particular both
// of the crater's scripted weapon placements have origin BSP -1.
fn active(row: &Struct, mask: u32) -> Result<bool> {
    Ok(sky_children::placement_mask(row)? & mask != 0)
}

/// Placement flag bits with no Halo 2 counterpart whose loss leaves
/// nothing out of what is shown or played (docs/games/h3/scenario.md,
/// "By-design differences"): the environment locks (4, 5, 7) tie the
/// editor's copy to a BSP environment object, whose type, transform and
/// name the placement already holds; `store_orientations` (9) only says to
/// apply `node_orientations`, named on their own when they turn a joint; `pvs_bound`
/// (10) lists the object in its cluster's `pvs_bound_object_references`,
/// where Halo 2 activates and draws every object by its own cluster.
const BY_DESIGN_BITS: u32 = (1 << 4) | (1 << 5) | (1 << 7) | (1 << 9) | (1 << 10);
/// What [`BY_DESIGN_BITS`]' loss says, so the import keeps it out of the errors.
const BY_DESIGN_WHY: &str = "(by design: editor locks, an orientation switch and a cluster activation list, where Halo 2 activates each object by its cluster)";

/// What a stored pose loses in Halo 2 ([`posed_nodes`]).
const POSE_WHY: &str = "(by design: Halo 2's placement holds a place and a turn and no joint pose. A body lies as its own ragdoll falls, and a jointed crate starts in its model's pose)";

/// How many nodes a placement's stored pose (`node_orientations`) turns.
/// Halo 3's editor stores one rotation for each flagged node of an object
/// its physics moved: of the disc's 1,863 stored poses 413 are dead bodies, and
/// 1,290 hold only the first node, turned by nothing. The placement's
/// own rotation already says that, so such a pose loses nothing.
fn posed_nodes(records: &[Struct]) -> usize {
    // 0.1 degrees of a 16-bit quaternion.
    const STILL: i64 = 32;
    let mut posed = 0;
    for record in records {
        let flags = record.block("node_flags").unwrap_or_default();
        let set = |node: usize| {
            flags.get(node / 8).and_then(|f| f.int("flags")).is_some_and(|f| f & (1 << (node % 8)) != 0)
        };
        let stored = (0..flags.len() * 8).filter(|&n| set(n)).count();
        // The rotations follow the flagged nodes in order: `i, j, k, w`.
        let first: Vec<i64> = record
            .block("orientations")
            .unwrap_or_default()
            .iter()
            .take(3)
            .filter_map(|e| e.int("rotation_i_j_k_w"))
            .collect();
        let first_still = set(0) && first.len() == 3 && first.iter().all(|v| v.abs() <= STILL);
        posed += stored - usize::from(first_still);
    }
    posed
}

// The source key stays on the loss. A crate without a solid body can be
// written as scenery, so also name the group that received the placement.
fn placement_flags(
    flags: u32,
    row: Option<&Struct>,
    group: FourCC,
    losses: &mut Vec<String>,
) -> u32 {
    // Both scnr layouts use bits 0..=3 for not-automatically and the
    // Easy, Normal and Hard exclusions. Never-placed and create-at-rest
    // also agree. The environment locks have no target binding here.
    const SHARED: u32 = 0xf | (1 << 6) | (1 << 8);
    let omitted = flags & !SHARED;
    // Keep the numeric mask even for bits the schema does not name.
    let label = |bits: u32| {
        let mut names = Vec::new();
        if let Some(row) = row
            && let Some(i) = row.def.index("placement_flags")
            && let h3_map::def::Kind::Flags(_, named) = &row.def.fields[i].kind
        {
            for (bit, name) in named {
                if *bit < 32 && bits & (1 << *bit) != 0 {
                    names.push(name.as_str());
                }
            }
        }
        if names.is_empty() {
            String::new()
        } else {
            format!(" ({})", names.join(", "))
        }
    };
    let lost = omitted & !BY_DESIGN_BITS;
    if lost != 0 {
        losses.push(format!("campaign placement flags {lost:#x}{} on {group}", label(lost)));
    }
    let design = omitted & BY_DESIGN_BITS;
    if design != 0 {
        losses.push(format!(
            "campaign placement flags {design:#x}{} on {group} {BY_DESIGN_WHY}",
            label(design)
        ));
    }
    // A flag alone does not establish that the row contains node data.
    if let Some(records) = row.and_then(|r| r.block("node_orientations"))
        && let posed @ 1.. = posed_nodes(records)
    {
        losses.push(format!("node_orientations on {group}: {posed} node(s) posed {POSE_WHY}"));
    }
    flags & SHARED
}

/// Keeps a placement in every structure that has its room: `within`, a bit
/// each, `home` the one it names. The structures it needs a copy for.
///
/// Halo 2 makes what is unnamed and cannot break when its own structure is
/// loaded, and deletes it with that (`0xd5640`, `0xd4e60`). It makes the rest
/// as the level starts (`0xd5560`), and puts scenery, sounds, machines and
/// controls away while another structure is loaded (`0xd5a70`), unless they
/// are placed always. Every other kind stays.
fn follow(b: &mut Block, ty: u8, named: bool, home: u16, within: u16) -> Vec<u16> {
    let scenery = matches!(ty, object_type::SCENERY | object_type::SOUND_SCENERY);
    let device = matches!(ty, object_type::MACHINE | object_type::CONTROL);
    if within.count_ones() < 2 || !(scenery || device) {
        return Vec::new();
    }
    if named || device {
        b.bytes[placement::BSP_POLICY] = placement::ALWAYS;
        return Vec::new();
    }
    (0..16).filter(|&i| within >> i & 1 != 0 && i != home).collect()
}

/// The most device groups a converted mission has, with the ones its doors
/// are given.
const MOST_GROUPS: usize = 256;

/// The object names kept free for the people and things of films, which are
/// named after the level's own.
const FILM_NAMES: usize = 256;

#[allow(clippy::too_many_arguments)]
pub(super) fn write<R: Read + Seek>(
    map: &H3Map<R>,
    s: &Struct,
    src: &Source,
    level: &Level<'_>,
    mask: u32,
    sections: Sections<'_>,
    within: &BTreeMap<usize, u16>,
    root: &mut Block,
    refs: &mut Refs,
    report: &mut Report,
) -> Result<()> {
    let prefix = Game::Halo3.prefix();
    let mut misses = Misses::default();
    let mut blocks = BTreeMap::<u8, (Layout, Placed)>::new();
    let mut copies = src.placements.len();
    let mut names = Vec::new();
    for name in rows(s, "object_names")? {
        let mut e = Block::zeroed(OBJECT_NAME_STRIDE as usize);
        name32(
            &mut e,
            0,
            &name.text("name").ok_or_else(|| invalid("missing object name"))?,
        )?;
        // Keep source script indices stable, including names outside this zone.
        e.put_u32(0x20, u32::MAX);
        names.push(e);
    }
    // H2 has no folder form of object_create. Only these anonymous
    // scripted scenery placements need an appended object name.
    let debris = if map.header().name == "100_citadel" && src.scripted_folders.is_empty() {
        rows(s, "editor_folders")?.iter().position(|r| {
            r.text("name").as_deref() == Some(h3_map::campaign::squads::tower::crash::FOLDER)
        })
    } else { None };
    sky_children::validate_bound(src)?;
    let mut groups = src.device_groups.clone();
    let rides = squad_starts::rides(s);
    for (unique, p) in src.placements.iter().enumerate() {
        if sky_children::bound(src, p) {
            continue;
        }
        let row = if matches!(
            p.block,
            BSP_SCENERY | BSP_CRATES | BSP_MACHINES | BSP_CONTROLS | BSP_OTHER
        ) {
            let bit = 1u32
                .checked_shl(p.bsp as u32)
                .ok_or_else(|| invalid("invalid environment BSP"))?;
            if bit & mask == 0 {
                continue;
            }
            None
        } else if p.block == RIDES {
            if !(-1..32).contains(&p.bsp) || (p.bsp >= 0 && 1u32 << p.bsp & mask == 0) {
                continue;
            }
            None
        } else {
            let row = rows(s, p.block)?
                .get(p.index)
                .ok_or_else(|| invalid(format!("missing {} {}", p.block, p.index)))?;
            if !active(row, mask)? {
                continue;
            }
            Some(row)
        };
        let Some(object) = &p.object else {
            misses.add(
                level.key.clone(),
                format!("{} {} has no resolved palette tag", p.block, p.index),
                true,
            );
            continue;
        };
        let key = object.key(prefix);
        let mut sound = None;
        let target = match p.block {
            // The actor step exports the biped for this mission. Require
            // that export just as we require a campaign vehicle's own tag.
            "bipeds" | "weapons" | "vehicles" | RIDES | "equipment" => (level.items)(object),
            "sound_scenery" => (level.sound_scenery)(object).map(|(key, bounds)| {
                sound = Some(bounds);
                key
            }),
            _ => (level.objects)(object),
        };
        let mut to = match target {
            Ok(k) => k,
            Err(e) => {
                misses.add(key, e, true);
                continue;
            }
        };
        if matches!(p.block, "bipeds" | "weapons" | "vehicles" | RIDES | "equipment") && to != key {
            return Err(invalid(format!("campaign placement requires {key}, got {to}")));
        }
        if matches!(p.block, "controls" | BSP_CONTROLS) && &to.group.0 == b"mach" {
            to.group = FourCC(*b"ctrl");
        }
        let Some(l) = layout(&to.group.0) else {
            misses.add(key, format!("campaign placement cannot use {to}"), true);
            continue;
        };
        let (l, placed) = blocks.entry(l.ty).or_insert_with(|| (l, Placed::default()));
        if placed.placements.len() >= l.limit {
            return Err(invalid(format!("{} exceeds its {} placement limit", p.block, l.limit)));
        }
        let slot = placed.slot(refs.id(&to));
        let (mut b, mut losses) = if let Some([distance, cone]) = sound {
            if l.ty != object_type::SOUND_SCENERY {
                return Err(invalid(format!("expected sound scenery for {key}")));
            }
            sound_placement(p, slot, unique as u32, distance, cone)
        } else {
            (object_placement(p, slot, unique as u32, l.ty, l.stride), Vec::new())
        };
        if matches!(l.ty, object_type::MACHINE | object_type::CONTROL) {
            // Halo 2 opens a door for who comes near by setting its position
            // group, so a door that opens by itself needs one of its own.
            let mut own = None;
            if l.ty == object_type::MACHINE && p.groups[1] < 0 && p.own_flags & 1 == 0 {
                let door = object.group == "mach" && src.door_tags.contains(&object.path);
                if door && groups.len() < MOST_GROUPS {
                    let open = p.device_flags & 1 != 0;
                    groups.push(DeviceGroup {
                        name: format!("door_{}", groups.len()),
                        initial_value: if open { 1.0 } else { 0.0 },
                        flags: 0,
                    });
                    let mut with = p.clone();
                    with.groups[1] = (groups.len() - 1) as i16;
                    own = Some(with);
                } else if door {
                    losses.push("a door that opens by itself has no position group left: it stays shut".into());
                }
            }
            losses.extend(device_fields(
                &mut b,
                own.as_ref().unwrap_or(p),
                groups.len(),
                l.ty == object_type::CONTROL,
            ));
        }
        let flags = placement_flags(p.flags, row, to.group, &mut losses);
        b.put_u32(placement::FLAGS, flags);
        if let Some(section) = sections.target(p.bsp as usize) {
            b.put_u16(placement::ORIGIN_BSP, section);
        }
        if let Some(row) = row {
            let mut i = int(row, "name_index")?;
            if i == -1 && p.block == "scenery"
                && debris.is_some_and(|d| row.int("editor_folder_index") == Some(d as i64))
            {
                if names.len() >= Limits::ENGINE.object_names {
                    return Err(invalid("crash debris exceeds the object name limit"));
                }
                let mut entry = Block::zeroed(OBJECT_NAME_STRIDE as usize);
                name32(&mut entry, 0, &format!("flood_chunks_{}", p.index))?;
                i = names.len() as i64;
                names.push(entry);
            }
            let scripted = || usize::try_from(row.int("editor_folder_index")?).ok().filter(|f| src.scripted_folders.contains(f));
            if i == -1 && let Some(folder) = scripted() {
                if names.len() < Limits::ENGINE.object_names - FILM_NAMES {
                    let mut entry = Block::zeroed(OBJECT_NAME_STRIDE as usize);
                    name32(&mut entry, 0, &format!("{}{}", folder_mark(folder), names.len()))?;
                    i = names.len() as i64;
                    names.push(entry);
                } else {
                    misses.add(level.key.clone(), "no name is free for an object in a folder a script makes", true);
                }
            }
            if i != -1 {
                let name = names
                    .get_mut(i as usize)
                    .ok_or_else(|| invalid(format!("missing placement name {i}")))?;
                name.put_u16(0x20, l.ty as u16)
                    .put_u16(0x22, placed.placements.len() as u16);
                b.put_u16(placement::NAME, i as u16);
            }
            if l.ty == object_type::BIPED {
                biped_fields(&mut b, row, &mut losses)?;
            }
            if matches!(l.ty, object_type::SCENERY | object_type::CRATE | object_type::BIPED)
                && row.int("variant_name").is_some_and(|id| id != 0)
            {
                b.string_id(0x34, string(map, row, "variant_name")?);
            }
        }
        if p.block == RIDES {
            if names.len() >= Limits::ENGINE.object_names - FILM_NAMES {
                misses.add(level.key.clone(), "no name is free for a squad's empty vehicle", true);
                continue;
            }
            let mut entry = Block::zeroed(OBJECT_NAME_STRIDE as usize);
            name32(&mut entry, 0, &ride_name(p.index))?;
            entry.put_u16(0x20, l.ty as u16).put_u16(0x22, placed.placements.len() as u16);
            b.put_u16(placement::NAME, names.len() as u16);
            names.push(entry);
            let variant = rides.get(p.index).and_then(|r| map.string_id(r.variant)).filter(|v| !v.is_empty());
            if let Some(variant) = variant {
                b.string_id(0x34, variant);
            }
        }
        for why in losses {
            misses.add(key.clone(), why, false);
        }
        let home = opening_threads::word(&b.bytes, placement::ORIGIN_BSP);
        let named = opening_threads::word(&b.bytes, placement::NAME) != u16::MAX;
        let within = usize::try_from(p.bsp).ok().and_then(|bsp| within.get(&bsp)).copied().unwrap_or_default();
        let others = follow(&mut b, l.ty, named, home, within);
        placed.placements.push(b);
        for section in others {
            if placed.placements.len() >= l.limit {
                return Err(invalid(format!("{} exceeds its {} placement limit", p.block, l.limit)));
            }
            let mut b = placed.placements[placed.placements.len() - 1].clone();
            b.put_u16(placement::ORIGIN_BSP, section)
                .put_u32(placement::UNIQUE_ID, UNIQUE_ID_HIGH << 16 | (copies as u32 & 0xffff));
            copies += 1;
            placed.placements.push(b);
        }
    }
    for (ty, (l, placed)) in blocks {
        let counts = (placed.placements.len(), placed.palette.len());
        match ty {
            object_type::SCENERY => (report.scenery, report.scenery_palette) = counts,
            object_type::CRATE => (report.crates, report.crate_palette) = counts,
            object_type::MACHINE => (report.machines, report.machine_palette) = counts,
            object_type::CONTROL => (report.controls, report.control_palette) = counts,
            object_type::SOUND_SCENERY => (report.sound_scenery, report.sound_scenery_palette) = counts,
            _ => {}
        }
        let palette = placed
            .palette
            .into_iter()
            .map(|id| {
                let mut b = Block::zeroed(0x28);
                b.tag_ref(0, id);
                b
            })
            .collect();
        put_block(root, l.palette, 0x28, palette);
        put_block(root, l.at, l.stride, placed.placements);
    }
    put_block(root, OBJECT_NAMES, OBJECT_NAME_STRIDE as usize, names);
    put_block(
        root,
        DEVICE_GROUPS,
        DEVICE_GROUP,
        device_group_blocks(&groups),
    );
    report.device_groups = groups.len();
    let mut skies = Vec::new();
    for (i, slot) in sky_children::palette(s, mask)?.into_iter().enumerate() {
        if slot.is_none() {
            continue;
        }
        let o = src
            .skies
            .get(i)
            .and_then(Option::as_ref)
            .ok_or_else(|| invalid(format!("missing sky {i}")))?;
        let key = (level.skies)(o).map_err(|e| invalid(format!("opening sky {}: {e}", o.path)))?;
        let mut b = Block::zeroed(SKY);
        b.tag_ref(0, refs.id(&key));
        skies.push(b);
    }
    report.skies = skies.len();
    put_block(root, SKIES, SKY, skies);
    report.unmapped = misses.into_vec();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use h3_map::def::{Kind, StructDef};
    use h3_map::tag::Value;

    fn child(def: &'static StructDef, name: &str) -> &'static StructDef {
        let Kind::Block(child) = &def.fields[def.index(name).unwrap()].kind else {
            panic!()
        };
        child
    }

    #[test]
    fn campaign_biped_preserves_dead_state_vitality_and_colours() {
        let scnr = h3_map::def::group(h3_map::FourCc::new("scnr").unwrap()).unwrap();
        let def = child(&scnr.root, "bipeds");
        let mut row = Struct {
            def,
            values: vec![Value::Int(0); def.fields.len()],
        };
        for name in [
            "primary_color",
            "secondary_color",
            "tertiary_color",
            "quaternary_color",
        ] {
            row.values[def.index(name).unwrap()] = Value::Bytes(vec![0, 1, 2, 3]);
        }
        row.values[def.index("active_change_colors").unwrap()] = Value::Flags(1);
        row.values[def.index("body_vitality_percentage").unwrap()] = Value::Float(0.5);
        row.values[def.index("unit_flags").unwrap()] = Value::Flags(7);
        let l = layout(b"bipd").unwrap();
        assert_eq!((l.ty, l.at, l.palette, l.stride), (0, 0x60, 0x68, 0x54));
        let mut b = Block::zeroed(l.stride);
        let mut losses = Vec::new();
        biped_fields(&mut b, &row, &mut losses).unwrap();
        assert_eq!(&b.bytes[0x38..0x40], &[1, 0, 0, 0, 3, 2, 1, 0]);
        assert_eq!(&b.bytes[0x4c..0x50], &0.5f32.to_le_bytes());
        assert_eq!(&b.bytes[0x50..], &[5, 0, 0, 0]);
        assert_eq!(losses, ["unsupported biped unit flags 0x2"]);
    }

    #[test]
    fn a_placement_follows_its_room_into_every_structure() {
        let block = || Block::zeroed(0x54);
        let mut b = block();
        assert_eq!(follow(&mut b, object_type::SCENERY, false, 1, 0b10110), [2, 4], "a copy for each other one");
        assert_eq!(b, block());
        assert!(follow(&mut b, object_type::SCENERY, false, 1, 0b10).is_empty());
        assert!(follow(&mut b, object_type::CRATE, false, 1, 0b110).is_empty());
        assert_eq!(b, block(), "a crate stays by itself");
        assert!(follow(&mut b, object_type::SCENERY, true, 1, 0b110).is_empty(), "a script means one thing by a name");
        assert_eq!(b.bytes[placement::BSP_POLICY], placement::ALWAYS);
        let mut b = block();
        assert!(follow(&mut b, object_type::MACHINE, false, 1, 0b110).is_empty());
        assert_eq!(b.bytes[placement::BSP_POLICY], placement::ALWAYS);
    }

    #[test]
    fn campaign_placements_keep_difficulty_exclusions_independently() {
        // Sierra's turbines and turbine room use not_on_hard on sound scenery.
        let group = FourCC(*b"ssce");
        for mask in 0..8 {
            let mut losses = Vec::new();
            let flags = mask << 1;
            assert_eq!(placement_flags(flags, None, group, &mut losses), flags);
            assert!(losses.is_empty());
        }
        let mut losses = Vec::new();
        assert_eq!(placement_flags(0x559, None, group, &mut losses), 0x149);
        // lock_type_to_environment_object and pvs_bound: by design.
        assert_eq!(losses, [format!("campaign placement flags 0x410 on ssce {BY_DESIGN_WHY}")]);
    }

    #[test]
    fn campaign_flag_losses_keep_unknown_bits_and_distinguish_node_data() {
        let scnr = h3_map::def::group(h3_map::FourCc::new("scnr").unwrap()).unwrap();
        let def = child(&scnr.root, "crates");
        let mut row = Struct {
            def,
            values: vec![Value::Int(0); def.fields.len()],
        };
        let i = def.index("node_orientations").unwrap();
        row.values[i] = Value::Block(h3_map::tag::Block {
            addr: 0,
            extra: 0,
            elements: vec![],
        });
        let mut losses = Vec::new();
        let group = FourCC(*b"scen");
        assert_eq!(
            placement_flags(0x141, Some(&row), group, &mut losses),
            0x141
        );
        assert!(losses.is_empty());
        assert_eq!(
            placement_flags(0x8000_0701, Some(&row), group, &mut losses),
            0x101
        );
        assert_eq!(
            losses,
            [
                "campaign placement flags 0x80000000 on scen".to_owned(),
                format!("campaign placement flags 0x600 (store_orientations, pvs_bound) on scen {BY_DESIGN_WHY}"),
            ]
        );
        losses.clear();
        let pose = |flags: &[u8], turns: &[i64]| {
            let def = child(def, "node_orientations");
            let rows = |name: &str, values: Vec<Value>| {
                let def = child(def, name);
                let elements = values.into_iter().map(|v| Struct { def, values: vec![v] }).collect();
                Value::Block(h3_map::tag::Block { addr: 0, extra: 0, elements })
            };
            let mut pose = Struct { def, values: vec![Value::Int(0); def.fields.len()] };
            pose.values[def.index("node_flags").unwrap()] =
                rows("node_flags", flags.iter().map(|&f| Value::Flags(f.into())).collect());
            pose.values[def.index("orientations").unwrap()] =
                rows("orientations", turns.iter().map(|&t| Value::Int(t)).collect());
            pose
        };
        let mut losses_of = |pose: Struct| {
            let Value::Block(block) = &mut row.values[i] else {
                panic!()
            };
            block.elements = vec![pose];
            let mut losses = Vec::new();
            assert_eq!(placement_flags(1, Some(&row), group, &mut losses), 1);
            losses
        };
        // A crate its physics left as it was placed: its one node turns by nothing.
        assert!(losses_of(pose(&[1, 0], &[0, 0, 0, 32767])).is_empty());
        assert!(losses_of(pose(&[1], &[-3, 0, 2, 32767])).is_empty());
        assert!(losses_of(pose(&[0], &[])).is_empty());
        let named = |posed: usize| vec![format!("node_orientations on scen: {posed} node(s) posed {POSE_WHY}")];
        assert_eq!(losses_of(pose(&[1], &[0, 9000, 0, 31507])), named(1));
        // A body: node 0 left out, nodes 1, 3 and 9 turned.
        assert_eq!(losses_of(pose(&[0b1010, 0b10], &[0; 12])), named(3));
        assert_eq!(losses_of(pose(&[0b1011], &[0; 12])), named(2));
        // A flag with no rotation behind it is not taken as still.
        assert_eq!(losses_of(pose(&[1], &[])), named(1));
        assert!(POSE_WHY.starts_with("(by design:"));
        losses.clear();
        assert_eq!(placement_flags(0x8000, None, group, &mut losses), 0);
        assert_eq!(losses, ["campaign placement flags 0x8000 on scen"]);
    }
}
