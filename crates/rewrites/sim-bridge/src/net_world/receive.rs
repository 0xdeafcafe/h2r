//! The receive side's apply of a state record to a unit
//! ([`sim_net::apply`]) over the objects store: `0x82980`'s object facts,
//! the entity lookup `0xa58d0` and the facts of the decision `0xa9f70`.
//! The applier `0xaa260` (the set `0xaab40`, the blend `0xaaca0`) and the
//! decision's ray test are the [`ReceiveEnv`]'s; each has a
//! `logging::gap!` answer in [`NoReceiveEnv`] (a kept transform needs
//! nothing and is not a gap).

use std::collections::HashMap;

use sim_net::apply::{NONE, Receiver, Seen};
use sim_net::control::StateRecord;
use sim_net::correction::{Facts, Mode, Pass};
use sim_objects::{ObjectCore, ObjectRecord, ObjectTable};

const PARENT: usize = 0x14;
const PLAYER: usize = 0x13c;
const FLAGS: usize = 0x134;
const SEAT_FLAGS: usize = 0x10a;
const DRIVER: usize = 0x248;

/// What the stores do not hold of the decision and its applier.
pub trait ReceiveEnv {
    /// `0xaa970`: the object is driven by a controller on this machine.
    fn driven_here(&self, object: u32) -> bool;
    /// The session byte `0x4e6948 + 0xc` is 4.
    fn session_mode_4(&self) -> bool;
    /// The ray test at the end of `0xa9f70`.
    fn blocked(&mut self, object: u32) -> bool;
    /// `0xaa260` for a [`Mode::Set`] or [`Mode::Blend`] (a [`Mode::Keep`]
    /// drops the update and is not asked).
    fn apply(&mut self, object: u32, mode: Mode, record: &StateRecord);
}

/// The environment of a world that has given none.
pub struct NoReceiveEnv;

impl ReceiveEnv for NoReceiveEnv {
    fn driven_here(&self, object: u32) -> bool {
        logging::gap!(
            false,
            "sim-net bridge: whether a controller on this machine drives the object {object:#x} (0xaa970) is read by the state apply and no `ReceiveEnv` was given"
        )
    }
    fn session_mode_4(&self) -> bool {
        logging::gap!(true, "sim-net bridge: the session byte (0x4e6948 + 0xc) is read by the state apply's decision (0xa9f70) and no `ReceiveEnv` was given")
    }
    fn blocked(&mut self, object: u32) -> bool {
        logging::gap!(false, "sim-net bridge: the ray test of the object {object:#x} (end of 0xa9f70) is read by the state apply and no `ReceiveEnv` was given")
    }
    fn apply(&mut self, object: u32, mode: Mode, _: &StateRecord) {
        logging::gap!(
            (),
            "sim-net bridge: the applier (0xaa260: the set 0xaab40, the blend 0xaaca0) of mode {mode:?} for the object {object:#x} is not ported; the update is dropped"
        )
    }
}

/// [`Receiver`] over the objects store.
pub struct WorldReceiver<'a> {
    pub objects: &'a ObjectTable,
    /// Entity id to object handle.
    pub by_entity: &'a HashMap<u32, u32>,
    pub env: &'a mut dyn ReceiveEnv,
}

fn record(objects: &ObjectTable, object: u32) -> Option<&ObjectRecord> {
    Some(objects.at_slot_of(object)?.1)
}

impl Receiver for WorldReceiver<'_> {
    fn tied(&mut self, handle: u32) -> u32 {
        self.by_entity.get(&handle).copied().unwrap_or(NONE)
    }

    fn seen(&self, object: u32) -> Option<Seen> {
        let rec = record(self.objects, object)?;
        // The fields past the core are a unit's (types 0 and 1).
        if rec.kind >= 2 {
            return Some(Seen { kind: rec.kind, player: NONE, flag: false, driver: NONE, parent: rec.body_u32(PARENT) });
        }
        Some(Seen {
            kind: rec.kind,
            player: rec.body_u32(PLAYER),
            flag: rec.body_u8(SEAT_FLAGS) >> 2 & 1 != 0,
            driver: rec.body_u32(DRIVER),
            parent: rec.body_u32(PARENT),
        })
    }

    fn facts(&self, object: u32, host: [f32; 3]) -> Facts {
        let rec = record(self.objects, object)
            .unwrap_or_else(|| panic!("sim-net bridge: the object {object:#x} the state apply decides on is not in the store"));
        let own = rec.field(ObjectCore::POSITION);
        Facts {
            pass: Pass::Other,
            kind: rec.kind,
            flags: rec.body_u32(FLAGS),
            local: self.env.driven_here(object),
            unattached: rec.body_u32(PARENT) == NONE,
            slot_kind: rec.kind,
            delta: Some([host[0] - own[0], host[1] - own[1], host[2] - own[2]]),
            session_mode_4: self.env.session_mode_4(),
        }
    }

    fn blocked(&mut self, object: u32) -> bool {
        self.env.blocked(object)
    }

    fn apply(&mut self, object: u32, mode: Mode, record: &StateRecord) {
        if mode != Mode::Keep {
            self.env.apply(object, mode, record);
        }
    }
}
