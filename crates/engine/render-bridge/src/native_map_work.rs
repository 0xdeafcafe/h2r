//! Map-wide empty results from the native loaders. Draw hooks only read the
//! atomic mask. The lock coordinates map activation with worker reports.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};

use guest_layout::memory::GuestMemory;
use guest_layout::points;

use hooks::{BuildError, Builder, Feature, Manifest, SnapshotPolicy};

pub const ID: &str = "native-map-work";

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum Stage {
    World = 1 << 0,
    Lights = 1 << 1,
    Fog = 1 << 2,
    Water = 1 << 3,
    Objects = 1 << 4,
}

impl Stage {
    fn name(self) -> &'static str {
        match self {
            Self::World => "native-world",
            Self::Lights => "native-lights",
            Self::Fog => "native-fog",
            Self::Water => "native-water layer-6 edge blend",
            Self::Objects => "native-objects",
        }
    }

    fn log_stand_down(self, map: &str) {
        logging::debug!(
            target: "native_map_work",
            "{}: nothing native on {map}; standing down until the next map",
            self.name()
        );
    }

    #[inline]
    pub fn standing_down(self) -> bool {
        MAP.standing_down(self)
    }
}

const BSP_STAGES: [Stage; 4] = [Stage::World, Stage::Lights, Stage::Fog, Stage::Water];

struct MapWork {
    generation: AtomicU64,
    standing_down: AtomicU8,
    // One result per BSP. Unvisited BSPs supply no evidence of map-wide emptiness.
    bsps: Mutex<Vec<Option<u8>>>,
}

impl MapWork {
    const fn new() -> Self {
        Self {
            generation: AtomicU64::new(0),
            standing_down: AtomicU8::new(0),
            bsps: Mutex::new(Vec::new()),
        }
    }

    fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    #[inline]
    fn standing_down(&self, stage: Stage) -> bool {
        self.standing_down.load(Ordering::Relaxed) & stage as u8 != 0
    }

    fn reset(&self) {
        let mut bsps = self.bsps.lock().unwrap_or_else(|e| e.into_inner());
        bsps.clear();
        self.standing_down.store(0, Ordering::Relaxed);
        self.generation.fetch_add(1, Ordering::Release);
    }

    fn bsp_loaded(
        &self,
        generation: u64,
        map: &str,
        index: usize,
        count: usize,
        empty: [Option<Stage>; 4],
    ) {
        let mut bsps = self.bsps.lock().unwrap_or_else(|e| e.into_inner());
        if self.generation() != generation || index >= count {
            return;
        }
        if bsps.is_empty() {
            bsps.resize(count, None);
        }
        if bsps.len() != count {
            return;
        }
        let empty = empty
            .into_iter()
            .flatten()
            .fold(0, |mask, stage| mask | stage as u8);
        // A BSP that supplied work earlier can do so again on a revisit.
        let previous = bsps[index].unwrap_or(u8::MAX);
        bsps[index] = Some(previous & empty);
        let map_empty = bsps
            .iter()
            .fold(u8::MAX, |mask, entry| mask & entry.unwrap_or(0));
        // Publish the bits while holding the activation lock. Diagnostics
        // may write to a full pipe and must never hold up a map switch.
        let previous = self.standing_down.fetch_or(map_empty, Ordering::Relaxed);
        drop(bsps);
        for stage in BSP_STAGES {
            if map_empty & !previous & stage as u8 != 0 {
                stage.log_stand_down(map);
            }
        }
    }

    fn map_stage_empty(&self, generation: u64, map: &str, stage: Stage) {
        let bsps = self.bsps.lock().unwrap_or_else(|e| e.into_inner());
        if self.generation() == generation {
            let bit = stage as u8;
            let previous = self.standing_down.fetch_or(bit, Ordering::Relaxed);
            drop(bsps);
            if previous & bit == 0 { stage.log_stand_down(map); }
        }
    }

}

// Also distinguishes a reload into the same BSP address on revert or switch.
static BSP_GENERATION: AtomicU64 = AtomicU64::new(0);

pub fn bsp_generation() -> u64 {
    BSP_GENERATION.load(Ordering::Acquire)
}

/// Counts the swap reloads ([`reload_bsp_swap`]): a world loaded for a swap
/// has a key of its own while the world it replaces keeps drawing.
static BSP_SWAP: AtomicU64 = AtomicU64::new(0);

pub fn bsp_swap() -> u64 {
    BSP_SWAP.load(Ordering::Acquire)
}

static MAP: MapWork = MapWork::new();
pub(crate) static BSP_LOAD_PENDING: AtomicBool = AtomicBool::new(true);

