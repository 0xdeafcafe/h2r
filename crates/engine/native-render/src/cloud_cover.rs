//! The clouds' coverage, driven by a map's script (`cloud_cover_set`,
//! `cloud_cover_fade`; docs/formats/hs/haloscript.md, "Host builtins"). It
//! sets the same value the `clouds.coverage` render param sets
//! ([`sky_clouds::set_override`], docs/engine/native-render/post/clouds.md,
//! "Tuning live"), and nothing the sim reads.
//!
//! A fade counts game ticks like `sun_live`'s sweeps: [`advance`] runs once a
//! frame on the tick the frame noted, so a pause holds it and a replay runs
//! it the same.

use std::sync::Mutex;

/// A coverage glide: linear from `from` to `to` over `ticks` game ticks from
/// tick `start`, then held at `to`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glide {
    pub from: f32,
    pub to: f32,
    pub ticks: u32,
    pub start: u32,
}

impl Glide {
    /// The coverage at game tick `now`.
    pub fn value_at(&self, now: u32) -> f32 {
        let t = now.saturating_sub(self.start);
        let k = if self.ticks > 0 { (t as f32 / self.ticks as f32).clamp(0.0, 1.0) } else { 1.0 };
        self.from + (self.to - self.from) * k
    }

    /// Whether the glide has not reached its end at tick `now`.
    pub fn running_at(&self, now: u32) -> bool {
        now.saturating_sub(self.start) < self.ticks
    }
}

/// The glide running now, if any.
static GLIDE: Mutex<Option<Glide>> = Mutex::new(None);

fn glide() -> std::sync::MutexGuard<'static, Option<Glide>> {
    GLIDE.lock().unwrap_or_else(|e| e.into_inner())
}

fn apply(v: f32) {
    if let Err(why) = sky_clouds::set_override("coverage", Some(v.clamp(0.0, 1.0))) {
        logging::warn!(target: "clouds", "cloud cover {v} not set: {why}");
    }
}

/// Sets the coverage (clamped 0 to 1; not finite: nothing) and stops a fade.
pub fn set(coverage: f32) {
    if !coverage.is_finite() {
        return;
    }
    *glide() = None;
    apply(coverage);
}

/// Glides the coverage from its value now to `to` (clamped 0 to 1) over
/// `seconds` of game time from the noted tick, then holds it. `seconds` of 0
/// or less sets it at once; not finite `to`: nothing.
pub fn fade(to: f32, seconds: f32) {
    if !to.is_finite() {
        return;
    }
    let to = to.clamp(0.0, 1.0);
    if !(seconds.is_finite() && seconds > 0.0) {
        return set(to);
    }
    // The value in force: a set or fade's own, which stands without a layer
    // (`sky_clouds::get` is `None` for a map with no clouds), else the layer's.
    let from = sky_clouds::overrides()
        .iter()
        .find(|(n, _)| *n == "coverage")
        .map(|(_, v)| *v)
        .unwrap_or_else(|| sky_clouds::get().unwrap_or_default().coverage);
    let ticks = (seconds * crate::sun_live::TICKS_PER_SECOND).round().max(1.0).min(u32::MAX as f32) as u32;
    *glide() = Some(Glide { from, to, ticks, start: crate::sun_live::noted_tick() });
}

/// Moves a running fade to the tick the frame about to draw has
/// (`frame_graph`).
pub fn advance(now: u32) {
    let mut g = glide();
    let Some(gl) = *g else { return };
    if !gl.running_at(now) {
        *g = None;
    }
    drop(g);
    apply(gl.value_at(now));
}

/// A map change: a fade in flight stops.
pub fn retire() {
    *glide() = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cover() -> f32 {
        sky_clouds::overrides().iter().find(|(n, _)| *n == "coverage").map(|(_, v)| *v).unwrap()
    }

    #[test]
    fn a_glide_is_linear_over_game_ticks_then_holds() {
        let g = Glide { from: 0.2, to: 0.8, ticks: 60, start: 100 };
        assert_eq!(g.value_at(100), 0.2);
        assert!((g.value_at(130) - 0.5).abs() < 1e-6);
        assert_eq!(g.value_at(160), 0.8);
        assert_eq!(g.value_at(10_000), 0.8);
        assert_eq!(g.value_at(0), 0.2, "before its start it waits");
        assert!(g.running_at(159) && !g.running_at(160));
        let falling = Glide { from: 1.0, to: 0.0, ticks: 30, start: 0 };
        assert!((falling.value_at(15) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn a_fade_runs_on_the_noted_tick_and_a_set_stops_it() {
        // The process-wide state: this is the one test that touches it.
        let _ = sky_clouds::set_override("coverage", None);
        crate::sun_live::note_tick(1000);
        set(0.2);
        fade(0.8, 2.0);
        advance(1000);
        assert!((cover() - 0.2).abs() < 1e-6);
        advance(1030);
        assert!((cover() - 0.5).abs() < 1e-5, "{}", cover());
        advance(1060);
        assert_eq!(*glide(), None, "ended");
        assert!((cover() - 0.8).abs() < 1e-6);
        // A set clamps and stops a fade in flight.
        fade(0.1, 4.0);
        set(2.0);
        advance(1090);
        assert_eq!(cover(), 1.0);
        set(f32::NAN);
        assert_eq!(cover(), 1.0);
        let _ = sky_clouds::set_override("coverage", None);
    }
}
