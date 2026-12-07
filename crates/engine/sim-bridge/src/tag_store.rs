//! The process-wide typed tag store over guest memory
//! (docs/engine/sim-tags/tag-store.md).
//!
//! One [`TagStore`] holds the records the simulation reads from tags. It
//! reads through [`GuestTags`] (the tag index at `[0x4e3b44]`), is dropped
//! whenever `sim_core::epoch::SIM` moves (map load, revert, restore,
//! snapshot load) and decodes one tag again when the editor writes it
//! ([`written`], from `game::hot_glue`).

use guest_layout::entry::Cx;
use guest_layout::{Datum, GuestMemory};
use sim_objects::defs::GuestTags;
use sim_tags::TagBytes as _;
use sim_tags::{Record, TagStore};
use std::sync::Arc;
#[cfg(not(test))]
use std::sync::Mutex;

#[cfg(not(test))]
static STORE: Mutex<TagStore> = Mutex::new(TagStore::new());

/// Run `f` over the process store. Under test each thread holds its own, so
/// the synthetic images of a differential (one per seed, one thread per
/// test) never answer for each other; [`reset`] empties it between images.
fn with_store<R>(f: impl FnOnce(&mut TagStore) -> R) -> R {
    #[cfg(not(test))]
    {
        f(&mut STORE.lock().unwrap_or_else(|e| e.into_inner()))
    }
    #[cfg(test)]
    {
        thread_local!(static LOCAL: std::cell::RefCell<TagStore> = const { std::cell::RefCell::new(TagStore::new()) });
        LOCAL.with(|s| f(&mut s.borrow_mut()))
    }
}

/// Drop every decoded tag: a test has written a new image over guest memory.
#[cfg(test)]
pub fn reset() {
    with_store(TagStore::clear);
}

/// The `T` record of `tag`, decoded now if this epoch has not seen it.
/// `None` when the tag does not resolve or is not of `T`'s group; the
/// caller names which tag it expected.
///
/// A fault while decoding is a bug in a definition or in the map, so it
/// panics with the tag and the fault rather than answering a default.
pub fn record<T: Record>(cx: &Cx, tag: Datum) -> Option<Arc<T>> {
    cx.read(|m| record_in::<T>(m, tag))
}

/// [`record`] over a memory already held.
pub fn record_in<T: Record>(m: &dyn GuestMemory, tag: Datum) -> Option<Arc<T>> {
    with_store(|store| {
        store
            .get::<T>(&GuestTags(m), &sim_core::epoch::SIM, tag.raw())
            .unwrap_or_else(|e| panic!("tags: {:#010x} did not decode: {e:?}", tag.raw()))
    })
}

/// The loaded map's tag index as a [`sim_tags::TagBytes`] source over an
/// entry's memory: what a registered step reads its numbers from (the
/// damage seam's `strike_tags` and `recharge_tags`). Each read goes through
/// the entry's [`Cx`], so it holds no borrow of the memory.
pub struct CxTags(pub Cx);

impl sim_tags::TagBytes for CxTags {
    fn tag_count(&self) -> u32 {
        self.0.read(|m| GuestTags(m).tag_count())
    }

    fn locate(&self, index: u16) -> Result<Option<sim_tags::TagLoc>, sim_tags::Fault> {
        self.0.read(|m| GuestTags(m).locate(index))
    }

    fn read(&self, at: u32, buf: &mut [u8]) -> Result<(), sim_tags::Fault> {
        self.0.read(|m| GuestTags(m).read(at, buf))
    }
}

/// The `h3_damage_flags` of the model the biped definition `definition`
/// names (the `hlmt` extension); 0 for a definition that is not a biped or
/// has no model.
pub fn h3_damage_flags(cx: &Cx, definition: u32) -> u32 {
    let Some(bipd) = record::<sim_tags::generated::Bipd>(cx, Datum(definition)) else {
        return 0;
    };
    record::<sim_tags::generated::Hlmt>(cx, Datum(bipd.unit.obje.model.datum)).map_or(0, |model| model.h3_damage_flags)
}

