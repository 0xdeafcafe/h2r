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

/// Runs `f` over the process store: the one the render side's readers share
/// (`scene_extract::GuestRead::with_tag_store`), so a tag write or an epoch
/// drops what they decoded too.
pub fn with_shared(f: &mut dyn FnMut(&mut TagStore)) {
    with_store(|store| f(store));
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
/// A fault while decoding is a bug in a definition or in the map: it logs
/// once per tag with the fault and answers `None`, as an unresolved tag does.
pub fn record<T: Record>(cx: &Cx, tag: Datum) -> Option<Arc<T>> {
    cx.read(|m| record_in::<T>(m, tag))
}

/// [`record`] over a memory already held.
pub fn record_in<T: Record>(m: &dyn GuestMemory, tag: Datum) -> Option<Arc<T>> {
    with_store(|store| {
        store
            .get::<T>(&GuestTags(m), &sim_core::epoch::SIM, tag.raw())
            .unwrap_or_else(|e| {
                logging::error_once!(target: "tags", key: tag.raw(), "tag {:#010x} did not decode: {e:?}", tag.raw());
                None
            })
    })
}

/// The loaded map's tag index as a [`sim_tags::TagBytes`] source over an
/// entry's memory: what a registered step reads its numbers from (the
/// damage seam's aftermath, the grenade and unit steps). Each read goes through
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

/// The jump velocity and gravity scale of the loaded map's Halo 3 movement
/// table (`matg` `h3_biped_movement`, the first and last of its sixteen
/// floats), `None` when the map has no Halo 3 `matg` or its table is
/// empty. Read once at a map's load, after [`install_formats`]: the match's
/// movement as the nav links are made for it
/// (`bots::movement::MovementProfile::of_model`).
pub fn h3_movement(m: &dyn GuestMemory) -> Option<(f32, f32)> {
    use sim_tags::formats::TagFormat;
    let tags = GuestTags(m);
    let n = tags.tag_count().min(u32::from(u16::MAX) + 1);
    let matg = (0..n).find_map(|i| {
        let loc = tags.locate(i as u16).ok().flatten()?;
        (loc.group == *b"matg" && tags.format_at(loc.address) == TagFormat::Halo3).then_some(loc.address)
    })?;
    let at = matg + crate::sim_biped::MATG_MOVEMENT;
    let (count, block) = (m.u32(at).ok()?, m.u32(at + 4).ok()?);
    if count == 0 || block == 0 {
        return None;
    }
    let float = |i: u32| m.u32(block + 4 * i).ok().map(f32::from_bits);
    Some((float(0)?, float(15)?))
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
/// one said), with `own_game` when the sandbox's Gameplay is the level's
/// own game (each vehicle then runs the game of its format): rules may
/// override it before the first tick (`sim_objects::movement`,
/// docs/games/h1/physics.md, "Which objects").
pub fn start_movement(word: &str, own_game: bool) {
    sim_objects::movement::start(movement_model(word), own_game);
    // A new map: the game stores a registered step holds start empty.
    sim_objects::steps::reset_stores();
}

/// The model a sandbox word names; empty or unknown is Halo 2's, the
/// unknown one said.
fn movement_model(word: &str) -> sim_objects::movement::MovementModel {
    if word.trim().is_empty() {
        return sim_objects::movement::MovementModel::Halo2;
    }
    sim_objects::movement::MovementModel::from_word(word).unwrap_or_else(|| {
        logging::warn!(target: "sandbox", "movement model {word:?} is not halo1, halo2 or halo3; Halo 2's runs");
        sim_objects::movement::MovementModel::Halo2
    })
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use sim_objects::movement::{MovementModel, vehicle_game};
    use sim_objects::vehicle_behaviour::{Motion, Tick, VehicleBehaviour, VehicleBehaviours};
    use sim_tags::formats::TagFormat;

    /// A Halo 3 behaviour, as `h3-sim` registers: it claims Halo 3's format.
    struct Halo3;

    impl VehicleBehaviour for Halo3 {
        fn model(&self) -> MovementModel {
            MovementModel::Halo3
        }
        fn claims(&self, format: TagFormat) -> bool {
            format == TagFormat::Halo3
        }
        fn applies(&self, _: &dyn Fn(u32) -> u32) -> bool {
            true
        }
        fn step(&self, _: &dyn Fn(u32) -> u32, m: Motion, _: Tick) -> Motion {
            m
        }
    }

    /// The game a vehicle in `format` runs under the loaded map's sandbox
    /// word and Gameplay, and the behaviour the bridge's `game_behaviour`
    /// picks for it.
    fn pick(word: &str, own_game: bool, format: TagFormat) -> (MovementModel, Option<MovementModel>) {
        let mut all = VehicleBehaviours::default();
        all.register(Arc::new(Halo3));
        let game = vehicle_game(super::movement_model(word), own_game, format);
        (game, all.for_vehicle(game, format).map(|b| b.model()))
    }

    #[test]
    fn gameplay_halo_2_and_a_disc_map_run_no_games_vehicle_behaviour() {
        for word in ["halo2", ""] {
            for format in TagFormat::ALL {
                assert_eq!(pick(word, false, format), (MovementModel::Halo2, None), "{word:?} {format:?}");
            }
        }
    }

    #[test]
    fn gameplay_halo_3_runs_its_behaviour_on_its_vehicles_only() {
        assert_eq!(pick("halo3", false, TagFormat::Halo3).1, Some(MovementModel::Halo3));
        assert_eq!(pick("halo3", false, TagFormat::Halo2).1, None);
        assert_eq!(pick("halo3", false, TagFormat::Halo1).1, None);
    }

    #[test]
    fn gameplay_halo_1_names_halo_1_and_runs_no_halo_3_behaviour() {
        for format in TagFormat::ALL {
            assert_eq!(pick("halo1", false, format), (MovementModel::Halo1, None), "{format:?}");
        }
    }

    #[test]
    fn its_own_game_runs_each_vehicle_by_its_format() {
        for word in ["halo1", "halo2", "halo3"] {
            assert_eq!(pick(word, true, TagFormat::Halo1), (MovementModel::Halo1, None));
            assert_eq!(pick(word, true, TagFormat::Halo2), (MovementModel::Halo2, None));
            assert_eq!(pick(word, true, TagFormat::Halo3), (MovementModel::Halo3, Some(MovementModel::Halo3)));
        }
    }
}
