//! The loading screen drawn by the host while the guest thread is away
//! (docs/rewrites/native-render/world/native-map-load.md, "Progress off the
//! guest thread"). The guest's draw ([`super::draw`]) keeps what its plan
//! needs in a [`Kept`], none of it in guest memory. When no guest frame
//! arrives for a while the host's loop replans the screen from it with
//! [`Replay`]: the host clock takes the place of the game clock, the share
//! is the larger of the guest's and the load's own
//! ([`crate::load_progress`]). Nothing here reads or writes guest memory.

use std::sync::{Arc, Mutex};

use frame_scene::{Overlay, OverlayError};
use timeline::host_clock::Instant;

use super::{Bitmaps, Frame, ROWS, Timers, row_phase, screen};

/// What one guest loading draw used, kept for the host's redraws.
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    pub bitmaps: Bitmaps,
    pub tint: [f32; 3],
    /// The view the screen draws over (left, right, top, bottom).
    pub rect: [f32; 4],
    /// The animation state after that draw.
    pub timers: Timers,
    /// The widget's offset (`[0x004b99a4]`), which the fade-in takes.
    pub offset: f32,
    /// The fade that draw used.
    pub fade: f32,
    /// The clock when the screen opened.
    pub start: f32,
    /// The game clock at that draw, seconds.
    pub clock: f32,
    /// The share the guest's screen showed.
    pub share: f32,
    /// Seconds between the guest's last two draws: the step the fade-in's
    /// smoothing takes (it runs once a guest frame).
    pub step: f32,
    /// The host's clock at that draw.
    pub at: Instant,
}

/// The guest's draws before this one's are not kept; a step outside these
/// is its default.
const STEP_MIN: f32 = 1.0 / 120.0;
const STEP_MAX: f32 = 1.0 / 15.0;
/// A guest frame's length when the draws gave none.
pub const STEP_DEFAULT: f32 = 1.0 / 30.0;
/// Most smoothing steps one stall takes (the fade is at its share by then).
const STEPS_MAX: u32 = 240;

/// The step between two guest draws `gap` seconds apart.
pub fn step_of(gap: f32) -> f32 {
    if gap.is_finite() && (STEP_MIN..=STEP_MAX).contains(&gap) { gap } else { STEP_DEFAULT }
}

/// The last guest draw and its number.
#[derive(Default)]
pub struct Keep(Option<(u64, Arc<Kept>)>);

impl Keep {
    /// Keeps `kept`, numbered after the last, with its step measured from
    /// the draw before.
    pub fn keep(&mut self, mut kept: Kept) {
        let seq = self.0.as_ref().map_or(1, |(n, _)| n + 1);
        kept.step = match self.0.as_ref() {
            Some((_, last)) => step_of(kept.at.saturating_duration_since(last.at).as_secs_f32()),
            None => STEP_DEFAULT,
        };
        self.0 = Some((seq, Arc::new(kept)));
    }

    pub fn get(&self) -> Option<(u64, Arc<Kept>)> {
        self.0.clone()
    }

    pub fn forget(&mut self) {
        self.0 = None;
    }
}

static KEPT: Mutex<Keep> = Mutex::new(Keep(None));

fn with<R>(f: impl FnOnce(&mut Keep) -> R) -> R {
    f(&mut KEPT.lock().unwrap_or_else(|e| e.into_inner()))
}

/// The guest drew the screen: keep what it used.
pub fn keep(kept: Kept) {
    with(|k| k.keep(kept));
}

/// The screen ended: nothing to redraw.
pub fn forget() {
    with(Keep::forget);
}

/// The last guest draw and its number, from any thread.
pub fn kept() -> Option<(u64, Arc<Kept>)> {
    with(|k| k.get())
}

/// The host's redraws from one [`Kept`]: its own copy of the animation
/// state, stepped by the host clock.
#[derive(Clone, Debug)]
pub struct Replay {
    kept: Arc<Kept>,
    timers: Timers,
    fade: f32,
    /// Smoothing steps taken since the guest's draw.
    steps: u32,
}

impl Replay {
    pub fn new(kept: Arc<Kept>) -> Replay {
        Replay { timers: kept.timers, fade: kept.fade, steps: 0, kept }
    }

    /// The frame `elapsed` host seconds after the guest's last draw, at
    /// `share` (the larger of the guest's and the load's). The smoothing
    /// takes one step per guest frame length passed, the game clock
    /// moves with the host's, and the sweep starts when the fade does.
    pub fn frame(&mut self, elapsed: f32, share: f32) -> Frame {
        let k = &self.kept;
        let elapsed = if elapsed.is_finite() { elapsed.max(0.0) } else { 0.0 };
        let share = if share.is_nan() { 0.0 } else { share.clamp(0.0, 1.0) };
        // Whole guest frames since the draw, counted in integers so the
        // number does not depend on how often this is asked.
        let target = ((elapsed / k.step + 1e-3).floor() as u32).min(STEPS_MAX);
        for _ in self.steps..target {
            self.fade = self.timers.fade_in(share, k.offset);
        }
        self.steps = self.steps.max(target);
        let now = k.clock + elapsed;
        self.timers.start_sweep(self.fade, now);
        let phases = std::array::from_fn(|row| row_phase(self.timers.sweep, k.start, now, row as u32));
        Frame::new(self.fade, phases, now, k.tint)
    }

