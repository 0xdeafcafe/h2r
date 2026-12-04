//! The loading screen drawn by the host while the guest thread is away
//! (docs/rewrites/native-render/world/native-map-load.md, "Progress off
//! the guest thread"). A map load runs inside one guest frame, so for
//! seconds no guest frame seals. When none has for [`QUIET`] during a load,
//! this loop plans the screen again from what the guest's last draw kept
//! (`render_bridge::native_hud::loading::host`) at the host's clock and
//! the load's own progress (`render_bridge::load_progress`), and publishes
//! a frame holding only that overlay to the frame owner's mailbox. The
//! next sealed guest frame replaces it. The loop reads no guest memory and
//! writes none, and nothing it draws reaches the sim.

// The page has no thread to run it on (`spawn`).
#![cfg_attr(target_arch = "wasm32", allow(dead_code))]

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use frame_scene::scene::{Cut, SceneId, Stamp};
use frame_scene::{FreeList, Overlay, SceneBuilder};
use native_render::overlay::OverlayAssets;
use render_bridge::load_progress::{self, Phase, Progress};
use render_bridge::native_hud::loading::host::{self, Kept, Replay};

/// No guest frame for this long during a load: the host draws the screen.
pub const QUIET: Duration = Duration::from_millis(100);
/// How often the loop looks, and so the host's frame rate.
pub const POLL: Duration = Duration::from_millis(16);

/// The assets the guest's loading draw resolved
/// (`hud_overlay::place_menu`), which the host's frames draw from.
static ASSETS: Mutex<Option<Arc<Mutex<OverlayAssets>>>> = Mutex::new(None);

/// The loading draw's assets, kept for the host's frames.
pub fn keep_assets(assets: &Arc<Mutex<OverlayAssets>>) {
    *ASSETS.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(assets));
}

