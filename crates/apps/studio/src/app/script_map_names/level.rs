//! Names from the current level, with placement, cinematic and tag edits applied.

use forge_doc::{FlagRow, VolumeRow, flag_label};
use hs::cinematic::level::{CAMERA_POINTS, CameraPoint, FLAGS, Flag, TITLES, Title};
use map::TagId;
use rules::ir::LabelKind;
use rules::labels::{Class, of_name};
use scenario_edit::{BlockKind, NameKind, Scenario, encounters, layout, volumes::VolumeKind};
use script_names::{Builder, Name, Target};
use tags::bytes::{f32_at, i16_at, u16_at, u32_at};

use crate::app::tag_doc::{TagDoc, TagEntry};

const POINT_DATA: u32 = 0x1d8;
const POINT_SETS: u32 = 0x0;
const POINTS: u32 = 0x20;
const STARTING_PROFILES: u32 = 0xf8;
const MISSION_SCENES: u32 = 0x170;
const MISSION_DIALOGUE: u32 = 0x3b0;
const OBJECTIVES: u32 = 0x3b8;
const HUD_MESSAGES: u32 = 0x208;
const STRUCTURE_BSPS: u32 = 0x210;
const SKIES: u32 = 0x8;

const RULES_LABELS: &[(LabelKind, &str)] = &[
    (LabelKind::Object, "rules:label:object"),
    (LabelKind::Zone, "rules:label:zone"),
    (LabelKind::Spawn, "rules:label:spawn"),
    (LabelKind::Path, "rules:label:path"),
];

pub(super) fn add_level(builder: &mut Builder, level: &Scenario, tags: &TagDoc) {
    // Flags and placements with the same label as a trigger volume are
    // resolved first by the game type's label table.
    add_multiplayer(builder, level);
    add_objects(builder, level);
    add_volumes(builder, level);
    add_encounters(builder, level, tags);
    add_recordings(builder, level, tags);
    add_voice_lines(builder, tags);

    if let Some(root) = tags.tag(level.tag) {
        add_cinematics(builder, level, tags, root);
        add_point_sets(builder, tags, root);
        add_named_blocks(builder, tags, root);
        add_dialogue(builder, tags, root);
        add_hud_messages(builder, tags, root);
    }
}

fn placement(
    name: impl Into<String>,
    kind: &str,
    detail: String,
    block: &str,
    indices: &[usize],
    value: Option<u32>,
) -> Name {
    Name {
        name: name.into(),
        kind: kind.to_owned(),
        detail,
        target: Some(Target::Level {
            block: block.to_owned(),
            indices: indices.to_vec(),
        }),
        value,
    }
}

fn at(point: [f32; 3]) -> String {
    if point.iter().all(|v| v.is_finite()) {
        let [x, y, z] = point;
        format!("{x:.1}, {y:.1}, {z:.1}")
    } else {
        "position unavailable".into()
    }
}

fn add_label(builder: &mut Builder, name: &Name, class: Class) {
    let Some(text) = of_name(&name.name) else {
        return;
    };
    let entry = Name {
        name: text,
        value: None,
        ..name.clone()
    };
    builder.add("rules:label", entry.clone());
    for &(kind, key) in RULES_LABELS {
        if class.satisfies(kind) {
            builder.add(key, entry.clone());
        }
    }
}

#[cfg(feature = "native")]
pub(super) fn add_forge_labels(builder: &mut Builder, labels: Vec<forge_doc::ActiveLabel>) {
    for row in labels {
        let (class, kind) = match row.block {
            BlockKind::NetgameFlags => (Class::Flag, "flag"),
            BlockKind::StartingLocations => (Class::Spawn, "spawn"),
            _ => (Class::Object, "label"),
        };
        let index = row.index as usize;
        let detail = match row.label.number {
            Some(number) => format!("Forge {kind} {number} · {}", layout::block(row.block).label),
            None => format!("Forge {kind} · {}", layout::block(row.block).label),
        };
        add_label(
            builder,
            &placement(
                row.label.text,
                kind,
                detail,
                row.block.name(),
                &[index],
                None,
            ),
            class,
        );
    }
}