/// Discard host-side coverage and queued mask restores on activation or
/// after boot restores guest RAM from a machine snapshot.
pub fn reset() {
    MAP.reset();
    BSP_GENERATION.fetch_add(1, Ordering::Release);
    bsp_load_started(None);
    crate::scene_step::map_changed();
    retire_bsp();
    crate::native_lights::retire_map();
    crate::native_objects::retire_map();
    crate::native_first_person::retire_map();
    crate::native_post::retire_map();
    request_bsp_load();
}

/// Set while `GAME_ACTIVATE` runs. Activation switches to the first BSP
/// (`BSP_SWITCH` at `0x0018f02f`) and may draw loading frames before it
/// returns; the game start then resets the native state and loads the
/// map's sets once ([`NativeMapWork`]). A BSP load started inside the
/// activation would be thrown away by that reset and done again.
static ACTIVATING: AtomicBool = AtomicBool::new(false);

/// Whether a map activation is running ([`ACTIVATING`]): the BSP loads
/// wait for its start.
pub(crate) fn activating() -> bool {
    ACTIVATING.load(Ordering::Acquire)
}

fn activation_begins() {
    ACTIVATING.store(true, Ordering::Release);
    crate::load_progress::activation_begins();
}

fn activation_ends() {
    ACTIVATING.store(false, Ordering::Release);
    crate::load_progress::activation_ends();
}

/// The active structure BSP's index in the scenario's BSP block: the
/// game globals' (`guest_layout::points::GAME_GLOBALS`) `i16` at `+2`, as
/// `0x0011c1b0` and `0x00137d40` index the block with it
/// (`live_telemetry::layout::GLOBALS_ACTIVE_BSP`). `None` when negative
/// or unread.
pub fn active_bsp_index(mem: &dyn GuestMemory) -> Option<u16> {
    let globals = mem.u32(points::GAME_GLOBALS.base).ok().filter(|&g| g != 0)?;
    u16::try_from(mem.u16(globals.checked_add(2)?).ok()? as i16).ok()
}

/// The BSP a load was started for: the map load (its generation), the BSP
/// tag data's address and its index. A revert into the same BSP matches it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct BspId {
    pub map: u64,
    pub address: u32,
    pub index: u16,
}

static LOADING_BSP: Mutex<Option<BspId>> = Mutex::new(None);

/// The active BSP as the guest holds it now.
pub(crate) fn active_bsp(mem: &dyn GuestMemory) -> Option<BspId> {
    let address = mem.u32(crate::native_world::ACTIVE_BSP).ok().filter(|a| *a != 0)?;
    let index = active_bsp_index(mem)?;
    Some(BspId { map: generation(), address, index })
}

/// A BSP load started for `id` (`native_world::load_active_bsp`).
pub(crate) fn bsp_load_started(id: Option<BspId>) {
    *LOADING_BSP.lock().unwrap_or_else(|e| e.into_inner()) = id;
}

/// A BSP switch or a revert returned with `now` the active BSP. Whether
/// the active BSP's sets reload ([`reload_bsp`]): not inside an activation,
/// whose start loads them, and not when `now` is the BSP already loaded
/// (a checkpoint revert into the same BSP keeps its world and pipelines).
fn bsp_changed(now: Option<BspId>) -> bool {
    if activating() {
        return false;
    }
    if now.is_some() && !bsp_load_pending() && *LOADING_BSP.lock().unwrap_or_else(|e| e.into_inner()) == now {
        return false;
    }
    reload_bsp();
    true
}

pub(crate) fn request_bsp_load() {
    BSP_LOAD_PENDING.store(true, Ordering::Release);
}

/// Whether a BSP load is asked for and not yet started: the next frame's
/// start begins it (`native_world::load_active_bsp`). A world stage that
/// finds no current world with no load in flight and none asked for
/// stops by name (`native_world_glue::ready_or_pending`).
pub fn bsp_load_pending() -> bool {
    BSP_LOAD_PENDING.load(Ordering::Acquire)
}

/// Reloads the active BSP's native stages from the map file, as a BSP
/// switch does: the loaded copy stops drawing at once (its key is no
/// longer current) and the reload publishes when ready. A BSP switch or a
/// revert asks for it, on the guest thread. Another thread uses
/// [`reload_bsp_swap`]: between this one's generation bump and its
/// request, a frame drawn on the guest thread finds the world stale with
/// no load in flight or asked for, and stops
/// (`native_world_glue::ready_or_pending`). A live edit the native copy
/// cannot take in place, applied on a worker, swaps
/// (docs/apps/studio/realtime-edits.md, "The native refresh").
pub fn reload_bsp() {
    BSP_GENERATION.fetch_add(1, Ordering::Release);
    bsp_load_started(None);
    retire_bsp();
    request_bsp_load();
}

