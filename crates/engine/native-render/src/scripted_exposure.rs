//! The exposure a map's script holds (`render_exposure`,
//! `render_exposure_fade_out`; docs/formats/hs/haloscript.md, "Host
//! builtins"), mixed with the level's own as Halo 3 mixes them
//! (docs/games/h3/materials.md, "Exposure"). Nothing the sim reads.
//!
//! A fade counts game ticks, as `cloud_cover`'s do, so a pause holds it.

use std::sync::Mutex;

/// A script's exposure: its stops and how much of the exposure it is, each
/// going straight from one value to another over `ticks` from `start`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Script {
    stops: [f32; 2],
    share: [f32; 2],
    start: u32,
    ticks: u32,
}

impl Script {
    /// The stops and the share at game tick `now`.
    fn at(&self, now: u32) -> (f32, f32) {
        let gone = now.saturating_sub(self.start);
        let k = if gone >= self.ticks {
            1.0
        } else {
            gone as f32 / self.ticks as f32
        };
        let along = |[from, to]: [f32; 2]| from + (to - from) * k;
        (along(self.stops), along(self.share))
    }
}

static SCRIPT: Mutex<Option<Script>> = Mutex::new(None);

fn script() -> std::sync::MutexGuard<'static, Option<Script>> {
    SCRIPT.lock().unwrap_or_else(|e| e.into_inner())
}

fn ticks(seconds: f32) -> u32 {
    (seconds.max(0.0) * crate::sun_live::TICKS_PER_SECOND).ceil() as u32
}

/// Takes the exposure to `stops` over `seconds` of game time and holds it
/// there. Not finite: nothing.
pub fn set(stops: f32, seconds: f32) {
    if !stops.is_finite() || !seconds.is_finite() {
        return;
    }
    let now = crate::sun_live::noted_tick();
    let mut script = script();
    let (from, share) = script.map_or((stops, 0.0), |s| s.at(now));
    let from = if share > 0.0 { from } else { stops };
    *script = Some(Script {
        stops: [from, stops],
        share: [share, 1.0],
        start: now,
        ticks: ticks(seconds),
    });
}

/// Gives the exposure back to the level over `seconds` of game time.
pub fn release(seconds: f32) {
    if !seconds.is_finite() {
        return;
    }
    let now = crate::sun_live::noted_tick();
    let mut script = script();
    let Some((stops, share)) = script.map(|s| s.at(now)) else {
        return;
    };
    let ticks = ticks(seconds);
    *script = (ticks > 0 && share > 0.0).then_some(Script {
        stops: [stops; 2],
        share: [share, 0.0],
        start: now,
        ticks,
    });
}

/// The script's stops and its share of the exposure now, 0 to 1. `None` when
/// no script holds any of it.
pub fn now() -> Option<(f32, f32)> {
    let (stops, share) = (*script())?.at(crate::sun_live::noted_tick());
    (share > 0.0).then_some((stops, share))
}

/// A map change: the exposure is the level's.
pub fn retire() {
    *script() = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_takes_the_exposure_and_gives_it_back() {
        let set = Script {
            stops: [2.0, 2.0],
            share: [0.0, 1.0],
            start: 100,
            ticks: 0,
        };
        assert_eq!(set.at(100), (2.0, 1.0), "at once");
        let back = Script {
            stops: [2.0, 2.0],
            share: [1.0, 0.0],
            start: 100,
            ticks: 30,
        };
        assert_eq!(
            (back.at(100), back.at(115), back.at(130)),
            ((2.0, 1.0), (2.0, 0.5), (2.0, 0.0))
        );
        let on = Script {
            stops: [0.0, 3.0],
            share: [1.0, 1.0],
            start: 0,
            ticks: 30,
        };
        assert_eq!((on.at(10), on.at(400)), ((1.0, 1.0), (3.0, 1.0)));
    }
}
