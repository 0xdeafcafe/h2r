//! A collision agent's destruction, inline (docs/engine/havok-integrate.md, "Island bookkeeping"):
//! what `0x30ed40` does when two islands hold a record for the same pair. The record in the second
//! list is dropped by `agent->vt[+0x14]()` and then `manager->vt[+0x10]()`, with `manager` the word
//! at `agent + 8` read first. Nothing here is a callout of its own: the guest calls the destroy makes
//! are the heap's free (`[0x480118]->vt[+0x14](storage, bytes, class)`, [`Callee::LifoGrow`]) and the
//! append to the world's deferred list (`0x30cd50`, whose regrowth is an [`ArrayOp`]); both come back
//! as [`Item`]s in retail's order, after the destroy's own memory effects are made.
//!
//! The agent's `vt[+0x14]` is one of fourteen functions across the thirty-nine agent tables
//! (`0x412988` to `0x412fd0`, `0x412290`, `0x41357c`; docs/engine/havok-step.md, "Collision agents"):
//!
//! | Function | Tables | What it destroys |
//! |---|---|---|
//! | `0x2ecc60` | `0x412988`, `0x4129a8`, `0x412ba4`, `0x412bc4` | the child at `+0x0c` |
//! | `0x2e6d40` | `0x4129dc`, `0x412a30` | the child at `+0x0c`, then the one at `+0x10` when set (cleared) |
//! | `0x2ebc50` | `0x412a54`, `0x412a74`, `0x412b60`, `0x412b80` | the children at `+4` of each eight-byte entry of the array `+0x0c` (count `+0x10`) |
//! | `0x2e90b0` | `0x412a98`, `0x412adc`, `0x412b08`, `0x412b28`, `0x412f5c`, `0x412f7c`, `0x412fb0`, `0x412fd0` | the child at `+8` of each twelve-byte entry of the array `+0x0c` (count `+0x10`), when set |
//! | `0x2ed770` | `0x412be4` | the type `0x16` shapes' detach `vt[+0x2c]` (not ported: a named stop) |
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
use sim_havok::halo::removal;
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
    assert_eq!(target, MANAGER_RELEASE, "physics.merge: a contact manager's release virtual is {target:#x}, not {MANAGER_RELEASE:#x}: no lifted fallback");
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
            let (first, second) = (m.u32(object.wrapping_add(0x1c))?, m.u32(object.wrapping_add(0x20))?);
            panic!("physics.agents: the type 0x16 agent {object:#x} (kinds {first:#x}, {second:#x}) detaches from its shapes through `vt[+0x2c]`, which is not ported, and there is no lifted fallback");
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
        other => panic!("physics.agents: an agent's destroy virtual is {other:#x} (object {object:#x}, table {table:#x}), not one of the fourteen the agent tables hold: no lifted fallback"),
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
    assert_eq!(target, MANAGER_REMOVE, "physics.agents: a contact manager's remove virtual is {target:#x}, not {MANAGER_REMOVE:#x}: no lifted fallback");
    let writes = {
        let words = GuestWords(&*m);
        let mut journal = Journal::new(&words);
        let fpu = Fpu { mxcsr: MXCSR_MASKS, control: X87_CONTROL };
        match removal::remove(&mut journal, fpu, manager, half, d.scratch) {
            Ok(_) => journal.finish(),
            Err(reason) => panic!("physics.agents: the contact manager {manager:#x}'s remove of the half {half:#x} declined ({reason:?}): 0x318e60 has no lifted fallback"),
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
        panic!("physics.agents: an agent's deleting destructor is {target:#x} (object {object:#x}), not one of the eleven the agent tables hold: no lifted fallback");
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
    assert_eq!(target, MANAGER_DELETE, "physics.merge: a contact manager's deleting destructor is {target:#x}, not {MANAGER_DELETE:#x}: no lifted fallback");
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
                Err(reason) => panic!("physics.agents: the world {world:#x}'s remove of the contact manager {manager:#x}'s constraint declined ({reason:?}): 0x30ca30 has no lifted fallback"),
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
                    panic!("physics.agents: the body {body:#x} lost its last reference to the contact manager's constraint {k:#x}: its destructor runs Halo callbacks, which are not ported, and there is no lifted fallback");
                }
            }
        }
    }
    m.set_u32(k.wrapping_add(8), CONSTRAINT_TABLE_3)?;
    // `0xdc370`: the base header; a heap-owned flag (bit 15 of the word at `+4`) is not a case the game builds.
    m.set_u32(k, BASE_TABLE_PRE)?;
    let header = m.u16(k.wrapping_add(4))?;
    if header & 0x8000 != 0 {
        panic!("physics.agents: the contact manager's constraint {k:#x} has its heap flag set ({header:#x}): `0x2d7240` is not ported, and there is no lifted fallback");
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
