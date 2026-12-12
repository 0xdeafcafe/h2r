//! The live sun (docs/engine/native-render/lighting/dynamic-lighting.md,
//! "Code:"): a render-only override of the sun's direction and strength that
//! `gpu::GpuWorld::sun_frame` reads every frame. The `sun.yaw`,
//! `sun.pitch`, `sun.scale`, `sun.time`, `sun.time.speed` and
//! `sun.time.real` render params and `render.sun`
//! (docs/extensions/agent/agent-api-render-passes.md) write it. It changes
//! the sun block the programs read and nothing the sim reads, a tag or the
//! scene; [`reset`] gives the tag's sun back.
//!
//! A time of day (`sun.time`, clock hours) puts the sun where the map's
//! world has it at that hour ([`crate::day_cycle::World::sun_at`]) and the
//! moon on its far side; [`light`] says which of the two lights the world
//! (docs/engine/native-render/lighting/dynamic-live-gi.md, "Day and night").
//!
//! Angles are radians here (the sky light record's `+0x0c`, `+0x10`), z up,
//! yaw about z from +x, and every direction is towards the sun
//! ([`sky_light::sun`] is the one conversion and says so): [`sun_direction`]
//! is its held form and [`yaw_pitch`] its inverse.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use serde_json::{Value, json};

/// The game tick rate the sweeps count in (`SceneId::tick`).
pub const TICKS_PER_SECOND: f32 = 30.0;

/// The direction toward a sun from its yaw and pitch (radians): z up, yaw
/// about z from +x. The pitch is held to the nadir and the zenith (-pi/2
/// to pi/2): a sun below the horizon goes on down, and [`light`] fades its
/// light out over its disc.
pub fn sun_direction(yaw: f32, pitch: f32) -> [f32; 3] {
    sky_light::sun::to_sun_held(yaw, pitch)
}

/// The yaw and pitch (radians) of a direction toward the sun: the inverse
/// of [`sun_direction`], pitch -pi/2 to pi/2.
pub fn yaw_pitch(to_sun: [f32; 3]) -> (f32, f32) {
    sky_light::sun::yaw_pitch(to_sun)
}

/// A running clock: `base` clock hours at game tick `start`, moving
/// `speed` clock hours a game second. It counts game ticks, so a pause
/// stops it and a replay runs it the same.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clock {
    pub base: f32,
    pub start: u32,
    pub speed: f32,
    /// A glide's end (`time_of_day_fade`): the tick it lands on and the
    /// hour it holds from then.
    pub end: Option<(u32, f32)>,
}

impl Clock {
    /// The clock hour at tick `now`, 0 to 24.
    pub fn hours_at(&self, now: u32) -> f32 {
        match self.end {
            Some((end, to)) if now >= end => return to.rem_euclid(24.0),
            _ => {}
        }
        let seconds = now.saturating_sub(self.start) as f32 / TICKS_PER_SECOND;
        (self.base + self.speed * seconds).rem_euclid(24.0)
    }

    /// The whole days the clock has run through midnight by tick `now`
    /// (back through it: negative).
    pub fn days_at(&self, now: u32) -> f32 {
        let now = self.end.map_or(now, |(end, _)| now.min(end));
        let seconds = now.saturating_sub(self.start) as f32 / TICKS_PER_SECOND;
        ((self.base + self.speed * seconds) / 24.0).floor()
    }
}

/// `sun.time.real`'s speed: clock hours a game second for a day of
/// `day_length_hours` real hours.
pub fn real_speed(day_length_hours: f32) -> f32 {
    if day_length_hours.is_finite() && day_length_hours > 0.0 { 24.0 / (day_length_hours * 3600.0) } else { 0.0 }
}

/// A yaw sweep: linear from `from` to `to` over `ticks` game ticks, then held
/// at `to`. It counts game ticks, not wall time, so a pause stops it and a
/// replay or lockstep run sweeps the same.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sweep {
    pub from: f32,
    pub to: f32,
    pub ticks: u32,
    pub start: u32,
}

impl Sweep {
    /// The yaw at game tick `now`.
    pub fn yaw_at(&self, now: u32) -> f32 {
        let t = now.saturating_sub(self.start);
        let k = if self.ticks > 0 {
            (t as f32 / self.ticks as f32).clamp(0.0, 1.0)
        } else {
            1.0
        };
        self.from + (self.to - self.from) * k
    }

    /// Whether the sweep has not reached its end at tick `now`.
    pub fn running_at(&self, now: u32) -> bool {
        now.saturating_sub(self.start) < self.ticks
    }
}

/// What the API shows: the tag's sun, the sun drawn, the scale, whether
/// a sweep runs, the time of day and the light that casts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snapshot {
    /// The tag's sun (radians), once a frame has noted it.
    pub tag: Option<(f32, f32)>,
    /// The sun drawn now (radians): `None` with no tag and no override.
    pub live: Option<(f32, f32)>,
    pub scale: f32,
    pub sweeping: bool,
    /// The clock hour (`None`: no time set) and its speed (clock hours a
    /// game second).
    pub time: Option<f32>,
    pub speed: f32,
    /// Days since the authored day ([`Live::orbit_days_at`]).
    pub orbit_day: f32,
    /// The world the time runs on.
    pub world: crate::day_cycle::World,
    /// What casts now, once a frame has noted the tag's sun.
    pub light: Option<crate::day_cycle::Light>,
}

