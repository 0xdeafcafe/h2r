//! The replication layer: the host's entity table, one view per machine,
//! the packet each machine is sent and the acknowledgements that settle it.
//! It is a slice of the simulation over typed facts a bridge reads from the
//! `World`'s objects, units and players stores
//! (`sim_bridge::net_world`); it owns no guest memory.
//!
//! ```text
//!  bridge ── create_entity / set_state / mark_dirty / queue_event ──┐
//!                                                                   v
//!  per machine:  rows (Absent, Creating, Live, Deleting)      gather (0x98150)
//!                dirty masks, in-flight masks            priority 0xabac0, events 0x8b2a0
//!                players (ViewerPlayer)                          │
//!                                                                v
//!                      candidate::select (0x97ab0: qsort, first 256, misfits passed over)
//!                                                                │ tags::write (0x984d0)
//!                                                                v
//!  Packet { Header { sequence, ack, ack_mask, tick, input }, bits, body }
//!                                                                │
//!  receive(Header) ── confirms or loses what each packet carried ┘
//! ```
//!
//! The row states are retail's (`0x99690`): absent (retail's state 1, a
//! creation wanted), creating (2, the creation is on a packet), live (3) and
//! deleting (4). The fill (`0x98150`) turns a row into a candidate:
//!
//! | Row | Candidate | Priority | Bits |
//! |---|---|---|---|
//! | absent, entity live | tag 1 create, or tag 3 with the parents the machine lacks | `0xabac0`'s, the largest over the chain; none if any is not over 0 | `14 n + 3 + 2 [n over 1]` and each body's estimate |
//! | live, entity deleted | tag 2 delete | `0xabac0`'s at its last place | 17 |
//! | live, dirty mask not 0 | tag 5 update | `0xabac0`'s | 17 and the body's estimate |
//! | an event waiting | the layer's event record | `0x8b2a0`'s | the record's |
//!
//! A group ([`Replicator::create_group`]) is retail's chain: entities
//! created together, the head with table flag 8 (`0x894c0`) and the others
//! with flag 0x10, which keeps them out of the fill's creations and
//! deletions. The head's creation is tag 3 and its deletion tag 4 with every
//! member (`0x89d20` walks the links, the head's first), whatever the machine
//! holds. An entity with no group is deleted by tag 2. The manager's own
//! priority calls (create slot 3, update slot 8, delete slot 9) are not read;
//! each row's priority is `0xabac0` on the entity's last known place, which is
//! what the manager asks of it (**S**).
//!
//! The wire carries the host's tick, the newest input number the host has
//! taken from the machine and the acknowledgements. The retail profile
//! stores the machine's tick and input number ([`Machine::peer_tick`],
//! [`Machine::peer_input`]) and reads neither: rewind, reconciliation and
//! interpolation are [`HostSettings`] that panic by name until built.
//!
//! Sizes come from [`NetLimits`]: machines, players per machine and entity
//! rows. An entity's wire id holds its row in as many bits as the table's
//! rows need ([`IdWire::of`]): 10 for retail's 1,024. A table past that is
//! the headroom profile; the codecs that name entities beside the entity
//! writers (events, aim) still write retail's 10 bits and panic by name for
//! a row past 1,023.

use std::collections::VecDeque;

use crate::candidate::{self, Candidate, Tag};
use crate::control;
use crate::fill;
use crate::event::{EVENT_KIND_BITS, EventQueue, EventSend, NetEvent, event_priority};
use crate::limits::NetLimits;
use crate::priority::{Priority, Sending, priority};
use crate::relevance::{Place, Target, ViewerPlayer};
use crate::settings::HostSettings;
use crate::space::Space;
use crate::stream::Stream;
use crate::tags::{self, Effect, Entities as _, IdWire, NO_ENTITY, slot_of};
use crate::tuning::NetTuning;
use crate::unit::row_allows;
use crate::view::View;
use crate::wire::{BitReader, BitWriter, Header, Truncated};

