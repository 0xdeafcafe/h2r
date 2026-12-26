//! The match's time of day, put on the live sun
//! (docs/extensions/game/match-time-of-day.md).
//!
//! What asks for one, first of these: the running script's clock
//! (`set_time_of_day`, handed in by [`set_script`] on the machine that runs
//! the script and by its cue on a client), then the game variant's
//! `time_of_day` with `day_night` and `day_length` ([`Ext::sun`]). A clock
//! is arithmetic over the game tick, and the variant's block is the same on
//! every machine of a Live game, so each works the hour out for itself and
//! they agree. `day_length` with no hour only paces the map's own clock.
//!
//! [`Clock`] looks after each tick and writes the sun only when what is
//! asked for changes, the map loads or the tick runs back (a checkpoint, a
//! film), so a sun moved by hand from the debug menu stays where it was put
//! until then. What the map had is kept from the first write and put back
//! when nothing asks any more, the match's end included; a map load drops
//! the lot (`sun_live::retire`).
//!
//! The renderer's sun reaches the picture with Lighting set to Dynamic.
//! Retail lighting is baked into the level and does not change. The
//! simulation reads none of this.

use std::sync::{Mutex, MutexGuard};

use hooks::{BuildError, Builder, Manifest};
use variants::ext::{Ext, Sun};

/// The feature id (`features.match-time-of-day` switches it).
pub const FEATURE: &str = "match-time-of-day";

/// How far the tick of the last frame drawn may be from the game's before
/// the sun waits for a new frame: a new match's first ticks still have the
/// last one's.
#[cfg(feature = "gpu")]
const NEAR: u32 = 30;

const TICKS_A_SECOND: f32 = 30.0;

/// What the match asks of the sun.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Want {
    /// Nothing: the map's own light.
    Map,
    Clock(Sun),
    /// The map's own clock at another pace, in clock hours a second of play.
    Pace(f32),
}

/// What is asked for, from the script's clock and the variant's options in
/// effect on this machine.
pub fn want(script: Option<Sun>, options: Option<Ext>) -> Want {
    if let Some(clock) = script {
        return Want::Clock(clock);
    }
    let Some(e) = options else { return Want::Map };
    if let Some(clock) = e.sun() {
        return Want::Clock(clock);
    }
    if e.day_night && e.day_length != 0 {
        return Want::Pace(pace(e.day_length));
    }
    Want::Map
}

/// The clock hours a second of play for a day of `minutes` minutes.
fn pace(minutes: u8) -> f32 {
    Sun { hour: 0, speed: Sun::speed_of(i32::from(minutes)), since: 0 }.hours_a_second()
}

/// The sun as the map had it at `tick`: its clock, or the angles set over
/// the level's own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Own {
    pub hour: Option<f32>,
    /// Clock hours a second of play.
    pub speed: f32,
    /// Yaw and pitch (radians), with no hour.
    pub angles: Option<(f32, f32)>,
    pub tick: u32,
}

impl Own {
    /// The hour its clock would read at `tick`, had it run at `speed`.
    fn hour_at(&self, tick: u32, speed: f32) -> Option<f32> {
        let seconds = (f64::from(tick) - f64::from(self.tick)) as f32 / TICKS_A_SECOND;
        self.hour.map(|h| (h + speed * seconds).rem_euclid(24.0))
    }
}

/// One write to the live sun.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Put {
    /// The clock at `hour`, moving `speed` clock hours a second of play.
    Time { hour: f32, speed: f32 },
    /// The map's own sun with no clock, at the angles it had set, if any.
    Own { speed: f32, angles: Option<(f32, f32)> },
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Held {
    want: Want,
    generation: u64,
    /// The latest tick seen under it.
    tick: u32,
    own: Own,
}

/// What this machine's sun was last given.
#[derive(Debug, Default)]
pub struct Driver {
    /// The map load whose own light is in force.
    loaded: Option<u64>,
    held: Option<Held>,
}

impl Driver {
    const fn new() -> Self {
        Self { loaded: None, held: None }
    }

