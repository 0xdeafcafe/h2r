//! Translate the source scenario's placement records into Halo 2's layout.

use std::collections::{BTreeMap, BTreeSet};

use h1_campaign::scenario::{
    OBJECT_NAME, OBJECT_NAMES, PALETTE, STARTING_LOCATION, STARTING_LOCATIONS, TRIGGER_VOLUME,
    TRIGGER_VOLUMES,
};
use map::build::{Block, TagPayload, TagSet};
use tags::object::OBJECT_TYPES;
use tags::repo::{TagKey, TagRepo};

use crate::source::{SourceAsset, SourceScenario, SourceStart};

pub(crate) fn starts(source: &SourceScenario) -> Vec<&SourceStart> {
    let mut starts: Vec<_> = source.starts.iter().collect();
    starts.sort_by_key(|s| (s.insertion != 0, s.insertion, s.slot));
    starts
}

fn contains(bounds: &[[f32; 2]; 3], point: [f32; 3]) -> bool {
    bounds
        .iter()
        .zip(point)
        .all(|(&[lo, hi], x)| (lo - 0.001..=hi + 0.001).contains(&x))
}

pub(crate) fn bsp_at(source: &SourceScenario, point: [f32; 3]) -> Option<usize> {
    source
        .bsps
        .iter()
        .position(|bsp| contains(&bsp.bounds, point))
}

pub(crate) fn bsp_name(path: &str) -> &str {
    path.rsplit('\\')
        .find(|part| !part.is_empty())
        .unwrap_or(path)
}