/// The candidate client id of entities and of events (`[client + 4]`).
pub const CLIENT_ENTITIES: u32 = 1;
pub const CLIENT_EVENTS: u32 = 2;
/// The 32-slot control client (`view + 0x14`, [`control`]).
pub const CLIENT_CONTROL: u32 = control::CLIENT_ID;
/// An event record's tag; the entity writers use 1 to 5, and 0 ends a body.
pub const TAG_EVENT: u32 = 6;
/// A control client slot's record (the layer's single stream tags it; retail
/// writes the clients as streams of their own, **S** until the packet differential).
pub const TAG_CONTROL: u32 = 7;
pub const TAG_END: u32 = 0;
const TAG_BITS: u32 = 3;
/// What a packet keeps free for its end tag.
const RESERVE: i32 = TAG_BITS as i32;
/// Every field of a fresh entity is dirty.
pub const FULL: u32 = u32::MAX;
/// A machine's packet payload until it is told another (retail's target
/// payload is 64 or 96 bytes, `0x78090`).
pub const DEFAULT_PACKET_BYTES: usize = 96;
/// The most entity rows an id can name: its index is the low 28 bits.
pub const ID_ROWS: usize = 1 << 28;

/// An entity's state on one machine (`0x99690`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowState {
    /// Retail's state 1 (or no row): the machine lacks it.
    Absent,
    /// State 2: the creation is on a packet.
    Creating,
    /// State 3.
    Live,
    /// State 4: the deletion is on a packet.
    Deleting,
}

/// One row of the host's entity table.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// The wire id: the row in the low 10 bits, the salt in the top 4.
    pub id: u32,
    /// The entity type (`0..ENTITY_TYPES`).
    pub kind: u16,
    /// The id of the entity this one is created after, or [`NO_ENTITY`].
    pub parent: u32,
    /// Where it is, as relevance sees it. Kept after a delete: the delete
    /// is prioritised from the last place.
    pub target: Target,
    /// A vehicle with a driver.
    pub driven: bool,
    pub deleted: bool,
    /// The head of a group: created and deleted with its members (retail's
    /// table flag 8).
    pub head: bool,
    /// A member of a group: left out of the fill's creations and deletions
    /// (flag 0x10).
    pub member: bool,
}

/// The bodies of entities, which the bridge writes from the stores with the
/// field codecs.
pub trait Bodies {
    /// A creation body (manager slot +0).
    fn create_body(&mut self, id: u32, dirty: u32, context: u32, w: &mut Stream, reserve: i32, written: &mut u32) -> bool;
    /// An update body (manager slot +0x14).
    fn update_body(&mut self, id: u32, dirty: u32, context: u32, w: &mut Stream, reserve: i32, written: &mut u32) -> bool;
    /// [`Bodies::create_body`] with the viewing machine's gate (`0x99640`):
    /// whether the entity manager's row for an id may be sent on this machine
    /// yet. A body that names another entity (the unit's parent) skips the id
    /// when the gate says no. Bodies that name none ignore it.
    #[allow(clippy::too_many_arguments)]
    fn create_body_gated(&mut self, id: u32, dirty: u32, context: u32, w: &mut Stream, reserve: i32, written: &mut u32, _gate: &dyn Fn(u32) -> bool) -> bool {
        self.create_body(id, dirty, context, w, reserve, written)
    }
    /// [`Bodies::update_body`] with the gate.
    #[allow(clippy::too_many_arguments)]
    fn update_body_gated(&mut self, id: u32, dirty: u32, context: u32, w: &mut Stream, reserve: i32, written: &mut u32, _gate: &dyn Fn(u32) -> bool) -> bool {
        self.update_body(id, dirty, context, w, reserve, written)
    }
    /// The bits a body is expected to take, for the candidate's estimate.
    fn estimate(&self, id: u32, update: bool) -> u32;
    /// The world's position grid, which the control client's state records
    /// are written on. Bodies without a world give none, and a state record
    /// waiting for a packet is then a panic by name.
    fn space(&self) -> Option<&Space<'_>> {
        None
    }
}

/// What a packet carried, until it is acknowledged or lost.
#[derive(Clone, Debug, PartialEq)]
struct Sent {
    sequence: u16,
    effects: Vec<Effect>,
    events: Vec<u64>,
}

