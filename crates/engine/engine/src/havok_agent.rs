//! A collision agent's destruction, inline (docs/engine/sim-havok/havok-integrate.md, "Island bookkeeping"):
//! what `0x30ed40` does when two islands hold a record for the same pair. The record in the second
//! list is dropped by `agent->vt[+0x14]()` and then `manager->vt[+0x10]()`, with `manager` the word
//! at `agent + 8` read first. Nothing here is a callout of its own: the guest calls the destroy makes
//! are the heap's free (`[0x480118]->vt[+0x14](storage, bytes, class)`, [`Callee::LifoGrow`]) and the
//! append to the world's deferred list (`0x30cd50`, whose regrowth is an [`ArrayOp`]); both come back
//! as [`Item`]s in retail's order, after the destroy's own memory effects are made.
//!
//! The agent's `vt[+0x14]` is one of fourteen functions across the thirty-nine agent tables
//! (`0x412988` to `0x412fd0`, `0x412290`, `0x41357c`; docs/engine/sim-havok/havok-step.md, "Collision agents"):
//!
//! | Function | Tables | What it destroys |
//! |---|---|---|
//! | `0x2ecc60` | `0x412988`, `0x4129a8`, `0x412ba4`, `0x412bc4` | the child at `+0x0c` |
//! | `0x2e6d40` | `0x4129dc`, `0x412a30` | the child at `+0x0c`, then the one at `+0x10` when set (cleared) |
//! | `0x2ebc50` | `0x412a54`, `0x412a74`, `0x412b60`, `0x412b80` | the children at `+4` of each eight-byte entry of the array `+0x0c` (count `+0x10`) |
//! | `0x2e90b0` | `0x412a98`, `0x412adc`, `0x412b08`, `0x412b28`, `0x412f5c`, `0x412f7c`, `0x412fb0`, `0x412fd0` | the child at `+8` of each twelve-byte entry of the array `+0x0c` (count `+0x10`), when set |
//! | `0x2ed770` | `0x412be4` | the type `0x16` shapes' detach `vt[+0x2c]` `0x1eb2a0` ([`phantom_leave`]) |
//! | `0x2eda00` | `0x412c08`, `0x412c28` | the children of the pointer array `+0x0c` (count `+0x10`) |
//! | `0x2ee2b0` | `0x412c48`, `0x412290` | `0x3029d0`: each point of the array `+0x30` (count `+0x18`, records of `0x30` bytes, last first) leaves the manager by its half at `+0x1c` |
//! | `0x2ef220` | `0x412c90` | the halves of the six-byte entries from `+0x34` (count `+0x64`) leave the manager |
//! | `0x2f0070` | `0x412d48`, `0x412d68`, `0x412cf4`, `0x412d14`, `0x412da0`, `0x412dc0` | the half at `+0x0c` leaves the manager unless it is `0xffff` |
//! | `0x2f2870` | `0x412e24`, `0x412e44`, `0x412df0` | three halves from `+0x0c` |
//! | `0x2f7ae0` | `0x412e94`, `0x412eb4` | eight halves from `+0x1c` |
//! | `0x2f8970` | `0x412f14`, `0x412f34` | the halves of the four-byte entries of the array `+0x0c` (count `+0x10`) whose first byte is set |
//! | `0x2ef940` | `0x412cc0` | the half at `+0x0c`, which is then cleared |
//! | `0x175f40` | `0x41357c` | nothing (a bare `ret`; the shared empty agent is not deleted) |
//!
//! Each but the last ends with the agent's own `vt[0](1)`, a deleting destructor (eleven functions,
//! one body each: [`delete_agent`]) that gives the array `+0x0c` back to the heap (a capacity word at
//! `+0x14` with its top bit clear, element 4, 8 or 12 bytes) and then the agent itself (`u16` at `+4`
//! bytes, class `0x1a`). A half leaves the manager through its `vt[+8]` `0x318e60`
//! (`sim_havok::halo::removal::remove`, a journal over the guest's words with Halo's removal listener
//! inline). The manager's own `vt[+0x10]` `0x318a80` is `manager->vt[0](1)`, `0x319190`: the contact
//! manager's destructor ([`delete_manager`]).
//!
//! A table or function not listed here is a named stop, and so is a listener the removal does not
//! transcribe: there is no lifted entry to go to.

use std::collections::BTreeMap;

use guest_layout::memory::{GuestMemory, MemFault};
use sim_havok::halo::calls::Halo;
use sim_havok::halo::{process, removal};
use sim_havok::{convex, sphere};
use sim_havok::jacobian::Fpu;
use sim_havok::mem::{Journal, Words};

use crate::havok_shell::{MXCSR_MASKS, X87_CONTROL, pending_kept};

type R<T> = Result<T, MemFault>;

/// The class tag of the agents' blocks, the arrays' blocks and the contact manager's.
const CLASS_AGENT: u32 = 0x1a;
const CLASS_ARRAY: u32 = 0x12;
const CLASS_MANAGER: u32 = 0x1d;
/// The base object's table, which every destructor leaves in the object's first word.
const BASE_TABLE: u32 = 0x0045_2c30;
/// The contact manager's table, then the constraint part's three.
const CONTACT_TABLE: u32 = 0x0041_5074;
const CONSTRAINT_TABLE: u32 = 0x0041_5360;
const CONSTRAINT_TABLE_2: u32 = 0x0041_5350;
const CONSTRAINT_TABLE_3: u32 = 0x0041_5340;
const BASE_TABLE_PRE: u32 = 0x0045_2c1c;
const BV_TREE_TABLE: u32 = 0x0041_2a98;

