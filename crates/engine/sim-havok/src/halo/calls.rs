//! The calls out of the contact commit and the manifold, answered by the
//! Rust ports of Halo's contact callback (docs/engine/sim-havok/havok-convex.md,
//! "Halo's contact callback"): the world's contact listener `0x00277a00`
//! ([`callback::listener`]) and the contact manager's removal `vt[+8]`
//! `0x00318e60` ([`removal::remove`]). [`Halo`] implements both
//! [`commit::Calls`] and [`manifold::PointCalls`]; a listener or class the
//! ports do not transcribe is a decline, with the slot's value in the
//! [`Fallback::Virtual`] the port returned.
use super::{Fallback, Fpu, callback, removal, resume, word};
use crate::commit::{self, Calls, Committed};
use crate::convex;
use crate::manifold::{self, PointCalls};
use crate::mem::Journal;

/// Halo's world listener, `vt[+0]`.
pub const CONTACT_LISTENER: u32 = 0x0027_7a00;

/// The ports' calls, for the float environment of the call being answered.
#[derive(Clone, Copy, Debug)]
pub struct Halo {
    pub fpu: Fpu,
    /// A manager call (the add or the removal) was made.
    pub called: bool,
}

impl Halo {
    pub fn new(fpu: Fpu) -> Self {
        Self { fpu, called: false }
    }
}

/// A port's decline as the commit's: a listener the ports do not
/// transcribe is [`commit::Fallback::First`].
pub fn commit_decline(f: Fallback) -> commit::Fallback {
    match f {
        Fallback::Memory => commit::Fallback::Memory,
        Fallback::Float => commit::Fallback::Float,
        Fallback::Virtual(_) => commit::Fallback::First,
    }
}

/// A port's decline as the manifold's.
pub fn point_decline(f: Fallback) -> convex::Fallback {
    match f {
        Fallback::Memory | Fallback::Virtual(_) => convex::Fallback::Memory,
        Fallback::Float => convex::Fallback::Float,
    }
}

impl Calls for Halo {
    fn world_add(&mut self, j: &mut Journal, world: u32, constraint: u32, _: u32) -> Result<(), commit::Fallback> {
        commit::world_add(j, world, constraint)
    }

    fn reserve(&mut self, j: &mut Journal, array: u32, capacity: u32, bytes: u32, _: u32) -> Result<(), commit::Fallback> {
        commit::grow_array(j, array, Some(capacity), bytes)
    }

    fn expand(&mut self, j: &mut Journal, array: u32, bytes: u32, _: u32) -> Result<(), commit::Fallback> {
        commit::grow_array(j, array, None, bytes)
    }

    fn listener(&mut self, j: &mut Journal, listener: u32, event: u32, esp: u32) -> Result<(), commit::Fallback> {
        let vt = word(j, listener).map_err(commit_decline)?;
        if word(j, vt).map_err(commit_decline)? != CONTACT_LISTENER {
            return Err(commit::Fallback::First);
        }
        callback::listener(j, self.fpu, listener, event, esp).map_err(commit_decline)
    }

    /// Halo's listener with the holds' effect calls as guest calls
    /// ([`resume::listener`]): each stops the walk at retail's stack and
    /// the listener replays past it on the next advance.
    fn listener_resumable(&mut self, j: &mut Journal, listener: u32, event: u32, esp: u32, state: &mut commit::Resume) -> Result<Option<commit::GuestCall>, commit::Fallback> {
        let vt = word(j, listener).map_err(commit_decline)?;
        if word(j, vt).map_err(commit_decline)? != CONTACT_LISTENER {
            return Err(commit::Fallback::First);
        }
        resume::listener(j, self.fpu, listener, event, esp, state).map_err(commit_decline)
    }

    fn remove(&mut self, j: &mut Journal, manager: u32, id: u32, esp: u32) -> Result<u32, commit::Fallback> {
        removal::remove(j, self.fpu, manager, id, esp).map(|(eax, _)| eax).map_err(commit_decline)
    }

    /// The removal with its calls out as guest calls
    /// ([`resume::removal`]): an untranscribed listener, a constraint's
    /// destructor and a contact release's effect code each stop the walk
    /// at retail's stack, and the removal replays past it on the next
    /// advance.
    fn remove_resumable(&mut self, j: &mut Journal, manager: u32, id: u32, esp: u32, state: &mut commit::Resume) -> Result<commit::Removed, commit::Fallback> {
        resume::removal(j, self.fpu, manager, id, esp, state).map_err(commit_decline)
    }

    /// Halo's contact listener ([`CONTACT_LISTENER`]) runs in Rust; any
    /// other is the guest's.
    fn answers(&mut self, j: &Journal, listener: u32) -> bool {
        j.get(listener).and_then(|vt| j.get(vt)) == Some(CONTACT_LISTENER)
    }

    /// The contact manager's removal ([`removal::MANAGER_REMOVE`]) runs in
    /// Rust; any other is the guest's.
    fn answers_removal(&mut self, j: &Journal, manager: u32) -> bool {
        j.get(manager).and_then(|vt| j.get(vt.wrapping_add(8))) == Some(removal::MANAGER_REMOVE)
    }
}