/// The live sun's state; the process has one ([`set`], [`direction`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Live {
    yaw: Option<f32>,
    pitch: Option<f32>,
    scale: f32,
    sweep: Option<Sweep>,
    tag: Option<[f32; 3]>,
    /// The time of day, when one is set.
    clock: Option<Clock>,
    /// The clock's speed (clock hours a game second), kept while no time
    /// is set.
    speed: f32,
    /// `sun.time.real`: the clock runs at the world's day length.
    real: bool,
    /// Whole days since the authored day before the running clock's own
    /// (`render.sun` `orbit_day`, and each clock replaced or rebased).
    orbit_day: f32,
}

impl Default for Live {
    fn default() -> Self {
        Self::new()
    }
}

impl Live {
    pub const fn new() -> Self {
        Self {
            yaw: None,
            pitch: None,
            scale: 1.0,
            sweep: None,
            tag: None,
            clock: None,
            speed: 0.0,
            real: false,
            orbit_day: 0.0,
        }
    }

    /// Ring days since the authored day at tick `now`: the days set, plus
    /// the midnights the clock has run through. The 3D sky's ring orbits
    /// its planet by it (`sky_bodies::at_time`).
    pub fn orbit_days_at(&self, now: u32) -> f32 {
        self.orbit_day + self.clock.map_or(0.0, |c| c.days_at(now))
    }

    /// Sets the days since the authored day (`render.sun` `orbit_day`; not
    /// finite: 0), from tick `now`.
    pub fn set_orbit_day_at(&mut self, day: f32, now: u32) {
        let run = self.clock.map_or(0.0, |c| c.days_at(now));
        self.orbit_day = if day.is_finite() { day - run } else { -run };
    }

    /// Keeps the days a clock has run before it is replaced at `now`.
    fn bank_days(&mut self, now: u32) {
        if let Some(c) = self.clock {
            self.orbit_day += c.days_at(now);
        }
    }

    /// Sets the yaw override (`None` or not finite: the tag's); stops a
    /// sweep, and a set yaw stops the time of day.
    pub fn set_yaw(&mut self, yaw: Option<f32>) {
        self.yaw = yaw.filter(|v| v.is_finite());
        self.sweep = None;
        if self.yaw.is_some() {
            self.clock = None;
        }
    }

    /// Sets the pitch override (`None` or not finite: the tag's); a set
    /// pitch stops the time of day.
    pub fn set_pitch(&mut self, pitch: Option<f32>) {
        self.pitch = pitch.filter(|v| v.is_finite());
        if self.pitch.is_some() {
            self.clock = None;
        }
    }

    /// Sets the time of day at tick `now` (clock hours; `None` or not
    /// finite: no time, so the tag's sun or the angles set). A time drops
    /// the yaw and pitch overrides and a sweep.
    pub fn set_time_at(&mut self, hours: Option<f32>, now: u32) {
        self.bank_days(now);
        match hours.filter(|h| h.is_finite()) {
            Some(h) => {
                self.yaw = None;
                self.pitch = None;
                self.sweep = None;
                self.clock = Some(Clock { base: h.rem_euclid(24.0), start: now, speed: self.speed_now(), end: None });
            }
            None => self.clock = None,
        }
    }

    /// Sets the clock's speed (clock hours a game second; not finite: 0)
    /// at tick `now`, from the hour it has reached.
    pub fn set_speed_at(&mut self, speed: f32, now: u32) {
        self.speed = if speed.is_finite() { speed } else { 0.0 };
        self.rebase(now);
    }

    /// `sun.time.real`: the clock runs at the world's own day length.
    pub fn set_real_at(&mut self, real: bool, now: u32) {
        self.real = real;
        self.rebase(now);
    }

    fn rebase(&mut self, now: u32) {
        let speed = self.speed_now();
        self.bank_days(now);
        if let Some(c) = self.clock {
            self.clock = Some(Clock { base: c.hours_at(now), start: now, speed, end: None });
        }
    }

    fn speed_now(&self) -> f32 {
        if self.real { real_speed(crate::day_cycle::world().day_length_hours) } else { self.speed }
    }

    /// Glides the clock from its hour at tick `now` (12 with no time set)
    /// to `hours` over `seconds` of game time, always forward through the
    /// day (past midnight when `hours` is earlier), then holds it there
    /// (speed 0). Not finite `hours`: nothing. `seconds` of 0 or less (or
    /// not finite) sets the hour at once. A later speed or time replaces it.
    pub fn fade_at(&mut self, hours: f32, seconds: f32, now: u32) {
        if !hours.is_finite() {
            return;
        }
        let from = self.hours_at(now).unwrap_or(12.0);
        let to = hours.rem_euclid(24.0);
        self.speed = 0.0;
        self.real = false;
        self.set_time_at(Some(from), now);
        if !(seconds.is_finite() && seconds > 0.0) {
            self.set_time_at(Some(to), now);
            return;
        }
        let ticks = (seconds * TICKS_PER_SECOND).round().max(1.0).min(u32::MAX as f32) as u32;
        let ahead = (to - from).rem_euclid(24.0);
        self.bank_days(now);
        let speed = ahead / (ticks as f32 / TICKS_PER_SECOND);
        self.clock = Some(Clock { base: from, start: now, speed, end: Some((now.saturating_add(ticks), to)) });
    }

    /// The clock hour at tick `now`, when a time is set.
    pub fn hours_at(&self, now: u32) -> Option<f32> {
        self.clock.map(|c| c.hours_at(now))
    }

    /// Sets the strength multiplier; not finite or negative: 1.
    pub fn set_scale(&mut self, scale: f32) {
        self.scale = if scale.is_finite() && scale >= 0.0 {
            scale
        } else {
            1.0
        };
    }