fn add_objects(builder: &mut Builder, level: &Scenario) {
    const SUBTYPES: &[(&str, &[i16])] = &[
        ("unit_name", &[0, 1]),
        ("vehicle_name", &[1]),
        ("weapon_name", &[2]),
        ("device_name", &[7, 8, 9]),
        ("scenery_name", &[6]),
    ];
    builder.declare("object_name");
    builder.declare("device_group");
    for &(key, _) in SUBTYPES {
        builder.declare(key);
    }
    for row in level.script_names() {
        let i = row.index;
        match row.kind {
            NameKind::Object => {
                let Some((kind, index)) = row
                    .of
                    .filter(|&(kind, index)| level.block(kind).entry(index).is_some())
                else {
                    builder.add(
                        "object_name",
                        placement(
                            row.name,
                            "object_name",
                            "Object name with no placement".into(),
                            "object_names",
                            &[i],
                            None,
                        ),
                    );
                    continue;
                };
                let def = layout::block(kind);
                let tag = level
                    .object_tag(kind, index)
                    .and_then(|r| level.tag_name(r.id));
                let place = def
                    .role(layout::Role::Position)
                    .and_then(|f| level.get(kind, index, f.name).ok())
                    .and_then(scenario_edit::Value::as_vec3);
                let mut detail = def.label.to_owned();
                if let Some(tag) = tag {
                    detail.push_str(&format!(" · {tag}"));
                }
                if let Some(point) = place {
                    detail.push_str(&format!(" · {}", at(point)));
                }
                let object_kind = match kind {
                    BlockKind::Vehicles => "vehicle",
                    BlockKind::Weapons => "weapon",
                    BlockKind::Machines | BlockKind::Controls | BlockKind::LightFixtures => {
                        "device"
                    }
                    BlockKind::Scenery => "scenery",
                    _ => "object",
                };
                let entry = placement(
                    row.name,
                    object_kind,
                    detail,
                    kind.name(),
                    &[index],
                    Some(row.kind.script_value(i)),
                );
                builder.add("object_name", entry.clone());
                builder.add(
                    "object_list",
                    Name {
                        value: None,
                        ..entry.clone()
                    },
                );
                if let Some(engine_type) = def.object_type {
                    for &(key, accepts) in SUBTYPES {
                        if accepts.contains(&engine_type) {
                            builder.add(key, entry.clone());
                        }
                    }
                }
                add_label(builder, &entry, Class::Object);
            }
            NameKind::DeviceGroup => builder.add(
                "device_group",
                placement(
                    row.name,
                    "device_group",
                    "Device group".into(),
                    BlockKind::DeviceGroups.name(),
                    &[i],
                    Some(row.kind.script_value(i)),
                ),
            ),
            _ => {}
        }
    }
}

fn add_volumes(builder: &mut Builder, level: &Scenario) {
    builder.declare("trigger_volume");
    let rows = level.volume_block(VolumeKind::Trigger);
    for (i, volume) in level.volumes.triggers.iter().enumerate() {
        let Some(name) = volume.name.as_deref() else {
            continue;
        };
        let [x, y, z] = volume.frame.size;
        let centre = at(volume.frame.center().unwrap_or(volume.frame.origin));
        let place = match volume.parent {
            None => centre,
            Some(parent) => match level.names.name(usize::from(parent)) {
                Some(name) => format!("{centre} relative to {name}"),
                None => format!("{centre} relative to object name {parent}"),
            },
        };
        let detail = format!("{x:.1} × {y:.1} × {z:.1} · {place}");
        let entry = placement(
            name,
            "trigger_volume",
            detail,
            "trigger_volumes",
            &[i],
            Some(i as u32),
        );
        builder.add("trigger_volume", entry.clone());
        if rows
            .entry(i)
            .is_some_and(|row| VolumeRow::of_entry(row, Some(name), i as u32).is_ok())
        {
            add_label(builder, &entry, Class::Volume);
        }
    }
}

