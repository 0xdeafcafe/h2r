use std::collections::{BTreeMap, BTreeSet};

use asset_flow::{Asset, Drive, Start};
use map::build::{Block, TagSet};
use map::{FourCC, TagId};

use crate::{Refusal, rig, words::*};

const VEHI: FourCC = FourCC(*b"vehi");

/// Donor settings and the addresses that its reference slots use in this level.
pub struct Donor {
    pub(crate) name: String,
    pub(crate) mode_name: String,
    pub(crate) model_name: String,
    pub(crate) animation_name: String,
    pub(crate) physics_name: String,
    pub(crate) vehicle: Block,
    pub(crate) model: Block,
    pub(crate) mode: Block,
    pub(crate) graph: Block,
    pub(crate) strings: Vec<String>,
    pub(crate) markers: Vec<rig::ReadMarker>,
    pub(crate) mass: f32,
    pub(crate) animation: TagId,
    /// Playable rider modes and the graphs which contain playable actions.
    pub(crate) rider_modes: BTreeMap<String, BTreeSet<String>>,
}

pub(crate) fn find(set: &TagSet, group: FourCC, path: &str) -> Option<TagId> {
    set.slots.iter().find_map(|s| {
        let t = s.tag.as_ref()?;
        (t.group == group && s.name.as_ref()?.eq_ignore_ascii_case(path)).then_some(t.id)
    })
}

pub(crate) fn drive_type(drive: Drive) -> u16 {
    match drive {
        Drive::Tracks => 0,
        Drive::Wheels => 1,
        Drive::Hover => 4,
        Drive::Fly => 5,
        Drive::Still => 6,
    }
}

fn candidates(drive: Drive) -> &'static [&'static str] {
    match drive {
        Drive::Wheels => &["warthog"],
        Drive::Tracks => &["scorpion"],
        Drive::Hover => &["ghost", "spectre"],
        Drive::Fly => &["banshee"],
        Drive::Still => &[],
    }
}

fn graph_id(model: &Block) -> Option<TagId> {
    model.tag_at(0x10).or_else(|| datum(model, 0x14))
}

impl Donor {
    /// Vehicle paths in preference order. The level is searched before the
    /// local disc tag tree, and the same addresses are used for both.
    pub fn candidates(asset: &Asset) -> Result<Vec<String>, Refusal> {
        match &asset.start {
            Start::From(tag) => {
                let Some(("vehi", path)) = tag.strip_prefix("tag:").unwrap_or(tag).split_once(':')
                else {
                    return Err(Self::refuse(format!("{tag} is not a vehi tag address")));
                };
                Ok(vec![path.replace('/', "\\")])
            }
            Start::Scratch => Ok(candidates(asset.physics.drive)
                .iter()
                .map(|name| format!(r"objects\vehicles\{name}\{name}"))
                .collect()),
        }
    }

    fn refuse(why: String) -> Refusal {
        Refusal::new(
            "start",
            why,
            "Choose a vehicle of this drive type from the level, or take it and its dependencies from a disc level",
        )
    }

    /// Resolve a source already available in the level. The caller supplies
    /// owned block trees, with tag references still pointing into the set.
    pub fn read(
        asset: &Asset,
        set: &TagSet,
        mut read: impl FnMut(TagId) -> Result<Block, String>,
    ) -> Result<Self, Refusal> {
        let refuse = Self::refuse;
        let id = Self::candidates(asset)?
            .iter()
            .find_map(|path| find(set, VEHI, path))
            .ok_or_else(|| {
                refuse(match &asset.start {
                    Start::From(tag) => format!("{tag} is absent from the level"),
                    Start::Scratch => format!(
                        "the level has no default donor for {:?}",
                        asset.physics.drive
                    ),
                })
            })?;
        let mut block = |id: TagId, slot: &str| {
            read(id).map_err(|why| {
                Refusal::new(
                    slot,
                    why,
                    "Take the donor with its dependencies or choose a donor already in the level",
                )
            })
        };
        let strings: Vec<_> = set
            .strings
            .iter()
            .map(|s| s.clone().unwrap_or_default())
            .collect();
        let name = address(set, id).ok_or_else(|| refuse("the donor tag has no path".into()))?;
        let vehicle = block(id, "donor vehicle")?;
        if vehicle.bytes.len() < 0x300 || u16_at(&vehicle, 0x1f0) != drive_type(asset.physics.drive)
        {
            return Err(refuse(format!(
                "{name} does not have the requested Halo 2 drive type"
            )));
        }
        let link = |id: Option<TagId>, group, label: &str| {
            let id = id.filter(|id| set.tag(*id).is_some_and(|t| t.group == FourCC(group)));
            id.and_then(|id| address(set, id).map(|name| (id, name)))
                .ok_or_else(|| refuse(format!("the donor has no readable {label} tag")))
        };
        let (model_id, model_name) = link(vehicle.tag_at(0x34), *b"hlmt", "model")?;
        let model = block(model_id, "donor model")?;
        let (mode_id, mode_name) = link(model.tag_at(0), *b"mode", "render model")?;
        let mode = block(mode_id, "donor render model")?;
        let (animation, animation_name) = link(graph_id(&model), *b"jmad", "animation graph")?;
        let graph = block(animation, "donor animation graph")?;
        let (physics_id, physics_name) = link(model.tag_at(0x20), *b"phmo", "physics model")?;
        let physics = block(physics_id, "donor physics model")?;
        let mass = rows(&physics, 0x38, 0x90)?
            .iter()
            .map(|b| float(b, 0x3c))
            .sum::<f32>();
        if asset.physics.weight.is_none() && !(mass.is_finite() && mass > 0.0) {
            return Err(Refusal::new(
                "physics.weight",
                "the donor has no positive rigid body mass",
                "Enter a mass in kilograms",
            ));
        }
        let markers = rig::markers(&mode, &strings)?;
        let mut rider_modes = BTreeMap::new();
        if asset.physics.seats().next().is_some() && set.tag(set.globals).is_some() {
            let globals = block(set.globals, "rider animation graphs")?;
            let units: BTreeSet<_> = rows(&globals, 0x138, 0xbc)?
                .iter()
                .filter_map(|row| row.tag_at(0xb0))
                .collect();
            for unit in units {
                let unit = block(unit, "rider unit")?;
                if let Some(id) = unit.tag_at(0x34) {
                    let unit_model = block(id, "rider model")?;
                    if let Some(graph) = graph_id(&unit_model) {
                        read_graph_modes(set, graph, &strings, &mut block, &mut rider_modes)?;
                    }
                }
            }
        }
        Ok(Self {
            name,
            mode_name,
            model_name,
            animation_name,
            physics_name,
            vehicle,
            model,
            mode,
            graph,
            strings,
            markers,
            mass,
            animation,
            rider_modes,
        })
    }

