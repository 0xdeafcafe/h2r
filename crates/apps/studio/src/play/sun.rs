//! The Sun strip's session (docs/apps/studio/game-view.md, "Sun"): the live
//! sun the World's Lighting menu offers under Dynamic, held on the
//! [`Engine`](super::engine::Engine) so the strip and `world.sun` read the
//! same state. It drives the game's `render.sun` (a private render
//! override, docs/extensions/agent/agent-api-render-passes.md, "The live
//! sun"); nothing here is a tag, scene or sim edit.
//!
//! The time of day is the game's (`render.sun`'s `time`, clock hours,
//! docs/engine/native-render/lighting/dynamic-live-gi.md, "Day and night"):
//! the slider is a whole day, midnight to midnight with noon in the middle,
//! and the game puts the sun (and past sunset the moon) where the map's
//! world has it at that hour. A sweep advances the slider each frame. The
//! yaw and pitch sliders set the angles by hand, which stops the time.
use std::time::Instant;

use serde_json::{Value, json};

/// The pitch slider's least (degrees): the nadir.
pub const PITCH_MIN: f32 = -90.0;
/// The pitch slider's most (degrees): the zenith.
pub const PITCH_MAX: f32 = 90.0;
/// The strength slider's top.
pub const SCALE_MAX: f32 = 2.0;
/// The slider at noon.
pub const NOON: f32 = 0.5;

/// The sweep's speeds: the menu's label and the seconds one day takes.
pub const DAYS: [(&str, f32); 3] = [("30 s", 30.0), ("2 min", 120.0), ("10 min", 600.0)];

/// The clock hour `render.sun` takes for `time`, a fraction of the day
/// (0 midnight, 0.5 noon, 1 midnight again).
pub fn time_to_hours(time: f32) -> f32 {
    time.clamp(0.0, 1.0) * 24.0
}

/// The sun as the strip holds it.
#[derive(Debug)]
pub struct Sun {
    /// The sky's own sun (yaw, pitch in degrees) as the game last said it.
    pub tag: Option<[f32; 2]>,
    /// The time slider, a fraction of the day (0.5 noon).
    pub time: f32,
    /// The time of day drives the sun (the yaw and pitch shown are the
    /// game's answer); off once an angle is set by hand.
    pub by_time: bool,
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
        Self {
            tag: None,
            time: NOON,
            by_time: false,
            yaw: 0.0,
            pitch: 45.0,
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
            Some(Value::Object(old)) => {
                // The later of a time and a hand-set angle wins: the game
                // turns the time off on a yaw or pitch, so one frame never
                // carries both.
                if new.contains_key("time") {
                    old.remove("yaw");
                    old.remove("pitch");
                } else if new.contains_key("yaw") || new.contains_key("pitch") {
                    old.remove("time");
                }
                old.extend(new);
            }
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

    /// The time slider: the game moves the sun to the hour on the map's
    /// world.
    pub fn set_time(&mut self, time: f32) {
        self.time = time.clamp(0.0, 1.0);
        self.by_time = true;
        self.touched = true;
        self.queue(json!({"time": time_to_hours(self.time)}));
    }

    /// The yaw slider (stops a sweep and the time of day, as the game's
    /// own yaw does).
    pub fn set_yaw(&mut self, yaw: f32) {
        self.sweeping = false;
        self.by_time = false;
        self.yaw = yaw;
        self.touched = true;
        self.queue(super::engine::sun_params(Some(yaw), None, None, false));
    }

    pub fn set_pitch(&mut self, pitch: f32) {
        self.sweeping = false;
        self.by_time = false;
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

    /// The tag's sun back, at strength 1; the game is told only when
    /// something was set here (it is at the tag's otherwise).
    pub fn reset(&mut self) {
        if self.touched || self.sweeping || self.by_time {
            self.reset_game();
            return;
        }
        self.scale = 1.0;
        self.time = NOON;
        if let Some([yaw, pitch]) = self.tag {
            (self.yaw, self.pitch) = (yaw, pitch);
        }
    }

    /// The tag's sun back, at strength 1, and the game told so (Reset to
    /// game: the game may hold a sun that was set outside Studio).
    pub fn reset_game(&mut self) {
        self.touched = false;
        self.sweeping = false;
        self.by_time = false;
        self.scale = 1.0;
        self.time = NOON;
        if let Some([yaw, pitch]) = self.tag {
            (self.yaw, self.pitch) = (yaw, pitch);
        }
        self.queue(super::engine::sun_params(None, None, None, true));
    }

    /// Once a frame: a sweep moves the time on by the frame's share of a
    /// day, from midnight round to midnight.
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
            if self.by_time {
                self.queue(json!({"time": time_to_hours(self.time), "scale": self.scale}));
            } else {
                self.queue(super::engine::sun_params(Some(self.yaw), Some(self.pitch), Some(self.scale), false));
            }
        }
    }