/// The agent's `vt[+0x14]` functions.
const CHILD: u32 = 0x002e_cc60;
const CHILDREN_TWO: u32 = 0x002e_6d40;
const CHILDREN_EIGHT: u32 = 0x002e_bc50;
const CHILDREN_TWELVE: u32 = 0x002e_90b0;
const SHAPE_DETACH: u32 = 0x002e_d770;
const CHILDREN_POINTERS: u32 = 0x002e_da00;
const CONVEX: u32 = 0x002e_e2b0;
const SIX_BYTE: u32 = 0x002e_f220;
const ONE_HALF: u32 = 0x002f_0070;
const THREE_HALVES: u32 = 0x002f_2870;
const EIGHT_HALVES: u32 = 0x002f_7ae0;
const FLAGGED_HALVES: u32 = 0x002f_8970;
const CLEARED_HALF: u32 = 0x002e_f940;
const EMPTY: u32 = 0x0017_5f40;

/// The type `0x16` shape's `vt[+0x2c]` (`0x455f8c`), the phantom callback's leave.
const PHANTOM_LEAVE: u32 = 0x001e_b2a0;
/// The datum arrays' base words `[0x51e9b8]` (records of `0xa0`), `[0x4e0300]` (records of `12`) and
/// `[0x4e3b44]` (tag instances of `16`), each with its data at `+0x44` (`+8` for the last's).
const DATA_A: u32 = 0x0051_e9b8;
const DATA_B: u32 = 0x004e_0300;
const DATA_TAGS: u32 = 0x004e_3b44;

/// The deleting destructors: `vt[0]` of the agent tables, each a body then the free.
const DELETE_BASE: u32 = 0x002f_4380;
const DELETE_EIGHT: [u32; 4] = [0x002e_8e60, 0x002e_8f80, 0x002e_ca20, 0x002e_cb40];
const DELETE_TWELVE: [u32; 2] = [0x002e_95a0, 0x002f_b8e0];
const DELETE_FOUR: [u32; 4] = [0x002e_e070, 0x002e_e190, 0x002f_9500, 0x002f_9620];

/// The contact manager's slots: `vt[+8]` removes a half, `vt[+0x10]` deletes the manager.
const MANAGER_REMOVE: u32 = 0x0031_8e60;
const MANAGER_RELEASE: u32 = 0x0031_8a80;
/// The contact manager's deleting destructor, `vt[0]`.
const MANAGER_DELETE: u32 = 0x0031_9190;

/// Where in the shell's frame the removal's event and `out` byte sit: `esp` of the call, so the event is
/// `0x14` bytes below it and the byte `4` above.
pub const SCRATCH_BYTES: u32 = 0x20;

/// One guest call a destroy owes, in retail's order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// `[0x480118]->vt[+0x14](storage, bytes, class)`: a block back to the heap.
    Free { storage: u32, bytes: u32, class: u32 },
    /// `0x30cd50(world; entity)` after the entity's count went up: it joins the world's deferred array
    /// (`+0x114`, count `+0x118`, capacity `+0x11c`), regrown by `0x2d91d0` when full.
    Defer { world: u32, entity: u32 },
}

/// The guest's words, for the removal's journal.
struct GuestWords<'a>(&'a dyn GuestMemory);

impl Words for GuestWords<'_> {
    fn get(&self, addr: u32) -> Option<u32> {
        self.0.u32(addr).ok()
    }
}

/// Commit both pose updates before the next agent observes the sweep.
pub(super) fn retime(m: &mut dyn GuestMemory, motion: u32, fraction: u32, step: u32) -> R<()> {
    let words = GuestWords(m);
    let mut journal = Journal::new(&words);
    let fpu = Fpu { mxcsr: MXCSR_MASKS, control: X87_CONTROL };
    sim_havok::motion_solve::retime(&mut journal, motion, fraction, step, fpu)
        .unwrap_or_else(|reason| panic!("physics.substep: motion {motion:#x} at fraction {fraction:#x}: {reason:?}"));
    let writes = journal.finish();
    apply(m, writes)
}

/// The two island pair passes call the same process virtual, including
/// the adaptive pass on a collector with no points.
pub(crate) fn process_points(
    m: &mut dyn GuestMemory,
    progress: &mut Option<process::Refresh>,
    manager: u32,
    a: u32,
    b: u32,
    collector: u32,
    event: u32,
) -> R<process::Action> {
    let words = GuestWords(m);
    let mut journal = Journal::new(&words);
    let fpu = Fpu { mxcsr: MXCSR_MASKS, control: X87_CONTROL };
    if progress.is_none() {
        let vt = m.u32(manager)?;
        let target = m.u32(vt.wrapping_add(0xc))?;
        assert_eq!(target, process::PROCESS, "physics.process: unsupported manager {manager:#x}, table {vt:#x}, target {target:#x}");
        *progress = process::begin(&mut journal, manager, a, b, collector)
            .unwrap_or_else(|reason| panic!("physics.process: manager {manager:#x}, collidables {a:#x}/{b:#x}: {reason:x?}"));
    }
    let action = if let Some(refresh) = progress {
        refresh.advance(&mut journal, fpu, event)
            .unwrap_or_else(|reason| panic!("physics.process: {refresh:x?}: {reason:x?}"))
    } else {
        process::Action::Done
    };
    let writes = journal.finish();
    apply(m, writes)?;
    Ok(action)
}

/// The bytes below the convex call's entry `esp` that its frame and its
/// callees' use: the call's `0x230`, the query's penetration solver's
/// `0x3004` and the commit's, as `sim_physics::convex_agent::DEAD_STACK`.
const CONVEX_DEAD_STACK: u32 = 0x1_0000;

