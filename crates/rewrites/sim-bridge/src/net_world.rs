//! The bridge from the `World`'s objects and players stores to the
//! replication layer (`sim_net::replicate`; docs/live/netcode-options.md,
//! "The bridge"). Each tick [`NetWorld::sync`] reads the stores and tells the
//! layer what exists, where it is and what changed; [`NetWorld::step`] runs
//! the layer and writes the bodies from the same stores.
//!
//! ```text
//!  ObjectTable  ── object type ──> entity type     biped 9, vehicle 12, weapon 14,
//!                                                  equipment and garbage 10, projectile 13
//!               ── body digest ──> mark_dirty      (every field: a changed body)
//!               ── bound centre, driver ──> Target, driven
//!  PlayersState ── machine id ──> machine          the host's own is not a view
//!               ── unit, aim ──> ViewerPlayer
//!  gone object / gone machine ──> delete_entity / drop_machine
//! ```
//!
//! What is not mapped is a panic by name, at the body that needs it:
//!
//! | Entity type | Gap |
//! |---|---|
//! | unit (9) | the 14 own fields (parent vehicle, aim, weapons, grenades, camouflage, control block) from the unit part |
//! | item (10), weapon (14) | the item's flag byte and the weapon's three fields |
//! | projectile (13) | the item's fields |
//! | every type | the shared record's region state (f8) and constraint state (f9) are sent as zeros, and the two bits after the vitalities (f6, f7) as 0 |
//!
//! Scenery, crates, machines, controls, light fixtures, sound scenery and
//! creatures are not entities: placed content is the same on every machine,
//! and AI bodies are host-run (docs/game/notes/ai-networking.md).
//!
//! The viewer's eye is the unit's bound centre (**S**: retail's is the
//! camera) and its facing the unit part's `aim`; zoom is "none" until the
//! first-person block is read.

use std::collections::{HashMap, HashSet};

use sim_net::kinds;
use sim_net::object::Object;
use sim_net::relevance::{Place, Target, ViewerPlayer};
use sim_net::replicate::{Bodies, FULL, Packet, Replicator};
use sim_net::space::Space;
use sim_net::stream::Stream;
use sim_net::tags::NO_ENTITY;
use sim_net::tuning::{TYPE_UNIT, TYPE_VEHICLE};
use sim_net::{HostSettings, NetLimits, NetTuning};
use sim_objects::unit_part::BODY_OFFSET;
use sim_objects::{ObjectCore, ObjectRecord, ObjectTable, UnitPart};
use sim_players::PlayersState;

/// Entity types (`docs/game/notes/ai-networking.md`, "Entity types").
const TYPE_ITEM: u16 = 10;
const TYPE_PROJECTILE: u16 = 13;
const TYPE_WEAPON: u16 = 14;

/// The shared record's ten fields.
const SHARED_FIELDS: u32 = 0x3ff;
/// The bits a shared record is expected to take at most (presence bits and
/// a typical body of each field), the manager's estimate (**S**).
const SHARED_ESTIMATE: u32 = 10 + 191;
/// Where the angular velocity sits in the body (**S**: after the velocity).
const ANGULAR_AT: usize = 0x94;
/// The player's eye needs a zoom; `0xff` is none.
const NO_ZOOM: u8 = 0xff;

/// The entity type an object type replicates as, or `None` for content that
/// is the same on every machine.
pub fn entity_type(object_kind: u8) -> Option<u16> {
    match object_kind {
        0 => Some(TYPE_UNIT),
        1 => Some(TYPE_VEHICLE),
        2 => Some(TYPE_WEAPON),
        3 | 4 => Some(TYPE_ITEM),
        5 => Some(TYPE_PROJECTILE),
        _ => None,
    }
}