fn add_multiplayer(builder: &mut Builder, level: &Scenario) {
    // A package can also give placements labels through its Forge document.
    // The part read here therefore does not mark the label groups complete.
    let flags = level.block(BlockKind::NetgameFlags);
    for i in 0..flags.len() {
        let Some(row) = flags.entry(i) else { continue };
        let flag = FlagRow::of(
            u16_at(row, 0x10),
            u16_at(row, 0x12),
            i16_at(row, 0x14),
            u16_at(row, 0x16),
        );
        let position = at(position(row, 0));
        let name = level
            .flag_label(i)
            .map(|label| {
                (
                    label.kind.text().to_owned(),
                    label.kind.has_phase().then_some(i32::from(label.phase)),
                )
            })
            .or_else(|| flag_label(flag).map(|label| (label.text, label.number)));
        let Some((name, number)) = name else {
            builder.add(
                "rules:flag",
                placement(
                    format!("netgame_flags[{i}]"),
                    "flag",
                    format!("Flag · {position}"),
                    BlockKind::NetgameFlags.name(),
                    &[i],
                    None,
                ),
            );
            continue;
        };
        let detail = match number {
            Some(number) => format!("Flag {number} · {position}"),
            None => format!("Flag · {position}"),
        };
        let entry = placement(
            name,
            "flag",
            detail,
            BlockKind::NetgameFlags.name(),
            &[i],
            None,
        );
        add_label(builder, &entry, Class::Flag);
        if matches!(
            entry.name.as_str(),
            "ctf_flag_return" | "assault_bomb_return" | "siege_goal"
        ) {
            builder.add("rules:goal", entry.clone());
        }
        builder.add("rules:flag", entry);
    }

    let starts = level.block(BlockKind::StartingLocations);
    for i in 0..starts.len() {
        let Some(row) = starts.entry(i) else { continue };
        let team = i16_at(row, 0x10);
        let point = at(position(row, 0));
        let detail = if (0..8).contains(&team) {
            format!("Starting location · team {team} · {point}")
        } else {
            format!("Starting location · {point}")
        };
        builder.add(
            "rules:spawn",
            placement(
                format!("starting_locations[{i}]"),
                "spawn",
                detail,
                BlockKind::StartingLocations.name(),
                &[i],
                None,
            ),
        );
    }
    for zone in &level.spawn_zones().zones {
        use forge_doc::game_markers::SpawnUse;
        let Some(name) = zone.name.as_deref() else {
            continue;
        };
        let (block, description) = match zone.spawn {
            SpawnUse::Respawn => ("respawn_zones", "Respawn zone"),
            SpawnUse::Start => ("initial_spawn_zones", "Initial spawn zone"),
        };
        builder.add(
            "rules:spawn",
            placement(
                name,
                "spawn_zone",
                format!(
                    "{description} · radius {:.1} · {}",
                    zone.outer,
                    at(zone.position)
                ),
                block,
                &[zone.row],
                None,
            ),
        );
    }
}