/// The convex agent's whole process call `0x2eeb40`
/// (`convex::process_full`): the separated path, the closest-feature
/// query, the manifold's add and refresh, and the manager's add
/// (`0x318c10`) and removal (`0x318e60`) through Halo's ports. `args.esp`
/// is the entry's stack pointer; the frame below it is dead at the
/// return, so its stores are dropped. `false` when the model declines:
/// nothing is written, and the pass makes the guest call, whose arm
/// (`sim_physics::convex_agent`) runs the same model on the same memory
/// and counts the decline by reason.
pub(crate) fn convex_pair(m: &mut dyn GuestMemory, args: convex::Full) -> R<bool> {
    let words = GuestWords(m);
    let mut j = Journal::new(&words);
    let fpu = Fpu { mxcsr: MXCSR_MASKS, control: X87_CONTROL };
    let mut calls = Halo::new(fpu);
    if convex::process_full(&mut j, &args, fpu, &mut calls).is_err() {
        return Ok(false);
    }
    let mut writes = j.finish();
    writes.retain(|&at, _| !(args.esp.saturating_sub(CONVEX_DEAD_STACK)..args.esp).contains(&at));
    apply(m, writes)?;
    Ok(true)
}

/// The sphere agent keeps its ID between frames. A separated pair
/// retires it through the same manager as an agent being destroyed.
pub(crate) fn sphere_pair(m: &mut dyn GuestMemory, args: convex::Full) -> R<Option<u32>> {
    let words = GuestWords(m);
    let mut j = Journal::new(&words);
    let fpu = Fpu { mxcsr: MXCSR_MASKS, control: X87_CONTROL };
    let action = sphere::collide(&mut j, fpu, args)
        .unwrap_or_else(|reason| panic!("physics.spheres: {args:x?}: {reason:x?}"));
    let point = match action {
        sphere::Action::Remove { id } => {
            let manager = m.u32(args.agent.wrapping_add(8))?;
            let target = m.u32(m.u32(manager)?.wrapping_add(8))?;
            assert_eq!(target, MANAGER_REMOVE, "physics.spheres: unsupported remove {target:#x}");
            let frame = (args.esp.wrapping_sub(4) & !15).wrapping_sub(0x30);
            removal::remove(&mut j, fpu, manager, u32::from(id), frame.wrapping_sub(8))
                .unwrap_or_else(|reason| panic!("physics.spheres: manager {manager:#x}, id {id}: {reason:x?}"));
            j.store(args.agent.wrapping_add(0xc), 2, 0xffff).expect("sphere ID was read above");
            None
        }
        sphere::Action::Add { point } => Some(point),
        sphere::Action::Done => None,
    };
    let mut writes = j.finish();
    // Only the removal event lives below the sphere frame.
    writes.retain(|&at, _| !(args.esp.wrapping_sub(0x80)..args.esp).contains(&at));
    apply(m, writes)?;
    Ok(point)
}

pub(crate) fn sphere_added(m: &mut dyn GuestMemory, agent: u32, collector: u32, point: u32, id: u16) -> R<()> {
    let words = GuestWords(m);
    let mut j = Journal::new(&words);
    sphere::added(&mut j, agent, collector, point, id)
        .unwrap_or_else(|reason| panic!("physics.spheres: agent {agent:#x}, point {point:#x}: {reason:x?}"));
    let writes = j.finish();
    apply(m, writes)
}

/// What a destroy is made of: the calls it owes and the `esp` the removal's event sits under.
pub struct Destroy {
    pub items: Vec<Item>,
    scratch: u32,
}

impl Destroy {
    /// A destroy whose removals keep their event in the [`SCRATCH_BYTES`] bytes that end at `esp + 8`
    /// (`esp` is word-aligned).
    pub fn new(esp: u32) -> Self {
        Destroy { items: Vec::new(), scratch: esp }
    }

    fn free(&mut self, storage: u32, bytes: u32, class: u32) {
        self.items.push(Item::Free { storage, bytes, class });
    }
}

/// A record's drop, `0x30ed40` at `0x30eecc`: `agent->vt[+0x14]()` with the manager word `agent + 8` read
/// first, then `manager->vt[+0x10]()`.
pub fn drop_record(m: &mut dyn GuestMemory, d: &mut Destroy, agent: u32) -> R<()> {
    let manager = m.u32(agent.wrapping_add(8))?;
    destroy(m, d, agent)?;
    let table = m.u32(manager)?;
    let target = m.u32(table.wrapping_add(0x10))?;
    if target != MANAGER_RELEASE {
        // A named gap: nothing is written; the call is skipped.
        return logging::gap!(Ok(()), "physics.merge: a contact manager's release virtual is {target:#x}, not {MANAGER_RELEASE:#x}: no lifted fallback; skipped");
    }
    delete_manager(m, d, manager)
}