/// One machine's side of the session.
#[derive(Clone, Debug)]
pub struct Machine {
    pub active: bool,
    pub view: View,
    state: Vec<RowState>,
    dirty: Vec<u32>,
    in_flight_mask: Vec<u32>,
    pub players: Vec<ViewerPlayer>,
    pub events: EventQueue,
    /// The machine's 32 control slots ([`control::Client`]).
    pub control: control::Client,
    /// The manager's answer for each control slot (`client + 0xc`, vtable
    /// `+4`): the relevance, and the age in ms past which the slot has
    /// waited long enough.
    pub control_probe: [(f32, i32); control::SLOTS],
    /// Payload bytes of one packet.
    pub packet_bytes: usize,
    /// A packet every this many ticks (1: every tick).
    pub every: u32,
    next_sequence: u16,
    sent: VecDeque<Sent>,
    have_received: bool,
    received: u16,
    received_mask: u32,
    /// The newest tick and input number the machine sent (stored; the
    /// retail profile reads neither).
    pub peer_tick: u32,
    pub peer_input: u32,
}

impl Machine {
    fn new(limits: &NetLimits) -> Self {
        Self {
            active: true,
            view: View::new(limits),
            state: vec![RowState::Absent; limits.entities],
            dirty: vec![0; limits.entities],
            in_flight_mask: vec![0; limits.entities],
            players: Vec::new(),
            events: EventQueue::default(),
            control: control::Client::default(),
            control_probe: [(1.0, 0); control::SLOTS],
            packet_bytes: DEFAULT_PACKET_BYTES,
            every: 1,
            next_sequence: 0,
            sent: VecDeque::new(),
            have_received: false,
            received: 0,
            received_mask: 0,
            peer_tick: 0,
            peer_input: 0,
        }
    }

    pub fn row(&self, slot: usize) -> RowState {
        self.state[slot]
    }

    pub fn dirty(&self, slot: usize) -> u32 {
        self.dirty[slot]
    }

    /// Packets sent and not yet settled.
    pub fn in_flight(&self) -> usize {
        self.sent.len()
    }

    /// Records that the machine's packet `sequence` arrived.
    fn note_received(&mut self, sequence: u16) {
        if !self.have_received {
            self.have_received = true;
            self.received = sequence;
            self.received_mask = 0;
            return;
        }
        let ahead = sequence.wrapping_sub(self.received);
        if ahead != 0 && ahead < 0x8000 {
            // The old newest becomes the bit `ahead - 1`.
            let shifted = self.received_mask.checked_shl(u32::from(ahead)).unwrap_or(0);
            let old = if ahead <= 32 { 1u32 << (ahead - 1) } else { 0 };
            self.received_mask = shifted | old;
            self.received = sequence;
        } else {
            let back = self.received.wrapping_sub(sequence);
            if (1..=32).contains(&back) {
                self.received_mask |= 1 << (back - 1);
            }
        }
    }
}

/// A packet for one machine.
#[derive(Clone, Debug, PartialEq)]
pub struct Packet {
    pub machine: usize,
    pub header: Header,
    /// Bits of `body` in use.
    pub bits: u32,
    pub body: Vec<u8>,
}

impl Packet {
    /// The datagram: the header, then the body's bytes.
    pub fn to_wire(&self) -> Vec<u8> {
        let mut w = BitWriter::new();
        self.header.write(&mut w);
        let mut out = w.finish();
        out.extend_from_slice(&self.body[..(self.bits as usize).div_ceil(8)]);
        out
    }

    /// Reads a datagram into its header and body.
    pub fn from_wire(bytes: &[u8]) -> Result<(Header, Vec<u8>), Truncated> {
        let mut r = BitReader::new(bytes);
        let header = Header::read(&mut r)?;
        Ok((header, bytes[(Header::BITS / 8) as usize..].to_vec()))
    }
}

/// The layer.
pub struct Replicator {
    limits: NetLimits,
    tuning: NetTuning,
    entries: Vec<Option<Entry>>,
    salts: Vec<u8>,
    machines: Vec<Machine>,
}

impl Replicator {
    /// A layer of `limits`' size. A host setting that is on and not built
    /// panics by name; so does a table past what an id can name.
    pub fn new(limits: NetLimits, tuning: NetTuning, settings: HostSettings) -> Self {
        settings.require_built();
        assert!(
            limits.entities <= ID_ROWS,
            "sim-net: {} entity rows; an entity id names {ID_ROWS} (its index is 28 bits)",
            limits.entities
        );
        Self {
            limits,
            tuning,
            entries: vec![None; limits.entities],
            salts: vec![0; limits.entities],
            machines: Vec::new(),
        }
    }

    pub fn limits(&self) -> &NetLimits {
        &self.limits
    }