    /// Starts a yaw sweep of `seconds` of game time at tick `now`; it stops
    /// the time of day.
    pub fn sweep_at(&mut self, from: f32, to: f32, seconds: f32, now: u32) {
        self.clock = None;
        let ticks = (seconds.max(0.0) * TICKS_PER_SECOND).round().min(u32::MAX as f32) as u32;
        self.sweep = Some(Sweep {
            from,
            to,
            ticks,
            start: now,
        });
    }

    /// Everything back to the tag's sun at full strength.
    pub fn reset(&mut self) {
        *self = Self {
            tag: self.tag,
            ..Self::new()
        };
    }

    fn yaw_now(&self, now: u32) -> Option<f32> {
        self.sweep.map(|s| s.yaw_at(now)).or(self.yaw)
    }

    /// The direction toward the sun at game tick `now` for the tag's
    /// `tag_to_sun`: the tag's own unless the yaw or pitch is overridden, a
    /// sweep runs or a time of day is set (here on the default world; the
    /// frame's is [`light`]'s, on the map's).
    pub fn direction_at(&self, tag_to_sun: [f32; 3], now: u32) -> [f32; 3] {
        self.sun_on(tag_to_sun, now, &crate::day_cycle::World::default()).0
    }

    /// The sun on `world` and how much of its disc the world leaves.
    fn sun_on(&self, tag_to_sun: [f32; 3], now: u32, world: &crate::day_cycle::World) -> ([f32; 3], f32) {
        let yaw = self.yaw_now(now);
        if yaw.is_none() && self.pitch.is_none() {
            // Under the 3D sky with a ring the ring's own day carries the
            // sun (`sky_bodies::sun_at`), whatever the world.
            return match self.hours_at(now) {
                Some(h) => crate::sky_bodies::sun_at(world, tag_to_sun, h),
                None => (tag_to_sun, 1.0),
            };
        }
        let (tag_yaw, tag_pitch) = yaw_pitch(tag_to_sun);
        (sun_direction(yaw.unwrap_or(tag_yaw), self.pitch.unwrap_or(tag_pitch)), 1.0)
    }

    /// What lights the world at tick `now` on `world` under `night`: the
    /// sun, or once it has set the moon (the world's at the time of day;
    /// the sun's opposite for angles set by hand).
    pub fn light_at(
        &self, tag_to_sun: [f32; 3], now: u32, world: &crate::day_cycle::World, night: &crate::day_cycle::Night,
    ) -> crate::day_cycle::Light {
        let (sun, visible) = self.sun_on(tag_to_sun, now, world);
        let hours = self.day_hours_at(now);
        // Under the 3D sky the level's ring, planet and moon, where the
        // day has turned them, hide the sun as it passes behind them (the
        // eclipse dims its light, its shadows and its shafts).
        let days = self.orbit_days_at(now);
        let visible = crate::sky_bodies::eclipse(sun, visible, hours, days);
        let moon = match hours {
            Some(h) => crate::sky_bodies::moon_at(world, tag_to_sun, h, night.offset, days),
            None => Some(sun.map(|c| -c)),
        };
        let mut light = crate::day_cycle::light_over(&crate::day_cycle::skyline(), sun, visible, moon, night, night.strength_on(world));
        // The sunlit arc of the ring lights the level too (ringshine), from
        // the true sun now; the orbit day is passed, never read here.
        let ring = crate::sky_bodies::ringshine(sun, hours, days);
        light.ringshine = ring.map(|c| c * night.ring.max(0.0));
        light
    }

    /// The clock hour at tick `now` while the time of day places the sun
    /// (no yaw or pitch set by hand, no sweep): what the 3D sky's bodies
    /// turn by.
    pub fn day_hours_at(&self, now: u32) -> Option<f32> {
        let by_time = self.yaw_now(now).is_none() && self.pitch.is_none();
        self.hours_at(now).filter(|_| by_time)
    }

    pub fn snapshot_at(&self, now: u32) -> Snapshot {
        let world = crate::day_cycle::world();
        let live = match self.tag {
            Some(tag) => Some(yaw_pitch(self.sun_on(tag, now, &world).0)),
            None => match (self.yaw_now(now), self.pitch) {
                (None, None) => None,
                (y, p) => Some((y.unwrap_or(0.0), p.unwrap_or(std::f32::consts::FRAC_PI_2))),
            },
        };
        Snapshot {
            tag: self.tag.map(yaw_pitch),
            live,
            scale: self.scale,
            sweeping: self.sweep.is_some_and(|s| s.running_at(now)),
            time: self.hours_at(now),
            speed: self.speed_now(),
            orbit_day: self.orbit_days_at(now),
            world,
            light: self.tag.map(|tag| self.light_at(tag, now, &world, &crate::day_cycle::night())),
        }
    }

