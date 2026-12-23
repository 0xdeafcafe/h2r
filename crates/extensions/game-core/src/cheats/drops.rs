//! The cheat commands that drop objects around the local player: all weapons, all vehicles and all
//! powerups ([`Action::AllWeapons`], [`Action::AllVehicles`], [`Action::AllPowerups`]).
//!
//! The original lists what to drop in the loaded game globals and makes each object in a ring
//! around the first player that has a unit:
//!
//! * **What.** Each action reads a block of tag references (a group and a datum, eight bytes
//!   each) out of the game globals (`GLOBALS_TAG`, the `matg` tag):
//!   - weapons and vehicles: the `weapons` and `vehicles` blocks of the first element of the
//!     `runtime` block of the multiplayer globals (`mulg`, the globals' `multiplayer_globals`
//!     reference). When the globals have no multiplayer reference the original lists the map's
//!     own tags instead ([`tagged`]): the first sixteen `weap` tags, or the first sixteen `vehi`
//!     tags that have at least one powered seat.
//!   - powerups: the globals' own `powerups` block (`matg` `+0x120`). It is empty in every retail
//!     map (read from `mainmenu`, `00a_introduction`, `lockout` and `07a_highcharity`: count and
//!     address are zero, which the tag definition records as "empty on disc"), so on retail data
//!     the command makes nothing and says so ([`Unavailable::Empty`]). The multiplayer globals'
//!     `powerups` block is a different list, of equipment, that the original's cheat does not
//!     read.
//! * **Where.** [`ring`]: the ring's radius is the largest bounding radius of the listed
//!   definitions plus [`MARGIN`], the objects are placed a [`LIFT`] above the player's position,
//!   spaced `2π / n` apart by their place in the list (an entry that is none still takes its
//!   slot), starting at the angle of the player's forward `atan2(forward.x, forward.y)` (the
//!   original's operand order), facing the way the player does (forward and up are the player's).
//! * **The player.** The first live player in the players array whose unit is not none
//!   ([`anchor`]). The unit's own position and orientation when it has no parent. A unit in a
//!   vehicle (or otherwise attached) is where the game's `object_get_origin` (`0xb9dd0`) and
//!   `object_get_orientation` (`0xb9fc0`) put it: its local position, forward and up carried
//!   through the parent's node (the one the unit is attached to, `body + 0x18`) by the node's
//!   scale (only when it is not one, position only) and matrix ([`seat`]).
//!
//! Each object is made the way `sim.spawn` makes one ([`agent::sim::calls::spawn`]): the game's
//! `placement_data_new` and `object_new`, ownerless. An entry the game refuses is skipped, as the
//! original does, and the refusal is logged with its tag. The original also tells the network
//! about each object it makes; these cheats act on the local game only, so that is not done.
//!
//! [`plan`] reads what to make; [`execute`] makes it and says what came of it: [`Outcome::Done`],
//! or [`Outcome::nothing`] with the reason from [`Unavailable`]. The caller has already checked the
//! policy and that a game is playing.

#[cfg(test)]
mod tests;

use std::fmt;

use agent::sim::calls::{self, addr};
use guest_layout::entry::{Cx, EntryError};
use guest_layout::handle::DatumHandle;
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::object::Object;
use guest_layout::points::GLOBALS_TAG;
use guest_layout::tags::{self, GroupTag, entry_layout, index_layout};
use guest_layout::view::{Vec3, objects, players};

use super::{Action, Outcome};

type R<T> = Result<T, MemFault>;

/// The guest calls the drops make: the ownerless placement and `object_new`.
pub(super) const GUEST_CALLS: &[u32] = &[addr::PLACEMENT_NEW, addr::OBJECT_NEW];

const MULTIPLAYER_GLOBALS: GroupTag = GroupTag::from_chars(*b"mulg");
const OBJECT: GroupTag = GroupTag::from_chars(*b"obje");
const WEAPON: GroupTag = GroupTag::from_chars(*b"weap");
const VEHICLE: GroupTag = GroupTag::from_chars(*b"vehi");