/// The data address of the loaded map's Halo 3 `matg` (the converted sheet
/// the step reads its player information from), `None` when the map has
/// none. The tag index is searched once per epoch (a map load drops it).
pub fn h3_globals(cx: &Cx) -> Option<u32> {
    use sim_tags::formats::TagFormat;
    let find = || {
        cx.read(|m| {
            let tags = GuestTags(m);
            let n = tags.tag_count().min(u32::from(u16::MAX) + 1);
            (0..n).find_map(|i| {
                let loc = tags.locate(i as u16).ok().flatten()?;
                (loc.group == *b"matg" && tags.format_at(loc.address) == TagFormat::Halo3).then_some(loc.address)
            })
        })
    };
    #[cfg(not(test))]
    {
        static HELD: Mutex<Option<(u64, Option<u32>)>> = Mutex::new(None);
        let epoch = sim_core::epoch::SIM.get();
        let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
        match *held {
            Some((e, at)) if e == epoch => at,
            _ => {
                let at = find();
                *held = Some((epoch, at));
                at
            }
        }
    }
    #[cfg(test)]
    find()
}

/// The numbers a registered damage step takes neutral where the host reads
/// none, named once (docs/games/h3/bipeds.md, "The engine host").
pub fn damage_gap() {
    logging::gap!(
        (),
        "a registered damage step runs on neutral numbers where the host reads none: the difficulty scales (1), the record's hit flags (Halo 3's skip-table, no-kill and pass-through bits have no Halo 2 counterpart) and the object's damage flags beyond Halo 2's (docs/games/h3/bipeds.md, \"The engine host\")"
    );
}

/// Decode the simulation's groups now, for the start of a map: what an
/// eager load costs once instead of at the first tick that reads each.
pub fn load_all(m: &dyn GuestMemory) -> usize {
    with_store(|store| {
        store
            .load_all(&GuestTags(m), &sim_core::epoch::SIM, sim_tags::generated::SIM_GROUPS)
            .unwrap_or_else(|e| panic!("tags: a simulation tag did not decode: {e:?}"))
    })
}

/// Makes `table` the loaded map's format table (`sim_tags::formats`): what
/// a reader asks a tag's format of until the next map starts.
pub fn install_formats(table: sim_tags::formats::FormatTable) {
    sim_tags::formats::install(table);
}

/// Starts the match's movement model from the loaded map's sandbox word
/// (`halo1`, `halo2`, `halo3`; empty or unknown is Halo 2's, the unknown
/// one said): rules may override it before the first tick
/// (`sim_objects::movement`, docs/games/h1/physics.md, "Which objects").
pub fn start_movement(word: &str) {
    let model = if word.trim().is_empty() {
        sim_objects::movement::MovementModel::Halo2
    } else {
        sim_objects::movement::MovementModel::from_word(word).unwrap_or_else(|| {
            logging::warn!(target: "sandbox", "movement model {word:?} is not halo1, halo2 or halo3; Halo 2's runs");
            sim_objects::movement::MovementModel::Halo2
        })
    };
    sim_objects::movement::start(model);
    // A new map: the game stores a registered step holds start empty.
    sim_objects::steps::reset_stores();
}

/// The loaded map's tag `datum`'s source format ([`install_formats`]).
pub fn format_of(datum: u32) -> sim_tags::formats::TagFormat {
    sim_tags::formats::of(datum)
}

/// A tag's bytes changed (`hot_tags::TagWrite`, after `edit.set` or a
/// revert): decode it again from the guest.
pub fn written(m: &dyn GuestMemory, tag: u32) {
    with_store(|store| {
        if let Err(e) = store.written(&GuestTags(m), &sim_core::epoch::SIM, tag) {
            // Drop it: the next read decodes from the guest and names the fault.
            store.clear();
            logging::info!(target: "tags", "tag {tag:#010x} did not decode after a write ({e:?}); the store is dropped");
        }
    })
}