fn add_encounters(builder: &mut Builder, level: &Scenario, tags: &TagDoc) {
    let state = level.encounters();
    if state.error.is_none() {
        builder.declare("ai");
        builder.declare("ai_orders");
        builder.declare("rules:squad");
        builder.declare("rules:order");
        builder.declare("ai_zone");
        builder.declare("ai_area");
    }
    let now = &state.now;
    let mut group_counts = vec![0; now.groups.len()];
    for squad in &now.squads {
        if let Some(count) = group_counts.get_mut(squad.group() as usize) {
            *count += 1;
        }
    }
    for (i, (group, count)) in now.groups.iter().zip(group_counts).enumerate() {
        let noun = if count == 1 { "squad" } else { "squads" };
        add_ai(
            builder,
            placement(
                encounters::name32(group, 0),
                "squad_group",
                format!("{count} {noun}"),
                "squad_groups",
                &[i],
                Some(NameKind::SquadGroup.script_value(i)),
            ),
        );
    }
    let character_name = |index: i16| {
        let character = now.characters.get(usize::try_from(index).ok()?)?;
        level.tag_name(character.id)
    };
    for (i, squad) in now.squads.iter().enumerate() {
        let name = squad.name();
        let count = squad.starts.len();
        let normal = i16_at(&squad.raw, 0x2c);
        let legendary = i16_at(&squad.raw, 0x2e);
        let character = character_name(squad.character());
        let mut detail = format!("{count} starts · {normal} normal, {legendary} legendary");
        if let Some(character) = character {
            detail.push_str(&format!(" · {character}"));
        } else if let Some(character) = squad
            .starts
            .iter()
            .find_map(|r| character_name(encounters::start_character(r)))
        {
            detail.push_str(&format!(" · includes {character}"));
        }
        let entry = placement(
            &name,
            "squad",
            detail,
            "squads",
            &[i],
            Some(NameKind::Squad.script_value(i)),
        );
        add_ai(builder, entry.clone());
        builder.add("rules:squad", entry);
        if name.is_empty() || i >= 0x4000 {
            continue;
        }
        for (j, raw) in squad.starts.iter().enumerate() {
            let id = encounters::start_name_id(raw);
            if id == 0 {
                continue;
            }
            let Some(start) = state.start_name(raw).or_else(|| tags.string(id)) else {
                continue;
            };
            if start.is_empty() || j > u16::MAX as usize {
                continue;
            }
            let point = at(encounters::start_position(raw));
            let kind = character_name(encounters::start_character(raw)).or(character);
            let detail = kind.map_or_else(
                || format!("{name} · {point}"),
                |kind| format!("{name} · {kind} · {point}"),
            );
            add_ai(
                builder,
                placement(
                    format!("{name}/{start}"),
                    "squad_start",
                    detail,
                    "squads.starting_locations",
                    &[i, j],
                    Some(0xc000_0000 | (i as u32) << 16 | j as u32),
                ),
            );
        }
    }
    for (i, zone) in now.zones.iter().enumerate() {
        let name = zone.name();
        builder.add(
            "ai_zone",
            placement(
                &name,
                "ai_zone",
                format!(
                    "{} areas · {} firing positions",
                    zone.areas.len(),
                    zone.positions.len()
                ),
                "zones",
                &[i],
                None,
            ),
        );
        for j in 0..zone.areas.len() {
            let Some(area) = zone.area_name(j).filter(|area| !area.is_empty()) else {
                continue;
            };
            let count = zone.area_positions(j).len();
            builder.add(
                "ai_area",
                placement(
                    format!("{name}/{area}"),
                    "ai_area",
                    format!("{count} firing positions in {name}"),
                    "zones.areas",
                    &[i, j],
                    None,
                ),
            );
        }
        for (j, raw) in zone.positions.iter().enumerate() {
            let place = at(encounters::position_at(raw));
            builder.add(
                "ai_firing_position",
                placement(
                    format!("{name}/firing_positions[{j}]"),
                    "ai_firing_position",
                    format!("Firing position · {place}"),
                    "zones.firing_positions",
                    &[i, j],
                    None,
                ),
            );
        }
    }
    for (i, order) in now.orders.iter().enumerate() {
        let entry = placement(
            order.name(),
            "ai_order",
            format!(
                "{} primary · {} secondary areas",
                order.primary.len(),
                order.secondary.len()
            ),
            "orders",
            &[i],
            Some(i as u32),
        );
        builder.add("ai_orders", entry.clone());
        builder.add("rules:order", entry);
    }
}

fn add_ai(builder: &mut Builder, entry: Name) {
    builder.add("ai", entry.clone());
    // The compiler performs the cast from an AI or object-name literal.
    // This group supplies suggestions without manufacturing a list datum.
    builder.add(
        "object_list",
        Name {
            value: None,
            ..entry
        },
    );
}

fn add_recordings(builder: &mut Builder, level: &Scenario, tags: &TagDoc) {
    let (offset, stride) = content::level_doc::recordings::BLOCK;
    if let Some(root) = tags.tag(level.tag)
        && Rows::read(tags, root.id, root.address, offset, stride).is_some()
    {
        builder.declare("cutscene_recording");
    }
    for (i, name) in level.names_for_scripts().recordings.into_iter().enumerate() {
        builder.add(
            "cutscene_recording",
            placement(
                name,
                "cutscene_recording",
                format!("Recording {}", i + 1),
                "recorded_animations",
                &[i],
                Some(content::script_names::place(i)),
            ),
        );
    }
}