    pub fn machine(&self, index: usize) -> &Machine {
        &self.machines[index]
    }

    pub fn machine_mut(&mut self, index: usize) -> &mut Machine {
        &mut self.machines[index]
    }

    pub fn entry(&self, slot: usize) -> Option<&Entry> {
        self.entries[slot].as_ref()
    }

    /// The entity `id` names, if it is still the row's.
    pub fn find(&self, id: u32) -> Option<&Entry> {
        let slot = slot_of(id);
        self.entries.get(slot)?.as_ref().filter(|e| e.id == id)
    }

    /// Joins a machine; reuses the index of one that left. Panics past
    /// `limits.machines`.
    pub fn add_machine(&mut self) -> usize {
        if let Some(i) = self.machines.iter().position(|m| !m.active) {
            self.machines[i] = Machine::new(&self.limits);
            return i;
        }
        assert!(
            self.machines.len() < self.limits.machines,
            "sim-net: a session of {} machines is full (NetLimits::machines)",
            self.limits.machines
        );
        self.machines.push(Machine::new(&self.limits));
        self.machines.len() - 1
    }

    /// A machine leaves: its rows are forgotten and no packet is built.
    pub fn drop_machine(&mut self, index: usize) {
        self.machines[index].active = false;
    }

    /// The players a machine plays (the relevance test's viewers). Panics
    /// past `limits.players`.
    pub fn set_players(&mut self, machine: usize, players: Vec<ViewerPlayer>) {
        assert!(
            players.len() <= self.limits.players,
            "sim-net: {} players on one machine, past NetLimits::players {}",
            players.len(),
            self.limits.players
        );
        self.machines[machine].players = players;
    }

    /// Adds an entity of type `kind`; every field of it is dirty on every
    /// machine. Panics when the table is full.
    pub fn create_entity(&mut self, kind: u16, parent: Option<u32>, target: Target, driven: bool) -> u32 {
        assert!(
            usize::from(kind) < crate::tuning::ENTITY_TYPES,
            "sim-net: entity type {kind} (retail has {})",
            crate::tuning::ENTITY_TYPES
        );
        let slot = self
            .entries
            .iter()
            .position(Option::is_none)
            .unwrap_or_else(|| panic!("sim-net: the entity table is full ({} rows, NetLimits::entities)", self.limits.entities));
        let salt = self.salts[slot] % 15 + 1;
        self.salts[slot] = salt;
        let id = u32::from(salt) << 28 | slot as u32;
        let target = Target { handle: id, place: target.place };
        self.entries[slot] =
            Some(Entry { id, kind, parent: parent.unwrap_or(NO_ENTITY), target, driven, deleted: false, head: false, member: false });
        for m in &mut self.machines {
            m.state[slot] = RowState::Absent;
            m.dirty[slot] = FULL;
            m.in_flight_mask[slot] = 0;
            m.view.rows[slot] = Default::default();
        }
        id
    }

    /// Adds a group of entities created and deleted together (retail's
    /// chain, `0x894c0`): `members[0]` is the head, and each member's parent
    /// is the next one. Returns the ids in order. A group holds 2 to 5.
    pub fn create_group(&mut self, members: &[(u16, Target, bool)]) -> Vec<u32> {
        assert!(
            (2..=5).contains(&members.len()),
            "sim-net: a group of {} entities (retail's count field holds 2 to 5)",
            members.len()
        );
        let mut ids = vec![NO_ENTITY; members.len()];
        for i in (0..members.len()).rev() {
            let (kind, target, driven) = members[i];
            let parent = ids.get(i + 1).copied().filter(|&p| p != NO_ENTITY);
            ids[i] = self.create_entity(kind, parent, target, driven);
            let slot = slot_of(ids[i]);
            let e = self.entries[slot].as_mut().expect("the entity was just created");
            e.head = i == 0;
            e.member = i != 0;
        }
        ids
    }