    /// `render.sun`'s work at `now` (see [`call`]); the answer is the state after.
    pub fn apply(&mut self, params: &Value, now: u32) -> Result<Value, String> {
        let number = |name: &str| -> Result<Option<Option<f32>>, String> {
            match params.get(name) {
                None => Ok(None),
                Some(Value::Null) => Ok(Some(None)),
                Some(v) => match v.as_f64() {
                    Some(f) if f.is_finite() => Ok(Some(Some(f as f32))),
                    _ => Err(format!("{name} is a number or null")),
                },
            }
        };
        let (yaw, pitch) = (number("yaw")?, number("pitch")?);
        let scale = match params.get("scale") {
            None => None,
            Some(v) => match v.as_f64() {
                Some(f) if f.is_finite() && f >= 0.0 => Some(f as f32),
                _ => return Err("scale is a number of at least 0".into()),
            },
        };
        let sweep = match params.get("sweep") {
            None | Some(Value::Null) => None,
            Some(s) => {
                let field = |n: &str| {
                    s.get(n)
                        .and_then(Value::as_f64)
                        .filter(|f| f.is_finite())
                        .ok_or_else(|| format!("sweep.{n} is a number"))
                };
                let (from, to, seconds) = (field("from")?, field("to")?, field("seconds")?);
                if seconds <= 0.0 {
                    return Err("sweep.seconds is above 0".into());
                }
                Some((from as f32, to as f32, seconds as f32))
            }
        };
        let time = number("time")?;
        let speed = match params.get("speed") {
            None => None,
            Some(v) => Some(v.as_f64().filter(|f| f.is_finite()).ok_or("speed is clock hours a game second")? as f32),
        };
        let real = match params.get("real") {
            None => None,
            Some(v) => Some(v.as_bool().ok_or("real is true or false")?),
        };
        let orbit_day = number("orbit_day")?;
        let night_edit = NightEdit::read(params)?;
        if params.get("reset").and_then(Value::as_bool) == Some(true) {
            self.reset();
        }
        if let Some(yaw) = yaw {
            self.set_yaw(yaw.map(f32::to_radians));
        }
        if let Some(pitch) = pitch {
            self.set_pitch(pitch.map(f32::to_radians));
        }
        if let Some(scale) = scale {
            self.set_scale(scale);
        }
        if let Some((from, to, seconds)) = sweep {
            self.sweep_at(from.to_radians(), to.to_radians(), seconds, now);
        }
        if let Some(speed) = speed {
            self.set_speed_at(speed, now);
        }
        if let Some(real) = real {
            self.set_real_at(real, now);
        }
        if let Some(time) = time {
            self.set_time_at(time, now);
        }
        if let Some(day) = orbit_day {
            self.set_orbit_day_at(day.unwrap_or(0.0), now);
        }
        if let Some(edit) = night_edit {
            crate::day_cycle::set_night(|n| edit.apply(n));
        }
        Ok(answer(&self.snapshot_at(now)))
    }
}

/// `render.sun`'s `moon` and `night` objects: the fields given.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct NightEdit {
    on: Option<bool>,
    strength: Option<Option<f32>>,
    colour: Option<[f32; 3]>,
    offset: Option<f32>,
    floor: Option<f32>,
}

impl NightEdit {
    fn read(params: &Value) -> Result<Option<Self>, String> {
        let moon = params.get("moon").filter(|v| !v.is_null());
        let night = params.get("night").filter(|v| !v.is_null());
        if moon.is_none() && night.is_none() {
            return Ok(None);
        }
        let num = |o: &Value, n: &str, min: f64| -> Result<Option<f32>, String> {
            match o.get(n) {
                None => Ok(None),
                Some(v) => v
                    .as_f64()
                    .filter(|f| f.is_finite() && *f >= min)
                    .map(|f| Some(f as f32))
                    .ok_or_else(|| format!("{n} is a number of at least {min}")),
            }
        };
        let mut e = Self::default();
        if let Some(m) = moon {
            if let Some(v) = m.get("on") {
                e.on = Some(v.as_bool().ok_or("moon.on is true or false")?);
            }
            e.strength = match m.get("strength") {
                None => None,
                Some(Value::Null) => Some(None),
                Some(_) => Some(num(m, "strength", 0.0)?),
            };
            if let Some(c) = m.get("colour") {
                let rgb: Vec<f32> = c
                    .as_array()
                    .map(|a| a.iter().filter_map(Value::as_f64).filter(|f| f.is_finite() && *f >= 0.0).map(|f| f as f32).collect())
                    .unwrap_or_default();
                let [r, g, b] = rgb[..] else {
                    return Err("moon.colour is [r, g, b], each at least 0".into());
                };
                e.colour = Some([r, g, b]);
            }
            e.offset = num(m, "offset", f64::MIN)?;
        }
        if let Some(n) = night {
            e.floor = num(n, "floor", 0.0)?;
        }
        Ok(Some(e))
    }

    fn apply(&self, n: &mut crate::day_cycle::Night) {
        if let Some(on) = self.on {
            n.moon = on;
        }
        if let Some(s) = self.strength {
            n.strength = s;
        }
        if let Some(c) = self.colour {
            n.colour = c;
        }
        if let Some(o) = self.offset {
            n.offset = o;
        }
        if let Some(f) = self.floor {
            n.floor = f;
        }
    }
}

fn degrees(angles: Option<(f32, f32)>) -> Value {
    match angles {
        Some((yaw, pitch)) => json!({"yaw": yaw.to_degrees(), "pitch": pitch.to_degrees()}),
        None => Value::Null,
    }
}

/// `render.sun`'s answer: `{tag: {yaw, pitch} | null, live: {yaw, pitch,
/// scale, sweeping, time, speed, light}, world, night}`, angles in degrees
/// (`live.yaw` and `pitch` are null until a frame has noted the tag's sun
/// or an angle is set; `time` null with no time of day; `light` null until
/// a frame has noted the tag's sun).
pub fn answer(s: &Snapshot) -> Value {
    let (yaw, pitch) = match s.live {
        Some((y, p)) => (json!(y.to_degrees()), json!(p.to_degrees())),
        None => (Value::Null, Value::Null),
    };
    let light = s.light.map_or(Value::Null, |l| {
        let (y, p) = yaw_pitch(l.to_light);
        json!({
            "by": if l.moon.is_some() { "moon" } else { "sun" },
            "yaw": y.to_degrees(),
            "pitch": p.to_degrees(),
            "weight": l.weight,
            "seen": l.seen,
        })
    });
    let w = &s.world;
    let n = crate::day_cycle::night();
    json!({
        "tag": degrees(s.tag),
        "live": {
            "yaw": yaw, "pitch": pitch, "scale": s.scale, "sweeping": s.sweeping,
            "time": s.time, "speed": s.speed, "orbit_day": s.orbit_day, "light": light,
        },
        "world": {
            "kind": w.kind.word(),
            "latitude": w.latitude,
            "tilt": w.tilt,
            "day": w.day,
            "day_length_hours": w.day_length_hours,
            "axis": w.axis,
            "ring_shadow": w.ring_shadow,
        },
        "night": {
            "moon": n.moon,
            "strength": n.strength_on(w),
            "colour": n.colour,
            "offset": n.offset,
            "floor": n.floor,
            "dials": sky_light::night::DIALS.iter().map(|d| (d.name, n.dial(d.name).filter(|v| v.is_finite()))).collect::<std::collections::BTreeMap<_, _>>(),
        },
    })
}

