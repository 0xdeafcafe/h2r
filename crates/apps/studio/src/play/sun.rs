//! The Sun strip's session (docs/apps/studio/game-view.md, "Sun"): the live
//! sun the World's Lighting menu offers under Dynamic, held on the
//! [`Engine`](super::engine::Engine) so the strip and `world.sun` read the
//! same state. It drives the game's `render.sun` (a private render
//! override, docs/extensions/agent/agent-api-render-passes.md, "The live
//! sun"); nothing here is a tag, scene or sim edit.
//!
//! The time of day is Studio's: one slider maps to a yaw along a fixed arc
//! and a pitch that rises over the day, and a sweep advances it each frame.
//! The game sees only `yaw`, `pitch` and `scale`.
use std::time::Instant;

use serde_json::{Value, json};

/// The sun's lowest pitch, at dawn and dusk (degrees).
pub const PITCH_MIN: f32 = -10.0;
/// The sun's highest pitch, at noon (degrees).
pub const PITCH_MAX: f32 = 90.0;
/// The yaw at dawn (degrees, about z from +x).
pub const YAW_RISE: f32 = 0.0;
/// The yaw at dusk (degrees).
pub const YAW_SET: f32 = 180.0;
/// The strength slider's top.
pub const SCALE_MAX: f32 = 2.0;

/// The sweep's speeds: the menu's label and the seconds one day takes.
pub const DAYS: [(&str, f32); 3] = [("30 s", 30.0), ("2 min", 120.0), ("10 min", 600.0)];

/// The (yaw, pitch) in degrees of `time`, a fraction of the day from 0
/// (dawn) through 0.5 (noon) to 1 (dusk). The yaw runs linearly from
/// [`YAW_RISE`] to [`YAW_SET`]; the pitch is a half sine from [`PITCH_MIN`]
/// up to [`PITCH_MAX`] and back.
pub fn time_to_sun(time: f32) -> (f32, f32) {
    let t = time.clamp(0.0, 1.0);
    let yaw = YAW_RISE + (YAW_SET - YAW_RISE) * t;
    let pitch = PITCH_MIN + (PITCH_MAX - PITCH_MIN) * (std::f32::consts::PI * t).sin();
    (yaw, pitch)
}

/// The sun as the strip holds it.
#[derive(Debug)]
pub struct Sun {
    /// The sky's own sun (yaw, pitch in degrees) as the game last said it.
    pub tag: Option<[f32; 2]>,
    /// The time slider, a fraction of the day.
    pub time: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub scale: f32,
    /// Whether the time advances each frame.
    pub sweeping: bool,
    /// The index in [`DAYS`] of the sweep's speed.
    pub day: usize,
    /// Whether a value was set here, which a game start sends again.
    pub touched: bool,
    /// The launch the game was last asked `render.sun` for.
    pub read_for: Option<u32>,
    /// A day's length set through `world.sun` that no menu choice names.
    custom_day: Option<f32>,
    pending: Option<Value>,
    last_tick: Option<Instant>,
}

impl Default for Sun {
    fn default() -> Self {
        let (yaw, pitch) = time_to_sun(0.5);
        Self {
            tag: None,
            time: 0.5,
            yaw,
            pitch,
            scale: 1.0,
            sweeping: false,
            day: 1,
            touched: false,
            read_for: None,
            custom_day: None,
            pending: None,
            last_tick: None,
        }
    }
}

impl Sun {
    /// The seconds one day takes at the chosen speed.
    pub fn day_seconds(&self) -> f32 {
        if let Some(s) = self.custom_day {
            return s;
        }
        DAYS[self.day.min(DAYS.len() - 1)].1
    }

    /// A day of `seconds`, a length no menu choice names, until a menu
    /// choice ([`Sun::choose_day`]) replaces it.
    pub fn day_override(&mut self, seconds: f32) {
        self.custom_day = Some(seconds);
    }

    /// The sweep menu's choice: the index in [`DAYS`].
    pub fn choose_day(&mut self, day: usize) {
        self.day = day.min(DAYS.len() - 1);
        self.custom_day = None;
    }

    /// Leave `params` for the next send; a frame's changes are one call.
    fn queue(&mut self, params: Value) {
        let Value::Object(new) = params else { return };
        if new.contains_key("reset") {
            self.pending = Some(Value::Object(new));
            return;
        }
        match &mut self.pending {
            Some(Value::Object(old)) => old.extend(new),
            _ => self.pending = Some(Value::Object(new)),
        }
    }

    /// What goes to the game this frame, if anything changed.
    pub fn take(&mut self) -> Option<Value> {
        self.pending.take()
    }

    /// Drop what waits (no game to send it to).
    pub fn discard(&mut self) {
        self.pending = None;
        self.last_tick = None;
    }

    fn aim(&mut self) {
        self.touched = true;
        self.queue(super::engine::sun_params(Some(self.yaw), Some(self.pitch), None, false));
    }

    /// The time slider: yaw and pitch follow the arc.
    pub fn set_time(&mut self, time: f32) {
        self.time = time.clamp(0.0, 1.0);
        (self.yaw, self.pitch) = time_to_sun(self.time);
        self.aim();
    }

    /// The yaw slider (stops a sweep, as the game's own yaw does).
    pub fn set_yaw(&mut self, yaw: f32) {
        self.sweeping = false;
        self.yaw = yaw;
        self.touched = true;
        self.queue(super::engine::sun_params(Some(yaw), None, None, false));
    }

