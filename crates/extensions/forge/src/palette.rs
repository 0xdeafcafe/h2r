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

/// Read a tag's leaf as words, without altering its stored name.
pub fn leaf(path: &str) -> String {
    path.rsplit('\\').next().unwrap_or(path).replace('_', " ")
}

fn qualified(path: &str) -> String {
    let mut parts = path.rsplit('\\');
    let name = parts.next().unwrap_or(path);
    match parts.find(|p| !p.is_empty() && *p != name) {
        Some(folder) => format!("{} ({})", leaf(name), leaf(folder)),
        None => leaf(name),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_labels_only_expand_when_the_same_group_needs_it() {
        assert_eq!(qualified("solo"), "solo");
        assert_eq!(
            qualified(r"objects\light_post\light_post"),
            "light post (objects)"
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
                "stone arch (cave)",
                "stone arch (ruins)",
                "stone arch",
                r"a\x\twin",
                r"b\x\twin"
            ]
        );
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