/// In the game globals: the `multiplayer_globals` reference's datum (the group is the word before)
/// and the `powerups` block (a count, then the address of the elements).
const GLOBALS_MULTIPLAYER: u32 = 0x16c;
const GLOBALS_POWERUPS: u32 = 0x120;
/// In the multiplayer globals: the `runtime` block (a count, then the elements' address).
const MULG_RUNTIME: u32 = 0x8;
/// In a `runtime` element: the `weapons` and `vehicles` blocks.
const RUNTIME_WEAPONS: u32 = 0x68;
const RUNTIME_VEHICLES: u32 = 0x70;
/// A tag reference's datum, after its group.
const REFERENCE_DATUM: u32 = 4;
const REFERENCE_SIZE: u32 = 8;
/// An object definition's bounding radius.
const BOUNDING_RADIUS: u32 = 4;
/// A vehicle definition's `powered_seats` block count.
const POWERED_SEATS: u32 = 0x1b8;
/// What the original lists of the map's own tags when the globals name none.
const TAGGED_LIMIT: usize = 16;
/// A block with more elements than this is not one of the globals' lists.
const BLOCK_LIMIT: i32 = 256;

/// The node matrices of a body: from `nodes_offset` (an `i16` in the body) on, [`NODE_SIZE`] bytes
/// each. A node is a scale, then the images of the x, y and z axes (three floats each), then the
/// translation.
const NODE_SIZE: u32 = 0x34;
const NODE_SCALE: u32 = 0x0;
const NODE_X: u32 = 0x4;
const NODE_Y: u32 = 0x10;
const NODE_Z: u32 = 0x1c;
const NODE_TRANSLATION: u32 = 0x28;

/// The ring's radius is this much past the largest definition's.
const MARGIN: f32 = 1.5;
/// How far above the player's position the ring is.
const LIFT: f32 = 0.8;
/// One turn, as the original's constant holds it.
const TAU: f32 = f32::from_bits(0x40c9_0fdb);

/// An entry of a list: the tag to make, or none for an entry the globals leave empty.
type Entry = Option<DatumHandle>;

/// What a list holds: weapons, vehicles or powerups.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Kind {
    Weapons,
    Vehicles,
    Powerups,
}

impl Kind {
    fn of(action: Action) -> Option<Kind> {
        match action {
            Action::AllWeapons => Some(Kind::Weapons),
            Action::AllVehicles => Some(Kind::Vehicles),
            Action::AllPowerups => Some(Kind::Powerups),
            _ => None,
        }
    }

    fn noun(self) -> &'static str {
        match self {
            Kind::Weapons => "weapons",
            Kind::Vehicles => "vehicles",
            Kind::Powerups => "powerups",
        }
    }
}

/// Why an action makes nothing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Unavailable {
    /// The action is not one of the drops.
    NotADrop,
    /// No map is loaded: the game globals are not.
    NoGlobals,
    /// The game globals name multiplayer globals that are not loaded.
    MultiplayerGlobalsNotLoaded,
    /// The multiplayer globals are loaded and have no `runtime` element.
    MultiplayerGlobalsEmpty,
    /// The list is empty.
    Empty(Kind),
    /// The game globals name no multiplayer globals and the map has no tag to list instead.
    NoTags(Kind),
    /// The list names nothing that is an object definition.
    NoDefinitions(Kind),
    /// No player has a unit: none is playing, or each is dead or not yet spawned.
    NoPlayerUnit,
    /// The player's unit is attached to an object that is not live.
    ParentNotLive,
    /// The player's unit is attached to a parent but to none of its nodes.
    NoParentNode,
}

impl fmt::Display for Unavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unavailable::NotADrop => write!(f, "that is not a drop command"),
            Unavailable::NoGlobals => write!(f, "no map is loaded: the game globals are not"),
            Unavailable::MultiplayerGlobalsNotLoaded => {
                write!(f, "this map's game globals name multiplayer globals that are not loaded")
            }
            Unavailable::MultiplayerGlobalsEmpty => write!(f, "this map's multiplayer globals hold no lists"),
            Unavailable::Empty(Kind::Powerups) => write!(
                f,
                "this map lists no powerups: the game globals' list is empty in every retail map, so the original's \
                 cheat makes nothing there either"
            ),
            Unavailable::Empty(kind) => write!(f, "this map's multiplayer globals list no {}", kind.noun()),
            Unavailable::NoTags(kind) => {
                write!(f, "this map names no multiplayer globals and has no {} tag to list instead", kind.noun())
            }
            Unavailable::NoDefinitions(kind) => {
                write!(f, "none of this map's listed {} is an object the game can make", kind.noun())
            }
            Unavailable::NoPlayerUnit => {
                write!(f, "no player has a unit to drop around (none is playing, or each is dead or not yet spawned)")
            }
            Unavailable::ParentNotLive => write!(f, "the player's unit is attached to an object that is not live"),
            Unavailable::NoParentNode => write!(f, "the player's unit is attached to a parent but to none of its nodes"),
        }
    }
}

