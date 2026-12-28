//! Halo 1's side of the level build's `vehicle.drive` fill
//! (docs/dev/cross-game-data.md, "`vehicle.drive`"), both ways:
//!
//! | Registered | Does |
//! |---|---|
//! | [`Halo1Drive`] ([`vehicle_points`]) | reads a converted vehicle's own drive from its `h1mv` entry (docs/games/h1/physics.md, "Data kept from Halo 1"): the type word, the `phys` mass and each mass point, in Halo 1's order. The build refits a donor's Halo 2 drive onto them; the entry is never changed |
//! | [`Halo1Maker`] ([`make_entry`]) | makes an `h1mv` entry for a Halo 2-form vehicle under Halo 1's gameplay: its own ground points and mass, a Halo 1 donor's tuning (`h1_contract::physics::entry::from_halo2_points`), and marks the vehicle as naming it |
//!
//! Both are keyed by the movement word `halo1`. [`register`] puts them in
//! `tags::facets`; `crate::register` calls it beside the movement step, so
//! every build that runs or assembles a Halo 1 level has them.

use h1_contract::physics::entry::{self, Entry, GroundPoint, GroundPoints, GroundSuspension, Kind, MARK, MARK_AT};
use h1_contract::physics::{phys, vehicle};
use map::FourCC;
use tags::facets::{DriveKind, DriveMaker, DrivePoint, DriveReader, OwnDrive, ReadTag};
use tags::repo::{Body, LooseTag, Node, TagFormat, TagKey, Tree, Value};

/// The movement model word both answer for (the sandbox files' `movement`).
pub const MODEL: &str = "halo1";

/// `phys` powered mass point flag bit 0: ground friction, the input a
/// wheeled or tread routine drives with (`h1_contract::physics::phys::powered`).
const GROUND_FRICTION: u32 = 1;

/// `phys` powered mass point flag bit 6: antigravity, the lift a hover or
/// flying routine holds the vehicle up with.
const ANTIGRAVITY: u32 = 1 << 6;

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

/// The `h1mv` tag `vehicle` names, read through `read`; `None` for a
/// vehicle with no mark.
fn entry_tag(vehicle: &LooseTag, read: &mut ReadTag<'_>) -> Result<Option<(TagKey, LooseTag)>, String> {
    let Some(tree) = vehicle.tree() else { return Ok(None) };
    let Some(key) = entry_key(tree) else { return Ok(None) };
    let tag = read(&key)
        .map_err(|e| format!("{key}: {e}"))?
        .ok_or_else(|| format!("its movement entry {key} is not in the store"))?;
    Ok(Some((key, tag)))
}

/// An `h1mv` tree as an [`Entry`]: the kind from its root, each part its
/// data field's bytes.
fn entry_of(key: &TagKey, tag: &LooseTag) -> Result<Entry, String> {
    let tree = tag.tree().ok_or_else(|| format!("{key}: an alias, not an entry"))?;
    let root = tree.nodes.first().ok_or_else(|| format!("{key}: an empty entry"))?;
    let word = root
        .bytes
        .get(entry::KIND..entry::KIND + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .ok_or_else(|| format!("{key}: a short root"))?;
    let kind = match word {
        0 => Kind::Vehicle,
        1 => Kind::Biped,
        w => return Err(format!("{key}: kind {w} is neither a vehicle nor a biped")),
    };
    let p = |i| part(tree, i);
    Ok(Entry {
        kind,
        phys: p(0),
        words: p(1),
        unit: p(2),
        materials: p(3),
        nodes: p(4),
        player: p(5),
        tail: p(6),
    })
}

/// The own drive of a converted Halo 1 vehicle: its `h1mv` entry's type
/// word, `phys` mass and mass points. A mass point steers when it rides a
/// powered mass point (the type routine turns a powered point's input,
/// `crate::vehicle::wheeled::inputs`), and is powered when that point's
/// ground friction flag is set; it lifts when that point's antigravity flag is
/// set. `None` for a vehicle with no mark or no
/// `phys` (Halo 1 runs no physics for it).
pub fn vehicle_points(vehicle: &LooseTag, read: &mut ReadTag<'_>) -> Result<Option<OwnDrive>, String> {
    let Some((key, tag)) = entry_tag(vehicle, read)? else { return Ok(None) };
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
                lifts: rides.is_some_and(|r| r.flags & ANTIGRAVITY != 0),
            }
        })
        .collect();
    Ok(Some(OwnDrive {
        kind,
        mass: p.mass,
        points,
        root_node: String::new(),
        suspension: Vec::new(),
        wheel_circumference: words.wheel_circumference,
        bodies: false,
    }))
}

