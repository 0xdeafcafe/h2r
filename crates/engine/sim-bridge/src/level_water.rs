//! Active BSP water loaded by the game supplying its level packs. The
//! projection belongs to the World and can be rebuilt from the loaded BSP.

use std::sync::{Arc, Mutex};

use guest_layout::{game, global, memory::GuestMemory, points};
use hooks::{BuildError, Builder, Feature, Manifest, SnapshotPolicy};
use sim_core::water::Bodies;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Structure {
    pub index: u16,
    pub checksum: u32,
    address: u32,
    map_name: [u8; 32],
    map_checksum: u32,
}

impl Structure {
    /// Capture the active BSP's identity without loading any of its assets.
    pub fn read(guest: &dyn GuestMemory) -> Option<Self> {
        let globals = game::GameGlobals::current(guest).ok()??;
        let index = u16::try_from(globals.active_bsp(guest).ok()?).ok()?;
        let address = guest
            .u32(sim_collision::layout::ACTIVE_STRUCTURE)
            .ok()
            .filter(|&address| address != 0)?;
        let checksum = guest.u32(address.checked_add(8)?).ok()?;
        let map_checksum = game::cache_checksum(guest).ok()?;
        let mut map_name = [0; 32];
        guest
            .read(global::CACHE_MAP_NAME.base, &mut map_name)
            .ok()?;
        Some(Self {
            index,
            checksum,
            address,
            map_name,
            map_checksum,
        })
    }

    /// The loaded map's name as its cache header holds it, without its
    /// padding: what a map's own items are found by.
    pub fn map_name(&self) -> &str {
        let end = self.map_name.iter().position(|&b| b == 0).unwrap_or(self.map_name.len());
        std::str::from_utf8(&self.map_name[..end]).unwrap_or_default()
    }
}

/// A snapshot of one BSP's waves. The loader finishes populating it before
/// sharing it with simulation and presentation.
type Waves = Arc<Bodies>;

#[derive(Default)]
pub(crate) struct State {
    active: Mutex<Option<(Structure, Waves)>>,
}

impl State {
    fn refresh(&self, structure: Option<Structure>, load: &dyn Fn(Structure) -> Bodies) {
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if active.as_ref().map(|(key, _)| *key) != structure {
            *active = structure.map(|key| (key, Arc::new(load(key))));
        }
    }

    fn clear(&self) {
        *self.active.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    fn snapshot(&self, accepts: impl FnOnce(Structure) -> bool) -> Option<Waves> {
        let active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let (key, waves) = active.as_ref()?;
        accepts(*key).then(|| Arc::clone(waves))
    }

    fn is_underwater(&self, structure: Structure, eye: [f32; 3], tick: u32) -> bool {
        self.snapshot(|key| key == structure)
            .and_then(|waves| waves.depth(eye, tick))
            .is_some_and(|depth| depth > 0.0)
    }
}

fn process_state() -> Arc<State> {
    Arc::clone(
        crate::world::lock(&crate::world::WORLD)
            .derived()
            .expect("world holds level water"),
    )
}

/// The snapshot read by the buoyancy phase.
pub(crate) fn current() -> Option<Waves> {
    process_state().snapshot(|_| true)
}

/// Test an eye against the active waves for the BSP a view draws.
/// Look up the key on each draw so a restore can replace the waves.
pub fn is_underwater(structure: Structure, eye: [f32; 3], tick: u32) -> bool {
    process_state().is_underwater(structure, eye, tick)
}

/// The file the loaded map was copied from, out of the guest's memory.
type Locator = fn(&dyn GuestMemory) -> Option<String>;
type Loader = dyn Fn(Structure, Option<String>) -> Bodies + Send + Sync;

/// Invokes the game's map asset loader on the CPU's lifecycle. The loaded
/// data is derived from the active BSP, including when a checkpoint or
/// machine snapshot restores it.
#[derive(Clone)]
pub struct Install {
    locate: Locator,
    load: Arc<Loader>,
}

impl Install {
    pub fn new(load: impl Fn(Structure) -> Bodies + Send + Sync + 'static) -> Self {
        Self::with_file(|_| None, move |structure, _| load(structure))
    }

