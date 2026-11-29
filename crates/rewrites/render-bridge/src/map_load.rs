//! The native stages' part of the map load
//! (docs/graphics/native-map-load.md).
//!
//! Retail has every resource of a map resident before the game's first
//! frame: activation (`GAME_ACTIVATE`, `0x0018f000`) reads the cache file
//! in with the loading screen up and returns with the map and its first
//! BSP in. The native stages load their own sets from the map file on
//! workers. Each registers a [`Set`]. When activation returns, and when a
//! BSP switch or a revert asks for the BSP again, [`finish`] starts every
//! set's load and waits on the guest's thread until each is resident.
//! Campaign activation presents its loading overlay during the wait.
//! No game tick or game view runs before the sets are in. A game view that finds a set still not
//! resident after that is a gap, which [`not_resident`] logs once by name
//! and the stage draws as nothing.
//!
//! A map load [`finish`] did not wait on (a snapshot restore resets the
//! native state with no activation, a live edit reloads the BSP) keeps
//! the old wait: the stage holds its frame back
//! (`crate::frame_wait::hold`) until its set publishes.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use guest_layout::memory::GuestMemory;

use crate::native_hud::{self, loading};
use crate::native_map_work::{bsp_generation, generation};

/// Where one set is for the map the guest has loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Poll {
    /// Published: drawn from the first game frame.
    Resident,
    /// Its load is running.
    Loading,
    /// The stage has no work for this map (it is off, or the map has
    /// nothing it draws).
    Idle,
}

/// One native stage's map set.
pub trait Set: Send + Sync {
    /// The stage, as a panic names it.
    fn name(&self) -> &'static str;
    /// Starts the set's load for the map `mem` has loaded if it has not
    /// started, publishes what its worker finished, and says where it is.
    /// Called on the guest's thread, as the stage's draw is.
    fn poll(&self, mem: &dyn GuestMemory) -> Poll;
}

static SETS: Mutex<Vec<Arc<dyn Set>>> = Mutex::new(Vec::new());

/// The map load (`native_map_work::generation`, `bsp_generation`) whose
/// sets [`finish`] waited for.
static LOADED: Mutex<Option<(u64, u64)>> = Mutex::new(None);

/// How long [`finish`] waits before it names the sets still loading. A
/// map's sets load in a few seconds; one that never publishes would hold
/// the loading screen up for good.
pub const LIMIT: Duration = Duration::from_secs(180);

/// The time between polls.
const POLL: Duration = Duration::from_millis(2);

/// Adds a stage's set to the map load (installation). A stage installed
/// again replaces its set.
pub fn register(set: Arc<dyn Set>) {
    let mut sets = SETS.lock().unwrap_or_else(|e| e.into_inner());
    sets.retain(|s| s.name() != set.name());
    sets.push(set);
}

/// Whether the current map load's sets were all resident before its first
/// game frame ([`finish`]).
pub fn loaded() -> bool {
    *LOADED.lock().unwrap_or_else(|e| e.into_inner()) == Some((generation(), bsp_generation()))
}

/// A stage that had work in this frame and found its set not resident.
/// After the map load [`finish`] waited for, that is a gap: logged once by
/// name, and the caller draws nothing. Before (a load [`finish`] did not
/// wait on), the frame is held back (`crate::frame_wait::hold`).
pub fn not_resident(stage: &'static str, what: impl std::fmt::Display) {
    if loaded() {
        crate::gap::once(format_args!("one_frame: {stage}: {what} not resident after the map load"));
        return;
    }
    crate::frame_wait::hold(stage);
}

/// The scenario in the successfully activated campaign's game options.
fn campaign_path(mem: &dyn GuestMemory) -> Option<String> {
    use guest_layout::game::{GameGlobals, MODE_CAMPAIGN};
    let options = GameGlobals::current(mem).ok()??.options();
    if options.mode(mem).ok()? != MODE_CAMPAIGN {
        return None;
    }
    // Game options scenario path, as published by the level boot request.
    let bytes = mem.cstr(options.addr + 0x1c, 0x103).ok()?;
    String::from_utf8(bytes).ok().filter(|path| !path.is_empty())
}