    /// Marks an entity deleted: each machine that has it is sent the
    /// deletion, and the row is freed once none does. A group is deleted by
    /// its head, with every member.
    pub fn delete_entity(&mut self, id: u32) {
        let slot = slot_of(id);
        let e = self.entries[slot]
            .as_mut()
            .filter(|e| e.id == id)
            .unwrap_or_else(|| panic!("sim-net: delete of entity {id:#x}, which is not in the table"));
        assert!(!e.member, "sim-net: delete of entity {id:#x}, a member of a group: the group goes by its head");
        e.deleted = true;
        let (mut next, head) = (e.parent, e.head);
        while head && next != NO_ENTITY {
            let m = self.entries[slot_of(next)]
                .as_mut()
                .filter(|m| m.id == next)
                .unwrap_or_else(|| panic!("sim-net: the group of entity {id:#x} names {next:#x}, which is not in the table"));
            m.deleted = true;
            next = m.parent;
        }
    }

    /// An entity's place and driver this tick.
    pub fn set_state(&mut self, id: u32, place: Option<Place>, driven: bool) {
        let slot = slot_of(id);
        let e = self.entries[slot]
            .as_mut()
            .filter(|e| e.id == id)
            .unwrap_or_else(|| panic!("sim-net: state of entity {id:#x}, which is not in the table"));
        e.target.place = place;
        e.driven = driven;
    }

    /// Fields of an entity changed.
    pub fn mark_dirty(&mut self, id: u32, mask: u32) {
        let slot = slot_of(id);
        assert!(self.find(id).is_some(), "sim-net: dirty fields of entity {id:#x}, which is not in the table");
        for m in &mut self.machines {
            m.dirty[slot] |= mask;
        }
    }

    /// Queues an event for every machine. Retail's priority decides, per
    /// machine, when it goes.
    pub fn queue_event(&mut self, event: &NetEvent, now: i32) {
        for m in self.machines.iter_mut().filter(|m| m.active) {
            m.events.push(event.clone(), now);
        }
    }

    /// A packet from a machine arrived: it settles what the packets it
    /// acknowledges carried, and what it passed over is taken as lost.
    pub fn receive(&mut self, machine: usize, h: &Header) {
        let m = &mut self.machines[machine];
        m.note_received(h.sequence);
        m.peer_tick = h.tick;
        m.peer_input = h.input;
        let mut keep = VecDeque::new();
        while let Some(s) = m.sent.pop_front() {
            let behind = h.ack.wrapping_sub(s.sequence);
            if h.acks(s.sequence) {
                settle(m, &s, true);
            } else if behind != 0 && behind < 0x8000 {
                settle(m, &s, false);
            } else {
                keep.push_back(s);
            }
        }
        m.sent = keep;
    }

    /// One tick: a packet for each machine that is due one and has
    /// something to carry. `now` is the host clock in ms.
    pub fn step(&mut self, tick: u32, now: i32, bodies: &mut impl Bodies) -> Vec<Packet> {
        let Self { tuning, entries, machines, limits, .. } = self;
        let wire = IdWire::of(limits);
        let mut out = Vec::new();
        for (index, m) in machines.iter_mut().enumerate() {
            if !m.active || m.every == 0 || tick % m.every != 0 {
                continue;
            }
            m.events.expire(now);
            if let Some(p) = build(&*tuning, &entries[..], wire, index, m, tick, now, bodies) {
                out.push(p);
            }
        }
        // A deleted entity is freed once no machine holds it.
        for slot in 0..entries.len() {
            let gone = entries[slot]
                .as_ref()
                .is_some_and(|e| e.deleted && machines.iter().all(|m| !m.active || m.state[slot] == RowState::Absent));
            if gone {
                entries[slot] = None;
            }
        }
        out
    }
}

/// A packet's effects confirmed or lost.
fn settle(m: &mut Machine, s: &Sent, arrived: bool) {
    for fx in &s.effects {
        match *fx {
            Effect::Created { id } => {
                if m.state[slot_of(id)] == RowState::Creating {
                    m.state[slot_of(id)] = if arrived { RowState::Live } else { RowState::Absent };
                }
            }
            Effect::Deleted { id } => {
                if m.state[slot_of(id)] == RowState::Deleting {
                    m.state[slot_of(id)] = if arrived { RowState::Absent } else { RowState::Live };
                }
            }
            Effect::Updated { id, mask } => {
                let slot = slot_of(id);
                m.in_flight_mask[slot] &= !mask;
                if !arrived {
                    m.dirty[slot] |= mask;
                }
            }
        }
    }
    for &serial in &s.events {
        if arrived {
            m.events.ack(serial);
        } else {
            m.events.lost(serial);
        }
    }
}