pub(crate) fn write(
    root: &mut Block,
    set: &mut TagSet,
    repo: &TagRepo,
    source: &SourceScenario,
    order: &[usize],
    report: &mut crate::ImportReport,
) -> Result<(), String> {
    for (name, count) in [
        ("object names", source.object_names.len()),
        ("object placements", source.placements.len()),
        ("trigger volumes", source.volumes.len()),
        ("kill triggers", source.kill_triggers.len()),
    ] {
        if count > i16::MAX as usize {
            return Err(format!(
                "E10 has {count} {name}, exceeding signed scenario indices"
            ));
        }
    }
    let losses = &mut report.losses;
    let host_bsp = |point| {
        bsp_at(source, point)
            .and_then(|bsp| order.iter().position(|&i| i == bsp))
            .map_or(u16::MAX, |index| index as u16)
    };

    let mut spawn_rows = Vec::new();
    for start in starts(source) {
        let bsp = host_bsp(start.position);
        if bsp == u16::MAX {
            return Err(format!(
                "E10 start {:?} is outside every source BSP",
                start.position
            ));
        }
        let mut row = Block::zeroed(STARTING_LOCATION);
        vector(&mut row, 0, start.position);
        row.put_f32(0xc, start.facing).put_u16(0x12, bsp);
        spawn_rows.push(row);
        if start.pitch != 0.0 {
            lose(losses, "starts: authored pitch");
        }
        if start.insertion != 0 || start.slot != 0 {
            lose(losses, "starts: insertion and player slot assignment");
        }
    }
    block(root, STARTING_LOCATIONS, STARTING_LOCATION, spawn_rows);

    let mut names: Vec<_> = source
        .object_names
        .iter()
        .enumerate()
        .map(|(i, _)| {
            let mut row = Block::zeroed(OBJECT_NAME);
            let name = format!("e10_object_{i}");
            row.bytes[..name.len()].copy_from_slice(name.as_bytes());
            row.put_u16(0x20, u16::MAX).put_u16(0x22, u16::MAX);
            row
        })
        .collect();
    let mut placed_names = BTreeSet::new();
    let available: BTreeSet<_> = repo
        .scan()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|key| key.path.starts_with("halo1\\"))
        .collect();
    let mut blocks: BTreeMap<u16, (Vec<Block>, Vec<Block>, BTreeMap<TagKey, u16>)> =
        BTreeMap::new();
    for placement in &source.placements {
        let count = report.placements.entry(placement.block).or_default();
        count.omitted += 1;
        let Some(asset) = &placement.asset else {
            lose(
                losses,
                &format!("{}: empty palette reference", placement.block),
            );
            continue;
        };
        let exact = counterpart(asset, &available);
        let substituted = exact.is_none();
        let Some(key) = exact.or_else(|| stand_in(asset, &available)) else {
            lose(
                losses,
                &format!(
                    "{}: no Halo 1 counterpart for {}",
                    placement.block, asset.path
                ),
            );
            continue;
        };
        let Some(ty) = OBJECT_TYPES
            .iter()
            .find(|ty| key.group.0 == ty.group.as_bytes() && ty.placement.is_some())
        else {
            lose(
                losses,
                &format!(
                    "{}: no Halo 2 placement class for {}",
                    placement.block, asset.path
                ),
            );
            continue;
        };
        if substituted {
            count.substituted += 1;
            let mapping = format!(
                "{}: {} => {}.{}",
                placement.block, asset.path, key.path, ty.group
            );
            *report.substitutions.entry(mapping).or_default() += 1;
        }
        let (_, _, stride) = ty.placement.expect("placeable type");
        let (palette, rows, slots) = blocks.entry(ty.index).or_default();
        let slot = if let Some(&slot) = slots.get(&key) {
            slot
        } else {
            let id = crate::writer::add(set, &key, TagPayload::Empty)?;
            let slot = u16::try_from(palette.len()).map_err(|e| e.to_string())?;
            let mut item = Block::zeroed(PALETTE);
            item.tag_ref(0, id);
            palette.push(item);
            slots.insert(key, slot);
            slot
        };
        let mut row = Block::zeroed(stride.into());
        let index = u16::try_from(rows.len()).map_err(|e| e.to_string())?;
        let source_name = usize::try_from(placement.name_index)
            .ok()
            .filter(|&i| i < names.len());
        let name = source_name.filter(|&i| placed_names.insert(i));
        if let Some(i) = name {
            names[i].put_u16(0x20, ty.index).put_u16(0x22, index);
        }
        row.put_u16(0, slot)
            .put_u16(2, name.map_or(u16::MAX, |i| i as u16));
        // H2 bit zero is "not at start". Keep Evolved's not-automatic and
        // never-placed rows inactive without its script and spawn systems.
        row.put_u32(4, u32::from(placement.placement_flags & 9 != 0));
        vector(&mut row, 8, placement.position);
        vector(&mut row, 0x14, placement.rotation);
        row.put_f32(0x20, placement.scale);
        if stride >= 0x34 {
            row.put_u32(0x28, (u32::from(ty.index) << 16) | u32::from(index));
            row.put_u16(0x2c, host_bsp(placement.position));
            row.bytes[0x2e] = ty.index as u8;
            row.bytes[0x2f] = 1;
            row.put_u16(0x32, u16::MAX);
        }
        if matches!(ty.group, "mach" | "ctrl") {
            row.put_u16(0x34, u16::MAX).put_u16(0x36, u16::MAX);
        }
        rows.push(row);
        count.omitted -= 1;
        count.placed += 1;
    }
    for (index, (palette, rows, _)) in blocks {
        let (at, pal_at, stride) = OBJECT_TYPES[usize::from(index)]
            .placement
            .expect("placeable type");
        block(root, u32::from(pal_at), PALETTE, palette);
        block(root, u32::from(at), stride.into(), rows);
    }
    block(root, OBJECT_NAMES, OBJECT_NAME, names);

    let mut volumes = Vec::new();
    let mut volume_indices = BTreeMap::new();
    for (index, volume) in source.volumes.iter().enumerate() {
        if volume.kind != 0 {
            lose(losses, &format!("volumes: non-box volume {index}"));
            continue;
        }
        let attached = usize::try_from(volume.object_name).ok();
        if attached.is_some_and(|i| !placed_names.contains(&i)) {
            lose(
                losses,
                &format!("volumes: missing attachment of volume {index}"),
            );
            continue;
        }
        let mut row = Block::zeroed(TRIGGER_VOLUME);
        row.string_id(0, &format!("e10_volume_{index}"));
        row.put_u16(4, attached.map_or(u16::MAX, |i| i as u16))
            .put_u16(6, u16::MAX);
        vector(&mut row, 0xc, volume.forward);
        vector(&mut row, 0x18, volume.up);
        vector(&mut row, 0x24, volume.position);
        vector(&mut row, 0x30, volume.extents);
        row.put_u16(0x40, u16::MAX);
        volume_indices.insert(index, volumes.len());
        volumes.push(row);
    }
    let mut kills = Vec::new();
    let mut kill_volumes = BTreeSet::new();
    for (index, kill) in source.kill_triggers.iter().enumerate() {
        let host_volume = usize::try_from(kill.volume)
            .ok()
            .and_then(|i| volume_indices.get(&i))
            .copied();
        let Some(volume) = host_volume else {
            lose(
                losses,
                &format!("kill triggers: omitted volume for trigger {index}"),
            );
            continue;
        };
        if kill.flags != 0 {
            lose(
                losses,
                &format!("kill triggers: delayed or unknown flags on trigger {index}"),
            );
            continue;
        }
        if !kill_volumes.insert(volume) {
            lose(
                losses,
                &format!("kill triggers: duplicate volume on trigger {index}"),
            );
            continue;
        }
        volumes[volume].put_u16(0x40, kills.len() as u16);
        let mut row = Block::zeroed(2);
        row.put_u16(0, volume as u16);
        kills.push(row);
    }
    block(root, TRIGGER_VOLUMES, TRIGGER_VOLUME, volumes);
    block(root, 0x230, 2, kills);
    for zone in &source.zones {
        // A zone mask is not a source/destination pair tied to a trigger.
        lose(
            losses,
            &format!("zone sets: {} (BSP mask {:#x})", zone.name, zone.bsp_flags),
        );
    }
    for name in [
        "zone set switch trigger volumes",
        "scenario safe zone triggers",
    ] {
        if let Some(&count) = source.campaign.get(name).filter(|&&count| count > 0) {
            losses.insert(name.into(), count);
        }
    }
    Ok(())
}

