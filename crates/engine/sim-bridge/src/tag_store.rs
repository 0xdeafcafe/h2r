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
use sim_objects::movement::MovementModel;
use sim_objects::steps::{MovementGlobals, MovementTable};
use sim_tags::formats::TagFormat;
use sim_tags::TagBytes;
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

/// The first globals sheet in the requested format. A built map may have
/// its original globals and a separate sheet for the match's model.
fn find_globals(tags: &dyn TagBytes, format: TagFormat) -> Option<u32> {
    let n = tags.tag_count().min(u32::from(u16::MAX) + 1);
    (0..n).find_map(|i| {
        let loc = tags.locate(i as u16).ok().flatten()?;
        (loc.group == *b"matg" && tags.format_at(loc.address) == format).then_some(loc.address)
    })
}

#[cfg(not(test))]
static GLOBALS: Mutex<Option<(u64, TagFormat, Option<u32>)>> = Mutex::new(None);

/// Cache the address, including a missing sheet, until the next epoch.
pub(crate) fn globals(tags: &dyn TagBytes, format: TagFormat) -> Option<u32> {
    #[cfg(not(test))]
    {
        let epoch = sim_core::epoch::SIM.get();
        let mut held = GLOBALS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((e, f, at)) = *held
            && (e, f) == (epoch, format)
        {
            return at;
        }
        let at = find_globals(tags, format);
        *held = Some((epoch, format, at));
        at
    }
    #[cfg(test)]
    find_globals(tags, format)
}