    /// The write to make at `tick` of map load `generation`, if any. `own`
    /// reads the sun as it stands, and is asked only before the first write
    /// of a load.
    pub fn step(&mut self, want: Want, generation: u64, tick: u32, own: impl FnOnce() -> Own) -> Option<Put> {
        // The level's own light goes on first: it would write over ours.
        if self.loaded != Some(generation) {
            return None;
        }
        // A load took ours off with the map's.
        self.held = self.held.filter(|h| h.generation == generation);
        let own = match &mut self.held {
            None if want == Want::Map => return None,
            None => own(),
            Some(h) if h.want == want && tick >= h.tick => {
                h.tick = tick;
                return None;
            }
            Some(h) => h.own,
        };
        self.held = (want != Want::Map).then_some(Held { want, generation, tick, own });
        let back = |speed: f32| match own.hour_at(tick, speed) {
            Some(hour) => Put::Time { hour, speed },
            None => Put::Own { speed: own.speed, angles: own.angles },
        };
        Some(match want {
            Want::Clock(clock) => Put::Time { hour: clock.hours(tick), speed: clock.hours_a_second() },
            Want::Pace(speed) => back(speed),
            Want::Map => back(own.speed),
        })
    }
}

static DRIVER: Mutex<Driver> = Mutex::new(Driver::new());
static SCRIPT: Mutex<Option<Sun>> = Mutex::new(None);
/// The match is over: nothing asks until the next one starts.
static OVER: Mutex<bool> = Mutex::new(false);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The running script's clock on this machine, or none when it has none or
/// no script runs.
pub fn set_script(clock: Option<Sun>) {
    *lock(&SCRIPT) = clock;
}

/// The script's clock this machine goes by.
pub fn script() -> Option<Sun> {
    *lock(&SCRIPT)
}

/// The level's own light is in force for map load `generation`
/// (`sky_light_package::ensure`), so the match's may go over it.
pub fn loaded(generation: u64) {
    lock(&DRIVER).loaded = Some(generation);
}

/// Puts what the match asks for on the live sun, after a tick. `options` is
/// the variant's in effect on this machine; `game_tick` the game's own.
#[cfg(feature = "gpu")]
fn drive(options: Option<Ext>, game_tick: u32) {
    use native_render::sun_live;
    let want = if *lock(&OVER) { Want::Map } else { want(script(), options) };
    // The sun runs on the tick the last frame noted. Until one of this
    // match has, a clock started on it would stand still.
    let tick = sun_live::noted_tick();
    if tick.abs_diff(game_tick) > NEAR {
        return;
    }
    let put = lock(&DRIVER).step(want, render_bridge::native_map_work::generation(), tick, || {
        let s = sun_live::snapshot();
        Own {
            hour: s.time,
            speed: s.speed,
            angles: s.live.filter(|live| s.time.is_none() && s.tag.is_none_or(|tag| !same(tag, *live))),
            tick,
        }
    });
    let Some(put) = put else { return };
    // The match's own speed, not the world's day length.
    sun_live::set_real(false);
    match put {
        Put::Time { hour, speed } => {
            sun_live::set_speed(speed);
            sun_live::set_time(hour);
        }
        Put::Own { speed, angles } => {
            sun_live::set_time(f32::NAN);
            sun_live::set_speed(speed);
            if let Some((yaw, pitch)) = angles {
                sun_live::set(yaw, pitch);
            }
        }
    }
    logging::info!(target: "variant_options", "time of day: {want:?} at tick {tick}: {put:?}");
}