/// `0xabac0` for an entry on one machine.
fn entry_priority(t: &NetTuning, m: &Machine, slot: usize, e: &Entry, now: i32) -> Priority {
    let row = m.view.rows[slot];
    priority(
        t,
        &Sending {
            kind: e.kind,
            target: e.target,
            flags: row.flags,
            last_sent: row.last_sent,
            viewer: &m.players,
            driven: e.driven,
        },
        now,
    )
}

/// The entry and the parents the machine lacks, own first (`0x89d20`, as
/// tag 3 walks them). A group's head takes every member, whatever the
/// machine holds.
fn chain(entries: &[Option<Entry>], m: &Machine, slot: usize) -> Vec<usize> {
    let mut out = vec![slot];
    let mut at = slot;
    let group = entries[slot].as_ref().is_some_and(|e| e.head);
    while let Some(e) = entries[at].as_ref() {
        if e.parent == NO_ENTITY {
            break;
        }
        let p = slot_of(e.parent);
        let lacks = matches!(entries[p].as_ref(), Some(pe) if pe.id == e.parent) && (group || m.state[p] == RowState::Absent);
        if !lacks {
            break;
        }
        assert!(out.len() < 5, "sim-net: an entity with {} parents the machine lacks (retail's count field holds 2 to 5)", out.len());
        out.push(p);
        at = p;
    }
    out
}

/// The manager's calls (`0x98150` makes them), answered from `0xabac0` on the
/// entity's last known place and the bridge's body estimates.
struct Oracle<'a, B> {
    t: &'a NetTuning,
    entries: &'a [Option<Entry>],
    m: &'a Machine,
    now: i32,
    bodies: &'a B,
    wire: IdWire,
}

impl<B: Bodies> fill::Manager for Oracle<'_, B> {
    fn id_bits(&self) -> u32 {
        self.wire.bits()
    }

    fn create(&mut self, row: usize, _dirty: u32) -> (f32, u32) {
        let Some(e) = self.entries[row].as_ref() else { return (0.0, 0) };
        (entry_priority(self.t, self.m, row, e, self.now).value, self.bodies.estimate(e.id, false))
    }

    fn update(&mut self, row: usize, _dirty: u32, _in_flight: u32) -> (f32, u32) {
        let Some(e) = self.entries[row].as_ref() else { return (0.0, 0) };
        (entry_priority(self.t, self.m, row, e, self.now).value, self.bodies.estimate(e.id, true))
    }

    fn delete(&mut self, row: usize) -> f32 {
        self.entries[row].as_ref().map_or(0.0, |e| entry_priority(self.t, self.m, row, e, self.now).value)
    }

    fn chain(&mut self, row: usize) -> Vec<usize> {
        chain(self.entries, self.m, row)
    }
}

/// The rows as retail's state numbers: an entity deleted before the machine
/// had it is no row.
fn facts(entries: &[Option<Entry>], m: &Machine) -> (Vec<fill::RowFacts>, Vec<fill::TableFlags>, Vec<usize>) {
    let mut rows = vec![fill::RowFacts::default(); entries.len()];
    let mut flags = vec![fill::TableFlags::default(); entries.len()];
    let mut order = Vec::new();
    for (slot, entry) in entries.iter().enumerate() {
        let Some(e) = entry else { continue };
        let state = match m.state[slot] {
            RowState::Absent if e.deleted => 0,
            RowState::Absent => 1,
            RowState::Creating => 2,
            RowState::Live => 3,
            RowState::Deleting => 4,
        };
        rows[slot] = fill::RowFacts { id: e.id, state, dirty: m.dirty[slot], in_flight: m.in_flight_mask[slot] };
        flags[slot] = fill::TableFlags {
            multi: e.head || (state == 1 && chain(entries, m, slot).len() > 1),
            suppressed: e.member,
            delete_here: e.deleted,
        };
        if state != 0 {
            order.push(slot);
        }
    }
    (rows, flags, order)
}