/// Capture the first movement row at map load. Navigation is built for
/// these same numbers, so neither consumer re-reads the block on edits.
fn movement_table(tags: &dyn TagBytes, layout: &MovementGlobals) -> Result<Option<MovementTable>, sim_tags::Fault> {
    let Some(matg) = globals(tags, layout.format) else { return Ok(None) };
    let mut header = [0; 8];
    let at = matg.checked_add(layout.table).ok_or(sim_tags::Fault::Read { at: matg, len: layout.table })?;
    tags.read(at, &mut header)?;
    let count = sim_tags::read::u32_at(&header, 0);
    let block = sim_tags::read::u32_at(&header, 4);
    if count == 0 || block == 0 {
        return Ok(None);
    }
    let mut row = [0; MovementTable::NAMES.len() * 4];
    tags.read(block, &mut row)?;
    Ok(Some(MovementTable::from_floats(layout.row_offsets.map(|offset| sim_tags::read::f32_at(&row, offset)))))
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
    #[cfg(not(test))]
    {
        *GLOBALS.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// Starts the match on the loaded map's sandbox words (`halo1`, `halo2`,
/// `halo3`; empty or unknown is Halo 2's, the unknown one said): `rules` for
/// shields, damage and weapons, `physics` for everything that moves, as
/// `sim_objects::steps::MovementSteps::whole` answers it. Rules may override the
/// physics before the first tick (`sim_objects::movement`,
/// docs/games/h1/physics.md, "Which objects").
/// Call after [`install_formats`]. Returns the physics the match runs, with
/// the same table used by the simulation so navigation can derive its
/// profile from the named fields.
pub fn start_movement(m: &dyn GuestMemory, rules: &str, physics: &str) -> (MovementModel, Option<MovementTable>) {
    let steps = sim_objects::steps::registered();
    let physics = steps.whole(movement_model(physics));
    let layout = steps.for_model(physics).and_then(|step| step.globals());
    let table = layout.and_then(|layout| {
        movement_table(&GuestTags(m), layout)
            .unwrap_or_else(|e| {
                logging::error!(target: "tags", "{physics} movement table did not decode: {e:?}");
                None
            })
            .map(|row| (layout.format, row))
    });
    sim_objects::movement::start(movement_model(rules), physics, table);
    // A new map: the game stores a registered step holds start empty.
    sim_objects::steps::reset_stores();
    (physics, table.map(|(_, row)| row))
}

/// The model a sandbox word names; empty or unknown is Halo 2's, the
/// unknown one said.
fn movement_model(word: &str) -> MovementModel {
    if word.trim().is_empty() {
        return MovementModel::Halo2;
    }
    MovementModel::from_word(word).unwrap_or_else(|| {
        logging::warn!(target: "sandbox", "movement model {word:?} is not halo1, halo2 or halo3; Halo 2's runs");
        MovementModel::Halo2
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

    use sim_objects::movement::MovementModel;
    use sim_objects::steps::MovementSteps;
    use sim_objects::vehicle_behaviour::{Motion, Tick, VehicleBehaviour, VehicleBehaviours};
    use sim_tags::formats::TagFormat;

    #[test]
    fn movement_table_uses_the_matching_globals_and_takes_one_snapshot() {
        use sim_objects::steps::{MovementGlobals, MovementTable};
        use sim_tags::{Fault, TagBytes, TagLoc};

        struct Sheets {
            count: u32,
            block: u32,
            row: [f32; 16],
        }
        impl TagBytes for Sheets {
            fn tag_count(&self) -> u32 {
                3
            }
            fn locate(&self, index: u16) -> Result<Option<TagLoc>, Fault> {
                let group = if index == 1 { *b"bipd" } else { *b"matg" };
                Ok(Some(TagLoc { datum: index.into(), group, address: (1 + u32::from(index)) * 0x100 }))
            }
            fn format_at(&self, at: u32) -> TagFormat {
                if at == 0x100 { TagFormat::default() } else { TagFormat::ALL[1] }
            }
            fn read(&self, at: u32, buf: &mut [u8]) -> Result<(), Fault> {
                match (at, buf.len()) {
                    (0x320, 8) => {
                        buf[..4].copy_from_slice(&self.count.to_le_bytes());
                        buf[4..].copy_from_slice(&self.block.to_le_bytes());
                    }
                    (0x400, 64) => {
                        for (dst, f) in buf.chunks_exact_mut(4).zip(self.row) {
                            dst.copy_from_slice(&f.to_le_bytes());
                        }
                    }
                    _ => return Err(Fault::Read { at, len: buf.len() as u32 }),
                }
                Ok(())
            }
        }
        let mut layout = MovementGlobals {
            format: TagFormat::ALL[1],
            table: 0x20,
            row_offsets: std::array::from_fn(|i| 4 * i),
            run_forward: 0,
            airborne_acceleration: 0,
            stun_movement_penalty: 0,
            stun_jumping_penalty: 0,
        };
        let mut sheets = Sheets { count: 1, block: 0x400, row: std::array::from_fn(|i| (i + 1) as f32) };
        layout.row_offsets.swap(0, 15);
        let read = |s: &Sheets| super::movement_table(s, &layout);
        let row = read(&sheets).unwrap().unwrap();
        let mut expected = sheets.row;
        expected.swap(0, 15);
        assert_eq!(row, MovementTable::from_floats(expected));
        assert_eq!((row.jump_velocity, row.gravity_scale), (16.0, 1.0));
        assert_eq!(super::movement_table(&sheets, &MovementGlobals { format: TagFormat::ALL[2], ..layout }), Ok(None));
        sheets.row[15] = 9.0;
        assert_eq!(row.jump_velocity, 16.0);
        assert_eq!(read(&sheets).unwrap().unwrap().jump_velocity, 9.0);
        sheets.count = 0;
        assert_eq!(read(&sheets), Ok(None));
        sheets.count = 1;
        sheets.block = 0;
        assert_eq!(read(&sheets), Ok(None));
        sheets.block = 0x500;
        assert_eq!(read(&sheets), Err(Fault::Read { at: 0x500, len: 64 }));
    }

    /// A Halo 3 behaviour, as `h3-sim` registers: it claims Halo 3's format.
    struct Halo3;

    /// Halo 3's step, as `h3-sim`'s: it moves bipeds and no vehicle.
    struct Bipeds;

    impl sim_objects::steps::MovementStep for Bipeds {
        fn model(&self) -> MovementModel {
            MovementModel::Halo3
        }
        fn serves(&self, kind: sim_objects::movement::Kind) -> bool {
            kind == sim_objects::movement::Kind::Biped
        }
        fn claims(&self, format: TagFormat) -> bool {
            format == TagFormat::Halo3
        }
        fn step(
            &self,
            _: sim_objects::movement::Kind,
            _: u32,
            _: &mut dyn sim_objects::steps::StepHost,
        ) -> sim_objects::steps::Step {
            sim_objects::steps::Step::Ran
        }
    }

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

    /// The physics a match asked for `word` runs, and the behaviour the
    /// bridge's `game_behaviour` picks for a vehicle in `format` under it.
    fn pick(word: &str, format: TagFormat) -> (MovementModel, Option<MovementModel>) {
        let mut all = VehicleBehaviours::default();
        all.register(Arc::new(Halo3));
        let mut steps = MovementSteps::default();
        steps.register(Arc::new(sim_objects::vehicle::Halo2Step));
        steps.register(Arc::new(Bipeds));
        let physics = steps.whole(super::movement_model(word));
        (physics, all.for_vehicle(physics, format).map(|b| b.model()))
    }

    /// Under Halo 3's physics a Halo 3 vehicle, the Hornet or the Chopper,
    /// has its behaviours on top of Halo 2's update; no other has.
    #[test]
    fn halo_3s_physics_runs_its_behaviours_on_its_vehicles_only() {
        let h3 = MovementModel::Halo3;
        assert_eq!(pick("halo3", TagFormat::Halo3), (h3, Some(h3)));
        for format in [TagFormat::Halo1, TagFormat::Halo2] {
            assert_eq!(pick("halo3", format), (h3, None), "{format:?}");
        }
    }

    #[test]
    fn a_vehicle_of_any_game_runs_no_behaviour_of_another_physics() {
        for word in ["halo2", "", "nonsense"] {
            for format in TagFormat::ALL {
                assert_eq!(pick(word, format), (MovementModel::Halo2, None), "{word:?} {format:?}");
            }
        }
    }
}