/// Reloads the active BSP's native stages as [`reload_bsp`] does, except the
/// loaded copy keeps drawing until the new one is complete (its world,
/// lights, fog, water and layers), and the frame after that draws the new
/// one: a reload for new lightmaps (`lighting.reload`) never shows a frame
/// with the world missing or half in
/// (docs/engine/native-render/lighting/gpu-lightmaps.md, "Atomic swap"). A
/// BSP switch or a map load meanwhile bumps the generation and the old copy
/// stops drawing as it always did.
pub fn reload_bsp_swap() {
    BSP_SWAP.fetch_add(1, Ordering::Release);
    request_bsp_load();
}

fn retire_bsp() {
    crate::native_world::retire_bsp();
}

/// A cache load's identity, including reloads of the same map.
pub fn generation() -> u64 {
    MAP.generation()
}

/// Reports which enabled stages cannot draw on the loaded BSP. A stage
/// stands down for the map when every BSP reports it empty.
pub fn bsp_loaded(
    generation: u64,
    map: &str,
    index: usize,
    count: usize,
    empty: [Option<Stage>; 4],
) {
    MAP.bsp_loaded(generation, map, index, count, empty);
}

/// Reports an empty stage whose coverage is known across all BSPs.
pub fn map_stage_empty(generation: u64, map: &str, stage: Stage) {
    MAP.map_stage_empty(generation, map, stage);
}

/// Keeps the stand-down flags and shared BSP loader in step with map changes.
pub struct NativeMapWork;