/// `0x98150` over the entities, then the events: the candidates of one
/// machine.
fn gather(t: &NetTuning, entries: &[Option<Entry>], wire: IdWire, m: &Machine, now: i32, bodies: &impl Bodies) -> Vec<Candidate> {
    let (rows, flags, order) = facts(entries, m);
    let mut oracle = Oracle { t, entries, m, now, bodies, wire };
    let mut out = fill::fill(&rows, &flags, &order, CLIENT_ENTITIES, candidate::MAX_CANDIDATES, &mut oracle);
    for (index, pending) in m.events.waiting() {
        let mut targets = Vec::new();
        let mut ready = true;
        for &id in &pending.event.entities {
            let slot = slot_of(id);
            match entries.get(slot).and_then(Option::as_ref).filter(|e| e.id == id) {
                Some(e) => {
                    ready &= m.state[slot] == RowState::Live;
                    targets.push(e.target);
                }
                None => ready = false,
            }
        }
        let send = EventSend { kind: pending.event.kind, targets: &targets, ready };
        if let Some(value) = event_priority(t, &send, &m.players) {
            out.push(Candidate {
                client: CLIENT_EVENTS,
                priority: Priority { value, relevance: -1.0, period: -1 },
                bits: pending.event.bits(),
                tag: Tag::Create,
                slot: index,
            });
        }
    }
    let mut probe = Probe(&m.control_probe);
    for g in m.control.gather(&mut probe, candidate::MAX_CANDIDATES.saturating_sub(out.len()), now, &t.control) {
        out.push(Candidate {
            client: CLIENT_CONTROL,
            priority: Priority { value: g.priority, relevance: -1.0, period: -1 },
            bits: g.bits,
            tag: Tag::Create,
            slot: g.slot,
        });
    }
    out
}

/// The control client's manager: the answers the bridge set.
struct Probe<'a>(&'a [(f32, i32); control::SLOTS]);

impl control::Manager for Probe<'_> {
    fn probe(&mut self, slot: usize) -> (f32, i32) {
        self.0[slot]
    }
}

/// `0x99640` for one machine: the entity manager's row for `id` may be sent
/// when it holds the id and, being allocated (table flag 4, set by `0x89cc0`),
/// is live on the machine (row state 3) and not marked for deletion (flag 2).
fn row_gate<'a>(entries: &'a [Option<Entry>], state: &'a [RowState]) -> impl Fn(u32) -> bool + 'a {
    move |id| {
        let slot = slot_of(id);
        let Some(e) = entries.get(slot).and_then(Option::as_ref) else { return false };
        let row = match state[slot] {
            RowState::Absent => 1,
            RowState::Creating => 2,
            RowState::Live => 3,
            RowState::Deleting => 4,
        };
        row_allows(id, e.id, 4 | if e.deleted { 2 } else { 0 }, row)
    }
}

/// The writers' view of the host's rows for one machine.
struct Rows<'a, B> {
    wire: IdWire,
    entries: &'a [Option<Entry>],
    state: &'a mut [RowState],
    dirty: &'a [u32],
    bodies: &'a mut B,
}

impl<B: Bodies> tags::Entities for Rows<'_, B> {
    fn row_id(&self, slot: usize) -> u32 {
        self.entries[slot].as_ref().map_or(NO_ENTITY, |e| e.id)
    }

    fn dirty(&self, index: usize) -> u32 {
        self.dirty[index]
    }

    fn parent(&self, id: u32) -> u32 {
        let slot = slot_of(id);
        let Some(e) = self.entries[slot].as_ref().filter(|e| e.id == id) else { return NO_ENTITY };
        if e.parent == NO_ENTITY {
            return NO_ENTITY;
        }
        if e.head || e.member {
            return e.parent;
        }
        let p = slot_of(e.parent);
        let lacks = matches!(self.entries[p].as_ref(), Some(pe) if pe.id == e.parent) && self.state[p] == RowState::Absent;
        if lacks { e.parent } else { NO_ENTITY }
    }

    fn wire(&self) -> IdWire {
        self.wire
    }

    fn create_body(&mut self, id: u32, dirty: u32, context: u32, w: &mut Stream, reserve: i32, written: &mut u32) -> bool {
        let gate = row_gate(self.entries, self.state);
        self.bodies.create_body_gated(id, dirty, context, w, reserve, written, &gate)
    }

    fn update_body(&mut self, id: u32, dirty: u32, context: u32, w: &mut Stream, reserve: i32, written: &mut u32) -> bool {
        let gate = row_gate(self.entries, self.state);
        self.bodies.update_body_gated(id, dirty, context, w, reserve, written, &gate)
    }
}