fn position(row: &[u8], offset: usize) -> [f32; 3] {
    std::array::from_fn(|i| f32_at(row, offset + i * 4))
}

struct Rows {
    address: u32,
    stride: usize,
    bytes: Vec<u8>,
}

impl Rows {
    fn read(tags: &TagDoc, tag: TagId, parent: u32, offset: u32, stride: u32) -> Option<Rows> {
        let source = tags.tag(tag)?;
        if parent == source.address && offset.checked_add(8)? > source.size {
            return None;
        }
        let (count, address) = tags.pair(tag, parent.checked_add(offset)?)?;
        if count > 0x8000 {
            return None;
        }
        let bytes = if count == 0 {
            Vec::new()
        } else {
            let len = count.checked_mul(stride)?;
            address.checked_add(len)?;
            tags.read(tag, address, len)?
        };
        Some(Rows {
            address,
            bytes,
            stride: stride as usize,
        })
    }

    fn iter(&self) -> impl Iterator<Item = (u32, &[u8])> {
        self.bytes
            .chunks_exact(self.stride)
            .enumerate()
            .map(|(i, row)| (self.address + (i * self.stride) as u32, row))
    }

    fn with_cinematic_edits(mut self, level: &Scenario) -> Self {
        let start = u64::from(self.address);
        let end = start + self.bytes.len() as u64;
        for (address, bytes) in level.cinematic_changes() {
            let patch = u64::from(*address);
            let lo = start.max(patch);
            let hi = end.min(patch + bytes.len() as u64);
            if lo < hi {
                self.bytes[(lo - start) as usize..(hi - start) as usize]
                    .copy_from_slice(&bytes[(lo - patch) as usize..(hi - patch) as usize]);
            }
        }
        self
    }
}

fn add_cinematics(builder: &mut Builder, level: &Scenario, tags: &TagDoc, root: &TagEntry) {
    let rows = |(offset, stride): (usize, usize)| {
        Rows::read(tags, root.id, root.address, offset as u32, stride as u32)
            .map(|rows| rows.with_cinematic_edits(level))
    };
    if let Some(rows) = rows(FLAGS) {
        builder.declare("cutscene_flag");
        for (i, (_, row)) in rows.iter().enumerate() {
            let Some(flag) = Flag::parse(row) else {
                continue;
            };
            builder.add(
                "cutscene_flag",
                placement(
                    flag.name,
                    "cutscene_flag",
                    format!("Cutscene flag · {}", at(flag.position)),
                    "cutscene_flags",
                    &[i],
                    Some(i as u32),
                ),
            );
        }
    }
    if let Some(rows) = rows(CAMERA_POINTS) {
        builder.declare("cutscene_camera_point");
        for (i, (_, row)) in rows.iter().enumerate() {
            let Some(point) = CameraPoint::parse(row) else {
                continue;
            };
            builder.add(
                "cutscene_camera_point",
                placement(
                    point.name,
                    "cutscene_camera_point",
                    format!("Camera point · {}", at(point.position)),
                    "cutscene_camera_points",
                    &[i],
                    Some(i as u32),
                ),
            );
        }
    }
    if let Some(rows) = rows(TITLES) {
        builder.declare("cutscene_title");
        for (i, (_, row)) in rows.iter().enumerate() {
            let Some(title) = Title::parse(row) else {
                continue;
            };
            let Some(name) = tags.string(title.name_id) else {
                continue;
            };
            let seconds = title.ticks() as f32 / hs::cinematic::TICKS_PER_SECOND as f32;
            builder.add(
                "cutscene_title",
                placement(
                    name,
                    "cutscene_title",
                    format!("Cutscene title · {seconds:.1} s"),
                    "cutscene_titles",
                    &[i],
                    Some(i as u32),
                ),
            );
        }
    }
}

