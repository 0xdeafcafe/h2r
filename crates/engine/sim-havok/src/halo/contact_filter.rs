//! The contact filter seam (docs/dev/multi-game.md, "Seams"; docs/games/h1/physics.md,
//! "Havok interplay"): a game whose objects meet the level's structure in
//! its own step, not in Havok, registers a [`ContactFilter`] at startup,
//! and Halo's contact listener ([`super::callback::listener`]) rejects a
//! contact the filter refuses before the callback sees it. A rejected
//! contact never reaches the solver: the commit takes it out of its
//! manager again (`commit::tail`).
//!
//! The listener sees two rigid bodies. [`classify`] reads each as
//!
//! | Body | Read |
//! |---|---|
//! | [`Body::Structure`] | no owner property (`0x2001`): the level's bodies in the fixed island (docs/engine/sim-havok/havok-runtime.md, "Entities") |
//! | [`Body::Object`] | the owner's object: its address, type byte (header `+3`) and definition tag (object `+0`, the full datum) |
//!
//! The engine names no game: a filter can inspect the object's state,
//! the definition's format and, when needed, its tag data ([`tag_data`]).
//!
//! With no filter registered nothing is read, so a Halo 2 run behaves as
//! the lifted listener.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

use super::{COMPONENTS, Fallback, OBJECT_HEADERS, byte, callback, datum, word};
use crate::mem::Journal;

/// What a rigid body is, as a filter sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Body {
    /// A body with no owner object: the level's structure.
    Structure,
    /// A body an object owns.
    Object {
        /// The object's type (`0` biped, `1` vehicle, ..., the header's byte `+3`).
        kind: u8,
        /// The object's definition tag, the full datum.
        definition: u32,
        /// Start of the owner object in the listener's journal.
        address: u32,
    },
}

/// A game's refusal of contacts Havok would solve.
pub trait ContactFilter: Send + Sync {
    /// Override world gravity for an owned dynamic body. No override
    /// leaves the original floating point operations unchanged.
    fn gravity_factor(&self, _body: Body) -> Option<f32> { None }
    /// Names the game in logs; a second registration of a name is ignored.
    fn name(&self) -> &'static str;
    /// Whether a contact between `a` and `b` is refused. Called with the
    /// pair in the listener's entity order; a filter answers either order.
    /// Read tag data through the current journal. A listener already holds
    /// the memory borrow, so a filter cannot reopen it through the host.
    fn rejects(&self, a: Body, b: Body, j: &Journal) -> bool;
}

/// The registered filters, asked in order.
#[derive(Clone, Default)]
pub struct ContactFilters(Vec<Arc<dyn ContactFilter>>);

