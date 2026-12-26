//! The object groups and display labels shared by the monitor and Studio.
//! The monitor has the loaded map's palette, Studio the whole tag tree.
//! A label never replaces a tag key or a palette index.

use std::collections::BTreeMap;

use crate::{BlockKind, PieceDef, kit, piece};

/// A group of the object menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Weapons,
    Vehicles,
    Equipment,
    Scenery,
    Crates,
    Machines,
    Teleporters,
    Spawns,
    Goals,
    /// Block-out pieces: Block, Wall, Floor plate and the rest
    /// (docs/extensions/forge/forge-blockout.md, "In the monitor").
    Structure,
    /// The five rocks, eight seeds each.
    Natural,
    Volumes,
}

/// A group's row: its name and what one of it is called in a line.
pub struct GroupDef {
    pub group: Group,
    pub key: &'static str,
    pub name: &'static str,
    pub one: &'static str,
}

/// The object menu's groups, in order (docs/extensions/forge/forge-editing.md "The
/// object menu"). A group with nothing on this map is absent.
pub const GROUPS: &[GroupDef] = &[
    GroupDef {
        group: Group::Weapons,
        key: "weapons",
        name: "Weapons",
        one: "Weapon",
    },
    GroupDef {
        group: Group::Vehicles,
        key: "vehicles",
        name: "Vehicles",
        one: "Vehicle",
    },
    GroupDef {
        group: Group::Equipment,
        key: "equipment",
        name: "Equipment",
        one: "Equipment",
    },
    GroupDef {
        group: Group::Scenery,
        key: "scenery",
        name: "Scenery",
        one: "Scenery",
    },
    GroupDef {
        group: Group::Crates,
        key: "crates",
        name: "Crates",
        one: "Crate",
    },
    GroupDef {
        group: Group::Machines,
        key: "machines",
        name: "Machines",
        one: "Machine",
    },
    GroupDef {
        group: Group::Teleporters,
        key: "teleporters",
        name: "Teleporters",
        one: "Teleporter",
    },
    GroupDef {
        group: Group::Spawns,
        key: "spawns",
        name: "Spawns",
        one: "Spawn",
    },
    GroupDef {
        group: Group::Goals,
        key: "goals",
        name: "Goals",
        one: "Goal",
    },
    GroupDef {
        group: Group::Structure,
        key: "structure",
        name: "Structure",
        one: "Structure",
    },
    GroupDef {
        group: Group::Natural,
        key: "natural",
        name: "Natural",
        one: "Natural",
    },
    GroupDef {
        group: Group::Volumes,
        key: "volumes",
        name: "Volumes",
        one: "Barrier",
    },
];

impl Group {
    /// The group a palette block's objects are in: every block has one, so
    /// nothing a map offers is left out.
    pub const fn of_block(b: BlockKind) -> Group {
        match b {
            BlockKind::Weapons => Group::Weapons,
            BlockKind::Vehicles => Group::Vehicles,
            BlockKind::Equipment | BlockKind::NetgameEquipment | BlockKind::StartingEquipment => {
                Group::Equipment
            }
            BlockKind::Scenery | BlockKind::SoundScenery => Group::Scenery,
            BlockKind::Crates => Group::Crates,
            BlockKind::Machines => Group::Machines,
            // Forge places none of these five: `ThingKind::of` has no kind
            // for them, and the loaded map's palette leaves them out.
            BlockKind::Controls | BlockKind::DeviceGroups => Group::Machines,
            BlockKind::LightFixtures | BlockKind::Decals | BlockKind::Creatures => Group::Scenery,
            BlockKind::StartingLocations => Group::Spawns,
            BlockKind::NetgameFlags => Group::Goals,
        }
    }

    pub fn def(self) -> &'static GroupDef {
        GROUPS
            .iter()
            .find(|d| d.group == self)
            .expect("every group is in GROUPS")
    }

    /// The monitor groups a collection with the kind of object it spawns.
    pub fn collection(group: &str, path: &str) -> Self {
        match kit::collection_group(group, path) {
            kit::ItemGroup::Weapons => Self::Weapons,
            kit::ItemGroup::Vehicles => Self::Vehicles,
            kit::ItemGroup::Equipment => Self::Equipment,
        }
    }
}