fn assets() -> Option<Arc<Mutex<OverlayAssets>>> {
    ASSETS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

static BASE: OnceLock<timeline::host_clock::Instant> = OnceLock::new();
/// Milliseconds past [`BASE`] when a guest frame last sealed, plus one (0:
/// none yet).
static LAST_GUEST: AtomicU64 = AtomicU64::new(0);

/// A guest frame sealed.
pub fn note_guest_frame() {
    let base = *BASE.get_or_init(timeline::host_clock::Instant::now);
    LAST_GUEST.store(base.elapsed().as_millis() as u64 + 1, Ordering::Release);
}

/// How long since a guest frame sealed; zero before the first.
fn quiet_for() -> Duration {
    let last = LAST_GUEST.load(Ordering::Acquire);
    match BASE.get() {
        Some(base) if last > 0 => base.elapsed().saturating_sub(Duration::from_millis(last - 1)),
        _ => Duration::ZERO,
    }
}

/// What the loop keeps between looks: the replay of one guest draw.
#[derive(Default)]
pub struct Loop {
    replay: Option<(u64, Replay)>,
}

impl Loop {
    /// The overlay the host draws now, or `None` to leave the screen as it
    /// is: no load running, a guest frame seen within [`QUIET`], or no
    /// guest draw kept (a load with no loading screen, a BSP switch).
    /// `now` is the host's clock on `kept`'s ([`Kept::at`]).
    pub fn plan(
        &mut self,
        progress: &Progress,
        quiet: Duration,
        kept: Option<(u64, Arc<Kept>)>,
        now: timeline::host_clock::Instant,
    ) -> Option<Result<Overlay, String>> {
        if progress.phase == Phase::Idle || quiet < QUIET {
            self.replay = None;
            return None;
        }
        let (seq, kept) = kept?;
        if self.replay.as_ref().is_none_or(|(n, _)| *n != seq) {
            self.replay = Some((seq, Replay::new(kept)));
        }
        let (_, replay) = self.replay.as_mut()?;
        let elapsed = now.saturating_duration_since(replay.kept().at).as_secs_f32();
        let share = host::share(replay.kept().share, progress.fraction);
        let frame = replay.frame(elapsed, share);
        Some(replay.overlay(&frame).map_err(|why| format!("{why:?}")))
    }
}

/// A frame of one scene with no view and `overlay` as its only op.
fn host_frame(builder: &mut SceneBuilder, n: u64, overlay: Overlay, assets: Arc<Mutex<OverlayAssets>>) -> Option<native_render::Frame> {
    let id = SceneId { map_epoch: render_bridge::native_map_work::generation(), frame: (1 << 62) + n, tick: 0 };
    builder.begin(id);
    builder.set_clear_colour([0.0, 0.0, 0.0, 1.0]).ok()?;
    // Not a continuation of the guest's scene: nothing blends toward it.
    builder.cut(Cut::LOAD);
    let scene = builder.seal(Stamp { published: Some(timeline::host_clock::Instant::now()), ticks_run: 0, menu: false })?;
    Some(native_render::Frame {
        scene,
        ops: vec![crate::hud_overlay::loading_stage(Arc::new(overlay), assets)],
        present: gfx::present_camera::Present::Guest { image: None, reference: false },
        readback: None,
        observe: None,
        projection_factor: None,
        particles: None,
    })
}

/// The loop: looks every [`POLL`] and publishes through `publish`, which
/// says whether the frame owner is still there.
fn run(publish: impl Fn(native_render::Frame) -> bool) {
    let mut state = Loop::default();
    let mut builder = SceneBuilder::new(FreeList::default());
    let mut n = 0u64;
    loop {
        std::thread::sleep(POLL);
        let progress = load_progress::snapshot();
        let planned = state.plan(&progress, quiet_for(), host::kept(), timeline::host_clock::Instant::now());
        let Some(planned) = planned else { continue };
        let overlay = match planned {
            Ok(overlay) if !overlay.is_empty() => overlay,
            Ok(_) => continue,
            Err(why) => {
                render_bridge::gap::once(format_args!("loading host: the overlay refused the pass: {why}"));
                continue;
            }
        };
        let Some(assets) = assets() else {
            render_bridge::gap::once("loading host: the guest's loading draw kept no assets");
            continue;
        };
        if !crate::hud_overlay::images_ready(&overlay, &assets) {
            render_bridge::gap::once("loading host: a bitmap image the screen names is not decoded");
            continue;
        }
        n += 1;
        let Some(frame) = host_frame(&mut builder, n, overlay, assets) else { continue };
        if !publish(frame) {
            return;
        }
    }
}

/// Starts the loop on a thread of its own, publishing to the frame owner.
#[cfg(not(target_arch = "wasm32"))]
pub fn spawn(publish: impl Fn(native_render::Frame) -> bool + Send + 'static) {
    BASE.get_or_init(timeline::host_clock::Instant::now);
    let started = std::thread::Builder::new().name("load-screen".into()).spawn(move || run(publish));
    if let Err(why) = started {
        render_bridge::gap::once(format_args!("loading host: no thread ({why}); the screen holds its last frame"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use render_bridge::native_hud::loading::{Art, Bitmaps, Timers};
    use timeline::host_clock::Instant as Clock;

    fn kept(at: Clock) -> Arc<Kept> {
        Arc::new(Kept {
            bitmaps: Bitmaps {
                background: Some(Art { tag: 0xe001_0001, images: vec![[640.0, 480.0]] }),
                rings: Some(Art { tag: 0xe002_0002, images: vec![[256.0, 256.0]] }),
                sweep: Some(Art { tag: 0xe003_0003, images: vec![[1280.0, 480.0]] }),
                ..Bitmaps::default()
            },
            tint: [0.2, 0.4, 0.6],
            rect: [0.0, 640.0, 0.0, 480.0],
            timers: Timers { smooth: 0.1, sweep: 0.0 },
            offset: 0.0,
            fade: 0.1,
            start: 0.0,
            clock: 5.0,
            share: 0.2,
            step: 1.0 / 30.0,
            at,
        })
    }

    fn loading(fraction: f32) -> Progress {
        Progress { phase: Phase::Activate, fraction, ..Progress::default() }
    }

    #[test]
    fn nothing_is_drawn_with_no_load_a_recent_guest_frame_or_no_kept_draw() {
        let t0 = Clock::now();
        let mut l = Loop::default();
        let long = Duration::from_millis(500);
        assert!(l.plan(&Progress::default(), long, Some((1, kept(t0))), t0).is_none(), "idle");
        assert!(l.plan(&loading(0.5), Duration::from_millis(40), Some((1, kept(t0))), t0).is_none(), "a guest frame just sealed");
        assert!(l.plan(&loading(0.5), long, None, t0).is_none(), "no loading screen kept");
        assert!(l.plan(&loading(0.5), QUIET, Some((1, kept(t0))), t0).is_some(), "quiet for the interval");
    }

    #[test]
    fn the_screen_advances_with_the_host_clock_and_the_loads_progress() {
        let t0 = Clock::now();
        let mut l = Loop::default();
        let k = kept(t0);
        let long = Duration::from_millis(500);
        let at = |ms| t0 + Duration::from_millis(ms);
        let first = l.plan(&loading(0.5), long, Some((1, k.clone())), at(150)).unwrap().unwrap();
        let later = l.plan(&loading(0.9), long, Some((1, k.clone())), at(2150)).unwrap().unwrap();
        assert!(!first.is_empty() && !later.is_empty());
        assert_ne!(first, later, "two seconds on and further through the load draw differently");
    }

    #[test]
    fn a_new_guest_draw_restarts_the_replay_and_a_resumed_guest_stops_it() {
        let t0 = Clock::now();
        let mut l = Loop::default();
        let long = Duration::from_millis(500);
        l.plan(&loading(0.5), long, Some((1, kept(t0))), t0 + Duration::from_secs(1)).unwrap().unwrap();
        assert_eq!(l.replay.as_ref().map(|(n, _)| *n), Some(1));
        l.plan(&loading(0.5), long, Some((2, kept(t0))), t0 + Duration::from_secs(1)).unwrap().unwrap();
        assert_eq!(l.replay.as_ref().map(|(n, _)| *n), Some(2));
        assert!(l.plan(&loading(0.5), Duration::ZERO, Some((2, kept(t0))), t0).is_none());
        assert!(l.replay.is_none());
    }
}