/// One object to make.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Piece {
    /// The definition's tag datum.
    pub tag: u32,
    pub at: Vec3,
}

/// What an action makes: the objects, all facing the way the player does.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Plan {
    pub forward: Vec3,
    pub up: Vec3,
    pub drops: Vec<Piece>,
}

/// Where the ring is centred and which way it faces: the player's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Anchor {
    pub origin: Vec3,
    pub forward: Vec3,
    pub up: Vec3,
}

/// Makes what `action` lists, around the first player with a unit. [`Outcome::Done`] when the game
/// made at least one object; otherwise [`Outcome::nothing`] with why: the action is not ours, its
/// list is empty, no player has a unit, or the game refused every object (the first refusal is
/// given).
///
/// `scratch` is the placement's memory: [`addr::PLACEMENT_SIZE`] bytes.
pub(super) async fn execute(cx: &Cx, action: Action, scratch: u32) -> Result<Outcome, EntryError> {
    let plan = match cx.read(|m| plan(m, action))? {
        Ok(plan) => plan,
        Err(why) => return Ok(Outcome::nothing(why.to_string())),
    };
    let mut made = 0usize;
    let mut first_refusal: Option<String> = None;
    for piece in &plan.drops {
        // The game may refuse a definition (`object_new` answers none): that entry is skipped, and
        // the refusal is kept.
        match calls::spawn(cx, scratch, piece.tag, piece.at, Some((plan.forward, plan.up))).await? {
            Ok(_) => made += 1,
            Err(refusal) => {
                logging::warn!(target: "cheats", "{action:?}: tag {:#010x} not made: {}", piece.tag, refusal.message);
                first_refusal.get_or_insert(refusal.message);
            }
        }
    }
    Ok(match (made, first_refusal) {
        (0, Some(why)) => Outcome::nothing(format!("the game refused all {} objects: {why}", plan.drops.len())),
        _ => Outcome::Done,
    })
}

/// What `action` makes, or why it makes nothing.
pub(super) fn plan(m: &dyn GuestMemory, action: Action) -> R<Result<Plan, Unavailable>> {
    let Some(kind) = Kind::of(action) else {
        return Ok(Err(Unavailable::NotADrop));
    };
    let list = match listed(m, kind)? {
        Ok(list) => list,
        Err(why) => return Ok(Err(why)),
    };
    let anchor = match anchor(m)? {
        Ok(anchor) => anchor,
        Err(why) => return Ok(Err(why)),
    };
    let drops = ring(m, &list, &anchor)?;
    if drops.is_empty() {
        return Ok(Err(Unavailable::NoDefinitions(kind)));
    }
    Ok(Ok(Plan { forward: anchor.forward, up: anchor.up, drops }))
}

/// The list `kind` drops: not empty.
fn listed(m: &dyn GuestMemory, kind: Kind) -> R<Result<Vec<Entry>, Unavailable>> {
    let list = match kind {
        Kind::Powerups => match globals(m)? {
            Some(globals) => references(m, globals.wrapping_add(GLOBALS_POWERUPS))?,
            None => return Ok(Err(Unavailable::NoGlobals)),
        },
        Kind::Weapons | Kind::Vehicles => {
            let field = if kind == Kind::Weapons { RUNTIME_WEAPONS } else { RUNTIME_VEHICLES };
            match multiplayer_block(m, field)? {
                Block::NoGlobals => return Ok(Err(Unavailable::NoGlobals)),
                Block::NotLoaded => return Ok(Err(Unavailable::MultiplayerGlobalsNotLoaded)),
                Block::NoElement => return Ok(Err(Unavailable::MultiplayerGlobalsEmpty)),
                Block::List(list) => list,
                Block::Tags => {
                    let found = if kind == Kind::Weapons { weapon_tags(m)? } else { vehicle_tags(m)? };
                    if found.is_empty() {
                        return Ok(Err(Unavailable::NoTags(kind)));
                    }
                    found
                }
            }
        }
    };
    Ok(if list.is_empty() { Err(Unavailable::Empty(kind)) } else { Ok(list) })
}

/// The map's own weapon tags, the first [`TAGGED_LIMIT`].
pub(super) fn weapon_tags(m: &dyn GuestMemory) -> R<Vec<Entry>> {
    tagged(m, WEAPON, |_, _| Ok(true))
}