    /// As [`Self::new`], for a loader that reads the level's own file, whose
    /// path `locate` finds. The guest's memory is let go before `load` runs.
    pub fn with_file(locate: Locator, load: impl Fn(Structure, Option<String>) -> Bodies + Send + Sync + 'static) -> Self {
        Self { locate, load: Arc::new(load) }
    }

    /// Bring `state` to the BSP of `guest`.
    fn refresh(&self, state: &State, guest: runtime::ffi::MemoryGuard<'_>) {
        let structure = Structure::read(&*guest);
        let file = (self.locate)(&*guest);
        drop(guest);
        state.refresh(structure, &|structure| (self.load)(structure, file.clone()));
    }

    /// A machine snapshot carries no wave pixels. Rebuild the projection
    /// from the restored guest in the existing World section's load.
    pub(crate) fn restore(&self, rt: &runtime::Runtime) {
        let state = process_state();
        state.clear();
        self.refresh(&state, rt.memory());
    }
}

impl Feature for Install {
    fn manifest(&self) -> Manifest {
        Manifest::new("level-water", "The active structure's simulation waves")
            .always_on()
            .doc("docs/engine/native-render/water.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        for (point, label) in [
            (
                &points::STRUCTURE_BSP_ACTIVATE,
                "load waves for the active structure",
            ),
            (
                &points::GAME_STATE_REVERT,
                "load waves after checkpoint revert",
            ),
            (
                &points::GAME_STATE_RESTORE,
                "load waves after game state restore",
            ),
        ] {
            let install = self.clone();
            b.raw()
                .observe_after(point, label, move |o| install.refresh(&process_state(), o.guest()))
                .first()
                .optional();
        }
        for (point, label) in [
            (
                &points::STRUCTURE_BSP_DEACTIVATE,
                "release the old structure's waves",
            ),
            (&points::GAME_DISPOSE_MAP, "release the old map's waves"),
        ] {
            b.raw()
                .observe_after(point, label, |_| process_state().clear())
                .optional();
        }
        b.snapshot(SnapshotPolicy::Stateless);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;
    use sim_core::water::{Sample, WaveSurfaces};

    struct Sheet(f32);

    impl WaveSurfaces for Sheet {
        fn sample(&self, position: [f32; 3], _tick: u32) -> Option<Sample> {
            if !(0.0..=8.0).contains(&position[0]) || !(0.0..=8.0).contains(&position[1]) {
                return None;
            }
            Some(Sample {
                height: self.0,
                normal: [0.0, 0.0, 1.0],
                ..Default::default()
            })
        }
    }

    fn guest(index: i16, structure_checksum: u32) -> FakeGuest {
        const GLOBALS: u32 = 0x0060_0000;
        const STRUCTURE: u32 = 0x0060_4000;
        let mut guest = FakeGuest::new();
        guest
            .put_u32(global::GAME_GLOBALS.base, GLOBALS)
            .put_u16(GLOBALS + 2, index as u16)
            .put_u32(sim_collision::layout::ACTIVE_STRUCTURE, STRUCTURE)
            .put_u32(STRUCTURE + 8, structure_checksum)
            .put_u32(global::CACHE_MAP_NAME.base - 0x198 + 0x2d0, 0x1122_3344);
        guest
    }

    #[test]
    fn only_an_eye_below_the_active_sheet_is_underwater() {
        let state = State::default();
        let key = Structure::read(&guest(0, 2)).unwrap();
        let other = Structure::read(&guest(1, 3)).unwrap();
        let below = [4.0, 4.0, 8.0];
        assert!(!state.is_underwater(key, below, 0));
        state.refresh(Some(key), &|_| {
            let waves = Bodies::default();
            waves.register(Arc::new(Sheet(10.0)));
            waves
        });
        assert!(state.is_underwater(key, below, 0));
        assert!(!state.is_underwater(key, [4.0, 4.0, 12.0], 0));
        assert!(!state.is_underwater(key, [4.0, 4.0, 10.0], 0));
        assert!(!state.is_underwater(key, [20.0, 4.0, 8.0], 0));
        assert!(!state.is_underwater(other, below, 0));
        state.refresh(Some(other), &|_| Bodies::default());
        assert!(!state.is_underwater(other, below, 0));
    }

    #[test]
    fn reusing_the_bsp_address_replaces_wet_state_and_keeps_other_worlds_independent() {
        let world = || {
            crate::world::with_table(Arc::new(Mutex::new(
                crate::sim_sound::entries::Table::guest(),
            )))
        };
        let world_a = world();
        let world_b = world();
        let a = world_a.derived::<Arc<State>>().unwrap();
        let b = world_b.derived::<Arc<State>>().unwrap();
        let load = |key: Structure| {
            let waves = Bodies::default();
            if key.checksum == 2 {
                waves.register(Arc::new(Sheet(10.0)));
            }
            waves
        };
        let wet = Structure::read(&guest(0, 2));
        let dry = Structure::read(&guest(1, 3));
        assert_eq!(dry.unwrap().address, wet.unwrap().address);
        a.refresh(wet, &load);
        b.refresh(dry, &load);
        let wet_waves = a.snapshot(|key| Some(key) == wet).unwrap();
        a.refresh(wet, &|_| panic!("the same structure does not reload"));
        assert_eq!(wet_waves.depth([1.0, 1.0, 8.0], 0), Some(2.0));
        assert!(b.snapshot(|_| true).unwrap().is_empty());

        use sim_objects::buoyancy::{Floater, step_in};
        use sim_objects::vehicle_behaviour::Motion;

        let vehicle = Floater {
            mass: 100.0,
            density: 0.23,
            drag: [0.0; 3],
            min: [-0.5, -0.5, -0.25],
            max: [0.5, 0.5, 0.25],
            center_of_mass: [0.0; 3],
        };
        let still = Motion {
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            linear: [0.0; 3],
            angular: [0.0; 3],
        };
        let step = |waves: &Bodies| {
            step_in(
                waves,
                0,
                &vehicle,
                [3.0, 2.0, 5.0],
                still,
                1.0 / 30.0,
                4.1712,
            )
        };
        assert!(
            step(&wet_waves).linear[2] > 0.0,
            "wet vehicle gets an upward impulse"
        );
        assert_eq!(
            step(&b.snapshot(|_| true).unwrap()),
            still,
            "dry vehicle is untouched"
        );

        b.refresh(wet, &load);
        a.refresh(dry, &load);
        assert!(a.snapshot(|key| Some(key) == wet).is_none());
        assert!(a.snapshot(|key| Some(key) == dry).unwrap().is_empty());
        assert_eq!(
            b.snapshot(|_| true).unwrap().depth([1.0, 1.0, 8.0], 0),
            Some(2.0)
        );
        assert_eq!(wet_waves.depth([1.0, 1.0, 8.0], 0), Some(2.0));

        a.refresh(Structure::read(&guest(-1, 3)), &load);
        assert!(a.snapshot(|_| true).is_none());
    }

    #[test]
    fn a_view_rechecks_its_identity_after_publication_or_restore() {
        let state = State::default();
        let mut guest = guest(0, 2);
        guest.put(global::CACHE_MAP_NAME.base, b"wet");
        let key = Structure::read(&guest).unwrap();
        assert!(state.snapshot(|active| active == key).is_none());
        let load = |height| {
            move |_| {
                let waves = Bodies::default();
                waves.register(Arc::new(Sheet(height)));
                waves
            }
        };
        state.refresh(Some(key), &load(10.0));
        let before = state.snapshot(|active| active == key).unwrap();
        state.clear();
        state.refresh(Some(key), &load(20.0));
        let after = state.snapshot(|active| active == key).unwrap();
        assert_eq!(before.depth([0.0, 0.0, 0.0], 0), Some(10.0));
        assert_eq!(after.depth([0.0, 0.0, 0.0], 0), Some(20.0));

        guest.put(global::CACHE_MAP_NAME.base, b"dry");
        let next = Structure::read(&guest).unwrap();
        assert_ne!(next, key);
        state.refresh(Some(next), &|_| Bodies::default());
        assert!(state.snapshot(|active| active == key).is_none());
    }
}