/// The whole-map activation is the owner of the loading overlay. A BSP
/// change or revert uses the same wait, with the last game frame up.
pub(crate) fn finish_activation(runtime: &runtime::Runtime) {
    let screen = native_hud::host().and_then(|host| {
        let path = campaign_path(&*runtime.memory())?;
        Some((host, path))
    });
    finish_with(runtime, screen);
}

/// The map load's end: starts every registered set's load and waits until
/// none is loading, polling each with the guest's memory (taken for the
/// poll only, so other threads read it in between). Then the frame clock
/// ticks once (`timeline::frame`): what published during the load is
/// resident from the first game frame, as a set published in a frame is
/// from the next. A set still loading after [`LIMIT`] stops by name. With
/// no set registered (no native renderer) there is nothing to wait for.
pub fn finish(runtime: &runtime::Runtime) {
    finish_with(runtime, None);
}

fn finish_with(runtime: &runtime::Runtime, mut screen: Option<(Arc<dyn native_hud::Host>, String)>) {
    let sets = SETS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let key = (generation(), bsp_generation());
    if sets.is_empty() {
        return;
    }
    let start = Instant::now();
    let mut next_frame = start;
    let mut timers = loading::Timers::default();
    let wait = wait_for(&sets, &|poll| poll(&*runtime.memory()), LIMIT, |pending| {
        let Some((host, path)) = &screen else { return };
        let now = Instant::now();
        if now < next_frame {
            return;
        }
        // A ready or idle set contributes its share; the load ends when
        // the last pending set publishes. Guest time is stopped here.
        let inputs = loading::Inputs {
            now: now.duration_since(start).as_secs_f32(),
            start: 0.0,
            progress: Some((sets.len() - pending) as f32 / sets.len() as f32),
            duration: 0.0,
        };
        let placed = {
            let mut mem = runtime.memory();
            crate::scene_step::begin_loading(&*mem);
            host.loading_copy(&mut *mem, path, inputs, &mut timers)
        };
        // Present callbacks and the renderer run without the guest lock.
        crate::scene_step::finish_loading(placed);
        if !placed {
            screen = None;
        }
        next_frame = Instant::now() + Duration::from_secs_f64(1.0 / 30.0);
    });
    if let Err(loading) = wait {
        panic!(
            "map load: {} still loading after {} s",
            loading.join(", "),
            LIMIT.as_secs()
        );
    }
    timeline::frame();
    *LOADED.lock().unwrap_or_else(|e| e.into_inner()) = Some(key);
}

