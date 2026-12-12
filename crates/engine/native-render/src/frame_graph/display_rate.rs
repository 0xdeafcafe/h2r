//! Display frames between sealed scenes (docs/engine/frame-scene/frame-scene.md,
//! section 7 and slice 8).
//!
//! [`Display`] holds the render thread's [`DisplayLoop`] over the last two
//! frames the owner drew. At a frame's present the loop decides whether
//! the window shows that frame or a blend toward it from the frame before
//! ([`Display::at_swap`]); while nothing is queued the frame owner asks it
//! for the frames after ([`Display::idle`]). A display frame is the newer
//! frame drawn again with each view's camera blended
//! (`frame_scene::blend`), which the graph hands its stages.
//!
//! While the editor's live camera is published (`crate::live_view`) the
//! loop also draws the newest scene again at every display slot, after a
//! blend has reached 1 and for scene pairs that never blend (a paused or
//! unmounted simulation): the camera moves every display frame, and the
//! scene's cameras are replaced at the draw (`head_present::placed`).
//!
//! Each display frame is presented as `gfx::present_camera::Present::Synthetic`
//! ([`marks_present`]): the window projects the world marks of the game's
//! image with the cameras the frame drew its views with
//! (docs/extensions/game/high-framerate.md, "World marks on made frames").

use std::sync::{Arc, Mutex, MutexGuard, Weak};
use timeline::host_clock::Instant;

use frame_scene::Camera;
use frame_scene::blend::{BlendCounts, Plan};
use frame_scene::display::{AtSwap, DisplayLoop, DisplayStats, Drawn, Idle};
use frame_scene::pace::Rate;
use gfx::present_camera::{self, MarkShifts, Present};

use crate::renderer::Renderer;
use crate::stage::Frame;

/// What the loop keeps of a drawn frame to draw it again.
#[derive(Clone)]
pub struct Kept {
    pub frame: Arc<Mutex<Frame>>,
    /// The game's image at its present: its world marks and their cameras.
    pub image: Option<Arc<present_camera::Image>>,
}

impl Kept {
    pub fn new(frame: Frame) -> Self {
        let image = match &frame.present {
            Present::Guest { image, .. } => image.clone(),
            Present::Synthetic { source, .. } => source.clone(),
        };
        Self { frame: Arc::new(Mutex::new(frame)), image }
    }

    fn lock(&self) -> MutexGuard<'_, Frame> {
        self.frame.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// `render.stats`' `display_rate`: the loop's counters and the marks the
/// display frames moved.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DisplayRateStats {
    pub frames: DisplayStats,
    /// Views of the marks' image on display frames whose marks were moved
    /// onto the camera the frame drew the view with.
    pub marks_moved: u64,
    /// Views of the marks' image on display frames whose marks kept the
    /// image's camera: no drawn view at their viewport, or a camera that
    /// cannot be inverted.
    pub marks_held: u64,
    /// Game views the head's present-rate motion has turned at presents
    /// (`head_present`): the freshest pose drawn between ticks.
    pub head_moved: u64,
    /// Objects (instances) on display frames drawn at the blended pose.
    pub objects_blended: u64,
    /// Objects on display frames that snapped to the newer tick's pose: new,
    /// teleported, another model or node count, or moved too far in a tick.
    pub objects_snapped: u64,
    /// Parts' palette rows blended and snapped, as for objects.
    pub parts_blended: u64,
    pub parts_snapped: u64,
    /// Subset of the part totals for palettes drawn by a native stage.
    pub native_parts_blended: u64,
    pub native_parts_snapped: u64,
    /// Snaps for which the earlier scene had no matching draw.
    pub native_parts_unmatched: u64,
    /// Lights drawn at the blended position.
    pub lights_blended: u64,
}

/// The present metadata of a display frame drawn at `plan` from `a` toward
/// `b` with `cameras` (its game views'): the marks come from `b`'s image,
/// or from `a`'s while the blend is under one half, so what they show lags
/// the world by at most half a tick; each view's camera is moved onto the
/// one the frame drew it with.
pub fn marks_present(
    a: Option<&Arc<present_camera::Image>>,
    b: Option<&Arc<present_camera::Image>>,
    plan: Plan,
    cameras: &[Camera],
) -> (Present, MarkShifts) {
    let fraction = match plan {
        Plan::Blend(alpha) => alpha,
        Plan::Newest => 1.0,
    };
    let source = if fraction < 0.5 { a } else { b };
    Present::display_frame(source.cloned(), cameras, fraction)
}