fn add_point_sets(builder: &mut Builder, tags: &TagDoc, root: &TagEntry) {
    let Some(data) = Rows::read(tags, root.id, root.address, POINT_DATA, 0x80) else {
        return;
    };
    let Some((scripting, _)) = data.iter().next() else {
        builder.declare("point reference");
        builder.declare("point_set");
        return;
    };
    let Some(sets) = Rows::read(tags, root.id, scripting, POINT_SETS, 0x30) else {
        return;
    };
    builder.declare("point_set");
    let mut complete = true;
    for (i, (address, set)) in sets.iter().enumerate() {
        let name = content::script_names::text32(set);
        let Some(points) = Rows::read(tags, root.id, address, POINTS, 0x3c) else {
            complete = false;
            builder.add(
                "point_set",
                placement(
                    name,
                    "point_set",
                    "Point set".into(),
                    "scripting_data.point_sets",
                    &[0, i],
                    None,
                ),
            );
            continue;
        };
        builder.add(
            "point_set",
            placement(
                name,
                "point_set",
                format!("{} points", points.bytes.len() / points.stride),
                "scripting_data.point_sets",
                &[0, i],
                None,
            ),
        );
        if name.is_empty() {
            continue;
        }
        for (j, (_, point)) in points.iter().enumerate() {
            let point_name = content::script_names::text32(point);
            if point_name.is_empty() {
                continue;
            }
            let place = at(position(point, 0x20));
            builder.add(
                "point reference",
                placement(
                    format!("{name}/{point_name}"),
                    "point",
                    format!("Point in {name} · {place}"),
                    "scripting_data.point_sets.points",
                    &[0, i, j],
                    Some((i as u32) << 16 | j as u32),
                ),
            );
        }
    }
    if complete {
        builder.declare("point reference");
    }
}

fn tag_id(tags: &TagDoc, tag: TagId, base: u32, offset: u32) -> Option<TagId> {
    if offset.checked_add(8)? > tags.tag(tag)?.size {
        return None;
    }
    let bytes = tags.read(tag, base.checked_add(offset)?.checked_add(4)?, 4)?;
    let id = TagId(u32_at(&bytes, 0));
    (id != TagId::NULL).then_some(id)
}

fn add_named_blocks(builder: &mut Builder, tags: &TagDoc, root: &TagEntry) {
    if let Some(rows) = Rows::read(tags, root.id, root.address, STARTING_PROFILES, 0x44) {
        builder.declare("starting_profile");
        for (i, (_, row)) in rows.iter().enumerate() {
            let weapon = tags.tag(TagId(u32_at(row, 0x2c)));
            let detail = weapon.map_or_else(
                || "Starting profile".to_owned(),
                |tag| format!("Starting profile · {}", short(&tag.name)),
            );
            builder.add(
                "starting_profile",
                placement(
                    content::script_names::text32(row),
                    "starting_profile",
                    detail,
                    "player_starting_profiles",
                    &[i],
                    Some(i as u32),
                ),
            );
        }
    }
    if let Some(rows) = Rows::read(tags, root.id, root.address, MISSION_SCENES, 0x18) {
        builder.declare("mission_scene");
        for (i, (_, row)) in rows.iter().enumerate() {
            let id = u32_at(row, 0);
            let Some(name) = tags.string(id) else {
                continue;
            };
            builder.add(
                "mission_scene",
                placement(
                    name,
                    "mission_scene",
                    "AI mission scene".into(),
                    "mission_scenes",
                    &[i],
                    Some(id),
                ),
            );
        }
    }
    for (offset, stride, tag_offset, key, block, description) in [
        (
            STRUCTURE_BSPS,
            0x44,
            0x10,
            "structure_bsp",
            "structure_bsps",
            "Structure BSP",
        ),
        (SKIES, 0x8, 0, "sky", "skies", "Sky"),
    ] {
        let Some(rows) = Rows::read(tags, root.id, root.address, offset, stride) else {
            continue;
        };
        let mut complete = true;
        for (i, (_, row)) in rows.iter().enumerate() {
            let id = TagId(u32_at(row, tag_offset + 4));
            if id == TagId::NULL {
                continue;
            }
            let Some(tag) = tags.tag(id).filter(|tag| !tag.name.starts_with('#')) else {
                complete = false;
                continue;
            };
            let detail = format!("{description} · {}", tag.name);
            let entry = placement(
                short(&tag.name),
                key,
                detail,
                block,
                &[i],
                (key == "structure_bsp").then_some(i as u32),
            );
            builder.add(key, entry);
        }
        if complete {
            builder.declare(key);
        }
    }
}