impl ContactFilters {
    pub fn register(&mut self, filter: Arc<dyn ContactFilter>) {
        if !self.0.iter().any(|f| f.name() == filter.name()) {
            self.0.push(filter);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether any filter refuses the pair.
    pub fn rejects(&self, a: Body, b: Body, j: &Journal) -> bool {
        self.0.iter().any(|f| f.rejects(a, b, j))
    }
}

static REGISTRY: RwLock<ContactFilters> = RwLock::new(ContactFilters(Vec::new()));

/// What the filters have done since the process started: contacts asked
/// about, contacts refused, and contacts whose bodies could not be read
/// (the listener fell back to the lifted one, which has no filter).
/// `havok.contacts` reports them (docs/engine/sim-havok/havok-runtime.md,
/// "Keeping a body off the structure").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub asked: u64,
    pub rejected: u64,
    pub unread: u64,
}

static ASKED: AtomicU64 = AtomicU64::new(0);
static REJECTED: AtomicU64 = AtomicU64::new(0);
static UNREAD: AtomicU64 = AtomicU64::new(0);

/// The counts so far.
pub fn counts() -> Counts {
    Counts {
        asked: ASKED.load(Ordering::Relaxed),
        rejected: REJECTED.load(Ordering::Relaxed),
        unread: UNREAD.load(Ordering::Relaxed),
    }
}

/// Registers a game's filter in the process's registry (the composition
/// root, once at startup).
pub fn register(filter: Arc<dyn ContactFilter>) {
    REGISTRY.write().unwrap_or_else(|e| e.into_inner()).register(filter);
}

/// The tag data for a filter's definition or one of its references.
/// Check the slot bound, group and full datum before following the address
/// (docs/hooking/guest-layout/tag_get_checked.md).
pub fn tag_data(j: &Journal, datum: u32, group: [u8; 4]) -> Option<u32> {
    let index = j.get(0x0054_7f00)?;
    let entries = j.get(crate::deactivation::TAG_INSTANCES)?;
    let slot = datum & 0xffff;
    if index == 0 || entries == 0 || datum == u32::MAX || j.get(index.checked_add(0x18)?)? as i32 <= slot as i32 {
        return None;
    }
    let row = entries.checked_add(slot * 0x10)?;
    if j.get(row)? != u32::from_be_bytes(group) || j.get(row.checked_add(4)?)? != datum {
        return None;
    }
    j.get(row.checked_add(8)?).filter(|&at| at != 0)
}

/// The owner property key of a rigid body: the physics component's handle.
const OWNER: u32 = 0x2001;

/// What the rigid body `entity` is.
pub fn classify(j: &Journal, entity: u32) -> Result<Body, Fallback> {
    // The listener treats an explicit NONE as unowned too (callback::surface).
    // A component with index zero is valid.
    let Some(handle) = callback::find_property(j, entity, OWNER)?.filter(|&h| h != u32::MAX) else {
        return Ok(Body::Structure);
    };
    let component = datum(j, COMPONENTS, handle, 0xa0)?;
    let object_handle = word(j, component.wrapping_add(8))?;
    if object_handle == u32::MAX {
        return Err(Fallback::Memory);
    }
    let header = datum(j, OBJECT_HEADERS, object_handle, 12)?;
    let kind = byte(j, header.wrapping_add(3))?;
    let object = word(j, header.wrapping_add(8))?;
    if object == 0 {
        return Err(Fallback::Memory);
    }
    Ok(Body::Object { kind, definition: word(j, object)?, address: object })
}

/// Resolve the owner through this step's journal. The world vector
/// belongs to all bodies in the island and must never be edited.
pub fn gravity_factor(j: &Journal, entity: u32) -> f32 {
    let filters = REGISTRY.read().unwrap_or_else(|e| e.into_inner());
    if filters.is_empty() || entity == 0 { return 1.0; }
    let Ok(body) = classify(j, entity) else { return 1.0 };
    filters.0.iter().find_map(|f| f.gravity_factor(body)).unwrap_or(1.0)
}

/// Whether the registered filters refuse a contact between the rigid
/// bodies `a` and `b`. Nothing is read when no filter is registered.
pub fn rejects(j: &Journal, a: u32, b: u32) -> Result<bool, Fallback> {
    rejects_with(&REGISTRY.read().unwrap_or_else(|e| e.into_inner()), j, a, b)
}

/// [`rejects`] over the filters `filters`.
pub fn rejects_with(filters: &ContactFilters, j: &Journal, a: u32, b: u32) -> Result<bool, Fallback> {
    if filters.is_empty() {
        return Ok(false);
    }
    ASKED.fetch_add(1, Ordering::Relaxed);
    let (a, b) = classify(j, a)
        .and_then(|a| Ok((a, classify(j, b)?)))
        .inspect_err(|_| {
            UNREAD.fetch_add(1, Ordering::Relaxed);
        })?;
    let refused = filters.rejects(a, b, j);
    if refused {
        REJECTED.fetch_add(1, Ordering::Relaxed);
    }
    Ok(refused)
}

/// The guest listener's entry (`0x00277a00`, `HAVOK_CONTACT_LISTENER`):
/// whether the registered filters refuse `event`'s pair. The caller sets
/// the event's reject word ([`REJECT`]) to 1; the listener's own first test
/// then returns, and the commit takes the contact out of its manager.
/// `false` with no filter registered, an event already rejected, or a side
/// with no entity.
pub fn refuses_event(j: &Journal, event: u32) -> Result<bool, Fallback> {
    if REGISTRY.read().unwrap_or_else(|e| e.into_inner()).is_empty() {
        return Ok(false);
    }
    match callback::event_bodies(j, event)? {
        Some((a, b)) => rejects(j, a, b),
        None => Ok(false),
    }
}

/// The event's reject word.
pub const REJECT: u32 = 0x20;

#[cfg(test)]
mod tests;