fn counterpart(asset: &SourceAsset, available: &BTreeSet<TagKey>) -> Option<TagKey> {
    let group = asset.group.parse().ok()?;
    let path = normalized_path(asset);
    let relative = path.strip_prefix("objects\\").unwrap_or(&path);
    let normalized = relative.replace('_', " ");
    let alias = match relative {
        "characters\\elite_ai\\elite_ai" => Some("characters\\elite\\elite"),
        "equipment\\active_camouflage\\active_camouflage" => Some("powerups\\active camouflage"),
        "equipment\\overshield\\overshield" => Some("powerups\\over shield"),
        "gear\\human\\military\\needler_ammo\\needler_ammo" => {
            Some("powerups\\needler ammo\\needler ammo")
        }
        "gear\\human\\military\\rocket_launcher_ammo\\rocket_launcher_ammo" => {
            Some("powerups\\rocket launcher ammo\\rocket launcher ammo")
        }
        "gear\\human\\military\\sniper_rifle_ammo\\sniper_rifle_ammo" => {
            Some("powerups\\sniper rifle ammo\\sniper rifle ammo")
        }
        "weapons\\grenade\\plasma_grenade\\plasma_grenade" => {
            Some("weapons\\plasma grenade\\plasma grenade")
        }
        "weapons\\grenade\\frag_grenade\\frag_grenade" => {
            Some("weapons\\frag grenade\\frag grenade")
        }
        "weapons\\pistol\\magnum\\magnum" => Some("weapons\\pistol\\pistol"),
        "vehicles\\covenant\\turrets\\shade\\shade" => Some("vehicles\\c gun turret\\c gun turret"),
        _ => None,
    };
    let collapsed = match normalized.split('\\').collect::<Vec<_>>().as_slice() {
        [kind @ ("weapons" | "vehicles"), _, name, leaf] if name == leaf => {
            Some(format!("{kind}\\{name}\\{leaf}"))
        }
        _ => None,
    };
    [
        Some(path.as_str()),
        Some(relative),
        Some(&normalized),
        alias,
        collapsed.as_deref(),
    ]
    .into_iter()
    .flatten()
    .map(|path| TagKey::new(group, format!("halo1\\{path}")))
    .find(|key| available.contains(key))
}