    /// The game's `render.sun` answer: the tag's sun fills the sliders until
    /// one is set here; while the time drives the sun, the angles it gives.
    pub fn answered(&mut self, answer: &Value) {
        if self.by_time
            && let (Some(yaw), Some(pitch)) = (answer["live"]["yaw"].as_f64(), answer["live"]["pitch"].as_f64())
        {
            (self.yaw, self.pitch) = (yaw as f32, pitch as f32);
        }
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
            "hours": time_to_hours(self.time),
            "by_time": self.by_time,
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
    fn a_frame_carries_the_later_of_a_time_and_an_angle() {
        let mut s = Sun::default();
        s.set_yaw(30.0);
        s.set_time(0.75);
        let v = s.take().unwrap();
        assert!(v.get("yaw").is_none() && v.get("time").is_some(), "{v}");
        s.set_time(0.25);
        s.set_pitch(10.0);
        let v = s.take().unwrap();
        assert!(v.get("time").is_none() && v.get("pitch").is_some(), "{v}");
    }

    #[test]
    fn the_slider_is_a_whole_day_in_clock_hours() {
        assert_eq!(time_to_hours(0.0), 0.0);
        assert_eq!(time_to_hours(NOON), 12.0);
        assert_eq!(time_to_hours(0.75), 18.0);
        assert_eq!(time_to_hours(-3.0), 0.0);
        assert_eq!(time_to_hours(3.0), 24.0);
    }

    #[test]
    fn a_frames_changes_are_one_call() {
        let mut s = Sun::default();
        s.set_time(0.25);
        s.set_scale(1.5);
        let call = s.take().unwrap();
        assert_eq!(call, json!({"time": 6.0, "scale": 1.5}));
        assert!(s.take().is_none());
    }

    #[test]
    fn the_time_shows_the_games_angles_until_an_angle_is_set() {
        let mut s = Sun::default();
        s.set_time(0.8);
        s.answered(&json!({"tag": {"yaw": 40.0, "pitch": 30.0}, "live": {"yaw": 200.0, "pitch": -12.0}}));
        assert_eq!((s.yaw, s.pitch), (200.0, -12.0));
        s.set_pitch(-30.0);
        assert!(!s.by_time);
        assert_eq!(s.pitch, -30.0, "below the horizon is allowed");
        s.answered(&json!({"tag": {"yaw": 40.0, "pitch": 30.0}, "live": {"yaw": 1.0, "pitch": 2.0}}));
        assert_eq!(s.pitch, -30.0);
    }

    #[test]
    fn reset_replaces_what_waits_and_gives_the_tag_back() {
        let mut s = Sun::default();
        s.answered(&json!({"tag": {"yaw": 40.0, "pitch": 30.0}, "live": {}}));
        assert_eq!((s.yaw, s.pitch), (40.0, 30.0));
        s.set_time(0.1);
        s.reset();
        assert!(!s.by_time);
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