/// A genuine frame's present, its marks moved onto the cameras the head
/// turned at the present (`head_present`): the same move a made frame's
/// marks take, for a frame the head turned itself. `None` when the frame
/// has no marks image.
fn head_moved_present(
    image: Option<&Arc<present_camera::Image>>,
    cameras: &[Camera],
) -> Option<(Present, MarkShifts)> {
    Some(marks_present(None, image, Plan::Newest, cameras))
}

/// Only pace repeats of a held editor view. A new scene always draws.
/// Recheck the eye frequently so a pan never waits for the idle interval.
#[derive(Default)]
struct HeldView {
    eye: Option<crate::live_view::Eye>,
    steady_since: Option<Instant>,
    repeated: Option<Instant>,
}

impl HeldView {
    fn defer(&mut self, now: Instant, eye: Option<crate::live_view::Eye>) -> bool {
        use std::time::Duration;
        if eye.is_none() || self.eye != eye {
            *self = Self { eye, steady_since: Some(now), repeated: None };
            return false;
        }
        self.steady_since.is_some_and(|t| now >= t + Duration::from_millis(500))
            && self.repeated.is_some_and(|t| now < t + Duration::from_millis(100))
    }
}

struct State {
    held: HeldView,
    paused_scene: bool,
    frames: DisplayLoop<Kept>,
    stats: DisplayRateStats,
    /// Game views the head's present-rate motion has turned at presents.
    head_moved: u64,
    /// The frame-rate setting (`graphics.fps`) as a display rate.
    rate: Box<dyn Fn() -> Rate + Send>,
}

impl State {
    fn moved(&mut self, marks: MarkShifts) {
        self.stats.marks_moved += u64::from(marks.moved);
        self.stats.marks_held += u64::from(marks.held);
    }

    /// What a display frame's blend did to the objects, parts and lights.
    fn blended(&mut self, c: BlendCounts) {
        self.stats.objects_blended += u64::from(c.instances_blended);
        self.stats.objects_snapped += u64::from(c.instances_snapped);
        self.stats.parts_blended += u64::from(c.parts_blended);
        self.stats.parts_snapped += u64::from(c.parts_snapped);
        self.stats.native_parts_blended += u64::from(c.native_parts_blended);
        self.stats.native_parts_snapped += u64::from(c.native_parts_snapped);
        self.stats.native_parts_unmatched += u64::from(c.native_parts_unmatched);
        self.stats.lights_blended += u64::from(c.lights_blended);
    }
}

/// The installed loop `render.stats` reads.
static ACTIVE: Mutex<Weak<Mutex<State>>> = Mutex::new(Weak::new());

/// The installed loop's counters; `None` without a frame owner.
pub fn stats() -> Option<DisplayRateStats> {
    let state = ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).upgrade()?;
    let state = state.lock().unwrap_or_else(|e| e.into_inner());
    Some(DisplayRateStats {
        frames: state.frames.stats(),
        head_moved: state.head_moved,
        ..state.stats
    })
}

/// What the frame owner does on an idle turn.
pub enum IdleTurn {
    /// Nothing until the next frame.
    Stop,
    /// Ask again at this time.
    Wait(Instant),
    /// A display frame is drawn: present it with this metadata, then ask
    /// again at once.
    Drawn(Present),
}

/// The display-rate loop the frame owner drives.
#[derive(Clone)]
pub struct Display {
    state: Arc<Mutex<State>>,
}