static LIVE: Mutex<Live> = Mutex::new(Live::new());

fn live() -> std::sync::MutexGuard<'static, Live> {
    LIVE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Overrides the sun's yaw and pitch (radians); NaN: the tag's. Stops a sweep.
pub fn set(yaw: f32, pitch: f32) {
    let mut l = live();
    l.set_yaw(Some(yaw));
    l.set_pitch(Some(pitch));
}

/// Overrides the yaw alone (radians; `None`: the tag's). Stops a sweep.
pub fn set_yaw(yaw: Option<f32>) {
    live().set_yaw(yaw);
}

/// Overrides the pitch alone (radians; `None`: the tag's).
pub fn set_pitch(pitch: Option<f32>) {
    live().set_pitch(pitch);
}

/// Sets the time of day (clock hours, noon 12; NaN: none).
pub fn set_time(hours: f32) {
    live().set_time_at(Some(hours), tick());
}

/// Sets the clock's speed: clock hours a game second (0 holds it).
pub fn set_speed(speed: f32) {
    live().set_speed_at(speed, tick());
}

/// Glides the clock to `hours` over `seconds` of game time, forward through
/// the day, then holds it (`time_of_day_fade`).
pub fn fade_time(hours: f32, seconds: f32) {
    live().fade_at(hours, seconds, tick());
}

/// The clock hour now (0 to 24), `None` with no time set (`time_of_day_get`).
pub fn time_now() -> Option<f32> {
    live().hours_at(tick())
}

/// The clock hour now while the time of day places the sun
/// ([`Live::day_hours_at`]): the 3D sky's bodies turn by it
/// (`sky_bodies::drawn`).
pub fn day_hours() -> Option<f32> {
    live().day_hours_at(tick())
}

/// Ring days since the authored day now ([`Live::orbit_days_at`]): the 3D
/// sky's ring orbits its planet by it (`sky_bodies::drawn`, `eclipse`).
pub fn orbit_days() -> f32 {
    live().orbit_days_at(tick())
}

/// Runs the clock at the world's own day length (`sun.time.real`).
pub fn set_real(real: bool) {
    live().set_real_at(real, tick());
}

/// Multiplies the sun's strength (default 1).
pub fn set_scale(scale: f32) {
    live().set_scale(scale);
}

/// Sweeps the yaw from `from` to `to` (radians) over `seconds` of game time,
/// from the current tick.
pub fn sweep(from: f32, to: f32, seconds: f32) {
    live().sweep_at(from, to, seconds, tick());
}

/// The game tick the sweeps run on (`SceneId::tick`): the last one a frame
/// noted. A paused game's does not advance, so its sweeps stand still.
static TICK: AtomicU32 = AtomicU32::new(0);

/// Notes the game tick of the frame about to draw (`frame_graph`).
pub fn note_tick(tick: u32) {
    TICK.store(tick, Ordering::Relaxed);
}

/// The game tick the last frame noted ([`note_tick`]).
pub fn noted_tick() -> u32 {
    tick()
}

/// The game's tick count (it stops with the game): what the stars'
/// scintillation runs on ([`crate::sky_compose::twinkle`]).
pub fn game_tick() -> u32 {
    tick()
}

fn tick() -> u32 {
    TICK.load(Ordering::Relaxed)
}

/// A map change: the override, the sweep, the strength and the noted tag's
/// sun all go, so the next level starts from its own sky
/// (`native_lights_glue`'s `retire_map`). The tick count stays: it is the
/// game's, not the sun's.
pub fn retire() {
    *live() = Live::new();
}

/// Gives back the tag's sun at full strength.
pub fn reset() {
    live().reset();
}

/// Records the tag's sun the frame drawing now has (`sun_frame`).
pub fn note_tag(to_sun: [f32; 3]) {
    live().tag = Some(to_sun);
}

/// The tag's sun [`note_tag`] last noted: what a game's family turns its
/// own sun-facing terms from, to [`noted_light`]'s
/// (docs/engine/native-render/lighting/day-night.md, "Other games").
pub fn noted_tag() -> Option<[f32; 3]> {
    live().tag
}

/// The direction toward the sun to draw for the tag's `tag_to_sun`, on
/// the map's world.
pub fn direction(tag_to_sun: [f32; 3]) -> [f32; 3] {
    light(tag_to_sun).to_sun
}