/// `object->vt[+0x14]()`: an agent's destroy.
fn destroy(m: &mut dyn GuestMemory, d: &mut Destroy, object: u32) -> R<()> {
    let table = m.u32(object)?;
    let target = m.u32(table.wrapping_add(0x14))?;
    match target {
        CHILD => {
            let child = m.u32(object.wrapping_add(0x0c))?;
            destroy(m, d, child)?;
            delete_agent(m, d, object)
        }
        CHILDREN_TWO => {
            let child = m.u32(object.wrapping_add(0x0c))?;
            destroy(m, d, child)?;
            let second = m.u32(object.wrapping_add(0x10))?;
            if second != 0 {
                destroy(m, d, second)?;
                m.set_u32(object.wrapping_add(0x10), 0)?;
            }
            delete_agent(m, d, object)
        }
        CHILDREN_EIGHT => {
            // The count is read again after each destroy.
            let mut i = 0u32;
            if (m.u32(object.wrapping_add(0x10))? as i32) > 0 {
                loop {
                    let array = m.u32(object.wrapping_add(0x0c))?;
                    let child = m.u32(array.wrapping_add(i.wrapping_mul(8)).wrapping_add(4))?;
                    destroy(m, d, child)?;
                    i = i.wrapping_add(1);
                    if (i as i32) >= m.u32(object.wrapping_add(0x10))? as i32 {
                        break;
                    }
                }
            }
            delete_agent(m, d, object)
        }
        CHILDREN_TWELVE => {
            // The end is fixed before the walk.
            let start = m.u32(object.wrapping_add(0x0c))?;
            let count = m.u32(object.wrapping_add(0x10))?;
            let end = start.wrapping_add(count.wrapping_mul(12));
            let mut at = start;
            while at != end {
                let child = m.u32(at.wrapping_add(8))?;
                if child != 0 {
                    destroy(m, d, child)?;
                }
                at = at.wrapping_add(12);
            }
            delete_agent(m, d, object)
        }
        SHAPE_DETACH => {
            // `0x2ed770`: each side of kind `0x16` has its shape leave the pair, `shape->vt[+0x2c](a, b)`
            // with `(a, b)` the two bodies at `+0x0c`, `+0x10` and the second side's reversed.
            let (a, b) = (m.u32(object.wrapping_add(0x0c))?, m.u32(object.wrapping_add(0x10))?);
            if m.u32(object.wrapping_add(0x1c))? == 0x16 {
                let shape = m.u32(object.wrapping_add(0x14))?;
                phantom_leave(m, d, shape, a, b)?;
            }
            if m.u32(object.wrapping_add(0x20))? == 0x16 {
                let shape = m.u32(object.wrapping_add(0x18))?;
                phantom_leave(m, d, shape, b, a)?;
            }
            delete_agent(m, d, object)
        }
        CHILDREN_POINTERS => {
            if (m.u32(object.wrapping_add(0x10))? as i32) > 0 {
                let mut i = 0u32;
                loop {
                    let array = m.u32(object.wrapping_add(0x0c))?;
                    let child = m.u32(array.wrapping_add(i.wrapping_mul(4)))?;
                    destroy(m, d, child)?;
                    i = i.wrapping_add(1);
                    if (i as i32) >= m.u32(object.wrapping_add(0x10))? as i32 {
                        break;
                    }
                }
            }
            delete_agent(m, d, object)
        }
        CONVEX => {
            // `0x3029d0(&points[+0x30], &count[+0x18], manager)`: the points leave the manager, last first.
            let manager = m.u32(object.wrapping_add(8))?;
            let (points, count) = (object.wrapping_add(0x30), object.wrapping_add(0x18));
            if m.u32(count)? != 0 {
                loop {
                    let n = m.u32(count)?.wrapping_sub(1);
                    m.set_u32(count, n)?;
                    let half = m.u16(points.wrapping_add(n.wrapping_mul(0x30)).wrapping_add(0x1c))?;
                    release_half(m, d, manager, u32::from(half))?;
                    if m.u32(count)? == 0 {
                        break;
                    }
                }
            }
            delete_agent(m, d, object)
        }
        SIX_BYTE => {
            if (m.u32(object.wrapping_add(0x64))? as i32) > 0 {
                let mut i = 0u32;
                loop {
                    let manager = m.u32(object.wrapping_add(8))?;
                    let half = m.u16(object.wrapping_add(0x34).wrapping_add(i.wrapping_mul(6)))?;
                    release_half(m, d, manager, u32::from(half))?;
                    i = i.wrapping_add(1);
                    if (i as i32) >= m.u32(object.wrapping_add(0x64))? as i32 {
                        break;
                    }
                }
            }
            delete_agent(m, d, object)
        }
        ONE_HALF => {
            let half = m.u16(object.wrapping_add(0x0c))?;
            if half != 0xffff {
                let manager = m.u32(object.wrapping_add(8))?;
                release_half(m, d, manager, u32::from(half))?;
            }
            delete_agent(m, d, object)
        }
        THREE_HALVES => halves(m, d, object, 0x0c, 3),
        EIGHT_HALVES => halves(m, d, object, 0x1c, 8),
        FLAGGED_HALVES => {
            // The count is read once.
            let n = m.u32(object.wrapping_add(0x10))? as i32;
            let mut i = 0i32;
            while i < n {
                let array = m.u32(object.wrapping_add(0x0c))?;
                let entry = array.wrapping_add((i as u32).wrapping_mul(4));
                if m.u8(entry)? != 0 {
                    let manager = m.u32(object.wrapping_add(8))?;
                    let half = m.u16(entry.wrapping_add(2))?;
                    release_half(m, d, manager, u32::from(half))?;
                }
                i += 1;
            }
            delete_agent(m, d, object)
        }
        CLEARED_HALF => {
            let half = m.u16(object.wrapping_add(0x0c))?;
            if half != 0xffff {
                let manager = m.u32(object.wrapping_add(8))?;
                release_half(m, d, manager, u32::from(half))?;
                m.set_u16(object.wrapping_add(0x0c), 0xffff)?;
            }
            delete_agent(m, d, object)
        }
        EMPTY => Ok(()),
        // A named gap: nothing is written, the agent is left undestroyed.
        other => logging::gap!(Ok(()), "physics.agents: an agent's destroy virtual is {other:#x} (object {object:#x}, table {table:#x}), not one of the fourteen the agent tables hold: no lifted fallback; the agent is left undestroyed"),
    }
}

/// `n` halves from `+first`, each that is not `0xffff` leaving the manager, then the delete.
fn halves(m: &mut dyn GuestMemory, d: &mut Destroy, object: u32, first: u32, n: u32) -> R<()> {
    for i in 0..n {
        let half = m.u16(object.wrapping_add(first).wrapping_add(2 * i))?;
        if half != 0xffff {
            let manager = m.u32(object.wrapping_add(8))?;
            release_half(m, d, manager, u32::from(half))?;
        }
    }
    delete_agent(m, d, object)
}

