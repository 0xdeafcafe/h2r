//! The native BSP loader transfers ownership at the start of a render frame.
//! A receiver belongs to exactly one BSP activation, including same-map reverts.

use super::{BspKey, Ready, StagePalettes};
use crate::{
    native_decorators_glue::DecoratorLooks, native_fog_glue::FogView,
    native_layers_glue::LayersView, native_lights_glue::LightsWorld, native_water_glue::WaterData,
};
use native_render::{fog_gpu::FogSet, light_gpu::LightSet, water_gpu::WaterSet};
use std::sync::{Arc, mpsc};

pub(super) enum StageReady {
    World(Arc<Ready>),
    Lights(Arc<LightsWorld>, Box<LightSet>),
    Fog(Arc<FogView>, StagePalettes, FogSet),
    Water(Arc<WaterData>, StagePalettes, Box<WaterSet>),
    Ocean(Arc<Result<crate::native_ocean_glue::OceanData, String>>),
    Layers(Arc<LayersView>, StagePalettes, Vec<(u8, FogSet)>),
    Decorators(Arc<DecoratorLooks>),
    /// The worker's load failed: its reason, sent before its sender drops,
    /// so the publish that finds no world names it ([`MapState::publish`]).
    Failed(String),
    /// The editor's replacement map is not activated by the guest yet
    /// (`native_map::AwaitingActivation`): the load is started again after
    /// [`RETRY`], and a draw waits for it as for one in flight.
    Waiting,
}

/// How long a load that waited for the editor map's activation waits
/// before it is started again.
const RETRY: std::time::Duration = std::time::Duration::from_millis(250);

#[derive(Default)]
pub struct MapState {
    pub(super) key: Option<BspKey>,
    pub(super) ready: Option<Arc<Ready>>,
    pending: Option<mpsc::Receiver<StageReady>>,
    /// The world a swap reload replaces, which keeps drawing until the new
    /// one is complete ([`Self::drawn`]).
    serving: Option<(BspKey, Arc<Ready>)>,
    /// When a load that waited for the editor map's activation
    /// ([`StageReady::Waiting`]) is started again.
    retry_at: Option<timeline::host_clock::Instant>,
    /// That this activation's load has waited, so the wait is logged once.
    waited: bool,
}

impl MapState {
    pub(super) fn loading(key: BspKey, pending: mpsc::Receiver<StageReady>) -> Self {
        Self {
            key: Some(key),
            ready: None,
            pending: Some(pending),
            serving: None,
            retry_at: None,
            waited: false,
        }
    }

    /// Whether this load waited for the editor map's activation and is due
    /// to start again ([`RETRY`]).
    pub(super) fn retry_due(&self) -> bool {
        self.retry_at.is_some_and(|at| timeline::host_clock::Instant::now() >= at)
    }

    /// A load started again for the same key keeps that it has waited.
    pub(super) fn carry_wait(&mut self, old: &Self) {
        self.waited = old.waited && old.key == self.key;
    }

    /// [`Self::loading`] for `key`, which keeps `old`'s drawn world drawing
    /// when `key` is a swap reload of the same activation (same map load
    /// and BSP load, another swap): the new world's lightmaps then switch
    /// in whole, in one frame. Any other load (a BSP switch, a map load)
    /// draws nothing of the old one.
    pub(super) fn loading_over(key: BspKey, pending: mpsc::Receiver<StageReady>, old: &Self) -> Self {
        let mut next = Self::loading(key, pending);
        next.serving = old
            .drawn()
            .filter(|(old_key, _)| {
                let new = next.key.as_ref().expect("a load has a key");
                old_key.generation == new.generation
                    && old_key.bsp_generation == new.bsp_generation
                    && old_key.bsp == new.bsp
                    && old_key.index == new.index
                    && old_key.swap != new.swap
            })
            .map(|(k, r)| (k.clone(), Arc::clone(r)));
        next
    }

    /// The world to draw and its key: this load's once it is complete (its
    /// worker has ended with every stage published, [`Self::loaded`]), the
    /// world a swap reload replaces until then, and nothing for a load with
    /// no world to show yet. A world whose activation has ended is none.
    pub(super) fn drawn(&self) -> Option<(&BspKey, &Arc<Ready>)> {
        let own = self.key.as_ref().zip(self.ready.as_ref());
        let shown = match (&self.serving, own) {
            (Some((k, r)), _) if !self.loaded() => Some((k, r)),
            (_, own) => own,
        };
        shown.filter(|(k, _)| k.current())
    }