/// A size as a line says it: "128 by 16 by 128 units".
pub fn size_line(def: &PieceDef) -> String {
    let [x, y, z] = def.size;
    format!("{x} by {y} by {z} units")
}

/// A piece's name in the readout, Properties and the placed objects
/// browser: "Block 64 by 64 by 64", "Boulder 3".
pub fn piece_name(def: &PieceDef) -> String {
    let title = if def.is_barrier() {
        "Barrier"
    } else {
        piece::title(def.shape)
    };
    if def.shape.is_natural() && !def.is_barrier() {
        format!("{title} {}", u32::from(def.param) + 1)
    } else {
        format!("{title} {}", size_line(def).trim_end_matches(" units"))
    }
}

/// Case the first word only, keeping the spelling of custom names. A few
/// common identifiers arrive from the map entirely in lower case.
fn words(stem: &str, sentence: bool) -> String {
    let mut out = String::with_capacity(stem.len());
    for word in stem
        .split(|c: char| c == '_' || c.is_whitespace())
        .filter(|w| !w.is_empty())
    {
        let word = match word {
            "1way" => "1-way",
            "2way" => "2-way",
            "ai" => "AI",
            "ctf" => "CTF",
            "emp" => "EMP",
            "hud" => "HUD",
            "odst" => "ODST",
            "smg" => "SMG",
            "unsc" => "UNSC",
            "warthog" => "Warthog",
            "banshee" => "Banshee",
            "covenant" => "Covenant",
            "forerunner" => "Forerunner",
            other => other,
        };
        if !out.is_empty() {
            out.push(' ');
        } else if sentence && !word.chars().any(char::is_uppercase) {
            let mut chars = word.chars();
            if let Some(first) = chars.next() {
                out.extend(first.to_uppercase());
                out.push_str(chars.as_str());
                continue;
            }
        }
        out.push_str(word);
    }
    out
}

/// Display name only. The original path remains the asset and search key.
pub fn leaf(path: &str) -> String {
    let stem = path.rsplit(['\\', '/']).next().unwrap_or(path);
    if path.starts_with(r"forge\blockout\")
        && let Ok(parsed) = forge_shapes::ParsedName::parse(stem)
    {
        let mut def = PieceDef::dev(parsed.shape, parsed.size, parsed.param);
        if parsed.shape == crate::Shape::Block {
            let mut barrier = PieceDef::barrier();
            barrier.size = parsed.size;
            if parsed.matches(&barrier) {
                def = barrier;
            }
        }
        return piece_name(&def);
    }
    let name = words(stem, true);
    // Group the family together, with material and size in the same
    // order as the source. The narrow variant has no material.
    if let Some(variant) = name.strip_prefix("Boulder ") {
        return match variant.rsplit_once(' ') {
            Some((material, size @ ("small" | "medium" | "large" | "giant"))) => {
                format!("Boulder ({material}, {size})")
            }
            _ => format!("Boulder ({variant})"),
        };
    }
    name
}

/// The same visible suffix the palette gives to collection rows.
pub fn tag_label(tag: &crate::TagKey) -> String {
    let name = leaf(&tag.path);
    match tag.group.as_str() {
        "itmc" | "vehc" => format!("{name} spawner"),
        _ => name,
    }
}

fn qualified(path: &str) -> String {
    let mut parts = path.rsplit(['\\', '/']);
    let name = parts.next().unwrap_or(path);
    match parts.find(|p| !p.is_empty() && *p != name) {
        Some(folder) => format!("{} ({})", leaf(path), words(folder, false)),
        None => leaf(path),
    }
}

/// Keep the input order, resolving collisions within a group first by the
/// nearest distinct folder and then by the full path.
pub fn labels<'a>(items: impl IntoIterator<Item = (Group, &'a str)>) -> Vec<(Group, String)> {
    let rows: Vec<_> = items.into_iter().collect();
    let mut labels: Vec<_> = rows
        .iter()
        .map(|&(group, path)| (group, leaf(path)))
        .collect();
    for expand in [qualified as fn(&str) -> String, str::to_owned] {
        let mut counts = BTreeMap::new();
        for key in &labels {
            *counts.entry(key).or_insert(0usize) += 1;
        }
        let duplicate: Vec<_> = labels.iter().map(|key| counts[key] > 1).collect();
        for ((label, &(_, path)), duplicate) in labels.iter_mut().zip(&rows).zip(duplicate) {
            if duplicate {
                label.1 = expand(path);
            }
        }
    }
    labels
}