/// `0x97ab0` for one machine: gather, order, write what fits, close the
/// body, stamp the header.
#[allow(clippy::too_many_arguments)]
fn build(
    t: &NetTuning,
    entries: &[Option<Entry>],
    wire: IdWire,
    index: usize,
    m: &mut Machine,
    tick: u32,
    now: i32,
    bodies: &mut impl Bodies,
) -> Option<Packet> {
    let mut all = gather(t, entries, wire, m, now, &*bodies);
    if all.is_empty() {
        return None;
    }
    let mut w = Stream::writer(m.packet_bytes);
    let left = w.remaining() - RESERVE;
    let mut effects: Vec<Effect> = Vec::new();
    let mut events: Vec<u64> = Vec::new();
    let mut controls = 0usize;
    {
        let mut rows = Rows { wire, entries, state: &mut m.state, dirty: &m.dirty, bodies };
        let queue = &m.events;
        let control_client = &mut m.control;
        let _ = candidate::select(&mut all, left, |c, _| {
            let before = w.pos;
            if c.client == CLIENT_CONTROL {
                let space = rows.bodies.space().unwrap_or_else(|| {
                    panic!("sim-net: the control client has slot {} to write and the bodies give no position grid", c.slot)
                });
                w.push_marker();
                w.write_bits(TAG_CONTROL, TAG_BITS);
                match control_client.write_slot(c.slot, &mut w, RESERVE, space, now) {
                    Ok(true) => {
                        w.pop_marker();
                        controls += 1;
                    }
                    Ok(false) => {
                        w.rollback();
                        return None;
                    }
                    Err(refusal) => panic!("sim-net: control slot {}: {refusal:?}", c.slot),
                }
            } else if c.client == CLIENT_EVENTS {
                let pending = queue.get(c.slot)?;
                w.push_marker();
                w.write_bits(TAG_EVENT, TAG_BITS);
                w.write_bits(u32::from(pending.event.kind), EVENT_KIND_BITS);
                w.write_raw(pending.event.payload(), pending.event.payload_bits());
                if w.remaining() >= RESERVE {
                    w.pop_marker();
                    events.push(pending.serial);
                } else {
                    w.rollback();
                    return None;
                }
            } else {
                // An earlier write in this packet may have moved the row.
                let row = rows.state[c.slot];
                let due = match c.tag {
                    Tag::Create | Tag::CreateWithParents => row == RowState::Absent,
                    Tag::Delete | Tag::DeleteWithParents | Tag::Update => row == RowState::Live,
                };
                if !due {
                    return None;
                }
                // Its parents may have been created since the gather.
                let tag = if c.tag == Tag::CreateWithParents && rows.parent(rows.row_id(c.slot)) == NO_ENTITY {
                    Tag::Create
                } else {
                    c.tag
                };
                let fx = tags::write(tag, &mut rows, c.slot, 0, &mut w, RESERVE)?;
                for f in &fx {
                    match *f {
                        Effect::Created { id } => rows.state[slot_of(id)] = RowState::Creating,
                        Effect::Deleted { id } => rows.state[slot_of(id)] = RowState::Deleting,
                        Effect::Updated { .. } => {}
                    }
                }
                effects.extend(fx);
            }
            Some(w.pos - before)
        });
    }
    if effects.is_empty() && events.is_empty() && controls == 0 {
        return None;
    }
    w.write_bits(TAG_END, TAG_BITS);
    let sequence = m.next_sequence;
    m.next_sequence = m.next_sequence.wrapping_add(1);
    for fx in &effects {
        match *fx {
            Effect::Created { id } => {
                m.state[slot_of(id)] = RowState::Creating;
                m.view.sent(&[slot_of(id)], now);
            }
            Effect::Deleted { id } => m.state[slot_of(id)] = RowState::Deleting,
            Effect::Updated { id, mask } => {
                let slot = slot_of(id);
                m.dirty[slot] &= !mask;
                m.in_flight_mask[slot] |= mask;
                m.view.sent(&[slot], now);
            }
        }
    }
    for &serial in &events {
        m.events.mark_sent(serial, sequence);
    }
    m.sent.push_back(Sent { sequence, effects, events });
    let header = Header { sequence, ack: m.received, ack_mask: m.received_mask, tick, input: m.peer_input };
    Some(Packet { machine: index, header, bits: w.pos as u32, body: w.bytes().to_vec() })
}

#[cfg(test)]
mod tests;