impl PointCalls for Halo {
    /// The manager's `vt[+4]` is the commit ([`commit::ADD`]) with the
    /// registers the caller does not own as zero: the words it saves are
    /// below the caller's stack pointer. eax at the call is B (`0x00302c70`
    /// loads it for its push), which a full manager's exit returns with
    /// `0xffff` in the low half.
    fn add(&mut self, j: &mut Journal, manager: u32, args: [u32; 4], esp: u32) -> Result<u32, convex::Fallback> {
        self.called = true;
        let vt = word(j, manager).map_err(point_decline)?;
        if word(j, vt.wrapping_add(4)).map_err(point_decline)? != commit::ADD {
            return Err(convex::Fallback::Memory);
        }
        let a = commit::Args {
            manager,
            a: args[0],
            b: args[1],
            input: args[2],
            contact: args[3],
            esp,
            eax: args[1],
            ebx: 0,
            ebp: 0,
            esi: 0,
            edi: 0,
        };
        match commit::add(j, &a, self.fpu, self) {
            // The caller reads only eax: the full exit's ecx and edx go unread.
            Ok(Committed::Added { eax, .. } | Committed::Rejected { eax } | Committed::Full { eax, .. }) => Ok(eax),
            Err(commit::Fallback::Float) => Err(convex::Fallback::Float),
            Err(_) => Err(convex::Fallback::Memory),
        }
    }

    fn remove(&mut self, j: &mut Journal, manager: u32, id: u32, esp: u32) -> Result<(), convex::Fallback> {
        self.called = true;
        let vt = word(j, manager).map_err(point_decline)?;
        if word(j, vt.wrapping_add(8)).map_err(point_decline)? != removal::MANAGER_REMOVE {
            return Err(convex::Fallback::Memory);
        }
        removal::remove(j, self.fpu, manager, id, esp).map(|_| ()).map_err(point_decline)
    }

    fn remove_regs(&mut self, j: &mut Journal, manager: u32, id: u32, esp: u32) -> Result<(u32, u32), convex::Fallback> {
        self.called = true;
        let vt = word(j, manager).map_err(point_decline)?;
        if word(j, vt.wrapping_add(8)).map_err(point_decline)? != removal::MANAGER_REMOVE {
            return Err(convex::Fallback::Memory);
        }
        removal::remove(j, self.fpu, manager, id, esp).map_err(point_decline)
    }
}

/// The refresh's calls out: the collector array's growth through the
/// allocator model (`0x002d9160`, `(array, capacity, 0x30)`) and the
/// manager's removal.
impl manifold::Calls for Halo {
    fn reserve(&mut self, j: &mut Journal, array: u32, capacity: u32, _: u32) -> Result<(), convex::Fallback> {
        commit::grow_array(j, array, Some(capacity), 0x30).map_err(|_| convex::Fallback::Memory)
    }

    fn remove(&mut self, j: &mut Journal, manager: u32, id: u32, esp: u32) -> Result<(), convex::Fallback> {
        PointCalls::remove(self, j, manager, id, esp)
    }

    fn remove_regs(&mut self, j: &mut Journal, manager: u32, id: u32, esp: u32) -> Result<(u32, u32), convex::Fallback> {
        PointCalls::remove_regs(self, j, manager, id, esp)
    }
}

/// The contact manager as the response's object: `vt[+0x14]` `0x00318f30`
/// the property of an ID (`+0xa0` the properties, `0x1c` bytes each, by
/// the ID map `+0x30`) and `vt[+0x18]` `0x00318f10` its point (`+0x44`,
/// `0x20` bytes each).
pub struct Manager;

const MANAGER_PROPERTY: u32 = 0x0031_8f30;
const MANAGER_POINT: u32 = 0x0031_8f10;

fn by_id(j: &mut Journal, object: u32, slot: u32, target: u32, base: u32, bytes: u32, index: u32) -> Result<u32, Fallback> {
    let vt = word(j, object)?;
    let found = word(j, vt.wrapping_add(slot))?;
    if found != target {
        return Err(Fallback::Virtual(found));
    }
    let map = word(j, object.wrapping_add(0x30))?;
    let slot = super::byte(j, map.wrapping_add(index & 0xffff))? as u32;
    let array = word(j, object.wrapping_add(base))?;
    Ok(slot.wrapping_mul(bytes).wrapping_add(array))
}

impl super::contact_effects::ObjectCalls for Manager {
    fn record(&mut self, j: &mut Journal, object: u32, index: u32) -> Result<u32, Fallback> {
        by_id(j, object, 0x18, MANAGER_POINT, 0x44, 0x20, index)
    }

    fn depth(&mut self, j: &mut Journal, object: u32, index: u32) -> Result<u32, Fallback> {
        by_id(j, object, 0x14, MANAGER_PROPERTY, 0xa0, 0x1c, index)
    }
}