#[cfg(feature = "gpu")]
fn same(a: (f32, f32), b: (f32, f32)) -> bool {
    (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3
}

/// The match's clock on this machine's sun.
pub struct Clock;

impl hooks::Feature for Clock {
    fn manifest(&self) -> Manifest {
        Manifest::new(FEATURE, "Game variant time of day").doc("docs/extensions/game/match-time-of-day.md")
    }
    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        b.game().on_start("the match's time of day starts", |_| *lock(&OVER) = false);
        b.game().on_end("the map's own time of day again", |_| {
            *lock(&OVER) = true;
            set_script(None);
        });
        #[cfg(feature = "gpu")]
        b.tick().observe_after("the match's time of day", |o| {
            let asked = {
                let mem = o.guest();
                crate::coop_players::game_tick(&*mem)
                    .map(|tick| (crate::variant_ext::in_game(&*mem).light(), tick))
            };
            if let Some((options, tick)) = asked {
                drive(options, tick);
            }
        });
        // Render only: a snapshot holds none of it, and a restore is a map
        // load to the sun.
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: i32 = 1 << 16;

    fn dusk() -> Ext {
        Ext { time_of_day: 19, ..Ext::RETAIL }
    }

    fn map_clock(hour: f32, speed: f32, tick: u32) -> Own {
        Own { hour: Some(hour), speed, angles: None, tick }
    }

    #[test]
    fn the_scripts_clock_stands_over_the_variants() {
        let clock = Sun::new(6 * H, 0, 90).unwrap();
        assert_eq!(want(None, None), Want::Map);
        assert_eq!(want(None, Some(Ext::RETAIL)), Want::Map);
        assert_eq!(want(None, Some(dusk())), Want::Clock(dusk().sun().unwrap()));
        assert_eq!(want(Some(clock), Some(dusk())), Want::Clock(clock));
        // A moving sun with no hour is the map's own clock, as the level
        // light starts it; a length only paces it, and moves nothing alone.
        let moving = Ext { day_night: true, ..Ext::RETAIL };
        assert_eq!(want(None, Some(moving)), Want::Map);
        let Want::Pace(speed) = want(None, Some(Ext { day_length: 12, ..moving })) else {
            panic!("a pace")
        };
        assert!((speed - 2.0 / 60.0).abs() < 1e-5, "two hours a minute: {speed}");
        assert_eq!(want(None, Some(Ext { day_length: 12, ..Ext::RETAIL })), Want::Map);
    }

    #[test]
    fn the_sun_is_written_once_and_the_maps_own_put_back() {
        let mut d = Driver::default();
        let at = Want::Clock(dusk().sun().unwrap());
        let own = || map_clock(9.0, 0.0, 10);
        assert_eq!(d.step(at, 1, 10, own), None, "the level's own light is not on yet");
        d.loaded = Some(1);
        assert_eq!(d.step(Want::Map, 1, 10, || panic!("nothing asked")), None);
        assert_eq!(d.step(at, 1, 10, own), Some(Put::Time { hour: 19.0, speed: 0.0 }));
        assert_eq!(d.step(at, 1, 11, || panic!("read twice")), None, "a sun moved by hand stays");
        assert_eq!(d.step(Want::Map, 1, 40, own), Some(Put::Time { hour: 9.0, speed: 0.0 }));
        assert_eq!(d.step(Want::Map, 1, 41, own), None);
    }

    #[test]
    fn the_maps_own_clock_comes_back_where_it_would_have_run_to() {
        let mut d = Driver { loaded: Some(3), held: None };
        let at = Want::Clock(dusk().sun().unwrap());
        assert!(d.step(at, 3, 100, || map_clock(6.0, 0.5, 100)).is_some());
        // Two seconds on, at half an hour a second.
        assert_eq!(d.step(Want::Map, 3, 160, || panic!()), Some(Put::Time { hour: 7.0, speed: 0.5 }));
        // A level with no clock takes its angles back.
        let angles = Some((1.0, 0.25));
        let still = Own { hour: None, speed: 0.0, angles, tick: 200 };
        assert!(d.step(at, 3, 200, || still).is_some());
        assert_eq!(d.step(Want::Map, 3, 260, || panic!()), Some(Put::Own { speed: 0.0, angles }));
    }

    #[test]
    fn a_new_load_or_a_rewind_writes_it_again() {
        let mut d = Driver { loaded: Some(1), held: None };
        let moving = Ext { day_night: true, day_length: 24, ..dusk() };
        let at = Want::Clock(moving.sun().unwrap());
        let own = || map_clock(12.0, 0.0, 0);
        assert!(d.step(at, 1, 1800, own).is_some());
        assert_eq!(d.step(at, 1, 3600, own), None);
        let Some(Put::Time { hour, .. }) = d.step(at, 1, 0, own) else { panic!("a rewind") };
        assert_eq!(hour, 19.0);
        assert_eq!(d.step(at, 2, 5, own), None, "the new level's light is not on yet");
        d.loaded = Some(2);
        let Some(Put::Time { hour, speed }) = d.step(at, 2, 1800, own) else { panic!("a new load") };
        assert!((hour - 20.0).abs() < 1e-3, "{hour}");
        assert!((speed - 1.0 / 60.0).abs() < 1e-5, "{speed}");
    }

    #[test]
    fn a_pace_moves_the_maps_own_clock_from_its_own_hour() {
        let mut d = Driver { loaded: Some(1), held: None };
        let own = || map_clock(12.0, 0.01, 300);
        assert_eq!(d.step(Want::Pace(0.1), 1, 300, own), Some(Put::Time { hour: 12.0, speed: 0.1 }));
        // From a clock to the pace: where the pace would have it.
        let mut d = Driver { loaded: Some(1), held: None };
        assert!(d.step(Want::Clock(dusk().sun().unwrap()), 1, 300, own).is_some());
        let Some(Put::Time { hour, .. }) = d.step(Want::Pace(0.1), 1, 600, own) else { panic!() };
        assert!((hour - 13.0).abs() < 1e-4, "{hour}");
    }
}
