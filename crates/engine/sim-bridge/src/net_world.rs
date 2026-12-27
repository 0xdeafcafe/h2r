//! The bridge from the `World`'s objects and players stores to the
//! replication layer (`sim_net::replicate`; docs/live/netcode-options.md,
//! "The bridge"). Each tick [`NetWorld::sync`] reads the stores and tells the
//! layer what exists, where it is and what changed; [`NetWorld::step`] runs
//! the layer and writes the bodies from the same stores.
//!
//! ```text
//!  ObjectTable  ── object type ──> entity type     [`entity_type`]: biped 9, vehicle 12 (a child 15),
//!                                                  weapon 14, equipment and garbage 10, projectile 13,
//!                                                  scenery and crate 11, machine and control 16
//!               ── body digest ──> mark_dirty      (every field: a changed body)
//!               ── bound centre, driver ──> Target, driven
//!  PlayersState ── machine id ──> machine          the host's own is not a view
//!               ── unit, aim ──> ViewerPlayer
//!  gone object / gone machine ──> delete_entity / drop_machine
//! ```
//!
//! The own fields of the unit, item, weapon and projectile are captured from
//! the store the way retail's capture slot reads them ([`capture`]): each
//! entity keeps a record, and a capture marks the fields that changed. A
//! weapon's definition facts are a [`Definitions`] the caller gives
//! ([`NetWorld::set_definitions`]); a capture that needs one without it
//! panics by name.
//!
//! Every entity type retail registers has a writer: types 9 to 16 from their
//! object types ([`entity_type`]; a device's fractions through
//! [`NetWorld::set_device`]), and an object the caller gives a type with
//! [`NetWorld::attach`] overrides the mapping; and the engine
//! globals (0 to 5), game-engine player (6), statborg (7) and breakable
//! group (8) from a [`Record`] the owner of that state gives
//! ([`NetWorld::set_record`], `records.rs`).
//!
//! What is not mapped is a panic by name, at the body that needs it:
//!
//! | Entity type | Gap |
//! |---|---|
//! | every type | the shared record's region state (f8) and constraint state (f9) are sent as zeros, and the two bits after the vitalities (f6, f7) as 0 |
//!
//! Scenery, crates, machines, controls, light fixtures, sound scenery and
//! creatures are not entities: placed content is the same on every machine,
//! and AI bodies are host-run (docs/live/actor-net/notes/ai-networking.md).
//!
//! The viewer's eye is the unit's bound centre (**S**: retail's is the
//! camera) and its facing the unit part's `aim`; zoom is "none" until the
//! first-person block is read.

use std::collections::{HashMap, HashSet};

use sim_net::device::{self, Device};
use sim_net::kinds::{self, Item, Weapon};
use sim_net::object::Object;
use sim_net::relevance::{Place, Target, ViewerPlayer};
use sim_net::replicate::{Bodies, Packet, Replicator};
use sim_net::space::Space;
use sim_net::stream::Stream;
use sim_net::tags::{IdWire, NO_ENTITY};
use sim_net::tuning::{TYPE_UNIT, TYPE_VEHICLE};
use sim_net::unit::{self, IdList, Unit};
use sim_net::{HostSettings, NetLimits, NetTuning};
use sim_objects::unit_part::BODY_OFFSET;
use sim_objects::{ObjectCore, ObjectRecord, ObjectTable, UnitPart};
use sim_players::PlayersState;

mod capture;
mod receive;
mod records;
mod units;
pub use capture::{Definitions, NoDefinitions};
pub use receive::{NoReceiveEnv, ReceiveEnv, WorldReceiver};
pub use units::{MovingScales, NoUnitEnv, TriggerRecord, UnitEnv, WeaponShape, WorldUnits};
pub use records::Record;

pub use sim_net::online_clan::online_menu_get_clan;

/// The menu buffer shared by the native text and invitation handlers.
/// Its ordered accesses live with the boundary adapter.
pub struct MenuClan<'a> {
    pub cpu: &'a mut runtime::CpuAbi,
    pub mem: &'a mut runtime::Guest,
}