fn digest(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn place_of(rec: &ObjectRecord) -> Place {
    Place { position: rec.field(ObjectCore::BOUND_CENTER), aimable: rec.kind < 2 }
}

fn has_unit_part(rec: &ObjectRecord) -> bool {
    rec.body.len() >= BODY_OFFSET + UnitPart::SIZE
}

/// A vehicle with a driver (`object + 0x248` is not none, `0xabac0`).
fn driven_of(rec: &ObjectRecord) -> bool {
    rec.kind == 1 && has_unit_part(rec) && !rec.unit_field(UnitPart::DRIVER).is_none()
}

fn f32_at(bytes: &[u8], at: usize) -> f32 {
    f32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// The shared record of an object, from its core.
pub fn shared_object(rec: &ObjectRecord) -> Object {
    let core = rec.core();
    Object {
        position: rec.field(ObjectCore::POSITION),
        forward: rec.field(ObjectCore::FORWARD),
        up: rec.field(ObjectCore::UP),
        f24: rec.field(ObjectCore::SCALE).clamp(0.0, 10.0),
        velocity: rec.field(ObjectCore::VELOCITY),
        angular: [
            f32_at(&rec.body, ANGULAR_AT),
            f32_at(&rec.body, ANGULAR_AT + 4),
            f32_at(&rec.body, ANGULAR_AT + 8),
        ],
        f40: core.health().clamp(-1.0, 1.0),
        f48: core.shield().clamp(0.0, 3.0),
        ..Object::default()
    }
}

/// The bodies of entities, written from the objects store.
pub struct WorldBodies<'a> {
    pub objects: &'a ObjectTable,
    /// Entity id to object handle.
    pub by_entity: &'a HashMap<u32, u32>,
    pub space: &'a Space<'a>,
}

impl WorldBodies<'_> {
    fn write(&mut self, id: u32, dirty: u32, w: &mut Stream, reserve: i32, written: &mut u32) -> bool {
        let raw = *self
            .by_entity
            .get(&id)
            .unwrap_or_else(|| panic!("sim-net bridge: entity {id:#x} names no object"));
        let rec = self
            .objects
            .by_raw(raw)
            .unwrap_or_else(|| panic!("sim-net bridge: entity {id:#x}'s object {raw:#x} is gone from the objects store"));
        let kind = entity_type(rec.kind).unwrap_or_else(|| panic!("sim-net bridge: entity {id:#x} is an object of type {}", rec.kind));
        match kind {
            TYPE_VEHICLE => {}
            TYPE_UNIT => panic!("sim-net bridge: the unit's own fields (parent vehicle, aim, weapons, grenades, camouflage, control block) are not mapped from the unit part"),
            TYPE_ITEM | TYPE_WEAPON | TYPE_PROJECTILE => {
                panic!("sim-net bridge: the item, weapon and projectile own fields are not mapped from the store")
            }
            other => panic!("sim-net bridge: entity type {other} has no body written from the store"),
        }
        match kinds::encode_generic(&shared_object(rec), dirty, reserve, false, self.space, w) {
            Ok(Some(enc)) => {
                // A vehicle has ten fields: the mask's other bits mean nothing.
                *written = enc.written | (dirty & !SHARED_FIELDS);
                true
            }
            Ok(None) => false,
            Err(refusal) => panic!("sim-net bridge: entity {id:#x}: {refusal:?}"),
        }
    }
}

impl Bodies for WorldBodies<'_> {
    fn create_body(&mut self, id: u32, dirty: u32, _context: u32, w: &mut Stream, reserve: i32, written: &mut u32) -> bool {
        self.write(id, dirty, w, reserve, written)
    }

    fn update_body(&mut self, id: u32, dirty: u32, _context: u32, w: &mut Stream, reserve: i32, written: &mut u32) -> bool {
        self.write(id, dirty, w, reserve, written)
    }

    fn estimate(&self, _id: u32, _update: bool) -> u32 {
        SHARED_ESTIMATE
    }
}

/// The play the layer would carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Campaign co-op over Live (docs/live/netcode-options.md, "Online co-op").
    Coop,
    /// Every distributed multiplayer game type.
    Multiplayer,
}

/// The switch from the lifted distributed server to the layer. A mode the
/// layer cannot carry yet panics with what it lacks; nothing falls back to
/// the lifted group.
pub fn require_built(mode: Mode) {
    match mode {
        Mode::Coop => panic!(
            "sim-net: co-op on the layer needs script, cutscene, checkpoint and device replication, host migration of AI and script state, \
             late join, the unit, item and weapon own fields, control forwarding and the session messages (docs/live/netcode-options.md)"
        ),
        Mode::Multiplayer => panic!(
            "sim-net: multiplayer on the layer needs control forwarding (0x69a00), the receive side (0x8a460, the apply routines), \
             the budget's driver (0x78ac0), the session messages (0xac800 to 0xb2cc0) and the unit, item and weapon own fields \
             (docs/live/netcode-options.md)"
        ),
    }
}

/// The layer and what maps it to the stores.
pub struct NetWorld {
    layer: Replicator,
    host: [u8; 6],
    by_object: HashMap<u32, u32>,
    by_entity: HashMap<u32, u32>,
    digests: HashMap<u32, u64>,
    machines: HashMap<[u8; 6], usize>,
}