/// The map's own vehicle tags that have a powered seat, the first [`TAGGED_LIMIT`].
pub(super) fn vehicle_tags(m: &dyn GuestMemory) -> R<Vec<Entry>> {
    tagged(m, VEHICLE, |m, data| Ok(m.i32(data.wrapping_add(POWERED_SEATS))? > 0))
}

/// The game globals' tag data, none before a map is loaded.
fn globals(m: &dyn GuestMemory) -> R<Option<u32>> {
    let globals = m.u32(GLOBALS_TAG.base)?;
    Ok((globals != 0).then_some(globals))
}

/// The tag references of a block whose count word is at `block` (the address of its elements the
/// word after). Empty for a block that is empty, has no elements or is too long to be a list.
fn references(m: &dyn GuestMemory, block: u32) -> R<Vec<Entry>> {
    let count = m.i32(block)?;
    let elements = m.u32(block.wrapping_add(4))?;
    if count <= 0 || count > BLOCK_LIMIT || elements == 0 {
        return Ok(Vec::new());
    }
    (0..count as u32)
        .map(|i| {
            let at = elements.wrapping_add(i * REFERENCE_SIZE + REFERENCE_DATUM);
            m.u32(at).map(DatumHandle::from_raw)
        })
        .collect()
}

/// What the multiplayer globals give for a list.
#[derive(Debug, Eq, PartialEq)]
enum Block {
    /// No game globals.
    NoGlobals,
    /// The game globals name no multiplayer globals: the map's own tags are listed instead.
    Tags,
    /// They name ones that are not loaded.
    NotLoaded,
    /// They are loaded and have no `runtime` element.
    NoElement,
    List(Vec<Entry>),
}

/// The list at `field` of the first `runtime` element of the multiplayer globals.
fn multiplayer_block(m: &dyn GuestMemory, field: u32) -> R<Block> {
    let Some(globals) = globals(m)? else {
        return Ok(Block::NoGlobals);
    };
    let Some(mulg) = DatumHandle::from_raw(m.u32(globals.wrapping_add(GLOBALS_MULTIPLAYER))?) else {
        return Ok(Block::Tags);
    };
    let Some(data) = tags::tag_get_checked(m, mulg, MULTIPLAYER_GLOBALS)? else {
        return Ok(Block::NotLoaded);
    };
    let runtime = data.wrapping_add(MULG_RUNTIME);
    if m.i32(runtime)? <= 0 {
        return Ok(Block::NoElement);
    }
    let element = m.u32(runtime.wrapping_add(4))?;
    if element == 0 {
        return Ok(Block::NoElement);
    }
    references(m, element.wrapping_add(field)).map(Block::List)
}

/// The first [`TAGGED_LIMIT`] tags of `group` in the map's tag table, in table order, that `keep`
/// accepts (given the tag's data address).
fn tagged(m: &dyn GuestMemory, group: GroupTag, keep: impl Fn(&dyn GuestMemory, u32) -> R<bool>) -> R<Vec<Entry>> {
    let index = m.u32(tags::TAG_INDEX_GLOBAL)?;
    let entries = m.u32(tags::TAG_ENTRIES_GLOBAL)?;
    if index == 0 || entries == 0 {
        return Ok(Vec::new());
    }
    let count = m.i32(index.wrapping_add(index_layout::TAG_COUNT))?.max(0) as u32;
    let mut found = Vec::new();
    for slot in 0..count {
        if found.len() == TAGGED_LIMIT {
            break;
        }
        let entry = entries.wrapping_add(slot * entry_layout::STRIDE);
        if m.u32(entry.wrapping_add(entry_layout::GROUP))? != group.0 {
            continue;
        }
        let Some(datum) = DatumHandle::from_raw(m.u32(entry.wrapping_add(entry_layout::DATUM))?) else {
            continue;
        };
        let data = m.u32(entry.wrapping_add(entry_layout::ADDRESS))?;
        if data != 0 && keep(m, data)? {
            found.push(Some(datum));
        }
    }
    Ok(found)
}

/// The first live player with a unit, and where and which way that unit is.
pub(super) fn anchor(m: &dyn GuestMemory) -> R<Result<Anchor, Unavailable>> {
    let Some(array) = players::array(m)? else {
        return Ok(Err(Unavailable::NoPlayerUnit));
    };
    for (_, player) in array.live_all(m)? {
        let Some(unit) = player.unit(m)? else {
            continue;
        };
        let Some((_, body)) = objects::get(m, unit)? else {
            continue;
        };
        return match body.parent(m)? {
            None => Ok(Ok(Anchor { origin: body.position(m)?, forward: body.forward(m)?, up: body.up(m)? })),
            Some(parent) => seat(m, body, parent),
        };
    }
    Ok(Err(Unavailable::NoPlayerUnit))
}