/// Entity types (`docs/live/actor-net/notes/ai-networking.md`, "Entity types").
const TYPE_ITEM: u16 = 10;
/// A generic object, a turret and a device: no object type is mapped to
/// them (which retail gives an entity is not read), so an object takes one
/// through [`NetWorld::attach`].
pub const TYPE_GENERIC: u16 = 11;
const TYPE_PROJECTILE: u16 = 13;
const TYPE_WEAPON: u16 = 14;
pub const TYPE_TURRET: u16 = 15;
pub const TYPE_DEVICE: u16 = 16;

/// The shared record's ten fields.
const SHARED_FIELDS: u32 = 0x3ff;
/// The bits a shared record is expected to take at most (presence bits and
/// a typical body of each field), the manager's estimate (**S**).
const SHARED_ESTIMATE: u32 = 10 + 191;
/// Where the angular velocity sits in the body (**S**: after the velocity).
const ANGULAR_AT: usize = 0x94;
/// The player's eye needs a zoom; `0xff` is none.
const NO_ZOOM: u8 = 0xff;

/// The entity type an object replicates as, or `None` for content that is
/// the same on every machine (`0xb5990`, a jump table over the definition
/// tag's object type and the "top level" flag its caller `0xa7970` passes:
/// 1 for the object a creation names, 0 for the children it walks).
///
/// | Object type | Entity type |
/// |---|---|
/// | biped | unit (9) |
/// | vehicle | vehicle (12) at the top level, turret (15) as a child |
/// | weapon | weapon (14) at the top level, none as a child (a unit's carried weapon) |
/// | equipment, garbage | item (10) |
/// | projectile | projectile (13) |
/// | scenery | generic (11) when [`Definitions::scenery_replicates`], else none |
/// | machine, control | device (16) |
/// | crate | generic (11) |
/// | everything else | none |
///
/// An object has a parent exactly when it is a child here (**S**: retail's
/// flag is the walk's, and a walk reaches a child through its parent).
pub fn entity_type(rec: &ObjectRecord, defs: &dyn Definitions) -> Option<u16> {
    let top_level = rec.field(ObjectCore::PARENT).is_none();
    match rec.kind {
        0 => Some(TYPE_UNIT),
        1 => Some(if top_level { TYPE_VEHICLE } else { TYPE_TURRET }),
        2 => top_level.then_some(TYPE_WEAPON),
        3 | 4 => Some(TYPE_ITEM),
        5 => Some(TYPE_PROJECTILE),
        6 => defs.scenery_replicates(rec.body_u32(0x00)).then_some(TYPE_GENERIC),
        7 | 8 => Some(TYPE_DEVICE),
        11 => Some(TYPE_GENERIC),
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
    /// The own-field records the captures keep, by entity id.
    pub units: &'a HashMap<u32, Unit>,
    pub items: &'a HashMap<u32, Item>,
    pub weapons: &'a HashMap<u32, Weapon>,
    /// The type an attached object (generic, turret, device) replicates as.
    pub attached: &'a HashMap<u32, u16>,
    /// A device's two fractions (position, power), by entity id.
    pub devices: &'a HashMap<u32, (f32, f32)>,
    /// The bodies with no object behind them, by entity id.
    pub records: &'a HashMap<u32, Record>,
    /// The sorted weapon definition ids a unit's slot codes index.
    pub weapon_ids: &'a [u32],
    /// The definitions behind the object-type mapping.
    pub defs: &'a dyn Definitions,
    /// The width of an id on the wire (the table's).
    pub wire: IdWire,
}

/// The record a capture keeps for an entity, or the named gap.
fn kept<'a, T>(map: &'a HashMap<u32, T>, id: u32, what: &str) -> &'a T {
    map.get(&id)
        .unwrap_or_else(|| panic!("sim-net bridge: entity {id:#x} has no captured {what} record (`sync` has not seen it)"))
}