/// `manager->vt[+8](half)`: `0x318e60`, the contact manager's remove. A listener the removal does not
/// transcribe stops by name.
fn release_half(m: &mut dyn GuestMemory, d: &mut Destroy, manager: u32, half: u32) -> R<()> {
    let table = m.u32(manager)?;
    let target = m.u32(table.wrapping_add(8))?;
    if target != MANAGER_REMOVE {
        // A named gap: nothing is written; the call is skipped.
        return logging::gap!(Ok(()), "physics.agents: a contact manager's remove virtual is {target:#x}, not {MANAGER_REMOVE:#x}: no lifted fallback; skipped");
    }
    let writes = {
        let words = GuestWords(&*m);
        let mut journal = Journal::new(&words);
        let fpu = Fpu { mxcsr: MXCSR_MASKS, control: X87_CONTROL };
        match removal::remove(&mut journal, fpu, manager, half, d.scratch) {
            Ok(_) => journal.finish(),
            // A named gap: the journal holds the removal's writes, so none are applied and the half stays.
            Err(reason) => logging::gap!(BTreeMap::new(), "physics.agents: the contact manager {manager:#x}'s remove of the half {half:#x} declined ({reason:?}): 0x318e60 has no lifted fallback; the half stays"),
        }
    };
    apply(m, writes)
}

fn apply(m: &mut dyn GuestMemory, writes: BTreeMap<u32, u32>) -> R<()> {
    for (at, word) in writes {
        m.set_u32(at, word)?;
    }
    Ok(())
}

/// `agent->vt[0](1)`: the deleting destructor, a body by class and then the agent's block back to the
/// heap (`u16` at `+4` bytes, class `0x1a`).
fn delete_agent(m: &mut dyn GuestMemory, d: &mut Destroy, object: u32) -> R<()> {
    let table = m.u32(object)?;
    let target = m.u32(table)?;
    if target == DELETE_BASE {
        // `0x318970`: the base table only.
        m.set_u32(object, BASE_TABLE)?;
    } else if DELETE_EIGHT.contains(&target) {
        array_body(m, d, object, 8, None)?;
    } else if DELETE_TWELVE.contains(&target) {
        array_body(m, d, object, 12, Some(BV_TREE_TABLE))?;
    } else if DELETE_FOUR.contains(&target) {
        array_body(m, d, object, 4, None)?;
    } else {
        // A named gap: the agent's block is not freed and its tables stay.
        return logging::gap!(Ok(()), "physics.agents: an agent's deleting destructor is {target:#x} (object {object:#x}), not one of the eleven the agent tables hold: no lifted fallback; the agent is left in place");
    }
    let bytes = u32::from(m.u16(object.wrapping_add(4))?);
    d.free(object, bytes, CLASS_AGENT);
    Ok(())
}

/// The destructor bodies `0x2e8c80`, `0x2e9530` (which first stores the BV-tree table), `0x2ec820`, `0x2ede70`
/// and `0x2f9380`: the array `+0x0c` goes back unless its capacity word `+0x14` has the top bit (borrowed),
/// then the base table is stored.
fn array_body(m: &mut dyn GuestMemory, d: &mut Destroy, object: u32, element: u32, first: Option<u32>) -> R<()> {
    if let Some(table) = first {
        m.set_u32(object, table)?;
    }
    let word = m.u32(object.wrapping_add(0x14))?;
    if (word as i32) >= 0 {
        let storage = m.u32(object.wrapping_add(0x0c))?;
        d.free(storage, (word & 0x7fff_ffff).wrapping_mul(element), CLASS_ARRAY);
    }
    m.set_u32(object, BASE_TABLE)
}

/// `manager->vt[0](1)`, `0x319190`: `0x3190a0`, then the manager's block back (class `0x1d`).
fn delete_manager(m: &mut dyn GuestMemory, d: &mut Destroy, manager: u32) -> R<()> {
    if manager == 0 {
        return Ok(());
    }
    let table = m.u32(manager)?;
    let target = m.u32(table)?;
    if target != MANAGER_DELETE {
        // A named gap: nothing is written; the call is skipped.
        return logging::gap!(Ok(()), "physics.merge: a contact manager's deleting destructor is {target:#x}, not {MANAGER_DELETE:#x}: no lifted fallback; skipped");
    }
    let constraint = manager.wrapping_add(0x10);
    m.set_u32(manager, CONTACT_TABLE)?;
    // Holding contacts: the world removes the constraint first (`0x30ca30`, the `out` byte under `esp`).
    if m.u32(manager.wrapping_add(0xa4))? != 0 {
        let world = m.u32(manager.wrapping_add(8))?;
        let writes = {
            let words = GuestWords(&*m);
            let mut journal = Journal::new(&words);
            let fpu = Fpu { mxcsr: MXCSR_MASKS, control: X87_CONTROL };
            match removal::world_remove(&mut journal, fpu, world, d.scratch.wrapping_add(4), constraint) {
                Ok(()) => journal.finish(),
                // A named gap: no writes were applied; the manager is left in place, not freed.
                Err(reason) => {
                    return logging::gap!(Ok(()), "physics.agents: the world {world:#x}'s remove of the contact manager {manager:#x}'s constraint declined ({reason:?}): 0x30ca30 has no lifted fallback; the manager is left in place")
                }
            }
        };
        apply(m, writes)?;
    }
    constraint_body(m, d, constraint)?;
    m.set_u32(manager, BASE_TABLE)?;
    let bytes = u32::from(m.u16(manager.wrapping_add(4))?);
    d.free(manager, bytes, CLASS_MANAGER);
    Ok(())
}

