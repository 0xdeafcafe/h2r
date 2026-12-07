//! The live sun (docs/engine/native-render/lighting/dynamic-lighting.md,
//! "Code:"): a render-only override of the sun's direction and strength that
//! `gpu::GpuWorld::sun_frame` reads every frame. The `sun.yaw`,
//! `sun.pitch` and `sun.scale` render params and `render.sun`
//! (docs/extensions/agent/agent-api-render-passes.md) write it. It changes
//! the sun block the programs read and nothing the sim reads, a tag or the
//! scene; [`reset`] gives the tag's sun back.
//!
//! Angles are radians here (the sky light record's `+0x0c`, `+0x10`), z up,
//! yaw about z from +x: [`sun_direction`] is the viewport's conversion
//! (`scenario-edit`'s `scene::sun_direction`) and [`yaw_pitch`] its inverse.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use serde_json::{Value, json};

/// The game tick rate the sweeps count in (`SceneId::tick`).
pub const TICKS_PER_SECOND: f32 = 30.0;

/// The direction toward a sun from its yaw and pitch (radians): z up, yaw
/// about z from +x. The pitch is held to the horizon and the zenith
/// (0 to pi/2): a sun below the horizon sits on it, so a pitch that crosses
/// 0 stops there rather than jumping to the far side of the sky.
pub fn sun_direction(yaw: f32, pitch: f32) -> [f32; 3] {
    let pitch = pitch.clamp(0.0, std::f32::consts::FRAC_PI_2);
    let d = [
        pitch.cos() * yaw.cos(),
        pitch.cos() * yaw.sin(),
        pitch.sin(),
    ];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if len > 1e-6 {
        d.map(|c| c / len)
    } else {
        [0.0, 0.0, 1.0]
    }
}

/// The yaw and pitch (radians) of a direction toward the sun: the inverse
/// of [`sun_direction`] for a direction above the horizon; a direction below
/// it reads as pitch 0, the nearest sun [`sun_direction`] makes.
pub fn yaw_pitch(to_sun: [f32; 3]) -> (f32, f32) {
    let len = (to_sun[0] * to_sun[0] + to_sun[1] * to_sun[1] + to_sun[2] * to_sun[2]).sqrt();
    if len < 1e-6 {
        return (0.0, std::f32::consts::FRAC_PI_2);
    }
    (
        to_sun[1].atan2(to_sun[0]),
        (to_sun[2] / len).clamp(0.0, 1.0).asin(),
    )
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

/// What the API shows: the tag's sun, the sun drawn, the scale and whether
/// a sweep runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snapshot {
    /// The tag's sun (radians), once a frame has noted it.
    pub tag: Option<(f32, f32)>,
    /// The sun drawn now (radians): `None` with no tag and no override.
    pub live: Option<(f32, f32)>,
    pub scale: f32,
    pub sweeping: bool,
}