    pub fn set_pitch(&mut self, pitch: f32) {
        self.sweeping = false;
        self.pitch = pitch.clamp(PITCH_MIN, PITCH_MAX);
        self.touched = true;
        self.queue(super::engine::sun_params(None, Some(self.pitch), None, false));
    }

    pub fn set_scale(&mut self, scale: f32) {
        self.scale = scale.clamp(0.0, SCALE_MAX);
        self.touched = true;
        self.queue(super::engine::sun_params(None, None, Some(self.scale), false));
    }

    /// Start or stop the sweep; a start keeps the time it is at.
    pub fn set_sweeping(&mut self, on: bool) {
        self.sweeping = on;
        self.last_tick = None;
        if on {
            self.touched = true;
        }
    }

    /// The tag's sun back, at strength 1.
    pub fn reset(&mut self) {
        self.touched = false;
        self.sweeping = false;
        self.scale = 1.0;
        self.time = 0.5;
        if let Some([yaw, pitch]) = self.tag {
            (self.yaw, self.pitch) = (yaw, pitch);
        }
        self.queue(super::engine::sun_params(None, None, None, true));
    }

    /// Once a frame: a sweep moves the time on by the frame's share of a day.
    pub fn advance(&mut self, now: Instant) {
        if !self.sweeping {
            self.last_tick = None;
            return;
        }
        let dt = self.last_tick.map_or(0.0, |t| now.duration_since(t).as_secs_f32());
        self.last_tick = Some(now);
        let t = self.time + dt / self.day_seconds();
        self.set_time(if t >= 1.0 { t.fract() } else { t });
    }

    /// A new game takes what was set here once.
    pub fn resend(&mut self) {
        if self.touched {
            self.queue(super::engine::sun_params(Some(self.yaw), Some(self.pitch), Some(self.scale), false));
        }
    }

    /// The game's `render.sun` answer: the tag's sun fills the sliders until
    /// one is set here.
    pub fn answered(&mut self, answer: &Value) {
        let tag = &answer["tag"];
        let (Some(yaw), Some(pitch)) = (tag["yaw"].as_f64(), tag["pitch"].as_f64()) else {
            return;
        };
        self.tag = Some([yaw as f32, pitch as f32]);
        if !self.touched {
            (self.yaw, self.pitch) = (yaw as f32, pitch as f32);
        }
    }

    /// The state as `world.sun` answers it.
    pub fn json(&self) -> Value {
        json!({
            "tag": self.tag.map(|[yaw, pitch]| json!({"yaw": yaw, "pitch": pitch})),
            "time": self.time,
            "yaw": self.yaw,
            "pitch": self.pitch,
            "scale": self.scale,
            "sweeping": self.sweeping,
            "seconds": self.day_seconds(),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn the_day_runs_dawn_noon_dusk_along_the_arc() {
        let (y, p) = time_to_sun(0.0);
        assert_eq!((y, p), (YAW_RISE, PITCH_MIN));
        let (y, p) = time_to_sun(0.5);
        assert_eq!(y, 90.0);
        assert!((p - PITCH_MAX).abs() < 1e-4, "{p}");
        let (y, p) = time_to_sun(1.0);
        assert_eq!(y, YAW_SET);
        assert!((p - PITCH_MIN).abs() < 1e-4, "{p}");
        // Out of range clamps; the pitch stays in -10..90 all day.
        assert_eq!(time_to_sun(-3.0), time_to_sun(0.0));
        for i in 0..=100 {
            let (_, p) = time_to_sun(i as f32 / 100.0);
            assert!((PITCH_MIN - 1e-4..=PITCH_MAX + 1e-4).contains(&p));
        }
    }

    #[test]
    fn a_frames_changes_are_one_call() {
        let mut s = Sun::default();
        s.set_time(0.25);
        s.set_scale(1.5);
        let call = s.take().unwrap();
        assert_eq!(call["scale"], 1.5);
        assert!(call["yaw"].is_number() && call["pitch"].is_number());
        assert!(s.take().is_none());
    }

    #[test]
    fn reset_replaces_what_waits_and_gives_the_tag_back() {
        let mut s = Sun::default();
        s.answered(&json!({"tag": {"yaw": 40.0, "pitch": 30.0}, "live": {}}));
        assert_eq!((s.yaw, s.pitch), (40.0, 30.0));
        s.set_time(0.1);
        s.reset();
        assert_eq!(s.take().unwrap(), json!({"reset": true}));
        assert_eq!((s.yaw, s.pitch, s.scale, s.touched), (40.0, 30.0, 1.0, false));
    }

    #[test]
    fn the_tag_fills_the_sliders_only_until_one_is_set() {
        let mut s = Sun::default();
        s.set_yaw(10.0);
        s.answered(&json!({"tag": {"yaw": 40.0, "pitch": 30.0}}));
        assert_eq!(s.yaw, 10.0);
        assert_eq!(s.tag, Some([40.0, 30.0]));
        s.answered(&json!({"tag": null}));
        assert_eq!(s.tag, Some([40.0, 30.0]));
    }

    #[test]
    fn a_sweep_advances_by_the_frames_share_of_a_day_and_wraps() {
        let mut s = Sun::default();
        s.choose_day(0); // 30 s
        s.set_time(0.9);
        s.take();
        s.set_sweeping(true);
        let t0 = Instant::now();
        s.advance(t0);
        s.advance(t0 + Duration::from_secs(6));
        assert!((s.time - 0.1).abs() < 1e-4, "{}", s.time);
        assert!(s.take().is_some());
        // Yaw or pitch set by hand stops it.
        s.set_pitch(20.0);
        assert!(!s.sweeping);
    }
}