/// `0x315510` on the manager's constraint part: its three arrays go back unless borrowed (`+0x90` with
/// the capacity `+0x98`, elements of `0x1c`; `+0x34`, `+0x3c`, `0x20`; `+0x20`, `+0x28`, 1), then
/// `0x31b9e0`: both bodies it holds (`+0x0c`, `+0x10`) lose the constraint and a count, and the base
/// header is cleared.
fn constraint_body(m: &mut dyn GuestMemory, d: &mut Destroy, k: u32) -> R<()> {
    for (data, capacity, element) in [(0x90, 0x98, 0x1c), (0x34, 0x3c, 0x20), (0x20, 0x28, 1)] {
        let word = m.u32(k.wrapping_add(capacity))?;
        if (word as i32) >= 0 {
            let storage = m.u32(k.wrapping_add(data))?;
            d.free(storage, (word & 0x7fff_ffff).wrapping_mul(element), CLASS_ARRAY);
        }
    }
    m.set_u32(k, CONSTRAINT_TABLE)?;
    m.set_u32(k.wrapping_add(8), CONSTRAINT_TABLE_2)?;
    for at in [0x0c, 0x10] {
        let body = m.u32(k.wrapping_add(at))?;
        if body != 0 {
            leave_listeners(m, d, body, k)?;
            let body = m.u32(k.wrapping_add(at))?;
            let count = m.u16(body.wrapping_add(6))?.wrapping_sub(1);
            m.set_u16(body.wrapping_add(6), count)?;
            if count == 0 {
                // `0x279740`: kept at one, or its virtual destructor, whose Halo callbacks have no port here.
                if pending_kept(&*m, body)? {
                    m.set_u16(body.wrapping_add(6), 1)?;
                } else {
                    // A named gap: the body is kept at one, as `pending_kept` does, and its destructor does not run.
                    logging::gap!((), "physics.agents: the body {body:#x} lost its last reference to the contact manager's constraint {k:#x}: its destructor runs Halo callbacks, which are not ported, and there is no lifted fallback; the body is kept");
                    m.set_u16(body.wrapping_add(6), 1)?;
                }
            }
        }
    }
    m.set_u32(k.wrapping_add(8), CONSTRAINT_TABLE_3)?;
    // `0xdc370`: the base header; a heap-owned flag (bit 15 of the word at `+4`) is not a case the game builds.
    m.set_u32(k, BASE_TABLE_PRE)?;
    let header = m.u16(k.wrapping_add(4))?;
    if header & 0x8000 != 0 {
        // A named gap: the heap-owned free is skipped (the block leaks); the table is stored as normal.
        logging::gap!((), "physics.agents: the contact manager's constraint {k:#x} has its heap flag set ({header:#x}): `0x2d7240` is not ported, and there is no lifted fallback; its block is not freed");
    }
    m.set_u32(k, BASE_TABLE)
}

/// `0x30bcc0(body; constraint)`: the body's constraint list (`+0x88`, count `+0x8c`) loses the entry (the
/// slot before the array when it is not there), and the body's world (`+8`) queues it, `0x30cd50`: the
/// body's count rises and it joins the world's deferred array ([`Item::Defer`]).
fn leave_listeners(m: &mut dyn GuestMemory, d: &mut Destroy, body: u32, constraint: u32) -> R<()> {
    let count = m.u32(body.wrapping_add(0x8c))? as i32;
    let mut found = -1i32;
    if count > 0 {
        let data = m.u32(body.wrapping_add(0x88))?;
        for i in 0..count {
            if m.u32(data.wrapping_add((i as u32).wrapping_mul(4)))? == constraint {
                found = i;
                break;
            }
        }
    }
    let data = m.u32(body.wrapping_add(0x88))?;
    m.set_u32(data.wrapping_add((found as u32).wrapping_mul(4)), 0)?;
    let world = m.u32(body.wrapping_add(8))?;
    if world != 0 {
        let refs = m.u16(body.wrapping_add(6))?.wrapping_add(1);
        m.set_u16(body.wrapping_add(6), refs)?;
        d.items.push(Item::Defer { world, entity: body });
    }
    Ok(())
}

/// `0x1cf280` and `0x1cf300`: the value of the first `{tag, value}` pair (eight bytes, array `+0x30`, signed
/// count `+0x34`) of `body` with `tag`, or 0.
fn property(m: &dyn GuestMemory, body: u32, tag: u32) -> R<u32> {
    let count = m.u32(body.wrapping_add(0x34))? as i32;
    let array = m.u32(body.wrapping_add(0x30))?;
    for i in 0..count.max(0) as u32 {
        let at = array.wrapping_add(i.wrapping_mul(8));
        if m.u32(at)? == tag {
            return m.u32(at.wrapping_add(4));
        }
    }
    Ok(0)
}

/// `shape->vt[+0x2c](a, b)`, `0x1eb2a0` (ret 8): when `a` and `b` are both type-1 bodies holding the
/// properties `0x2001` (not -1) and `0x2002`, `0x1d2070` takes the shape's key off the datum's array.
fn phantom_leave(m: &mut dyn GuestMemory, d: &mut Destroy, shape: u32, a: u32, b: u32) -> R<()> {
    let table = m.u32(shape)?;
    let target = m.u32(table.wrapping_add(0x2c))?;
    if target != PHANTOM_LEAVE {
        // A named gap: nothing is written; the call is skipped.
        return logging::gap!(Ok(()), "physics.agents: the shape {shape:#x}'s detach virtual is {target:#x}, not {PHANTOM_LEAVE:#x}: no lifted fallback; skipped");
    }
    let key = m.u32(shape.wrapping_add(8))?;
    let side = |m: &dyn GuestMemory, x: u32| -> R<u32> { if m.u32(x.wrapping_add(0x18))? == 1 { m.u32(x.wrapping_add(0x20)) } else { Ok(0) } };
    let (first, second) = (side(&*m, a)?, side(&*m, b)?);
    if first == 0 || second == 0 {
        return Ok(());
    }
    let raw = property(&*m, first, 0x2001)?;
    if raw == u32::MAX {
        return Ok(());
    }
    let level = property(&*m, first, 0x2002)?;
    let base = m.u32(m.u32(DATA_A)?.wrapping_add(0x44))?;
    let datum = base.wrapping_add((raw & 0xffff).wrapping_mul(0xa0));
    phantom_drop(m, d, second, datum, raw, level, key)
}