/// The live sun's state; the process has one ([`set`], [`direction`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Live {
    yaw: Option<f32>,
    pitch: Option<f32>,
    scale: f32,
    sweep: Option<Sweep>,
    tag: Option<[f32; 3]>,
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
        }
    }

    /// Sets the yaw override (`None` or not finite: the tag's); stops a sweep.
    pub fn set_yaw(&mut self, yaw: Option<f32>) {
        self.yaw = yaw.filter(|v| v.is_finite());
        self.sweep = None;
    }

    /// Sets the pitch override (`None` or not finite: the tag's).
    pub fn set_pitch(&mut self, pitch: Option<f32>) {
        self.pitch = pitch.filter(|v| v.is_finite());
    }

    /// Sets the strength multiplier; not finite or negative: 1.
    pub fn set_scale(&mut self, scale: f32) {
        self.scale = if scale.is_finite() && scale >= 0.0 {
            scale
        } else {
            1.0
        };
    }

    /// Starts a yaw sweep of `seconds` of game time at tick `now`.
    pub fn sweep_at(&mut self, from: f32, to: f32, seconds: f32, now: u32) {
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

    /// The direction toward the sun at game tick `now` for the tag's `tag_to_sun`: the
    /// tag's own unless the yaw or pitch is overridden or a sweep runs.
    pub fn direction_at(&self, tag_to_sun: [f32; 3], now: u32) -> [f32; 3] {
        let yaw = self.yaw_now(now);
        if yaw.is_none() && self.pitch.is_none() {
            return tag_to_sun;
        }
        let (tag_yaw, tag_pitch) = yaw_pitch(tag_to_sun);
        sun_direction(yaw.unwrap_or(tag_yaw), self.pitch.unwrap_or(tag_pitch))
    }

    pub fn snapshot_at(&self, now: u32) -> Snapshot {
        let live = match self.tag {
            Some(tag) => Some(yaw_pitch(self.direction_at(tag, now))),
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
                    _ => Err(format!("{name} is a number of degrees or null")),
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
        Ok(answer(&self.snapshot_at(now)))
    }
}

fn degrees(angles: Option<(f32, f32)>) -> Value {
    match angles {
        Some((yaw, pitch)) => json!({"yaw": yaw.to_degrees(), "pitch": pitch.to_degrees()}),
        None => Value::Null,
    }
}

/// `render.sun`'s answer: `{tag: {yaw, pitch} | null, live: {yaw, pitch,
/// scale, sweeping}}`, angles in degrees (`live.yaw` and `pitch` are null
/// until a frame has noted the tag's sun or an angle is set).
pub fn answer(s: &Snapshot) -> Value {
    let (yaw, pitch) = match s.live {
        Some((y, p)) => (json!(y.to_degrees()), json!(p.to_degrees())),
        None => (Value::Null, Value::Null),
    };
    json!({
        "tag": degrees(s.tag),
        "live": {"yaw": yaw, "pitch": pitch, "scale": s.scale, "sweeping": s.sweeping},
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

/// The last game tick a frame noted (the sweeps' and the day/night
/// cycle's clock, `sun_cycle`).
pub fn tick() -> u32 {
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

/// The direction toward the sun to draw for the tag's `tag_to_sun`: the
/// day/night cycle's while one runs (`sun_cycle`), else the override's.
pub fn direction(tag_to_sun: [f32; 3]) -> [f32; 3] {
    if let Some(p) = crate::sun_cycle::pose_now() {
        return sun_direction(p.yaw.to_radians(), p.pitch.to_radians());
    }
    live().direction_at(tag_to_sun, tick())
}

/// The strength multiplier (1: the tag's), times the cycle's daylight while
/// one runs (0 at night).
pub fn scale() -> f32 {
    let light = crate::sun_cycle::pose_now().map_or(1.0, |p| p.light);
    live().scale * light
}

/// The state now, for the API.
pub fn snapshot() -> Snapshot {
    live().snapshot_at(tick())
}

/// `render.sun`: optional `{yaw, pitch}` (degrees; null: the tag's),
/// `scale`, `sweep: {from, to, seconds}` (degrees) and `reset`; answers
/// [`answer`], with the day/night cycle as `cycle` (`sun_cycle::Cycle::json`).
pub fn call(params: &Value) -> Result<Value, String> {
    let mut v = live().apply(params, tick())?;
    v["cycle"] = crate::sun_cycle::json_now();
    Ok(v)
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
        assert!(
            near(sun_direction(0.0, -0.5), [1.0, 0.0, 0.0]),
            "a sun below the horizon sits on it"
        );
        assert!(near(sun_direction(0.0, 3.0), [0.0, 0.0, 1.0]), "past the zenith holds there");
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
            assert!(d[2] >= 0.0);
            last = d;
        }
        let (y, pitch) = yaw_pitch(sun_direction(0.4, -0.2));
        assert!((y - 0.4).abs() < 1e-4 && pitch.abs() < 1e-4, "{y} {pitch}");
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
        let a = l.apply(&json!({"reset": true}), t0).unwrap();
        assert_eq!(
            (a["live"]["scale"].as_f64(), a["live"]["sweeping"].as_bool()),
            (Some(1.0), Some(false))
        );
        assert!((a["live"]["yaw"].as_f64().unwrap() - 28.6479).abs() < 1e-2);
    }
}