impl Display {
    /// A loop paced by `rate`, read at every present and idle turn. It is
    /// the one `render.stats` reports from then on.
    pub fn new(rate: impl Fn() -> Rate + Send + 'static) -> Self {
        let state = Arc::new(Mutex::new(State {
            held: HeldView::default(),
            paused_scene: false,
            frames: DisplayLoop::new(Instant::now()),
            stats: DisplayRateStats::default(),
            head_moved: 0,
            rate: Box::new(rate),
        }));
        *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = Arc::downgrade(&state);
        Self { state }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A new frame at its present: draws it on `r`, or the blend toward it
    /// the loop asks for. Returns the metadata to present it with.
    pub fn at_swap(&self, r: &mut Renderer, frame: Kept) -> Present {
        let started = Instant::now();
        let mut state = self.lock();
        let rate = (state.rate)();
        state.frames.set_live(crate::live_view::active());
        let scene = Arc::clone(&frame.lock().scene);
        state.paused_scene = scene.stamp.ticks_run == 0 && !scene.stamp.menu;
        if !state.paused_scene {
            state.held = HeldView::default();
        }
        match state.frames.swap(scene, frame.clone(), started, rate) {
            AtSwap::Newest => {
                let mut f = frame.lock();
                let (_, cameras) = r.draw(&mut f, None);
                state.head_moved += u64::from(crate::head_present::last_turned());
                let image = match &f.present {
                    Present::Guest {
                        image: Some(image),
                        ..
                    } => Some(image),
                    _ => None,
                };
                match head_moved_present(image, &cameras.drawn()) {
                    Some((marks, shifts)) => {
                        state.moved(shifts);
                        marks
                    }
                    None => f.present.clone(),
                }
            }
            AtSwap::Blend { a, alpha } => {
                let (_, cameras) = r.draw(&mut frame.lock(), Some((&*a.scene, alpha)));
                state.head_moved += u64::from(crate::head_present::last_turned());
                let plan = Plan::Blend(alpha);
                let (marks, shifts) = marks_present(a.frame.image.as_ref(), frame.image.as_ref(), plan, &cameras.drawn());
                state.moved(shifts);
                state.blended(cameras.counts);
                state.frames.drawn(Drawn::Swap, started.elapsed());
                marks
            }
        }
    }

    /// Nothing is queued at `now`: draws the display frame that is due on
    /// `r`, if any.
    pub fn idle(&self, r: &mut Renderer, now: Instant) -> IdleTurn {
        let mut state = self.lock();
        let rate = (state.rate)();
        // The editor's live camera moves between scenes: the loop keeps
        // drawing the newest scene at the display rate (`live_view`).
        let eye = crate::live_view::current();
        state.frames.set_live(eye.is_some());
        if state.paused_scene && state.held.defer(now, eye) {
            return IdleTurn::Wait(now + std::time::Duration::from_millis(4));
        }
        match state.frames.idle(now, rate) {
            Idle::Stop => IdleTurn::Stop,
            Idle::Wait(at) => IdleTurn::Wait(at),
            Idle::Draw { a, b, plan } => {
                let started = Instant::now();
                state.held.repeated = Some(now);
                let from = match plan {
                    Plan::Blend(alpha) => Some((&*a.scene, alpha)),
                    Plan::Newest => None,
                };
                let (_, cameras) = r.draw(&mut b.frame.lock(), from);
                state.head_moved += u64::from(crate::head_present::last_turned());
                let (marks, shifts) = marks_present(a.frame.image.as_ref(), b.frame.image.as_ref(), plan, &cameras.drawn());
                state.moved(shifts);
                state.blended(cameras.counts);
                state.frames.drawn(Drawn::Between(plan.into()), started.elapsed());
                IdleTurn::Drawn(marks)
            }
        }
    }

    /// The timeline changed: the next frame does not follow on from what
    /// is on screen.
    pub fn reset(&self) {
        let mut state = self.lock();
        state.held = HeldView::default();
        state.paused_scene = false;
        state.frames.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gfx::present_camera::{Image, View, ViewShift};

    #[test]
    fn held_view_reduces_repeats_and_wakes_on_the_first_camera_change() {
        use std::time::Duration;
        let now = Instant::now();
        let ms = Duration::from_millis(1);
        let mut held = HeldView::default();
        let mut eye = crate::live_view::Eye {
            position: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0],
        };
        assert!(!held.defer(now, Some(eye)));
        held.repeated = Some(now + ms * 490);
        assert!(!held.defer(now + ms * 499, Some(eye)));
        assert!(held.defer(now + ms * 500, Some(eye)));
        assert!(!held.defer(now + ms * 590, Some(eye)));
        held.repeated = Some(now + ms * 590);
        eye.position[0] = 1.0;
        assert!(!held.defer(now + ms * 591, Some(eye)));
        assert!(!held.defer(now + ms * 592, None));
    }

    fn camera(yaw: f32) -> Camera {
        Camera {
            position: [0.0, 0.0, 1.0],
            forward: [yaw.cos(), yaw.sin(), 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.2,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.05,
            far: 500.0,
        }
    }

    fn image(yaw: f32) -> Arc<Image> {
        let view = View { camera: camera(yaw), horizontal_factor: 1.0 };
        Arc::new(Image { views: [Some(view), None, None, None], payload: Arc::new(()) })
    }

    fn synthetic(present: Present) -> (Arc<Image>, Vec<ViewShift>, f32) {
        let Present::Synthetic { source, shifts, fraction, .. } = present else {
            panic!("a display frame's present is synthetic")
        };
        (source.expect("an image"), shifts, fraction)
    }

    #[test]
    fn early_in_a_blend_the_marks_come_from_the_tick_before_moved_onto_the_blend() {
        let (a, b) = (image(0.3), image(0.5));
        let drawn = camera(0.35);
        let (present, counts) = marks_present(Some(&a), Some(&b), Plan::Blend(0.25), &[drawn]);
        assert_eq!(counts, MarkShifts { moved: 1, held: 0 });
        let (source, shifts, fraction) = synthetic(present);
        assert!(Arc::ptr_eq(&source, &a));
        assert_eq!(fraction, 0.25);
        assert_eq!(shifts, [ViewShift::between(&camera(0.3), &drawn).unwrap()]);
    }

    #[test]
    fn late_in_a_blend_the_marks_come_from_the_newest_tick() {
        let (a, b) = (image(0.3), image(0.5));
        let (present, counts) = marks_present(Some(&a), Some(&b), Plan::Blend(0.75), &[camera(0.45)]);
        assert_eq!(counts, MarkShifts { moved: 1, held: 0 });
        let (source, shifts, _) = synthetic(present);
        assert!(Arc::ptr_eq(&source, &b));
        assert_eq!(shifts, [ViewShift::between(&camera(0.5), &camera(0.45)).unwrap()]);
    }

    #[test]
    fn the_newest_scene_drawn_as_it_is_keeps_its_marks_where_they_are() {
        let (a, b) = (image(0.3), image(0.5));
        let (present, counts) = marks_present(Some(&a), Some(&b), Plan::Newest, &[camera(0.5)]);
        assert_eq!(counts, MarkShifts::default());
        let (source, shifts, fraction) = synthetic(present);
        assert!(Arc::ptr_eq(&source, &b));
        assert!(shifts.is_empty());
        assert_eq!(fraction, 1.0);
    }

    #[test]
    fn the_blend_counts_add_into_the_stats() {
        let display = Display::new(|| Rate::Off);
        let c = BlendCounts { instances_blended: 5, instances_snapped: 2, parts_blended: 7, parts_snapped: 1,
            native_parts_blended: 4, native_parts_snapped: 1, native_parts_unmatched: 1, lights_blended: 3, ..Default::default() };
        display.lock().blended(c);
        display.lock().blended(c);
        let s = display.lock().stats;
        assert_eq!((s.objects_blended, s.objects_snapped), (10, 4));
        assert_eq!((s.parts_blended, s.parts_snapped, s.lights_blended), (14, 2, 6));
        assert_eq!((s.native_parts_blended, s.native_parts_snapped, s.native_parts_unmatched), (8, 2, 2));
    }

    #[test]
    fn display_frame_marks_count_into_the_stats() {
        let display = Display::new(|| Rate::Off);
        display.lock().moved(MarkShifts { moved: 2, held: 1 });
        display.lock().moved(MarkShifts { moved: 1, held: 0 });
        let stats = display.lock().stats;
        assert_eq!((stats.marks_moved, stats.marks_held), (3, 1));
    }
}