/// Polls `sets` until none is loading: `Err` with the names of those still
/// loading after `limit`.
/// `with_memory` runs its argument with the guest's memory.
fn wait_for(
    sets: &[Arc<dyn Set>],
    with_memory: &dyn Fn(&mut dyn FnMut(&dyn GuestMemory)),
    limit: Duration,
    mut while_loading: impl FnMut(usize),
) -> Result<(), Vec<&'static str>> {
    let start = Instant::now();
    loop {
        let mut loading = Vec::new();
        with_memory(&mut |mem| {
            loading = sets
                .iter()
                .filter(|set| set.poll(mem) == Poll::Loading)
                .map(|set| set.name())
                .collect();
        });
        if loading.is_empty() {
            return Ok(());
        }
        if start.elapsed() >= limit {
            return Err(loading);
        }
        while_loading(loading.len());
        std::thread::sleep(POLL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    struct Flat;

    impl GuestMemory for Flat {
        fn read(&self, _: u32, out: &mut [u8]) -> Result<(), guest_layout::memory::MemFault> {
            out.fill(0);
            Ok(())
        }
        fn write(&mut self, _: u32, _: &[u8]) -> Result<(), guest_layout::memory::MemFault> {
            Ok(())
        }
    }

    #[test]
    fn activation_selects_the_campaign_options_path() {
        use guest_layout::game::{MODE_CAMPAIGN, MODE_MAIN_MENU, MODE_MULTIPLAYER, OPTIONS};
        use guest_layout::global::GAME_GLOBALS;
        use guest_layout::testing::FakeGuest;
        let mut guest = FakeGuest::new();
        let globals = 0x10000;
        guest.put_u32(GAME_GLOBALS.base, globals);
        guest.put(globals + OPTIONS + 0x1c, b"scenario\x00");
        for mode in [MODE_MAIN_MENU, MODE_MULTIPLAYER] {
            guest.put_u32(globals + OPTIONS, mode);
            assert_eq!(campaign_path(&guest), None);
        }
        guest.put_u32(globals + OPTIONS, MODE_CAMPAIGN);
        assert_eq!(campaign_path(&guest).as_deref(), Some("scenario"));
    }

    /// Loading for its first `polls` polls, then `then`.
    struct After {
        name: &'static str,
        polls: u32,
        seen: AtomicU32,
        then: Poll,
    }

    impl Set for After {
        fn name(&self) -> &'static str {
            self.name
        }
        fn poll(&self, _: &dyn GuestMemory) -> Poll {
            if self.seen.fetch_add(1, Ordering::Relaxed) < self.polls {
                Poll::Loading
            } else {
                self.then
            }
        }
    }

    fn set(name: &'static str, polls: u32, then: Poll) -> Arc<After> {
        Arc::new(After {
            name,
            polls,
            seen: AtomicU32::new(0),
            then,
        })
    }

    /// The wait ends once every set is resident or idle, having polled
    /// each until it was.
    #[test]
    fn the_load_waits_for_every_set() {
        let (objects, world, post) = (
            set("objects", 3, Poll::Resident),
            set("world", 7, Poll::Resident),
            set("post", 0, Poll::Idle),
        );
        let sets: Vec<Arc<dyn Set>> = vec![objects.clone(), world.clone(), post.clone()];
        let mut pending = Vec::new();
        assert_eq!(
            wait_for(&sets, &|poll| poll(&Flat), Duration::from_secs(10), |n| pending.push(n)),
            Ok(())
        );
        assert_eq!(
            objects.seen.load(Ordering::Relaxed),
            8,
            "polled with the slowest set"
        );
        assert_eq!(pending, [2, 2, 2, 1, 1, 1, 1]);
        assert_eq!(world.seen.load(Ordering::Relaxed), 8);
        assert_eq!(post.seen.load(Ordering::Relaxed), 8);
    }

    /// A set that never publishes is named, not waited on for good.
    #[test]
    fn a_set_that_never_publishes_is_named() {
        let sets: Vec<Arc<dyn Set>> = vec![
            set("objects", 0, Poll::Resident),
            set("world", u32::MAX, Poll::Resident),
        ];
        assert_eq!(
            wait_for(&sets, &|poll| poll(&Flat), Duration::from_millis(20), |_| {}),
            Err(vec!["world"])
        );
    }

    /// After a map load the wait covered, a set not resident in a game
    /// view is a gap, logged once by name. A later map or BSP load (another
    /// generation) is not that load: its stages hold instead.
    #[test]
    fn not_resident_after_the_load_is_a_gap() {
        let key = (generation(), bsp_generation());
        *LOADED.lock().unwrap() = Some(key);
        assert!(loaded());
        not_resident("objects", "the object models");
        assert!(
            !crate::gap::once("one_frame: objects: the object models not resident after the map load"),
            "logged"
        );
        *LOADED.lock().unwrap() = Some((key.0, key.1.wrapping_add(1)));
        assert!(!loaded(), "a BSP load the wait did not cover");
        *LOADED.lock().unwrap() = Some((key.0.wrapping_add(1), key.1));
        assert!(!loaded(), "a map load the wait did not cover");
        *LOADED.lock().unwrap() = None;
    }
}