impl NetWorld {
    /// `host` is the machine id the host's own players have: it is not a
    /// view.
    pub fn new(limits: NetLimits, tuning: NetTuning, settings: HostSettings, host: [u8; 6]) -> Self {
        Self {
            layer: Replicator::new(limits, tuning, settings),
            host,
            by_object: HashMap::new(),
            by_entity: HashMap::new(),
            digests: HashMap::new(),
            machines: HashMap::new(),
        }
    }

    pub fn layer(&self) -> &Replicator {
        &self.layer
    }

    pub fn layer_mut(&mut self) -> &mut Replicator {
        &mut self.layer
    }

    /// The view index of a machine id, once a player of it was seen.
    pub fn machine_of(&self, machine: &[u8; 6]) -> Option<usize> {
        self.machines.get(machine).copied()
    }

    /// The entity an object replicates as.
    pub fn entity_of(&self, object: u32) -> Option<u32> {
        self.by_object.get(&object).copied()
    }

    fn ensure(&mut self, objects: &ObjectTable, raw: u32, depth: usize) -> Option<u32> {
        if let Some(&id) = self.by_object.get(&raw) {
            return Some(id);
        }
        let rec = objects.by_raw(raw)?;
        let kind = entity_type(rec.kind)?;
        assert!(depth < 8, "sim-net bridge: object {raw:#x} has a chain of attachments deeper than 8");
        let parent = rec.field(ObjectCore::PARENT);
        let parent = if parent.is_none() { None } else { self.ensure(objects, parent.raw(), depth + 1) };
        let target = Target { handle: NO_ENTITY, place: Some(place_of(rec)) };
        let id = self.layer.create_entity(kind, parent, target, driven_of(rec));
        self.by_object.insert(raw, id);
        self.by_entity.insert(id, raw);
        self.digests.insert(id, digest(&rec.body));
        Some(id)
    }

    /// Reads the stores: new objects become entities, gone ones are
    /// deleted, a changed body marks every field dirty, and each remote
    /// machine's players become its viewers.
    pub fn sync(&mut self, objects: &ObjectTable, players: &PlayersState) {
        let mut live = HashSet::new();
        for (h, rec) in objects.iter() {
            if entity_type(rec.kind).is_none() {
                continue;
            }
            let raw = h.raw();
            live.insert(raw);
            let Some(id) = self.ensure(objects, raw, 0) else { continue };
            self.layer.set_state(id, Some(place_of(rec)), driven_of(rec));
            let now = digest(&rec.body);
            if self.digests.insert(id, now) != Some(now) {
                self.layer.mark_dirty(id, FULL);
            }
        }
        let gone: Vec<u32> = self.by_object.keys().copied().filter(|raw| !live.contains(raw)).collect();
        for raw in gone {
            if let Some(id) = self.by_object.remove(&raw) {
                self.by_entity.remove(&id);
                self.digests.remove(&id);
                self.layer.delete_entity(id);
            }
        }
        self.sync_players(objects, players);
    }

    fn sync_players(&mut self, objects: &ObjectTable, players: &PlayersState) {
        let mut viewers: HashMap<[u8; 6], Vec<ViewerPlayer>> = HashMap::new();
        for (_, p) in players.iter() {
            let machine = p.machine();
            if !p.listed() || machine == self.host {
                continue;
            }
            let seat = viewers.entry(machine).or_default();
            let raw = p.unit();
            let Some(rec) = (raw != u32::MAX).then(|| objects.by_raw(raw)).flatten() else { continue };
            seat.push(ViewerPlayer {
                unit: self.by_object.get(&raw).copied().unwrap_or(NO_ENTITY),
                position: place_of(rec).position,
                forward: if has_unit_part(rec) { rec.unit_field(UnitPart::AIM) } else { [0.0, 0.0, 1.0] },
                zoom: NO_ZOOM,
            });
        }
        let left: Vec<[u8; 6]> = self.machines.keys().filter(|m| !viewers.contains_key(*m)).copied().collect();
        for m in left {
            if let Some(index) = self.machines.remove(&m) {
                self.layer.drop_machine(index);
            }
        }
        for (machine, seats) in viewers {
            let index = match self.machines.get(&machine) {
                Some(&i) => i,
                None => {
                    let i = self.layer.add_machine();
                    self.machines.insert(machine, i);
                    i
                }
            };
            self.layer.set_players(index, seats);
        }
    }

    /// One tick of the layer: a packet for each machine due one. `space`
    /// is the loaded map's position grid.
    pub fn step(&mut self, objects: &ObjectTable, space: &Space<'_>, tick: u32, now: i32) -> Vec<Packet> {
        let mut bodies = WorldBodies { objects, by_entity: &self.by_entity, space };
        self.layer.step(tick, now, &mut bodies)
    }
}

#[cfg(test)]
mod tests;