/// Where a unit attached to `parent` is, as `object_get_origin` and `object_get_orientation` say:
/// its local position (scaled by the node's scale when that is not one) and its local forward and
/// up carried through the matrix of the parent's node it is attached to.
fn seat(m: &dyn GuestMemory, body: objects::Body, parent: DatumHandle) -> R<Result<Anchor, Unavailable>> {
    let Some((_, parent_body)) = objects::get(m, parent)? else {
        return Ok(Err(Unavailable::ParentNotLive));
    };
    let index = m.u8(body.addr.wrapping_add(Object::PARENT_NODE.offset))? as i8;
    let size = u32::from(m.u16(parent_body.addr.wrapping_add(Object::NODES_SIZE.offset))?);
    if index < 0 || (index as u32 + 1) * NODE_SIZE > size {
        return Ok(Err(Unavailable::NoParentNode));
    }
    let nodes = i32::from(m.u16(parent_body.addr.wrapping_add(Object::NODES_OFFSET.offset))? as i16);
    let node = parent_body.addr.wrapping_add((nodes + i32::from(index) * NODE_SIZE as i32) as u32);
    let scale = m.f32(node.wrapping_add(NODE_SCALE))?;
    let mut position = body.position(m)?;
    if scale != 1.0 {
        position = position.map(|c| scale * c);
    }
    let [x, y, z] = [axis(m, node, NODE_X)?, axis(m, node, NODE_Y)?, axis(m, node, NODE_Z)?];
    let translation = axis(m, node, NODE_TRANSLATION)?;
    let origin = carry(position, x, y, z, translation);
    let zero = [0.0; 3];
    Ok(Ok(Anchor {
        origin,
        forward: carry(body.forward(m)?, x, y, z, zero),
        up: carry(body.up(m)?, x, y, z, zero),
    }))
}

fn axis(m: &dyn GuestMemory, node: u32, at: u32) -> R<Vec3> {
    let at = node.wrapping_add(at);
    Ok([m.f32(at)?, m.f32(at.wrapping_add(4))?, m.f32(at.wrapping_add(8))?])
}

/// `v` carried through a node's axes and translation, each component summed in the game's order
/// (z, y, x, then the translation).
fn carry(v: Vec3, x: Vec3, y: Vec3, z: Vec3, translation: Vec3) -> Vec3 {
    let part = |i: usize| ((v[2] * z[i] + v[1] * y[i]) + v[0] * x[i]) + translation[i];
    [part(0), part(1), part(2)]
}

/// Where each listed object goes. The ring's radius is the largest definition's bounding radius
/// plus [`MARGIN`] (none for no definition); entry `i` of `n` is at the angle of the anchor's
/// forward plus `i · 2π / n`. An entry that is none or names no object definition takes its place
/// in the ring but makes nothing.
pub(super) fn ring(m: &dyn GuestMemory, list: &[Entry], anchor: &Anchor) -> R<Vec<Piece>> {
    let mut definitions = Vec::with_capacity(list.len());
    let mut radius = 0.0f32;
    for entry in list {
        let found = match entry {
            Some(tag) => tags::tag_get_checked(m, *tag, OBJECT)?.map(|data| (*tag, data)),
            None => None,
        };
        if let Some((_, data)) = found {
            radius = radius.max(m.f32(data.wrapping_add(BOUNDING_RADIUS))? + MARGIN);
        }
        definitions.push(found.map(|(tag, _)| tag));
    }
    let step = TAU / list.len() as f32;
    let base = f64::from(anchor.forward[0]).atan2(f64::from(anchor.forward[1])) as f32;
    let mut drops = Vec::new();
    for (i, tag) in definitions.iter().enumerate() {
        let Some(tag) = tag else {
            continue;
        };
        let angle = f64::from(base + i as f32 * step);
        let at = [
            anchor.origin[0] + (angle.cos() as f32) * radius,
            anchor.origin[1] + (angle.sin() as f32) * radius,
            anchor.origin[2] + LIFT,
        ];
        drops.push(Piece { tag: tag.raw(), at });
    }
    Ok(drops)
}
