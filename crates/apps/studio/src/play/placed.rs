//! What the level places, as rows with a place each: what is told apart from
//! the game's own when an edit goes to it. Both builds read it so.

use std::collections::BTreeMap;

use scenario_edit::geometry::{Vec3, rotation};
use scenario_edit::layout::{self, BLOCKS};
use scenario_edit::scenario::PlacementId;
use scenario_edit::{BlockKind, Role, Scenario};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Key {
    pub block: BlockKind,
    pub id: PlacementId,
}

pub(super) fn key(s: &Scenario, block: BlockKind, index: usize) -> Option<Key> {
    Some(Key {
        block,
        id: s.block(block).placement_id(index)?,
    })
}

/// The document row of a placement, wherever removals moved it.
pub(super) fn key_index(s: &Scenario, key: Key) -> Option<usize> {
    let block = s.block(key.block);
    (0..block.len()).find(|&i| block.placement_id(i) == Some(key.id))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Frame {
    pub pos: Vec3,
    pub forward: Vec3,
    pub up: Vec3,
}

impl Frame {
    pub(super) fn from_entry(block: BlockKind, bytes: &[u8]) -> Option<Self> {
        let vector = |role| -> Option<Vec3> {
            let at = layout::block(block).role(role)?.offset as usize;
            let mut result = [0.; 3];
            for (component, value) in result.iter_mut().enumerate() {
                let start = at + component * 4;
                *value = f32::from_le_bytes(bytes.get(start..start + 4)?.try_into().ok()?);
            }
            result.iter().all(|v| v.is_finite()).then_some(result)
        };
        let pos = vector(Role::Position)?;
        let [forward, _, up] = rotation(vector(Role::Rotation)?);
        Some(Self { pos, forward, up })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Row {
    pub index: usize,
    pub frame: Option<Frame>,
}

pub(super) type Rows = BTreeMap<Key, Row>;

fn placements(s: &Scenario, source: bool) -> Rows {
    let mut rows = Rows::new();
    for def in BLOCKS.iter().filter(|b| b.object_type.is_some()) {
        let block = s.block(def.kind);
        let len = if source {
            block.capacity()
        } else {
            block.len()
        };
        for index in 0..len {
            let (id, bytes) = if source {
                (
                    PlacementId::Source(index),
                    block.source_entries()[index].as_slice(),
                )
            } else {
                let (Some(id), Some(bytes)) = (block.placement_id(index), block.entry(index)) else {
                    continue;
                };
                (id, bytes)
            };
            let row = Row {
                index,
                frame: Frame::from_entry(def.kind, bytes),
            };
            rows.insert(Key { block: def.kind, id }, row);
        }
    }
    rows
}

pub(super) fn document(s: &Scenario) -> Rows {
    placements(s, false)
}

pub(super) fn source(s: &Scenario) -> Rows {
    placements(s, true)
}
/// Whether the game takes a block's added and removed entries live, and
/// whether its records make objects. The game makes no live sound scenery
/// (`placement::BLOCKS` lacks it), and it reads device groups, lights and
/// decals once, as the level loads. Those blocks wait for a reload, a
/// changed field as an added entry does (`sync::diff`).
pub(super) fn live(kind: BlockKind) -> Option<bool> {
    use BlockKind::*;
    match kind {
        Scenery | Vehicles | Equipment | Weapons | Machines | Crates | Controls | Creatures => Some(true),
        StartingLocations | NetgameFlags | NetgameEquipment | StartingEquipment => Some(false),
        SoundScenery => None,
        DeviceGroups | LightFixtures | Decals => None,
    }
}