    /// A load of the current BSP activation that has not published its
    /// world yet: a draw that finds no world waits for it. Its worker
    /// cannot end without the frame stopping by name ([`Self::publish`]).
    pub(super) fn in_flight(&self) -> bool {
        self.ready.is_none()
            && (self.pending.is_some() || self.retry_at.is_some())
            && self.key.as_ref().is_some_and(BspKey::current)
    }

    /// The world is published and its worker has ended with every stage it
    /// had for the BSP published ([`Self::publish`]).
    pub(super) fn loaded(&self) -> bool {
        self.ready.is_some() && self.pending.is_none()
    }

    /// The world a live edit's refresh applies to, and its key: this load's
    /// published world, while its activation is current. While a reload
    /// (a swap for an earlier edit) has not published its world there is
    /// none, and the edits wait in the queue: the load may have read the
    /// file before them, and they apply to its world once it is in.
    pub(super) fn edit_target(&self) -> Option<(Arc<Ready>, BspKey)> {
        match (self.ready.as_ref(), self.key.as_ref()) {
            (Some(ready), Some(key)) if key.current() => Some((Arc::clone(ready), key.clone())),
            _ => None,
        }
    }

    /// A swap reload that failed (`why`) gives way to the world it was
    /// replacing, which stays drawn and loaded as before: the reload's edit
    /// or new lightmaps are not applied, and the log says so. Whether there
    /// was such a world; a load with none to keep stops as before.
    fn keep_serving(&mut self, why: &str) -> bool {
        let Some((key, ready)) = self.serving.take() else { return false };
        if let Some(failed) = self.key.as_ref() {
            logging::warn!(
                target: "native_world",
                "{} BSP {}: the reload failed ({why}); the world drawn before it keeps drawing, and the live edit or lightmaps it was for are not applied",
                failed.map, failed.index
            );
        }
        // The failed world may have published its sun receivers.
        if let Some(receivers) = ready.sun_world.as_ref() {
            native_render::sun_casters::set_world(key.generation, Some(receivers));
        }
        self.key = Some(key);
        self.ready = Some(ready);
        self.pending = None;
        self.retry_at = None;
        true
    }

    pub(super) fn take_stale(&mut self) -> Option<Self> {
        self.key.as_ref().is_some_and(|key| !key.current()).then(|| std::mem::take(self))
    }

    pub(super) fn retire(self) {
        if self.key.is_some() {
            crate::native_map::retire_owned(timeline::setup::Stage::World, self);
        }
    }