/// The `h1mv` entry for `vehicle`, a Halo 2-form vehicle whose own ground
/// points and mass are `own`, its tuning from `donor`, a converted Halo 1
/// vehicle of the same type. Writes the mark into `vehicle`'s root and
/// names the entry from its datum (replacing any it named); the entry tag
/// sits at the vehicle's path. A donor with no entry, or of another type,
/// is an error.
pub fn make_entry(
    vehicle: &mut LooseTag,
    own: &OwnDrive,
    donor: &LooseTag,
    read: &mut ReadTag<'_>,
) -> Result<LooseTag, String> {
    let (donor_key, tag) =
        entry_tag(donor, read)?.ok_or_else(|| format!("donor {} has no movement entry", donor.key))?;
    let donor_entry = entry_of(&donor_key, &tag)?;
    let words = vehicle::Vehicle::read(&donor_entry.words).map_err(|e| format!("{donor_key}: {e}"))?;
    if words.kind.word() != Halo1Maker.tuning(own.kind).word()
        && !Halo1Maker.alternative(own.kind).is_some_and(|kind| words.kind.word() == kind.word())
    {
        return Err(format!(
            "donor {} has type word {}, the vehicle {}",
            donor.key,
            words.kind.word(),
            own.kind.word()
        ));
    }
    let body = GroundPoints {
        mass: own.mass,
        root_node: own.root_node.clone(),
        points: own
            .points
            .iter()
            .map(|p| GroundPoint { position: p.position, radius: p.radius, powered: p.powered, lifts: p.lifts })
            .collect(),
        suspension: own
            .suspension
            .iter()
            .map(|s| GroundSuspension { point: s.point, extension: s.extension, compression: s.compression })
            .collect(),
        wheel_circumference: own.wheel_circumference,
        bodies: own.bodies,
    };
    let made = entry::from_halo2_points(&body, &donor_entry).map_err(|e| format!("from donor {donor_key}: {e}"))?;
    let key = TagKey::new(FourCC(entry::GROUP), vehicle.key.path.clone());

    let parts = [&made.phys, &made.words, &made.unit, &made.materials, &made.nodes, &made.player, &made.tail];
    let mut nodes = vec![Node::default()];
    let mut fields = Vec::new();
    for (at, bytes) in entry::PARTS.iter().zip(parts) {
        if bytes.is_empty() {
            continue;
        }
        fields.push((*at as u32, Value::Data(nodes.len() as u32)));
        let count = bytes.len() as u32;
        nodes.push(Node { bytes: bytes.clone(), count, size: 1, align: 4, fields: Vec::new() });
    }
    let root = made.root();
    nodes[0] = Node { size: root.len() as u32, bytes: root, count: 1, align: 4, fields };
    let region = vehicle.tree().map(|t| t.region).unwrap_or_default();
    let h1mv = LooseTag {
        key: key.clone(),
        body: Body::Tree(Tree { region, nodes, raws: Vec::new(), losses: Vec::new(), format: TagFormat::Halo1 }),
    };

    mark(vehicle, key)?;
    Ok(h1mv)
}