/// The labels of tags that are all one kind, in order.
pub fn names(paths: &[String]) -> Vec<String> {
    labels(paths.iter().map(|p| (Group::Scenery, p.as_str())))
        .into_iter()
        .map(|(_, name)| name)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_labels_keep_their_indices_and_read_like_the_monitor() {
        let stems = [
            r"map\2way_teleporter",
            r"map\boulder_granite_giant",
            r"map\boulder_granite_small",
            r"map\boulder_narrow",
            r"map\flag_base",
            r"map\railing_pipe_1",
        ];
        let names = labels(stems.map(|path| (Group::Scenery, path)));
        assert_eq!(
            names.into_iter().map(|(_, name)| name).collect::<Vec<_>>(),
            [
                "2-way teleporter",
                "Boulder (granite, giant)",
                "Boulder (granite, small)",
                "Boulder (narrow)",
                "Flag base",
                "Railing pipe 1"
            ]
        );
    }

    #[test]
    fn keep_author_capitalization_and_read_acronyms_in_context() {
        assert_eq!(leaf("covenant__ctf__base"), "Covenant CTF base");
        assert_eq!(leaf("objects/team_UNSC_MkVII"), "Team UNSC MkVII");
        assert_eq!(leaf("iBeam_A"), "iBeam A");
        assert_eq!(leaf("éclair_wall"), "Éclair wall");
        assert_eq!(
            tag_label(&crate::TagKey {
                group: "itmc".into(),
                path: r"collections\smg".into(),
            }),
            "SMG spawner"
        );
    }

    #[test]
    fn generated_piece_tags_show_size_or_seed_instead_of_a_digest() {
        for def in [
            PieceDef::barrier(),
            piece::start(crate::Shape::Block, 0),
            piece::start(crate::Shape::Boulder, 2),
        ] {
            assert_eq!(leaf(&def.tag_path()), piece_name(&def));
        }
    }

    #[test]
    fn tag_labels_only_expand_when_the_same_group_needs_it() {
        assert_eq!(qualified("solo"), "Solo");
        assert_eq!(
            qualified(r"objects\light_post\light_post"),
            "Light post (objects)"
        );
        let labels = labels([
            (Group::Scenery, r"cave\stone_arch\stone_arch"),
            (Group::Scenery, r"ruins\stone_arch"),
            (Group::Crates, r"crate\stone_arch"),
            (Group::Scenery, r"a\x\twin"),
            (Group::Scenery, r"b\x\twin"),
        ]);
        assert_eq!(
            labels.into_iter().map(|(_, name)| name).collect::<Vec<_>>(),
            [
                "Stone arch (cave)",
                "Stone arch (ruins)",
                "Stone arch",
                r"a\x\twin",
                r"b\x\twin"
            ]
        );
    }

    #[test]
    fn two_things_of_one_name_are_told_apart() {
        let paths = [r"a\large\pillar".to_string(), r"a\small\pillar".to_string()];
        assert_eq!(names(&paths), ["Pillar (large)", "Pillar (small)"]);
    }

    #[test]
    fn a_collection_follows_the_kind_it_spawns() {
        assert_eq!(Group::collection("vehc", "jeeps"), Group::Vehicles);
        assert_eq!(
            Group::collection("itmc", r"powerups\shield"),
            Group::Equipment
        );
        assert_eq!(Group::collection("itmc", "rifles"), Group::Weapons);
    }
}