/// What lights the world for the tag's `tag_to_sun`: the sun or the moon
/// ([`crate::day_cycle::light_of`]). A fixed world with a time set keeps
/// the tag's sun and says so once.
pub fn light(tag_to_sun: [f32; 3]) -> crate::day_cycle::Light {
    // The ring's measured profile for the parts worn now, before the eclipse
    // below cuts by it (and before the live sun's lock is taken).
    crate::sky_bodies::publish_ring_profile();
    let world = crate::day_cycle::world();
    let l = live();
    if world.kind == crate::day_cycle::Kind::Fixed && l.clock.is_some() && !crate::sky_bodies::spins() {
        logging::gap!((), "sun.time: this map's world is fixed (a station, a ship or an interior); its sun stays the tag's");
    }
    l.light_at(tag_to_sun, tick(), &world, &crate::day_cycle::night())
}

static NOTED: Mutex<Option<crate::day_cycle::Light>> = Mutex::new(None);

/// Notes the light the frame drawing now casts with (`GpuWorld::note_sun`).
pub fn note_light(light: Option<crate::day_cycle::Light>) {
    *NOTED.lock().unwrap_or_else(|e| e.into_inner()) = light;
}

/// The light the frame drawing now casts with, which the volumes' sun and
/// the glare's gate read.
pub fn noted_light() -> Option<crate::day_cycle::Light> {
    *NOTED.lock().unwrap_or_else(|e| e.into_inner())
}

/// The strength multiplier (1: the tag's).
pub fn scale() -> f32 {
    live().scale
}

/// The state now, for the API.
pub fn snapshot() -> Snapshot {
    live().snapshot_at(tick())
}

