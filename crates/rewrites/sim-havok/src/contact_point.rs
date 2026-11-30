//! The add-point call `0x00302c70` as the game calls it
//! (docs/rewrites/sim-havok/havok-convex.md, "The add-point arm"): [`answer`] runs
//! [`manifold::add_point`] when the new point moves a slot it matches,
//! which makes no call out, and a point that takes a new slot, whose
//! manager's add (`vt[+0x04]`, the contact commit with Halo's contact
//! callback) runs in Rust ([`Halo`]). A point the manager refuses or that
//! cuts the manifold back is [`Fallback::Commit`]. On a [`Fallback`] the
//! journal is discarded and nothing has been written.
use crate::convex;
use crate::jacobian::Fpu;
use crate::halo::calls::Halo;
use crate::manifold::{self, Added, PointArgs};
use crate::mem::Journal;
use std::sync::atomic::{AtomicU64, Ordering};

/// Why an add-point call runs the guest. Each is counted ([`fallbacks`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    /// A word the call reads is unmapped or unaligned, a vector is not
    /// 16-byte aligned, a store is not plain writable memory, or the count
    /// is past 256.
    Memory,
    /// The manager refused the new contact, or the manifold was cut back: the
    /// registers the guest leaves are not modelled.
    Commit,
    /// An unmasked float exception or an x87 stack not empty at the entry.
    Float,
    /// The guest answered an audited call whose return could not be
    /// observed, so it went uncompared.
    Unobserved,
}

impl Fallback {
    pub const ALL: [Fallback; 4] = [Self::Memory, Self::Commit, Self::Float, Self::Unobserved];

    pub fn name(self) -> &'static str {
        match self {
            Self::Memory => "memory",
            Self::Commit => "commit",
            Self::Float => "float",
            Self::Unobserved => "unobserved",
        }
    }
}

static FALLBACKS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// Count a call sent to the guest.
pub fn count(reason: Fallback) {
    FALLBACKS[reason as usize].fetch_add(1, Ordering::Relaxed);
}

/// The add-point call's declines since start, by reason, in [`Fallback::ALL`] order.
pub fn fallbacks() -> [(&'static str, u64); 4] {
    Fallback::ALL.map(|f| (f.name(), FALLBACKS[f as usize].load(Ordering::Relaxed)))
}

/// The moved slot (eax) and ecx and edx at the return. A point that took
/// a new slot (the manager's add ran, [`Added::Taken`]) leaves the count
/// in eax and ecx and the ID word in edx.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moved {
    pub slot: u32,
    pub ecx: u32,
    pub edx: u32,
}

/// `0x00302c70`, or the reason it declines. The manager's add and removal
/// run in Rust ([`Halo`]); a point the manager refuses, or one that cuts
/// the manifold back, leaves ecx and edx the guest sets and declines
/// ([`Fallback::Commit`]).
pub fn answer(j: &mut Journal, args: &PointArgs, fpu: Fpu) -> Result<Moved, Fallback> {
    let mut calls = Halo::new(fpu);
    let added = manifold::add_point(j, args, fpu, &mut calls);
    match added {
        Ok(Added::Moved { slot, ecx, edx }) => Ok(Moved { slot, ecx, edx }),
        Ok(Added::Taken { count, id }) => Ok(Moved { slot: count, ecx: count, edx: id }),
        Ok(Added::Refused { .. } | Added::Cut { .. }) => Err(Fallback::Commit),
        Err(_) if calls.called => Err(Fallback::Commit),
        Err(convex::Fallback::Float) => Err(Fallback::Float),
        Err(_) => Err(Fallback::Memory),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declines_are_counted_by_reason_in_order() {
        let before = fallbacks();
        count(Fallback::Commit);
        let after = fallbacks();
        assert_eq!(after.map(|f| f.0), ["memory", "commit", "float", "unobserved"]);
        assert!(after[1].1 > before[1].1);
    }
}