fn normalized_path(asset: &SourceAsset) -> String {
    asset
        .path
        .split('\\')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\\")
        .to_ascii_lowercase()
}

// The source group and path limit each approximation to known E10 assets.
// Use the target's class when writing a lift or door authored as a source crate.
fn stand_in(asset: &SourceAsset, available: &BTreeSet<TagKey>) -> Option<TagKey> {
    let path = normalized_path(asset);
    let (folder, leaf) = path.rsplit_once('\\')?;
    let covenant_prop = folder.starts_with(r"objects\props\covenant\");
    let e10 = folder.starts_with(r"objects\levels\halo1\solo\e10\");
    let (group, target) = match (asset.group.as_str(), leaf) {
        ("bloc", leaf) if covenant_prop && leaf.starts_with("cov_crate_small_door_") => {
            ("mach", r"halo1\levels\a50\devices\small door\small door")
        }
        ("bloc", leaf)
            if covenant_prop
                && (leaf.starts_with("cov_crate_")
                    || leaf.starts_with("crate_comm_")
                    || leaf.starts_with("crate_space_")
                    || leaf.starts_with("crate_small")) =>
        {
            ("bloc", r"halo1\cinematics\props\b30_falling_box")
        }
        ("bloc", leaf)
            if folder.starts_with(r"objects\props\unsc\")
                && leaf.starts_with("unsc_gen_prop_crate_") =>
        {
            ("bloc", r"halo1\cinematics\props\b30_falling_box")
        }
        ("bloc", leaf)
            if e10 && (leaf.starts_with("e10_gravity_lift_") || leaf == "glr_gravlift_up") =>
        {
            (
                "mach",
                r"halo1\levels\b40\devices\b40_towerlift\b40_towerlift",
            )
        }
        (
            "mach",
            "cov_corridor_door_a" | "cov_san_corridor_door_a" | "cov_door_a" | "cov_johnson_window",
        ) => ("mach", r"halo1\levels\a50\devices\small door\small door"),
        ("mach", "cov_prison_door") => {
            ("mach", r"halo1\levels\a50\devices\prison door\prison door")
        }
        ("scen", "cov_portable_shield") if covenant_prop => {
            ("scen", r"halo1\scenery\teleporter_shield\teleporter")
        }
        ("weap", "smg") if folder == r"objects\weapons\rifle\assault_rifle" => {
            ("weap", r"halo1\weapons\assault rifle\assault rifle")
        }
        _ => return None,
    };
    let key = TagKey::new(group.parse().ok()?, target);
    available.contains(&key).then_some(key)
}

fn lose(losses: &mut BTreeMap<String, usize>, reason: &str) {
    *losses.entry(reason.to_owned()).or_default() += 1;
}

fn vector(row: &mut Block, offset: usize, value: [f32; 3]) {
    for (i, x) in value.into_iter().enumerate() {
        row.put_f32(offset + i * 4, x);
    }
}

fn block(root: &mut Block, at: u32, stride: usize, rows: Vec<Block>) {
    if !rows.is_empty() {
        let count = rows.len() as u32;
        let mut data = Block::zeroed(rows.len() * stride);
        for (i, row) in rows.into_iter().enumerate() {
            let offset = i * stride;
            data.bytes[offset..offset + stride].copy_from_slice(&row.bytes);
            data.fixups.extend(row.fixups.into_iter().map(|mut fixup| {
                fixup.offset += offset as u32;
                fixup
            }));
        }
        root.block(at, count, data);
    }
}