fn short(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

pub(super) fn objective_list(level: &Scenario, tags: &TagDoc) -> Option<TagId> {
    let root = tags.tag(level.tag)?;
    let id = tag_id(tags, root.id, root.address, OBJECTIVES)?;
    tags.tag(id)
        .is_some_and(|tag| tag.group.0 == *b"unic")
        .then_some(id)
}

fn add_dialogue(builder: &mut Builder, tags: &TagDoc, root: &TagEntry) {
    let Some(dialogue) = Rows::read(tags, root.id, root.address, MISSION_DIALOGUE, 8) else {
        return;
    };
    let mut complete = true;
    for (_, reference) in dialogue.iter() {
        let id = TagId(u32_at(reference, 4));
        if id == TagId::NULL {
            continue;
        }
        let Some(tag) = tags.tag(id).filter(|tag| tag.group.0 == *b"mdlg") else {
            complete = false;
            continue;
        };
        let Some(lines) = Rows::read(tags, id, tag.address, 0, 0x10) else {
            complete = false;
            continue;
        };
        for (_, line) in lines.iter() {
            let word = u32_at(line, 0);
            let Some(name) = tags.string(word) else {
                continue;
            };
            builder.add(
                "ai_line",
                Name {
                    name: name.to_owned(),
                    kind: "ai_line".into(),
                    detail: format!("AI dialogue · {}", short(&tag.name)),
                    target: Some(Target::Tag {
                        class: "mdlg".into(),
                        path: tag.name.clone(),
                        source: None,
                    }),
                    value: Some(word),
                },
            );
        }
    }
    if complete {
        builder.declare("ai_line");
    }
}

fn add_hud_messages(builder: &mut Builder, tags: &TagDoc, root: &TagEntry) {
    let Some(id) = tag_id(tags, root.id, root.address, HUD_MESSAGES) else {
        return;
    };
    let Some(tag) = tags.tag(id).filter(|tag| tag.group.0 == *b"hmt ") else {
        return;
    };
    let Some(rows) = Rows::read(tags, id, tag.address, 0x10, 0x40) else {
        return;
    };
    builder.declare("hud_message");
    for (i, (_, row)) in rows.iter().enumerate() {
        let name = content::script_names::text32(row);
        builder.add(
            "hud_message",
            Name {
                name: name.to_owned(),
                kind: "hud_message".into(),
                detail: format!("HUD message · {}", short(&tag.name)),
                target: Some(Target::Tag {
                    class: "hmt ".into(),
                    path: tag.name.clone(),
                    source: None,
                }),
                value: Some(i as u32),
            },
        );
    }
}

fn add_voice_lines(builder: &mut Builder, tags: &TagDoc) {
    for tag in tags.tags().iter().filter(|tag| tag.group.0 == *b"udlg") {
        let Some(lines) = Rows::read(tags, tag.id, tag.address, 0xc, 0x10) else {
            continue;
        };
        for (_, line) in lines.iter() {
            let word = u32_at(line, 4);
            let Some(name) = tags.string(word).filter(|_| word != 0) else {
                continue;
            };
            builder.add(
                "rules:voice_line",
                Name {
                    name: name.to_owned(),
                    kind: "ai_line".into(),
                    detail: format!("Voice line · {}", short(&tag.name)),
                    target: Some(Target::Tag {
                        class: "udlg".into(),
                        path: tag.name.clone(),
                        source: None,
                    }),
                    value: Some(word),
                },
            );
        }
    }
}