    pub(super) fn publish(&mut self) {
        let Some(pending) = self.pending.as_ref() else {
            return;
        };
        if !self.key.as_ref().is_some_and(BspKey::current) {
            return;
        }
        let _handoff = timeline::setup::dispatch();
        if self.ready.is_none() {
            match pending.try_recv() {
                Ok(StageReady::World(world)) => {
                    let key = self.key.as_ref().expect("a pending load has a key");
                    if let Some(receivers) = world.sun_world.as_ref() {
                        native_render::sun_casters::set_world(key.generation, Some(receivers));
                    }
                    self.ready = Some(world);
                }
                Ok(StageReady::Waiting) => {
                    let key = self.key.as_ref().expect("a pending load has a key");
                    if !self.waited {
                        logging::info!(target: "native_world", "{} BSP {}: waiting for the guest to load the editor's replacement map", key.map, key.index);
                    }
                    self.waited = true;
                    self.pending = None;
                    self.retry_at = Some(timeline::host_clock::Instant::now() + RETRY);
                    return;
                }
                Ok(StageReady::Failed(why)) => {
                    // A swap reload's failure keeps the world it replaces.
                    if self.keep_serving(&why) {
                        return;
                    }
                    let key = self.key.as_ref().expect("a pending load has a key");
                    panic!("one_frame: {} BSP {} load failed before publishing the world: {why}", key.map, key.index);
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    if self.keep_serving("its worker ended before publishing the world") {
                        return;
                    }
                    // A failed load sends its reason first (`Failed`); a
                    // worker that ends with neither panicked (its own
                    // panic is the one before this) or was dropped unrun.
                    let key = self.key.as_ref().expect("a pending load has a key");
                    panic!(
                        "one_frame: {} BSP {} load ended before publishing the world, with no error: its worker panicked or never ran",
                        key.map, key.index
                    );
                }
                Ok(_) => panic!("one_frame: BSP worker published another stage before its world"),
                Err(mpsc::TryRecvError::Empty) => return,
            }
        }
        // A swap reload that fails after its world gives way to the world
        // it replaces ([`Self::keep_serving`]), whole, rather than drawing
        // a new one without the stages it never sent.
        let failed = 'drain: {
            let ready = self.ready.as_ref().expect("world was published");
            // A render thread may still be encoding the previous frame. Leave
            // additions in the queue until another boundary if it holds the GPU.
            let Ok(mut gpu) = ready.gpu.try_lock() else {
                return;
            };
            let Some(gpu) = gpu.as_mut() else { return };
            loop {
                match pending.try_recv() {
                    Ok(StageReady::Lights(view, set)) => {
                        gpu.set_lights(*set);
                        let _ = ready.lights.set(view);
                    }
                    Ok(StageReady::Fog(view, palettes, set)) => {
                        gpu.set_fog(set);
                        let _ = ready.fog.set((view, palettes));
                    }
                    Ok(StageReady::Water(view, palettes, set)) => {
                        gpu.set_water(*set);
                        let _ = ready.water.set((view, palettes));
                    }
                    Ok(StageReady::Layers(view, palettes, sets)) => {
                        for (layer, set) in sets {
                            gpu.set_layer(layer, set);
                        }
                        let _ = ready.layers.set((view, palettes));
                    }
                    Ok(StageReady::Ocean(ocean)) => {
                        let _ = ready.ocean.set(ocean);
                    }
                    Ok(StageReady::Decorators(view)) => {
                        let _ = ready.decorators.set(view);
                    }
                    Ok(StageReady::World(_)) => unreachable!("a BSP worker emits its world once"),
                    Ok(StageReady::Waiting) => unreachable!("a BSP worker waits only before its world"),
                    Ok(StageReady::Failed(why)) if self.serving.is_some() => break 'drain why,
                    Ok(StageReady::Failed(why)) => {
                        // After its world: the stages it never sent stay unset
                        // ([`Ready::stage`]), the disconnect that follows ends it.
                        let key = self.key.as_ref().expect("a pending load has a key");
                        logging::warn!(target: "native_world", "{} BSP {}: load failed after its world ({why})", key.map, key.index);
                    }
                    Err(mpsc::TryRecvError::Empty) => return,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        // Every stage the worker had for this BSP is in: one
                        // still unset is one it never publishes
                        // ([`Ready::stage`]).
                        ready
                            .loader_ended
                            .store(true, std::sync::atomic::Ordering::Release);
                        self.pending = None;
                        // The new world is complete: the next frame draws it
                        // whole and the replaced one retires.
                        self.serving = None;
                        return;
                    }
                }
            }
        };
        self.keep_serving(&failed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use render_bridge::native_map_work;

    fn key() -> BspKey {
        BspKey {
            map: "synthetic".into(),
            bsp: 0,
            index: 0,
            generation: native_map_work::generation(),
            bsp_generation: native_map_work::bsp_generation(),
            swap: native_map_work::bsp_swap(),
        }
    }

    /// A swap reload keeps the old lightmaps (the world drawn) bound until
    /// the new world is complete, then switches in one step; a load of
    /// another activation never shows the old world.
    #[test]
    fn a_swap_reload_draws_the_old_world_until_the_new_one_is_complete() {
        let (old_send, old_receive) = mpsc::channel();
        let mut old = MapState::loading(key(), old_receive);
        let old_world = Arc::new(Ready::default());
        old_send.send(StageReady::World(Arc::clone(&old_world))).unwrap();
        drop(old_send);
        old.publish();
        // A test world has no GPU to drain the other stages into: its
        // worker ending is set as `publish` sets it.
        old.pending = None;
        assert!(old.loaded());
        assert!(Arc::ptr_eq(old.drawn().unwrap().1, &old_world));

        let swapped = BspKey { swap: key().swap + 1, ..key() };
        let (send, receive) = mpsc::channel();
        let mut state = MapState::loading_over(swapped, receive, &old);
        assert!(Arc::ptr_eq(state.drawn().unwrap().1, &old_world), "loading: the old lightmaps draw");
        let new_world = Arc::new(Ready::default());
        send.send(StageReady::World(Arc::clone(&new_world))).unwrap();
        state.publish();
        assert!(state.ready.is_some() && !state.loaded(), "the new world is in, its stages are not");
        assert!(Arc::ptr_eq(state.drawn().unwrap().1, &old_world), "published but incomplete: still the old");
        drop(send);
        state.pending = None;
        assert!(state.loaded());
        assert!(Arc::ptr_eq(state.drawn().unwrap().1, &new_world), "complete: the new one, whole");

        // Another BSP activation: nothing of the old world draws.
        let other = BspKey { bsp_generation: key().bsp_generation.wrapping_add(1), swap: key().swap + 2, ..key() };
        let (_send, receive) = mpsc::channel();
        assert!(MapState::loading_over(other, receive, &old).drawn().is_none());
    }

    /// A loaded world, as `publish` leaves one whose worker ended.
    fn loaded_world(key: BspKey) -> (MapState, Arc<Ready>) {
        let (send, receive) = mpsc::channel();
        let mut state = MapState::loading(key, receive);
        let world = Arc::new(Ready::default());
        send.send(StageReady::World(Arc::clone(&world))).unwrap();
        state.publish();
        state.pending = None;
        assert!(state.loaded());
        (state, world)
    }

    /// Edit → reload in flight: a live edit's reload is a swap
    /// (`reload_for_edit`), so the world drawn stays current and drawn
    /// while the reload loads, a draw never finds nothing to wait for, and
    /// the next edit waits for the new world. A second reload during the
    /// first still draws the first world; the new one draws once complete
    /// and takes the edits.
    #[test]
    fn a_live_edit_reload_keeps_the_old_world_drawn_while_in_flight() {
        use crate::native_world_glue::world_pending;
        let (old, old_world) = loaded_world(key());
        let edited = BspKey { swap: key().swap.wrapping_add(1), ..key() };
        let (send, receive) = mpsc::channel();
        let mut state = MapState::loading_over(edited, receive, &old);
        drop(old);
        assert!(state.in_flight(), "the reload is registered as in flight");
        assert!(world_pending(state.in_flight(), false).is_ok(), "a draw with no world would wait, not stop");
        assert!(Arc::ptr_eq(state.drawn().unwrap().1, &old_world), "the old world draws meanwhile");
        assert!(state.edit_target().is_none(), "a second edit waits in the queue for the new world");

        // A second edit's reload while the first loads.
        let again = BspKey { swap: key().swap.wrapping_add(2), ..key() };
        let (send_again, receive) = mpsc::channel();
        let replaced = std::mem::take(&mut state);
        state = MapState::loading_over(again, receive, &replaced);
        drop(replaced);
        drop(send);
        assert!(state.in_flight());
        assert!(Arc::ptr_eq(state.drawn().unwrap().1, &old_world), "still the world drawn before both");

        let new_world = Arc::new(Ready::default());
        send_again.send(StageReady::World(Arc::clone(&new_world))).unwrap();
        state.publish();
        assert!(Arc::ptr_eq(state.drawn().unwrap().1, &old_world), "published, not complete: the old one");
        assert!(Arc::ptr_eq(&state.edit_target().unwrap().0, &new_world), "queued edits apply to the new world");
        drop(send_again);
        state.pending = None;
        state.serving = None;
        assert!(Arc::ptr_eq(state.drawn().unwrap().1, &new_world), "complete: the new one");
    }

    /// Edit → reload refused: a swap reload whose load fails (the map's
    /// file is not found, or the worker ends with no world) keeps the world
    /// it was replacing, loaded and drawn, and does not stop the frame; the
    /// next edit applies to that world.
    #[test]
    fn a_failed_live_edit_reload_keeps_the_old_world() {
        for failure in [Some("the map's file is not found"), None] {
            let (old, old_world) = loaded_world(key());
            let edited = BspKey { swap: key().swap.wrapping_add(1), ..key() };
            let (send, receive) = mpsc::channel();
            let mut state = MapState::loading_over(edited, receive, &old);
            drop(old);
            if let Some(why) = failure {
                send.send(StageReady::Failed(why.into())).unwrap();
            }
            drop(send);
            state.publish();
            assert!(state.loaded() && !state.in_flight(), "{failure:?}: nothing left loading");
            assert!(Arc::ptr_eq(state.drawn().unwrap().1, &old_world), "{failure:?}: the old world draws");
            assert!(Arc::ptr_eq(&state.edit_target().unwrap().0, &old_world), "{failure:?}: and takes the next edit");
            state.publish();
            assert!(Arc::ptr_eq(state.drawn().unwrap().1, &old_world), "{failure:?}: and stays");
        }
        // A load with no world to keep still stops by name.
        let (send, receive) = mpsc::channel();
        let mut state = MapState::loading(key(), receive);
        send.send(StageReady::Failed("the map's file is not found".into())).unwrap();
        assert!(stops_with(&mut state).contains("load failed before publishing the world"));
    }

    #[test]
    fn the_last_packet_sends_its_world_to_retirement_once() {
        let (retire, receive) = mpsc::channel();
        let mut world = Ready::default();
        world.retire = Some(retire);
        let world = Arc::new(world);
        let packet = Arc::clone(&world);
        drop(world);
        assert!(matches!(receive.try_recv(), Err(mpsc::TryRecvError::Empty)));
        drop(packet);
        let (stage, retired) = receive.try_recv().expect("last release sends the world");
        assert!(matches!(stage, timeline::setup::Stage::World));
        drop(retired);
        assert!(matches!(
            receive.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        ));
    }

    /// A world stage with no current world waits only while a load of the
    /// active BSP is in flight or asked for; with neither it is named.
    #[test]
    fn a_world_stage_waits_only_for_a_load_in_flight_or_asked_for() {
        use crate::native_world_glue::world_pending;
        let (send, receive) = mpsc::channel();
        let mut state = MapState::loading(key(), receive);
        assert!(state.in_flight(), "a load of the current activation");
        assert!(world_pending(state.in_flight(), false).is_ok());
        assert!(
            send.send(StageReady::World(Arc::new(Ready::default())))
                .is_ok()
        );
        state.publish();
        assert!(!state.in_flight(), "its world is published");
        let stale = BspKey {
            bsp_generation: key().bsp_generation.wrapping_sub(1),
            ..key()
        };
        let (_send, receive) = mpsc::channel();
        assert!(
            !MapState::loading(stale, receive).in_flight(),
            "a load of an earlier activation"
        );
        assert!(!MapState::default().in_flight(), "no load at all");
        assert!(
            world_pending(false, true).is_ok(),
            "the next frame starts the asked-for load"
        );
        assert!(world_pending(false, false).is_err());
    }

    /// A stage the world's worker always publishes is a wait while the
    /// worker runs, and stops by name once it has ended without it.
    #[test]
    fn a_stage_the_ended_worker_never_published_is_named() {
        let world = Ready::default();
        let cell = std::sync::OnceLock::<u8>::new();
        assert_eq!(world.stage(&cell, "layers"), None, "the worker still runs");
        world
            .loader_ended
            .store(true, std::sync::atomic::Ordering::Release);
        let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            world.stage(&cell, "layers")
        }));
        assert!(ended.is_err(), "the worker ended without the layers");
        cell.set(7).unwrap();
        assert_eq!(world.stage(&cell, "layers"), Some(&7));
    }

    fn stops_with(state: &mut MapState) -> String {
        let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| state.publish()))
            .expect_err("the publish stops");
        stopped.downcast_ref::<String>().cloned().expect("a formatted panic")
    }

    /// A background load that fails sends its reason before its sender
    /// drops, and the publish that finds no world stops with it; one that
    /// ends with neither world nor reason says its worker panicked or never
    /// ran. In the browser the job is the page queue's, where a failure's
    /// warning reaches no log.
    #[test]
    fn a_failed_load_names_its_reason_where_its_world_was_due() {
        let (send, receive) = mpsc::channel();
        let mut state = MapState::loading(key(), receive);
        let worker = key();
        background::spawn("native-world load (test)", move || {
            super::super::report_load(&worker, &send, Err("the map's file is not found".into()));
        })
        .expect("the job starts")
        .join()
        .expect("the job returns");
        let why = stops_with(&mut state);
        assert!(
            why.contains("synthetic BSP 0 load failed before publishing the world: the map's file is not found"),
            "{why}"
        );

        let (send, receive) = mpsc::channel();
        let mut state = MapState::loading(key(), receive);
        let worker = key();
        background::spawn("native-world load (test)", move || {
            super::super::report_load(&worker, &send, Ok(()));
        })
        .expect("the job starts")
        .join()
        .expect("the job returns");
        let why = stops_with(&mut state);
        assert!(why.contains("with no error: its worker panicked or never ran"), "{why}");
    }

    /// A load that finds the editor's replacement map published but not
    /// yet loaded by the guest waits: the publish does not stop, a draw
    /// still waits for the world (in flight), and the load is due to start
    /// again after [`RETRY`].
    #[test]
    fn a_load_waiting_for_the_editor_map_is_retried_not_failed() {
        let (send, receive) = mpsc::channel();
        let mut state = MapState::loading(key(), receive);
        let worker = key();
        background::spawn("native-world load (test)", move || {
            super::super::report_load(&worker, &send, Err(Box::new(crate::native_map::AwaitingActivation)));
        })
        .expect("the job starts")
        .join()
        .expect("the job returns");
        state.publish();
        assert!(state.in_flight(), "a draw waits for the world");
        assert!(!state.loaded());
        assert!(!state.retry_due(), "not at once");
        state.retry_at = Some(timeline::host_clock::Instant::now());
        assert!(state.retry_due());

        let (_send, receive) = mpsc::channel();
        let mut again = MapState::loading(key(), receive);
        again.carry_wait(&state);
        assert!(again.waited && !again.retry_due(), "the restart logs no second wait");
    }

    #[test]
    fn a_completed_load_waits_for_a_frame_boundary() {
        let (send, receive) = mpsc::channel();
        let mut state = MapState::loading(key(), receive);
        state.publish();
        let world = Arc::new(Ready::default());
        assert!(send.send(StageReady::World(Arc::clone(&world))).is_ok());
        assert!(state.ready.is_none());
        state.publish();
        assert!(Arc::ptr_eq(state.ready.as_ref().unwrap(), &world));
    }

    #[test]
    fn map_and_bsp_activation_detach_the_world_and_unpublished_mailbox() {
        let current = key();
        let old_map = BspKey { generation: current.generation.wrapping_sub(1), ..current.clone() };
        let old_bsp = BspKey { bsp_generation: current.bsp_generation.wrapping_sub(1), ..current };
        for old_key in [old_map, old_bsp] {
            let (send, receive) = mpsc::channel();
            let mut state = MapState::loading(old_key, receive);
            let ready = Arc::new(Ready::default());
            state.ready = Some(Arc::clone(&ready));
            let published = Arc::downgrade(&ready);
            let queued = Arc::new(Ready::default());
            let pending = Arc::downgrade(&queued);
            assert!(send.send(StageReady::World(queued)).is_ok());

            let retired = state.take_stale().expect("activation detaches the old BSP");
            assert!(state.key.is_none() && state.ready.is_none() && state.pending.is_none());
            drop(retired);
            assert!(send.send(StageReady::World(Arc::new(Ready::default()))).is_err());
            assert!(pending.upgrade().is_none());
            drop(ready);
            assert!(published.upgrade().is_none());
        }
    }

    #[test]
    fn a_replacement_load_owns_a_fresh_mailbox() {
        let (send, receive) = mpsc::channel();
        let retired = MapState::loading(key(), receive);
        let (_current_send, receive) = mpsc::channel();
        let mut current = MapState::loading(key(), receive);
        assert!(
            send.send(StageReady::World(Arc::new(Ready::default())))
                .is_ok()
        );
        current.publish();
        assert!(current.ready.is_none());
        drop(retired);
        assert!(
            send.send(StageReady::World(Arc::new(Ready::default())))
                .is_err()
        );
    }
}