impl WorldBodies<'_> {
    fn write(&mut self, id: u32, dirty: u32, w: &mut Stream, reserve: i32, written: &mut u32, gate: Option<&dyn Fn(u32) -> bool>) -> bool {
        if let Some(record) = self.records.get(&id) {
            // The mask's bits past the type's fields mean nothing: they count as sent.
            return match record.encode(dirty, reserve, w) {
                Some(done) => {
                    *written = done | (dirty & !record.fields());
                    true
                }
                None => false,
            };
        }
        let raw = *self
            .by_entity
            .get(&id)
            .unwrap_or_else(|| panic!("sim-net bridge: entity {id:#x} names no object"));
        let rec = self
            .objects
            .by_raw(raw)
            .unwrap_or_else(|| panic!("sim-net bridge: entity {id:#x}'s object {raw:#x} is gone from the objects store"));
        let kind = self.attached.get(&id).copied().or_else(|| entity_type(rec, self.defs)).unwrap_or_else(|| panic!("sim-net bridge: entity {id:#x} is an object of type {}", rec.kind));
        let object = shared_object(rec);
        // The mask's bits past the type's fields mean nothing: they count as sent.
        let (result, fields) = match kind {
            TYPE_VEHICLE | TYPE_GENERIC | TYPE_TURRET => (kinds::encode_generic(&object, dirty, reserve, false, self.space, w), SHARED_FIELDS),
            TYPE_UNIT => {
                let mut u = *kept(self.units, id, "unit");
                u.object = object;
                let result = unit::encode_with(self.wire, &u, dirty, reserve, false, gate, IdList(self.weapon_ids), self.space, w);
                (result, (1u32 << (unit::FIRST_FIELD + unit::FIELDS)) - 1)
            }
            TYPE_ITEM | TYPE_PROJECTILE => {
                let mut it = *kept(self.items, id, "item");
                it.object = object;
                (kinds::encode_item(&it, dirty, reserve, self.space, w), (1u32 << 11) - 1)
            }
            TYPE_WEAPON => {
                let mut wp = *kept(self.weapons, id, "weapon");
                wp.item.object = object;
                (kinds::encode_weapon(&wp, dirty, reserve, self.space, w), (1u32 << 14) - 1)
            }
            TYPE_DEVICE => {
                let (f90, f94) = *self
                    .devices
                    .get(&id)
                    .unwrap_or_else(|| panic!("sim-net bridge: device entity {id:#x} has no fractions (`set_device` has not seen it)"));
                let d = Device { object, f90, f94 };
                (device::encode_device(&d, dirty, reserve, false, self.space, w), (1u32 << (10 + device::DEVICE_FIELDS)) - 1)
            }
            // A named gap: the entity writes nothing this pass.
            other => {
                return logging::gap!(
                    false,
                    "sim-net bridge: entity {id:#x} of type {other} is an object, and type {other} is written from a record (`set_record`); it is not written"
                );
            }
        };
        match result {
            Ok(Some(enc)) => {
                *written = enc.written | (dirty & !fields);
                true
            }
            Ok(None) => false,
            Err(refusal) => panic!("sim-net bridge: entity {id:#x}: {refusal:?}"),
        }
    }
}