impl Feature for NativeMapWork {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "Native render map lifecycle").always_on().doc("docs/engine/native-render/native-renderer.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        let needs_bsp = crate::native_world::on(b.switches())
            || crate::native_lights::on(b.switches())
            || crate::native_fog::on(b.switches())
            || crate::native_water::on(b.switches());
        // Boot resets this derived state after loading the feature sections.
        b.snapshot(SnapshotPolicy::Stateless);
        // The map load ends with the native sets in (`map_load::finish`),
        // as retail's ends with the whole cache file read.
        b.raw().observe_before(&points::GAME_ACTIVATE, "native_map_activation", |_| activation_begins());
        // A failed activation has no start: the flag still clears.
        b.raw().observe_after(&points::GAME_ACTIVATE, "native_map_activation_end", |_| activation_ends());
        b.game().on_start("native_map_reset", |o| {
            activation_ends();
            reset();
            crate::map_load::finish(o.runtime);
        });
        if needs_bsp {
            b.render_row(hooks::render_rows::At::Start, hooks::Kind::ObserveBefore, "native_bsp_publish", |rt, _| {
                    crate::native_world::begin_frame(&*rt.memory());
                    crate::native_world::load_active_bsp(&*rt.memory());
                })
                .context_only();
            for point in [&points::BSP_SWITCH, &points::GAME_STATE_REVERT] {
                b.raw()
                    .observe_after(point, "native_bsp_reload", |o| {
                        let now = active_bsp(&*o.runtime.memory());
                        if bsp_changed(now) {
                            crate::map_load::finish(o.runtime);
                        }
                    })
                    .optional();
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tests share the statics: one at a time.
    static SERIAL: Mutex<()> = Mutex::new(());

    const A: BspId = BspId { map: 1, address: 0x800e_6010, index: 0 };

    #[test]
    fn a_revert_to_the_loaded_bsp_does_not_reload() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        activation_ends();
        bsp_load_started(Some(A));
        BSP_LOAD_PENDING.store(false, Ordering::Release);
        let before = bsp_generation();
        assert!(!bsp_changed(Some(A)), "the same BSP keeps its world");
        assert!(!bsp_changed(Some(A)), "and again on the next revert");
        assert_eq!(bsp_generation(), before);
        assert!(!bsp_load_pending());
    }

    #[test]
    fn switching_slots_at_the_same_address_loads_the_new_world() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let mut mem = guest_layout::memory::FlatMemory::new(0x0040_0000, 0x0020_0000);
        let globals = 0x0050_0000;
        mem.set_u32(points::GAME_GLOBALS.base, globals).unwrap();
        mem.set_u32(crate::native_world::ACTIVE_BSP, 0x8008_6010).unwrap();
        // Collision data at +0x18 of the structure publishes this pointer.
        // Its low word can stay unchanged across a campaign BSP switch.
        mem.set_u32(0x004e_033c, 0x8009_6010).unwrap();
        mem.set_u16(globals + 2, 0).unwrap();
        let first = active_bsp(&mem).unwrap();
        assert_eq!(first.index, 0);
        activation_ends();
        bsp_load_started(Some(first));
        BSP_LOAD_PENDING.store(false, Ordering::Release);
        mem.set_u16(globals + 2, 1).unwrap();
        let next = active_bsp(&mem).unwrap();
        assert_eq!(next, BspId { index: 1, ..first });
        assert!(bsp_changed(Some(next)));
        assert!(bsp_load_pending());
        bsp_load_started(Some(next));
        BSP_LOAD_PENDING.store(false, Ordering::Release);
        assert!(!bsp_changed(active_bsp(&mem)), "same-slot revert reuses the world");
        mem.set_u16(globals + 2, u16::MAX).unwrap();
        assert_eq!(active_bsp(&mem), None);
        bsp_load_started(None);
    }

    #[test]
    fn a_swap_reload_asks_for_a_load_and_keeps_the_generation() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        BSP_LOAD_PENDING.store(false, Ordering::Release);
        let (generation, swap) = (bsp_generation(), bsp_swap());
        reload_bsp_swap();
        assert_eq!(bsp_generation(), generation, "the loaded copy stays current and keeps drawing");
        assert_eq!(bsp_swap(), swap + 1, "the new load has a key of its own");
        assert!(bsp_load_pending());
        BSP_LOAD_PENDING.store(false, Ordering::Release);
    }

    #[test]
    fn a_bsp_change_reloads_exactly_once() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        activation_ends();
        bsp_load_started(Some(A));
        BSP_LOAD_PENDING.store(false, Ordering::Release);
        let before = bsp_generation();
        let b = BspId { index: 1, ..A };
        assert!(bsp_changed(Some(b)), "another BSP reloads");
        assert_eq!(bsp_generation(), before + 1);
        // The BSP switch and the revert both observe it: the load the first
        // asked for has not started, the second finds it pending.
        assert!(bsp_load_pending());
        // The load starts for the new BSP; a second observer finds it loaded.
        bsp_load_started(Some(b));
        BSP_LOAD_PENDING.store(false, Ordering::Release);
        assert!(!bsp_changed(Some(b)));
        assert_eq!(bsp_generation(), before + 1, "one reload");
    }

    #[test]
    fn an_activations_bsp_switch_leaves_the_load_to_the_start() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        bsp_load_started(None);
        activation_begins();
        let before = bsp_generation();
        BSP_LOAD_PENDING.store(false, Ordering::Release);
        assert!(!bsp_changed(None), "inside the activation the start loads the sets");
        assert_eq!(bsp_generation(), before);
        assert!(!bsp_load_pending());
        activation_ends();
        assert!(bsp_changed(None), "a switch in a running game reloads");
        assert!(bsp_generation() > before);
        assert!(bsp_load_pending());
    }

    #[test]
    fn a_map_change_resets_stages_and_rejects_old_workers() {
        let work = MapWork::new();
        let first = work.generation();
        work.bsp_loaded(first, "menu", 0, 1, BSP_STAGES.map(Some));
        work.map_stage_empty(first, "menu", Stage::Objects);
        assert!(BSP_STAGES.into_iter().all(|stage| work.standing_down(stage)));
        assert!(work.standing_down(Stage::Objects));

        work.reset();
        assert!(BSP_STAGES.into_iter().all(|stage| !work.standing_down(stage)));
        assert!(!work.standing_down(Stage::Objects));
        work.bsp_loaded(first, "menu", 0, 1, BSP_STAGES.map(Some));
        work.map_stage_empty(first, "menu", Stage::Objects);
        assert!(BSP_STAGES.into_iter().all(|stage| !work.standing_down(stage)));
        assert!(!work.standing_down(Stage::Objects));

        let second = work.generation();
        work.bsp_loaded(second, "menu", 0, 1, [None, Some(Stage::Lights), None, None]);
        assert!(work.standing_down(Stage::Lights));
        assert!(!work.standing_down(Stage::World));
    }

    #[test]
    fn stand_down_requires_every_bsp_and_preserves_earlier_positive_results() {
        let work = MapWork::new();
        let map = work.generation();
        work.bsp_loaded(
            map,
            "level",
            0,
            2,
            [None, Some(Stage::Lights), Some(Stage::Fog), Some(Stage::Water)],
        );
        work.bsp_loaded(map, "level", 0, 2, BSP_STAGES.map(Some));
        assert!(!work.standing_down(Stage::Lights));

        work.bsp_loaded(
            map,
            "level",
            1,
            2,
            [Some(Stage::World), None, Some(Stage::Fog), Some(Stage::Water)],
        );
        assert!(!work.standing_down(Stage::World));
        assert!(!work.standing_down(Stage::Lights));
        assert!(work.standing_down(Stage::Fog));
        assert!(work.standing_down(Stage::Water));
    }
}