/// `0x1d2070(eax = body; datum, raw, level, key)` (ret 0x10): the reference `{key, ., count, level}` of the
/// datum's list (`+0x94`: `{array, count, capacity}`) that matches body `body`'s own datum loses one; at
/// zero it leaves the list (the last takes its slot), clears the body's reference if the owning tag asks
/// for it, and an emptied list is given back.
fn phantom_drop(m: &mut dyn GuestMemory, d: &mut Destroy, body: u32, datum: u32, raw: u32, level: u32, key: u32) -> R<()> {
    let own = property(&*m, body, 0x2001)?;
    let value = property(&*m, body, 0x2002)?;
    if own == u32::MAX || own == raw {
        return Ok(());
    }
    let list = m.u32(datum.wrapping_add(0x94))?;
    if list == 0 {
        return Ok(());
    }
    let base = m.u32(m.u32(DATA_A)?.wrapping_add(0x44))?;
    let other = base.wrapping_add((own & 0xffff).wrapping_mul(0xa0));
    let field = m.u32(other.wrapping_add(8))?;
    let count = m.u32(list.wrapping_add(4))?;
    let sbyte = |x: u8| i32::from(x as i8) as u32;
    if (count as i32) > 0 {
        let array = m.u32(list)?;
        for i in 0..count {
            let e = array.wrapping_add(i.wrapping_mul(8));
            if m.u32(e.wrapping_add(4))? == field
                && sbyte(m.u8(e.wrapping_add(3))?) == level
                && sbyte(m.u8(e.wrapping_add(1))?) == value
                && sbyte(m.u8(e)?) == key
            {
                let n = m.u8(e.wrapping_add(2))?.wrapping_sub(1);
                m.set_u8(e.wrapping_add(2), n)?;
                if n != 0 {
                    break;
                }
                phantom_release(m, datum, field, list, array, i, count, key)?;
                break;
            }
        }
    }
    if m.u32(list.wrapping_add(4))? != 0 {
        return Ok(());
    }
    let capacity = m.u32(list.wrapping_add(8))?;
    if (capacity as i32) >= 0 {
        d.free(m.u32(list)?, (capacity & 0x7fff_ffff) << 3, CLASS_ARRAY);
    }
    d.free(list, 0x0c, CLASS_ARRAY);
    m.set_u32(datum.wrapping_add(0x94), 0)
}

