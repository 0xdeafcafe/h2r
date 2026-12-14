//! Halo 1's converted objects to the shared facets, one function per kind
//! (docs/dev/cross-game-data.md, "How a converter fills it").
//!
//! [`vehicle_points`] reads a converted vehicle's own drive from its
//! `h1mv` entry (docs/games/h1/physics.md, "Data kept from Halo 1"): the
//! type word, the `phys` mass and each mass point, in Halo 1's order. The
//! level build refits a donor's Halo 2 drive onto them (`vehicle.drive`);
//! the entry itself is never changed. [`register`] puts the reader in
//! `tags::facets` for the composition root.

use h1_contract::physics::entry::{self, MARK, MARK_AT};
use h1_contract::physics::{phys, vehicle};
use map::FourCC;
use tags::facets::{DriveKind, DrivePoint, DriveReader, OwnDrive};
use tags::repo::{LooseTag, TagFormat, TagKey, Tree, Value};

/// `phys` powered mass point flag bit 0: ground friction, the input a
/// wheeled or tread routine drives with (`h1_contract::physics::phys::powered`).
const GROUND_FRICTION: u32 = 1;

/// The `h1mv` entry a converted object names: the datum at
/// [`entry::ID_AT`] when its root carries the mark, else none.
fn entry_key(vehicle: &Tree) -> Option<TagKey> {
    let root = vehicle.nodes.first()?;
    let mark = root.bytes.get(MARK_AT..MARK_AT + 4)?;
    if u32::from_le_bytes(mark.try_into().ok()?) != MARK {
        return None;
    }
    root.fields.iter().find_map(|(at, v)| match v {
        Value::Ref(k) if *at as usize == entry::ID_AT && k.group == FourCC(entry::GROUP) => Some(k.clone()),
        _ => None,
    })
}

/// Part `i` of an `h1mv` tree (the data field at `entry::PARTS[i]` of its
/// root); empty when the field is empty.
fn part(tree: &Tree, i: usize) -> Vec<u8> {
    let Some(root) = tree.nodes.first() else { return Vec::new() };
    root.fields
        .iter()
        .find_map(|(at, v)| match v {
            Value::Data(n) if *at as usize == entry::PARTS[i] => tree.nodes.get(*n as usize),
            _ => None,
        })
        .map(|n| n.bytes.clone())
        .unwrap_or_default()
}

/// The own drive of a converted Halo 1 vehicle: its `h1mv` entry's type
/// word, `phys` mass and mass points. A mass point steers when it rides a
/// powered mass point (the type routine turns a powered point's input,
/// `h1_sim::vehicle::wheeled::inputs`), and is powered when that point's
/// ground friction flag is set. `None` for a vehicle with no mark or no
/// `phys` (Halo 1 runs no physics for it).
pub fn vehicle_points(
    vehicle: &LooseTag,
    read: &mut dyn FnMut(&TagKey) -> tags::repo::Result<Option<LooseTag>>,
) -> Result<Option<OwnDrive>, String> {
    let Some(tree) = vehicle.tree() else { return Ok(None) };
    let Some(key) = entry_key(tree) else { return Ok(None) };
    let tag = read(&key)
        .map_err(|e| format!("{key}: {e}"))?
        .ok_or_else(|| format!("its movement entry {key} is not in the store"))?;
    let h1mv = tag.tree().ok_or_else(|| format!("{key}: an alias, not an entry"))?;
    // Part 0 is `phys`, part 1 the `vehicle` words (`entry::PARTS`).
    let phys_bytes = part(h1mv, 0);
    if phys_bytes.is_empty() {
        return Ok(None);
    }
    let words = vehicle::Vehicle::read(&part(h1mv, 1)).map_err(|e| format!("{key}: {e}"))?;
    let p = phys::Phys::read(&phys_bytes).map_err(|e| format!("{key}: {e}"))?;
    let kind = DriveKind::from_word(words.kind.word())
        .ok_or_else(|| format!("{key}: type word {} has no drive kind", words.kind.word()))?;
    let points = p
        .points
        .iter()
        .map(|m| {
            let rides = usize::try_from(m.powered).ok().and_then(|i| p.powered.get(i));
            DrivePoint {
                name: m.name.clone(),
                position: m.position,
                forward: m.forward,
                up: m.up,
                radius: m.radius,
                powered: rides.is_some_and(|r| r.flags & GROUND_FRICTION != 0),
                steers: rides.is_some(),
            }
        })
        .collect();
    Ok(Some(OwnDrive { kind, mass: p.mass, points }))
}

/// [`vehicle_points`] as a `tags::facets` reader: it claims the tags of
/// Halo 1's format.
pub struct Halo1Drive;

impl DriveReader for Halo1Drive {
    fn claims(&self, format: TagFormat) -> bool {
        format == TagFormat::Halo1
    }

    fn read(
        &self,
        vehicle: &LooseTag,
        read: &mut dyn FnMut(&TagKey) -> tags::repo::Result<Option<LooseTag>>,
    ) -> Result<Option<OwnDrive>, String> {
        vehicle_points(vehicle, read)
    }
}

/// Registers [`Halo1Drive`] with `tags::facets` (the composition root
/// calls it at start, before a level is built).
pub fn register() {
    tags::facets::register_drive(&Halo1Drive);
}

#[cfg(test)]
#[path = "facets_tests.rs"]
mod tests;