fn mark(vehicle: &mut LooseTag, key: TagKey) -> Result<(), String> {
    let Body::Tree(tree) = &mut vehicle.body else {
        return Err(format!("{}: an alias, not a vehicle", vehicle.key));
    };
    let root = tree.nodes.first_mut().ok_or_else(|| format!("{}: an empty vehicle", vehicle.key))?;
    if root.bytes.len() < entry::ID_AT + 4 {
        return Err(format!("{}: a root too short for the movement mark", vehicle.key));
    }
    entry::write_mark(&mut root.bytes);
    root.bytes[entry::ID_AT..entry::ID_AT + 4].fill(0);
    root.fields.retain(|(at, _)| *at as usize != entry::ID_AT);
    root.fields.push((entry::ID_AT as u32, Value::Ref(key)));
    root.fields.sort_by_key(|f| f.0);
    Ok(())
}

/// [`vehicle_points`] as a `tags::facets` reader for Halo 1's model.
pub struct Halo1Drive;

impl DriveReader for Halo1Drive {
    fn model(&self) -> &'static str {
        MODEL
    }

    fn read(&self, vehicle: &LooseTag, read: &mut ReadTag<'_>) -> Result<Option<OwnDrive>, String> {
        vehicle_points(vehicle, read)
    }
}

/// [`make_entry`] as a `tags::facets` maker for Halo 1's model.
pub struct Halo1Maker;

impl DriveMaker for Halo1Maker {
    fn model(&self) -> &'static str {
        MODEL
    }

    fn prepare_for_override(&self) -> bool { true }

    fn tuning(&self, kind: DriveKind) -> DriveKind {
        // The Xbox has 0x38e90 but no boat definition. Use the Ghost's
        // surface drive, including its antigravity inputs, for this class.
        if kind == DriveKind::Boat { DriveKind::Hover } else { kind }
    }

    fn alternative(&self, kind: DriveKind) -> Option<DriveKind> {
        (kind == DriveKind::Plane).then_some(DriveKind::Flying)
    }

    fn ready(&self, unit: &LooseTag, read: &mut ReadTag<'_>) -> Result<bool, String> {
        let Some((key, tag)) = entry_tag(unit, read)? else { return Ok(false) };
        let entry = entry_of(&key, &tag)?;
        let data = entry.read().map_err(|why| format!("{key}: {why}"))?;
        if unit.key.group == FourCC(*b"bipd") {
            return Ok(data.player.is_some() && crate::biped::Definition::of(&data).is_some());
        }
        let Some(vehicle) = data.vehicle else { return Err(format!("{key}: expected a vehicle")) };
        Ok(vehicle.kind == vehicle::Type::Turret ||
            (vehicle.kind != vehicle::Type::Boat && data.phys.is_some_and(|p| p.mass > 0.0 && !p.points.is_empty())))
    }

    fn marked(&self, root: &[u8]) -> bool { entry::marked(root).is_some() }

    fn binding(&self, unit: &LooseTag) -> Option<(u32, TagKey)> {
        Some((MARK_AT as u32, entry_key(unit.tree()?)?))
    }

    fn share(&self, unit: &mut LooseTag, donor: &LooseTag, read: &mut ReadTag<'_>) -> Result<(), String> {
        if unit.key.group != donor.key.group || !self.ready(donor, read)? {
            return Err(format!("{} has no usable {} movement record", donor.key, unit.key.group));
        }
        let key = donor.tree().and_then(entry_key).ok_or_else(|| format!("{} has no movement mark", donor.key))?;
        mark(unit, key)
    }

    fn make(
        &self,
        vehicle: &mut LooseTag,
        own: &OwnDrive,
        donor: &LooseTag,
        read: &mut ReadTag<'_>,
    ) -> Result<Vec<LooseTag>, String> {
        make_entry(vehicle, own, donor, read).map(|t| vec![t])
    }
}

/// Registers [`Halo1Drive`] and [`Halo1Maker`] with `tags::facets`
/// (`crate::register`, at start, before a level is built).
pub fn register() {
    tags::facets::register_drive(&Halo1Drive);
    tags::facets::register_drive_maker(&Halo1Maker);
}

#[cfg(test)]
#[path = "drive_facets_tests.rs"]
mod tests;