    pub(crate) fn marker(&self, name: &str) -> Option<&rig::ReadMarker> {
        self.markers.iter().find(|m| m.name == name)
    }

    pub(crate) fn required_markers(&self) -> Result<BTreeSet<String>, Refusal> {
        let mut markers = BTreeSet::new();
        let mut add = |b: &Block, at: u32| {
            let s = sid(b, at, &self.strings);
            if !s.is_empty() {
                markers.insert(s);
            }
        };
        // The object and the unit's own cameras, effects and mounted parts.
        add(&self.vehicle, 0xd4);
        add(&self.vehicle, 0xd8);
        for b in rows(&self.vehicle, 0x94, 0x18)? {
            if b.tag_at(0).is_some() {
                add(&b, 8);
            }
        }
        for b in rows(&self.graph, 0x3c, 0x28)? {
            add(&b, 8);
        }
        for b in rows(&self.model, 0x68, 0x1c)? {
            add(&b, 0);
        }
        if let Some(variant) = crate::damage::donor_variant(self)? {
            for b in rows(&variant, 0x1c, 0x10)? {
                add(&b, 0);
            }
            for region in rows(&variant, 0x14, 0x14)? {
                for permutation in rows(&region, 8, 0x20)? {
                    for state in rows(&permutation, 0xc, 0x18)? {
                        if state.tag_at(8).is_some() {
                            add(&state, 0x10);
                        }
                    }
                }
            }
        }
        for damage in rows(&self.model, 0x60, 0xf8)? {
            for section in rows(&damage, 0xc, 0x38)? {
                for response in rows(&section, 0xc, 0x50)? {
                    for at in [0x24, 0x28, 0x38, 0x48] {
                        add(&response, at);
                    }
                }
            }
        }
        Ok(markers)
    }
}

fn read_graph_modes(
    set: &TagSet,
    graph: TagId,
    strings: &[String],
    read: &mut impl FnMut(TagId, &str) -> Result<Block, Refusal>,
    out: &mut BTreeMap<String, BTreeSet<String>>,
) -> Result<(), Refusal> {
    let mut seen = BTreeSet::new();
    let mut pending = vec![graph];
    while let Some(id) = pending.pop() {
        if !seen.insert(id.0) {
            continue;
        }
        let graph = read(id, "rider animation graph")?;
        let name = address(set, id).ok_or_else(|| {
            Refusal::new(
                "seat animations",
                "a rider graph has no tag path",
                "Take the rider's animation graph into the level",
            )
        })?;
        let clips = rows(&graph, 0x2c, 0x6c)?.len();
        let inheritance = rows(&graph, 0x4c, 0x20)?;
        pending.extend(inheritance.iter().filter_map(|b| b.tag_at(0)));
        pending.extend(graph.tag_at(0));
        for mode in rows(&graph, 0x34, 0x14)? {
            let label = sid(&mode, 0, strings);
            let mut action = false;
            for class in rows(&mode, 4, 0x14)? {
                for kind in rows(&class, 4, 0x34)? {
                    for row in rows(&kind, 4, 8)? {
                        let library = u16_at(&row, 4) as i16;
                        let clip = u16_at(&row, 6) as i16;
                        if clip >= 0 && library == -1 && (clip as usize) < clips {
                            action = true;
                        } else if clip >= 0
                            && library >= 0
                            && let Some(parent) =
                                inheritance.get(library as usize).and_then(|b| b.tag_at(0))
                        {
                            let parent = read(parent, "inherited rider animation")?;
                            action |= (clip as usize) < rows(&parent, 0x2c, 0x6c)?.len();
                        }
                    }
                }
            }
            if action && !label.is_empty() {
                out.entry(label).or_default().insert(name.clone());
            }
        }
    }
    Ok(())
}