impl Bodies for WorldBodies<'_> {
    fn create_body(&mut self, id: u32, dirty: u32, _context: u32, w: &mut Stream, reserve: i32, written: &mut u32) -> bool {
        self.write(id, dirty, w, reserve, written, None)
    }

    fn update_body(&mut self, id: u32, dirty: u32, _context: u32, w: &mut Stream, reserve: i32, written: &mut u32) -> bool {
        self.write(id, dirty, w, reserve, written, None)
    }

    fn create_body_gated(&mut self, id: u32, dirty: u32, _context: u32, w: &mut Stream, reserve: i32, written: &mut u32, gate: &dyn Fn(u32) -> bool) -> bool {
        self.write(id, dirty, w, reserve, written, Some(gate))
    }

    fn update_body_gated(&mut self, id: u32, dirty: u32, _context: u32, w: &mut Stream, reserve: i32, written: &mut u32, gate: &dyn Fn(u32) -> bool) -> bool {
        self.write(id, dirty, w, reserve, written, Some(gate))
    }

    fn estimate(&self, _id: u32, _update: bool) -> u32 {
        SHARED_ESTIMATE
    }

    fn space(&self) -> Option<&Space<'_>> {
        Some(self.space)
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
/// layer cannot carry yet is a named gap: it logs what it lacks and the run
/// carries on (what the layer does not do is not done); nothing falls back to
/// the lifted group.
pub fn require_built(mode: Mode) {
    match mode {
        Mode::Coop => logging::gap!(
            (),
            "sim-net: co-op on the layer needs script, cutscene, checkpoint and device replication, host migration of AI and script state, \
             late join, the unit, item and weapon own fields, control forwarding and the session messages (docs/live/netcode-options.md)"
        ),
        Mode::Multiplayer => logging::gap!(
            (),
            "sim-net: multiplayer on the layer needs control forwarding (0x69a00), the receive side's creation (0x8a460) and the applier (0xaa260), \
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
    /// The own-field records the captures keep, by entity id.
    units: HashMap<u32, Unit>,
    items: HashMap<u32, Item>,
    weapons: HashMap<u32, Weapon>,
    weapon_ids: Vec<u32>,
    defs: Box<dyn Definitions>,
    machines: HashMap<[u8; 6], usize>,
    /// Object handle to the type it was attached as.
    attached_raw: HashMap<u32, u16>,
    /// The same by entity id.
    attached: HashMap<u32, u16>,
    devices: HashMap<u32, (f32, f32)>,
    records: HashMap<u32, Record>,
    records_by_key: HashMap<u32, u32>,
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
            units: HashMap::new(),
            items: HashMap::new(),
            weapons: HashMap::new(),
            weapon_ids: Vec::new(),
            defs: Box::new(NoDefinitions),
            machines: HashMap::new(),
            attached_raw: HashMap::new(),
            attached: HashMap::new(),
            devices: HashMap::new(),
            records: HashMap::new(),
            records_by_key: HashMap::new(),
        }
    }

    /// Makes an object an entity of a type its object type does not give:
    /// generic (11), turret (15) or device (16). Its shared fields come from
    /// the objects store like any other; a device's fractions from
    /// [`NetWorld::set_device`]. Retail maps device (16) objects itself ([`entity_type`]); this overrides it.
    pub fn attach(&mut self, objects: &ObjectTable, raw: u32, kind: u16) -> u32 {
        assert!(
            matches!(kind, TYPE_GENERIC | TYPE_TURRET | TYPE_DEVICE),
            "sim-net bridge: attach(type {kind}): only generic, turret and device attach to an object"
        );
        assert!(objects.by_raw(raw).is_some(), "sim-net bridge: attach to object {raw:#x}, which is not in the objects store");
        self.attached_raw.insert(raw, kind);
        let id = self.ensure(objects, raw, 0).expect("the object is in the store");
        self.attached.insert(id, kind);
        id
    }

    /// A device's position and power fractions (0 to 1); marks fields 10
    /// and 11 that changed.
    pub fn set_device(&mut self, id: u32, position: f32, power: f32) {
        assert!(self.attached.get(&id) == Some(&TYPE_DEVICE), "sim-net bridge: set_device({id:#x}): not an attached device");
        let old = self.devices.insert(id, (position, power));
        let mask = match old {
            None => 0xc00,
            Some((p, w)) => u32::from(p != position) << 10 | u32::from(w != power) << 11,
        };
        if mask != 0 {
            self.layer.mark_dirty(id, mask);
        }
    }

    /// The body of an entity with no object: the engine globals, a
    /// game-engine player, the statborg or a breakable surface group. The
    /// first call for `key` creates the entity; later calls mark the fields
    /// that changed. Returns the entity id.
    pub fn set_record(&mut self, key: u32, record: Record) -> u32 {
        let kind = record.entity_type();
        let existing = self.records_by_key.get(&key).copied();
        let id = match existing {
            Some(id) => id,
            None => {
                let target = Target { handle: NO_ENTITY, place: None };
                let id = self.layer.create_entity(kind, None, target, false);
                self.records_by_key.insert(key, id);
                id
            }
        };
        if let Some(old) = self.records.insert(id, record.clone()) {
            assert!(
                old.entity_type() == kind,
                "sim-net bridge: record key {key:#x} changes type {} to {kind}",
                old.entity_type()
            );
            let mask = record.changed(&old);
            if mask != 0 {
                self.layer.mark_dirty(id, mask);
            }
        }
        id
    }

    /// Deletes the entity of a record key.
    pub fn clear_record(&mut self, key: u32) {
        if let Some(id) = self.records_by_key.remove(&key) {
            self.records.remove(&id);
            self.layer.delete_entity(id);
        }
    }

    /// The weapon definition facts the captures read. Without them a
    /// capture that needs one panics by name.
    pub fn set_definitions(&mut self, defs: Box<dyn Definitions>) {
        self.defs = defs;
    }

    /// The sorted weapon definition ids a unit's weapon slot codes index
    /// (retail's list at `[0x4e0350] + 0x3dc`).
    pub fn set_weapon_ids(&mut self, mut ids: Vec<u32>) {
        ids.sort_by_key(|&id| id as i32);
        self.weapon_ids = ids;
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

    /// The producer's answers over the stores ([`sim_net::producer::Units`]):
    /// the packers' tail, the moving test, the player's unit and the tied
    /// lookup (the control producer row of docs/live/netcode-options.md).
    pub fn units<'a>(&'a self, objects: &'a mut ObjectTable, players: &'a PlayersState, env: &'a dyn UnitEnv) -> WorldUnits<'a> {
        WorldUnits { objects, players, by_entity: &self.by_entity, env }
    }

    /// The receive side's apply of a state record to a unit
    /// ([`sim_net::apply::Receiver`]).
    pub fn receiver<'a>(&'a self, objects: &'a ObjectTable, env: &'a mut dyn ReceiveEnv) -> WorldReceiver<'a> {
        WorldReceiver { objects, by_entity: &self.by_entity, env }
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
        let kind = self.attached_raw.get(&raw).copied().or_else(|| entity_type(rec, &*self.defs))?;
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

    /// The own-field capture of one object: the mask of the fields that
    /// changed in the entity's record.
    fn capture(&mut self, objects: &ObjectTable, rec: &ObjectRecord, id: u32) -> u32 {
        let by_object = &self.by_object;
        let entity_of = |raw: u32| by_object.get(&raw).copied();
        let facts = capture::Facts { objects, defs: &*self.defs, entity_of: &entity_of };
        match entity_type(rec, &*self.defs) {
            Some(TYPE_UNIT) => capture::unit(self.units.entry(id).or_default(), rec, &facts),
            Some(TYPE_ITEM | TYPE_PROJECTILE) => capture::item(self.items.entry(id).or_default(), rec),
            Some(TYPE_WEAPON) => capture::weapon(self.weapons.entry(id).or_default(), rec, &*self.defs),
            _ => 0,
        }
    }

    /// Reads the stores: new objects become entities, gone ones are
    /// deleted, a changed body marks the shared fields dirty and a capture
    /// the own fields that moved, and each remote machine's players become
    /// its viewers.
    pub fn sync(&mut self, objects: &ObjectTable, players: &PlayersState) {
        let mut live = HashSet::new();
        for (h, rec) in objects.iter() {
            let raw = h.raw();
            if entity_type(rec, &*self.defs).is_none() && !self.attached_raw.contains_key(&raw) {
                continue;
            }
            live.insert(raw);
            let Some(id) = self.ensure(objects, raw, 0) else { continue };
            self.layer.set_state(id, Some(place_of(rec)), driven_of(rec));
            let now = digest(&rec.body);
            let mut dirty = if self.digests.insert(id, now) != Some(now) { SHARED_FIELDS } else { 0 };
            dirty |= self.capture(objects, rec, id);
            if dirty != 0 {
                self.layer.mark_dirty(id, dirty);
            }
        }
        let gone: Vec<u32> = self.by_object.keys().copied().filter(|raw| !live.contains(raw)).collect();
        for raw in gone {
            if let Some(id) = self.by_object.remove(&raw) {
                self.by_entity.remove(&id);
                self.digests.remove(&id);
                self.units.remove(&id);
                self.items.remove(&id);
                self.weapons.remove(&id);
                self.attached.remove(&id);
                self.attached_raw.remove(&raw);
                self.devices.remove(&id);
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
        let mut bodies = WorldBodies {
            objects,
            by_entity: &self.by_entity,
            space,
            units: &self.units,
            items: &self.items,
            weapons: &self.weapons,
            attached: &self.attached,
            devices: &self.devices,
            records: &self.records,
            weapon_ids: &self.weapon_ids,
            defs: &*self.defs,
            wire: IdWire::of(self.layer.limits()),
        };
        self.layer.step(tick, now, &mut bodies)
    }
}

#[cfg(test)]
mod tests;