/// `render.sun`: optional `{yaw, pitch}` (degrees; null: the tag's),
/// `scale`, `sweep: {from, to, seconds}` (degrees) and `reset`; answers
/// [`answer`].
pub fn call(params: &Value) -> Result<Value, String> {
    live().apply(params, tick())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5)
    }

    #[test]
    fn yaw_and_pitch_make_a_z_up_direction() {
        assert!(near(sun_direction(0.0, 0.0), [1.0, 0.0, 0.0]));
        assert!(near(
            sun_direction(std::f32::consts::FRAC_PI_2, 0.0),
            [0.0, 1.0, 0.0]
        ));
        assert!(near(
            sun_direction(0.0, std::f32::consts::FRAC_PI_2),
            [0.0, 0.0, 1.0]
        ));
        assert!(sun_direction(0.0, -0.5)[2] < -0.47, "a sun below the horizon goes below it");
        assert!(near(sun_direction(0.0, 3.0), [0.0, 0.0, 1.0]), "past the zenith holds there");
        assert!(near(sun_direction(0.0, -3.0), [0.0, 0.0, -1.0]), "past the nadir holds there");
    }

    #[test]
    fn the_live_sun_is_the_shared_conversion_and_its_clock_the_worlds_sun() {
        use crate::day_cycle::{Night, World};
        // The one conversion (`sky_light::sun`), through the live sun's own
        // entry point, the yaw and pitch params and the clock.
        for (yaw, pitch) in [(0.3f32, 0.9f32), (-0.87, 0.61), (3.0, 0.2)] {
            assert_eq!(sun_direction(yaw, pitch), sky_light::sun::to_sun_held(yaw, pitch));
            let mut l = Live::new();
            l.set_yaw(Some(yaw));
            l.set_pitch(Some(pitch));
            let tag = sky_light::sun::to_sun(1.0, 0.5);
            assert!(near(l.direction_at(tag, 0), sky_light::sun::to_sun(yaw, pitch)), "{yaw} {pitch}");
        }
        let tag = sky_light::sun::to_sun((-50.0f32).to_radians(), 35.0f32.to_radians());
        let world = World::default();
        let mut l = Live::new();
        l.set_time_at(Some(8.0), 0);
        let light = l.light_at(tag, 0, &world, &Night::default());
        assert_eq!(light.to_sun, world.sun_at(tag, 8.0).0);
        assert_eq!(yaw_pitch(light.to_sun), sky_light::sun::yaw_pitch(light.to_sun));
    }

    #[test]
    fn the_inverse_returns_the_angles() {
        for (yaw, pitch) in [(0.3f32, 0.9f32), (-2.0, 0.2), (3.0, 1.4)] {
            let (y, p) = yaw_pitch(sun_direction(yaw, pitch));
            assert!(
                (y - yaw).abs() < 1e-4 && (p - pitch).abs() < 1e-4,
                "{yaw} {pitch} -> {y} {p}"
            );
        }
        assert_eq!(yaw_pitch([0.0; 3]).1, std::f32::consts::FRAC_PI_2);
    }

    #[test]
    fn a_pitch_sweep_through_the_horizon_does_not_jump() {
        let mut last = sun_direction(0.4, 0.2);
        let mut p = 0.2f32;
        while p > -0.2 {
            p -= 0.01;
            let d = sun_direction(0.4, p);
            let step: f32 = (0..3).map(|i| (d[i] - last[i]).powi(2)).sum::<f32>().sqrt();
            assert!(step < 0.02, "pitch {p}: a step of {step}");
            last = d;
        }
        let (y, pitch) = yaw_pitch(sun_direction(0.4, -0.2));
        assert!((y - 0.4).abs() < 1e-4 && (pitch + 0.2).abs() < 1e-4, "{y} {pitch}");
    }

    #[test]
    fn a_negative_pitch_sets_the_sun_and_the_moon_takes_over() {
        use crate::day_cycle::{Night, World};
        let tag = sun_direction(0.0, 0.6);
        let (world, night) = (World::default(), Night::default());
        let mut l = Live::new();
        l.set_pitch(Some(-0.5));
        let light = l.light_at(tag, 0, &world, &night);
        assert!(light.moon.is_some(), "the moon casts with the sun 28 degrees down");
        assert!(light.to_light[2] > 0.4, "from the sun's opposite: {:?}", light.to_light);
        assert!(light.to_sun[2] < -0.4);
        l.set_pitch(Some(0.3));
        let light = l.light_at(tag, 0, &world, &night);
        assert_eq!((light.moon, light.weight), (None, 1.0));
    }

    #[test]
    fn the_time_of_day_runs_on_game_ticks_and_angles_stop_it() {
        use crate::day_cycle::{Night, World};
        let tag = sun_direction(0.5, 0.7);
        let (world, night) = (World::default(), Night::default());
        let mut l = Live::new();
        l.set_speed_at(1.0, 0);
        l.set_time_at(Some(12.0), 100);
        // Noon is the tag's sun on the default world.
        let (y, p) = yaw_pitch(l.light_at(tag, 100, &world, &night).to_sun);
        assert!((y - 0.5).abs() < 1e-3 && (p - 0.7).abs() < 1e-3, "{y} {p}");
        // An hour a game second: 30 ticks later it is 13:00; 12 s on it wraps.
        assert!((l.hours_at(130).unwrap() - 13.0).abs() < 1e-4);
        assert!((l.hours_at(100 + 30 * 13).unwrap() - 1.0).abs() < 1e-3);
        // Midnight: the sun is down and the moon casts.
        l.set_speed_at(0.0, 0);
        l.set_time_at(Some(0.0), 0);
        let night_light = l.light_at(tag, 500, &world, &night);
        assert!(night_light.to_sun[2] < 0.0 && night_light.moon.is_some());
        // A yaw set by hand stops the clock.
        l.set_yaw(Some(1.0));
        assert_eq!(l.hours_at(0), None);
        // A time clears the angles.
        l.set_time_at(Some(9.0), 0);
        assert_eq!((l.yaw, l.pitch), (None, None));
        assert_eq!(l.hours_at(0), Some(9.0));
        l.set_time_at(Some(f32::NAN), 0);
        assert_eq!(l.hours_at(0), None);
    }

    #[test]
    fn a_fade_glides_forward_through_midnight_then_holds() {
        let mut l = Live::new();
        l.set_speed_at(5.0, 0);
        l.set_time_at(Some(22.0), 0);
        // 22:00 to 02:00 is four hours forward, over 8 s: half an hour a second.
        l.fade_at(2.0, 8.0, 0);
        assert_eq!(l.hours_at(0), Some(22.0));
        let midnight = l.hours_at(120).unwrap();
        assert!(midnight < 1e-3 || midnight > 23.999, "{midnight}");
        assert!((l.hours_at(60).unwrap() - 23.0).abs() < 1e-3);
        assert_eq!(l.hours_at(240), Some(2.0));
        assert_eq!(l.hours_at(10_000), Some(2.0), "held after the end");
        assert_eq!(l.snapshot_at(10_000).speed, 0.0);
        // A fade from where a fade has reached, never backward.
        l.fade_at(1.0, 2.0, 10_000);
        // 2:00 to 1:00 is 23 hours forward over 2 s: 11.5 an hour a second.
        assert!((l.hours_at(10_030).unwrap() - 13.5).abs() < 1e-3, "{:?}", l.hours_at(10_030));
        // A speed set mid-glide takes over from the hour reached.
        l.fade_at(12.0, 10.0, 0);
        l.set_speed_at(1.0, 150);
        let h = l.hours_at(150).unwrap();
        assert!((l.hours_at(180).unwrap() - (h + 1.0).rem_euclid(24.0)).abs() < 1e-3);
        // No seconds: at once. No time set: from noon.
        let mut l = Live::new();
        l.fade_at(18.0, 0.0, 0);
        assert_eq!(l.hours_at(0), Some(18.0));
        let mut l = Live::new();
        l.fade_at(18.0, 6.0, 0);
        assert!((l.hours_at(90).unwrap() - 15.0).abs() < 1e-3);
        // Nonsense changes nothing.
        l.fade_at(f32::NAN, 1.0, 0);
        assert!(l.hours_at(0).is_some());
    }

    #[test]
    fn a_fixed_world_keeps_the_tags_sun_at_every_hour() {
        use crate::day_cycle::{Kind, Night, World};
        let tag = sun_direction(0.5, 0.7);
        let mut l = Live::new();
        l.set_time_at(Some(0.0), 0);
        let light = l.light_at(tag, 0, &World::of_kind(Kind::Fixed), &Night::default());
        assert_eq!(light, crate::day_cycle::Light::sun(tag));
    }

    #[test]
    fn no_override_is_the_tags_own_direction_bit_for_bit() {
        let tag = sun_direction(0.7, 0.8);
        assert_eq!(Live::new().direction_at(tag, 0), tag);
    }

    #[test]
    fn an_override_keeps_what_it_does_not_name() {
        let tag = sun_direction(0.7, 0.8);
        let mut l = Live::new();
        l.set_yaw(Some(1.5));
        let (y, p) = yaw_pitch(l.direction_at(tag, 0));
        assert!((y - 1.5).abs() < 1e-4 && (p - 0.8).abs() < 1e-4);
        l.set_yaw(None);
        l.set_pitch(Some(0.3));
        let (y, p) = yaw_pitch(l.direction_at(tag, 0));
        assert!((y - 0.7).abs() < 1e-4 && (p - 0.3).abs() < 1e-4);
    }

    #[test]
    fn a_sweep_counts_game_ticks_so_a_pause_holds_it() {
        let tag = sun_direction(0.0, 0.6);
        let mut l = Live::new();
        // Four seconds at 30 ticks a second, started at tick 100.
        l.sweep_at(0.0, 2.0, 4.0, 100);
        for (tick, want) in [(100, 0.0), (130, 0.5), (160, 1.0), (220, 2.0), (900, 2.0), (50, 0.0)] {
            let (y, p) = yaw_pitch(l.direction_at(tag, tick));
            assert!(
                (y - want).abs() < 1e-4 && (p - 0.6).abs() < 1e-4,
                "at tick {tick}: {y} {p}"
            );
        }
        // A paused game's tick does not move, so neither does the sun,
        // however long the wall clock runs.
        let held = l.direction_at(tag, 145);
        assert_eq!(l.direction_at(tag, 145), held);
        assert!(l.snapshot_at(130).sweeping);
        assert!(!l.snapshot_at(221).sweeping);
        l.set_yaw(Some(0.1));
        assert!(!l.snapshot_at(130).sweeping, "setting the yaw stops it");
    }

    #[test]
    fn the_global_sweep_runs_on_the_noted_tick_and_retire_clears_everything() {
        // The process-wide state: this is the one test that touches it.
        retire();
        note_tick(1000);
        set_scale(2.0);
        note_tag(sun_direction(0.0, 0.5));
        sweep(0.0, 3.0, 2.0);
        note_tick(1030);
        let (y, _) = snapshot().live.unwrap();
        assert!((y - 1.5).abs() < 1e-4, "{y}");
        assert!(snapshot().sweeping, "half way is still running");
        retire();
        let s = snapshot();
        assert_eq!((s.tag, s.live, s.scale, s.sweeping), (None, None, 1.0, false));
    }

    #[test]
    fn reset_gives_back_the_tag_and_keeps_what_it_noted() {
        let tag = sun_direction(0.7, 0.8);
        let mut l = Live::new();
        l.tag = Some(tag);
        l.set_yaw(Some(2.0));
        l.set_pitch(Some(0.2));
        l.set_scale(3.0);
        l.sweep_at(0.0, 1.0, 1.0, 0);
        l.reset();
        assert_eq!(l.direction_at(tag, 0), tag);
        assert_eq!(l.scale, 1.0);
        assert_eq!(l.tag, Some(tag));
    }

    #[test]
    fn the_scale_refuses_nonsense() {
        let mut l = Live::new();
        l.set_scale(2.0);
        assert_eq!(l.scale, 2.0);
        l.set_scale(-1.0);
        assert_eq!(l.scale, 1.0);
        l.set_scale(f32::NAN);
        assert_eq!(l.scale, 1.0);
    }

    #[test]
    fn render_sun_sets_sweeps_resets_and_refuses() {
        let t0 = 0;
        let mut l = Live::new();
        l.tag = Some(sun_direction(0.5, 0.9));
        let a = l.apply(&json!({"yaw": 90.0, "scale": 2.0}), t0).unwrap();
        assert!((a["live"]["yaw"].as_f64().unwrap() - 90.0).abs() < 1e-3);
        assert_eq!(a["live"]["scale"], 2.0);
        assert!((a["tag"]["yaw"].as_f64().unwrap() - 28.6479).abs() < 1e-2);
        let a = l
            .apply(
                &json!({"sweep": {"from": 0.0, "to": 180.0, "seconds": 2.0}}),
                t0,
            )
            .unwrap();
        assert_eq!(a["live"]["sweeping"], true);
        assert!(
            l.apply(
                &json!({"sweep": {"from": 0.0, "to": 1.0, "seconds": 0.0}}),
                t0
            )
            .is_err()
        );
        assert!(l.apply(&json!({"yaw": "x"}), t0).is_err());
        assert!(l.apply(&json!({"scale": -1.0}), t0).is_err());
        let a = l.apply(&json!({"time": 6.5, "speed": 0.5}), t0).unwrap();
        assert_eq!((a["live"]["time"].as_f64(), a["live"]["speed"].as_f64()), (Some(6.5), Some(0.5)));
        assert!(l.apply(&json!({"time": "noon"}), t0).is_err());
        assert!(l.apply(&json!({"moon": {"colour": [1.0, 2.0]}}), t0).is_err());
        assert!(l.apply(&json!({"moon": {"strength": -1.0}}), t0).is_err());
        let a = l.apply(&json!({"time": null}), t0).unwrap();
        assert!(a["live"]["time"].is_null());
        let a = l.apply(&json!({"reset": true}), t0).unwrap();
        assert_eq!(
            (a["live"]["scale"].as_f64(), a["live"]["sweeping"].as_bool()),
            (Some(1.0), Some(false))
        );
        assert!((a["live"]["yaw"].as_f64().unwrap() - 28.6479).abs() < 1e-2);
    }

    /// The frame's light under the 3D sky with a time of day set takes the
    /// eclipse and the planet's shine at the live sun's orbit day, while
    /// `light` holds the live sun's lock: it must answer, not wait on that
    /// lock again (it hung Studio's and the game's frame once the 3D sky
    /// was chosen).
    #[test]
    fn the_light_under_the_3d_sky_answers_with_a_time_set() {
        use sky_light::sky3d::{Body, BodyKind};
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            crate::sky_bodies::set_bodies(&[Body::of(BodyKind::Ring), Body::of(BodyKind::Planet)]);
            crate::day_cycle::set_sky_3d(true);
            set_time(7.0);
            let l = light([0.0, 0.0, 1.0]);
            set_time(f32::NAN);
            crate::day_cycle::set_sky_3d(false);
            crate::sky_bodies::set_bodies(&[]);
            let _ = tx.send(l.weight);
        });
        let weight = rx.recv_timeout(std::time::Duration::from_secs(10)).expect("sun_live::light hung under the 3D sky");
        assert!(weight.is_finite());
    }
}