    /// The screen's overlay for `frame`, over the kept view; not the first
    /// frame, which the guest's draw was.
    pub fn overlay(&self, frame: &Frame) -> Result<Overlay, OverlayError> {
        match screen::screen() {
            Some(package) => screen::draw(package, frame, &self.kept.bitmaps, false, self.kept.rect),
            None => Ok(Overlay::new(super::CANVAS)),
        }
    }

    pub fn kept(&self) -> &Kept {
        &self.kept
    }
}

/// The share the host's screen draws with: the guest's last or the load's,
/// whichever is further.
pub fn share(guest: f32, load: f32) -> f32 {
    let (g, l) = (if guest.is_nan() { 0.0 } else { guest }, if load.is_nan() { 0.0 } else { load });
    g.max(l).clamp(0.0, 1.0)
}

const _: () = assert!(ROWS == 3);

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn kept() -> Kept {
        Kept {
            bitmaps: Bitmaps::default(),
            tint: [0.2, 0.4, 0.6],
            rect: [0.0, 640.0, 0.0, 480.0],
            timers: Timers { smooth: 0.1, sweep: 0.0 },
            offset: 0.0,
            fade: 0.1,
            start: 10.0,
            clock: 12.0,
            share: 0.3,
            step: 1.0 / 30.0,
            at: Instant::now(),
        }
    }

    #[test]
    fn the_share_is_the_larger_of_the_two_and_a_unit() {
        assert_eq!(share(0.2, 0.5), 0.5);
        assert_eq!(share(0.9, 0.5), 0.9);
        assert_eq!(share(f32::NAN, 0.5), 0.5);
        assert_eq!(share(3.0, 0.0), 1.0);
    }

    #[test]
    fn a_step_outside_a_frame_s_range_is_the_default() {
        assert_eq!(step_of(0.016), 0.016);
        assert_eq!(step_of(0.0), STEP_DEFAULT);
        assert_eq!(step_of(4.0), STEP_DEFAULT);
        assert_eq!(step_of(f32::NAN), STEP_DEFAULT);
    }

    #[test]
    fn the_fade_rises_with_host_time_and_the_share_and_never_falls() {
        let mut r = Replay::new(Arc::new(kept()));
        let mut last = r.frame(0.0, 0.5).look.fade;
        assert!((last - 0.1).abs() < 1e-6, "no time passed: the guest's fade");
        for ms in (50..=2000).step_by(50) {
            let f = r.frame(ms as f32 / 1000.0, 0.5).look.fade;
            assert!(f >= last, "{ms} ms: {f} < {last}");
            last = f;
        }
        // 60 smoothing steps toward 0.5 from 0.1.
        let want = 0.5 - 0.4 * 0.92f32.powi(60);
        assert!((last - want).abs() < 0.01, "{last} vs {want}");
        // A higher share lifts it further.
        let high = r.frame(2.5, 0.9).look.fade;
        assert!(high > last);
    }

    #[test]
    fn the_smoothing_takes_one_step_per_guest_frame_however_often_it_is_asked() {
        let mut a = Replay::new(Arc::new(kept()));
        let mut b = Replay::new(Arc::new(kept()));
        for i in 1..=100 {
            a.frame(i as f32 * 0.01, 0.8);
        }
        let fa = a.frame(1.0, 0.8).look.fade;
        let fb = b.frame(1.0, 0.8).look.fade;
        assert!((fa - fb).abs() < 1e-6, "{fa} vs {fb}");
    }

    #[test]
    fn the_sweep_starts_once_and_the_rows_move_with_the_host_clock() {
        let mut r = Replay::new(Arc::new(kept()));
        let early = r.frame(0.0, 1.0);
        assert_eq!(early.rings[0].angle0, 0.0, "no sweep yet");
        let mut later = early;
        for ms in (100..=3000).step_by(100) {
            later = r.frame(ms as f32 / 1000.0, 1.0);
        }
        assert!(r.timers.sweep > 12.0, "the sweep started at a host-clock time");
        let sweep = r.timers.sweep;
        r.frame(3.5, 1.0);
        assert_eq!(r.timers.sweep, sweep, "stamped once");
        assert_ne!(later.rings[0].angle0, 0.0);
        assert_eq!(later.now, 12.0 + 3.0);
    }

    #[test]
    fn a_stall_seen_late_is_bounded_and_odd_input_is_safe() {
        let mut r = Replay::new(Arc::new(kept()));
        let f = r.frame(10_000.0, 1.0);
        assert!(f.look.fade.is_finite() && f.look.fade <= 1.0);
        let f = r.frame(f32::NAN, f32::NAN);
        assert!(f.look.fade.is_finite());
    }

    #[test]
    fn the_overlay_draws_the_kept_view_and_art() {
        let mut r = Replay::new(Arc::new(kept()));
        let frame = r.frame(0.5, 0.5);
        // No bitmaps: the composite fans only, drawn without error.
        assert!(r.overlay(&frame).is_ok());
    }

    #[test]
    fn keeping_numbers_the_draws_measures_their_gap_and_forgets() {
        let mut keep = Keep::default();
        assert!(keep.get().is_none());
        let t0 = Instant::now();
        keep.keep(Kept { at: t0, ..kept() });
        let (n1, k1) = keep.get().unwrap();
        assert_eq!(k1.step, STEP_DEFAULT);
        keep.keep(Kept { at: t0 + Duration::from_millis(16), ..kept() });
        let (n2, k2) = keep.get().unwrap();
        assert_eq!(n2, n1 + 1);
        assert!((k2.step - 0.016).abs() < 1e-4);
        keep.forget();
        assert!(keep.get().is_none());
    }
}