/// The reference at `slot` reached zero (`0x1d2154`): the list's last entry takes its place, and the
/// record the datum's tag chain names for `key` (`0x68` bytes) decides whether the object holding the
/// datum's pair forgets it (`+0x3e4` back to -1).
fn phantom_release(m: &mut dyn GuestMemory, datum: u32, field: u32, list: u32, array: u32, slot: u32, count: u32, key: u32) -> R<()> {
    let b = m.u32(DATA_B)?;
    let tags = m.u32(DATA_TAGS)?;
    let tag = |m: &dyn GuestMemory, id: u32| -> R<u32> { m.u32(tags.wrapping_add((id & 0xffff) << 4).wrapping_add(8)) };
    let entry = m.u32(m.u32(b.wrapping_add(0x44))?.wrapping_add((m.u32(datum.wrapping_add(8))? & 0xffff).wrapping_mul(12)).wrapping_add(8))?;
    let r1 = tag(&*m, m.u32(entry)?)?;
    let r2 = tag(&*m, m.u32(r1.wrapping_add(0x38))?)?;
    let r3 = tag(&*m, m.u32(r2.wrapping_add(0x24))?)?;
    let index = m.u16(m.u32(r3.wrapping_add(0x44))?.wrapping_add(key.wrapping_mul(12)).wrapping_add(8))? as i16 as i32 as u32;
    let record = m.u32(r3.wrapping_add(0x2c))?.wrapping_add(index.wrapping_mul(0x68));
    let last = count.wrapping_sub(1);
    m.set_u32(list.wrapping_add(4), last)?;
    let from = array.wrapping_add(last.wrapping_mul(8));
    let to = array.wrapping_add(slot.wrapping_mul(8));
    let (lo, hi) = (m.u32(from)?, m.u32(from.wrapping_add(4))?);
    m.set_u32(to, lo)?;
    m.set_u32(to.wrapping_add(4), hi)?;
    if m.u32(record)? & 0x0100_0000 != 0 {
        let slot12 = m.u32(b.wrapping_add(0x44))?.wrapping_add((field & 0xffff).wrapping_mul(12));
        if m.u8(slot12.wrapping_add(3))? & 0x1f == 0 {
            let owner = m.u32(slot12.wrapping_add(8))?;
            if m.u32(owner.wrapping_add(0x3e4))? == m.u32(datum.wrapping_add(8))? {
                m.set_u32(owner.wrapping_add(0x3e4), u32::MAX)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::memory::FlatMemory;

    const AGENT: u32 = 0x58_0000;
    const LIST: u32 = 0x58_7000;
    const ARRAY: u32 = 0x58_8000;
    const OWNER: u32 = 0x58_c000;

    fn put(m: &mut FlatMemory, at: u32, words: &[u32]) {
        for (i, w) in words.iter().enumerate() {
            m.set_u32(at + 4 * i as u32, *w).unwrap();
        }
    }

    /// A type `0x16` agent over two bodies, one reference `{key 3, value 1, count, level 2}` in the
    /// first body's datum's list, and the tag chain that names a record with the forget flag.
    fn world(count: u8, entries: u32) -> FlatMemory {
        let mut m = FlatMemory::new(0x40_0000, 0x20_0000);
        // The agent, its table and its shapes.
        put(&mut m, AGENT, &[0x58_1000, 0, 0, 0x58_3000, 0x58_4000, 0x58_2000, 0x58_2100, 0x16, 0]);
        m.set_u16(AGENT + 4, 0x30).unwrap();
        put(&mut m, 0x58_1000, &[DELETE_BASE]);
        put(&mut m, 0x58_1000 + 0x14, &[SHAPE_DETACH]);
        put(&mut m, 0x58_2000, &[0x58_2200]);
        put(&mut m, 0x58_2008, &[3]);
        put(&mut m, 0x58_2200 + 0x2c, &[PHANTOM_LEAVE]);
        // Two type-1 bodies, each with its properties.
        for (body, x, props, own) in [(0x58_3000, 0x58_3100, 0x58_3200, [0x2001, 0x1_0005, 0x2002, 2]), (0x58_4000, 0x58_4100, 0x58_4200, [0x2001, 0x1_0007, 0x2002, 1])] {
            put(&mut m, body + 0x18, &[1]);
            put(&mut m, body + 0x20, &[x]);
            put(&mut m, x + 0x30, &[props, 2]);
            put(&mut m, props, &own);
        }
        // The datum arrays: `[0x51e9b8]`, `[0x4e0300]` and the tags `[0x4e3b44]`.
        put(&mut m, DATA_A, &[0x58_6000]);
        put(&mut m, 0x58_6044, &[0x59_0000]);
        let datum = |i: u32| 0x59_0000 + i * 0xa0;
        put(&mut m, datum(5) + 8, &[0x2_0009]);
        put(&mut m, datum(5) + 0x94, &[LIST]);
        put(&mut m, datum(7) + 8, &[0x3_0011]);
        put(&mut m, LIST, &[ARRAY, entries, 2]);
        let entry = |key: u8, value: u8, n: u8, level: u8| u32::from_le_bytes([key, value, n, level]);
        put(&mut m, ARRAY, &[entry(3, 1, count, 2), 0x3_0011, entry(9, 1, 1, 2), 0x3_0011]);
        put(&mut m, DATA_B, &[0x58_9000]);
        put(&mut m, 0x58_9044, &[0x58_a000]);
        put(&mut m, 0x58_a000 + 9 * 12 + 8, &[0x58_d000]);
        put(&mut m, 0x58_d000, &[1]);
        put(&mut m, 0x58_a000 + 0x11 * 12 + 3, &[]);
        m.write(0x58_a000 + 0x11 * 12 + 3, &[0x20]).unwrap();
        put(&mut m, 0x58_a000 + 0x11 * 12 + 8, &[OWNER]);
        put(&mut m, OWNER + 0x3e4, &[0x2_0009]);
        put(&mut m, DATA_TAGS, &[0x58_b000]);
        for (id, rec) in [(1u32, 0x58_e000u32), (2, 0x58_e100), (3, 0x58_e200)] {
            put(&mut m, 0x58_b000 + (id << 4) + 8, &[rec]);
        }
        put(&mut m, 0x58_e000 + 0x38, &[2]);
        put(&mut m, 0x58_e100 + 0x24, &[3]);
        put(&mut m, 0x58_e200 + 0x44, &[0x58_f000]);
        put(&mut m, 0x58_e200 + 0x2c, &[0x58_f800]);
        m.write(0x58_f000 + 3 * 12 + 8, &[4, 0]).unwrap();
        put(&mut m, 0x58_f800 + 4 * 0x68, &[0x0100_0000]);
        m
    }

    #[test]
    fn the_last_reference_leaves_the_list_and_the_owner_forgets() {
        let mut m = world(1, 2);
        let mut d = Destroy::new(0x5f_0000);
        destroy(&mut m, &mut d, AGENT).unwrap();
        assert_eq!(m.u32(LIST + 4).unwrap(), 1);
        // The last entry took the first's slot.
        assert_eq!(m.u32(ARRAY).unwrap(), u32::from_le_bytes([9, 1, 1, 2]));
        assert_eq!(m.u32(0x58_c000 + 0x3e4).unwrap(), u32::MAX);
        assert_eq!(d.items, [Item::Free { storage: AGENT, bytes: 0x30, class: CLASS_AGENT }]);
    }

    #[test]
    fn a_reference_with_more_counts_only_loses_one() {
        let mut m = world(3, 2);
        let mut d = Destroy::new(0x5f_0000);
        destroy(&mut m, &mut d, AGENT).unwrap();
        assert_eq!(m.u32(LIST + 4).unwrap(), 2);
        assert_eq!(m.u8(ARRAY + 2).unwrap(), 2);
        assert_eq!(m.u32(0x58_c000 + 0x3e4).unwrap(), 0x2_0009);
    }

    #[test]
    fn an_emptied_list_goes_back_to_the_heap() {
        let mut m = world(1, 1);
        let mut d = Destroy::new(0x5f_0000);
        destroy(&mut m, &mut d, AGENT).unwrap();
        assert_eq!(m.u32(0x59_0000 + 5 * 0xa0 + 0x94).unwrap(), 0);
        assert_eq!(
            d.items,
            [
                Item::Free { storage: ARRAY, bytes: 16, class: CLASS_ARRAY },
                Item::Free { storage: LIST, bytes: 0x0c, class: CLASS_ARRAY },
                Item::Free { storage: AGENT, bytes: 0x30, class: CLASS_AGENT },
            ]
        );
    }
}
