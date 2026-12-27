//! `vr.stream.measure`: the game's own stand-in for a headset, so the drawing,
//! the encoder and the pacing can be measured with none
//! (docs/extensions/game/vr-head-look.md, "Measuring without a headset").
//!
//! The stand-in sends head positions (or with `still` leaves them to a
//! recorded motion, `vr.replay`), takes the stream over the Mac's own
//! loopback and reports on each frame as a headset would. The game's and the
//! encoder's times are real. The link, the decoder and the panel are what the
//! caller says they are, so nothing they show is a measurement of a headset.
use serde::{Deserialize, Serialize};

/// What the stand-in pretends, and for how long.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VrStreamMeasureParams {
    /// How long, 1 to 120 seconds.
    pub seconds: f32,
    /// The panel's refresh, and the head positions a second.
    pub refresh_hz: f32,
    /// Every frame's time on the way, whatever its size.
    pub link_ms: f32,
    /// How fast the way carries bytes, Mbit/s; 0 for as fast as they come.
    pub link_mbps: f32,
    /// The decoder's time for a frame.
    pub decode_ms: f32,
    /// How far the head turns to each side, degrees, once every four
    /// seconds: a still picture is easier to encode than a moving one.
    pub turn_deg: f32,
    /// Something else moves the head, as `vr.replay` does: the stand-in
    /// sends no position of its own, and `turn_deg` is not read.
    pub still: bool,
    /// The pixels an eye of the headset asks for, before the stream's own
    /// sizes: a Quest 3's own unless given.
    pub eye: [u32; 2],
    /// End the one that runs.
    pub stop: bool,
}

impl Default for VrStreamMeasureParams {
    fn default() -> Self {
        Self { seconds: 10.0, refresh_hz: 72.0, link_ms: 0.0, link_mbps: 0.0, decode_ms: 0.0, turn_deg: 20.0, still: false, eye: [1680, 1760], stop: false }
    }
}

impl VrStreamMeasureParams {
    pub const SECONDS: [f32; 2] = [1.0, 120.0];
    pub const REFRESH: [f32; 2] = [30.0, 120.0];
    /// The most a frame is held on the way or in the decoder.
    pub const HELD_MS: f32 = 500.0;
    pub const TURN: f32 = 90.0;
    pub const EYE: [f32; 2] = [256.0, 4096.0];

    /// The reason a value cannot be run with.
    pub fn check(&self) -> Result<(), String> {
        let within = |name: &str, v: f32, [lo, hi]: [f32; 2]| {
            if v.is_finite() && (lo..=hi).contains(&v) { Ok(()) } else { Err(format!("`{name}` is {lo} to {hi}, not {v}")) }
        };
        within("seconds", self.seconds, Self::SECONDS)?;
        within("refresh_hz", self.refresh_hz, Self::REFRESH)?;
        within("link_ms", self.link_ms, [0.0, Self::HELD_MS])?;
        within("link_mbps", self.link_mbps, [0.0, 10_000.0])?;
        within("decode_ms", self.decode_ms, [0.0, Self::HELD_MS])?;
        within("turn_deg", self.turn_deg, [0.0, Self::TURN])?;
        self.eye.into_iter().try_for_each(|side| within("eye", side as f32, Self::EYE))
    }

    /// How long a frame of `bytes` is on the way.
    pub fn on_the_way_ms(&self, bytes: u64) -> f32 {
        let carried = if self.link_mbps > 0.0 { bytes as f32 * 8.0 / (self.link_mbps * 1000.0) } else { 0.0 };
        self.link_ms + carried
    }
}

/// `vr.stream.measure`'s reply. Read `vr.stream.frames` for the frames.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VrStreamMeasureReply {
    /// The stand-in runs.
    pub running: bool,
    /// What it was told, while it runs or once it has.
    pub of: Option<VrStreamMeasureParams>,
    /// The first row of `vr.stream.frames` that is its own.
    pub from: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_default_to_a_perfect_link_and_say_what_is_out_of_range() {
        let p: VrStreamMeasureParams = serde_json::from_value(serde_json::json!({"seconds": 5})).unwrap();
        assert_eq!(p, VrStreamMeasureParams { seconds: 5.0, ..Default::default() });
        assert!(p.check().is_ok());
        let bad = VrStreamMeasureParams { refresh_hz: 500.0, ..p };
        assert_eq!(bad.check().unwrap_err(), "`refresh_hz` is 30 to 120, not 500");
        assert!(VrStreamMeasureParams { link_ms: f32::NAN, ..p }.check().is_err());
        assert!(serde_json::from_value::<VrStreamMeasureParams>(serde_json::json!({"hz": 72})).is_err());
    }

    #[test]
    fn a_slow_link_holds_a_big_frame_longer() {
        let p = VrStreamMeasureParams { link_ms: 3.0, link_mbps: 100.0, ..Default::default() };
        assert_eq!(p.on_the_way_ms(0), 3.0);
        assert!((p.on_the_way_ms(125_000) - 13.0).abs() < 1e-4, "a megabit at 100 a second is 10 ms");
        assert_eq!(VrStreamMeasureParams::default().on_the_way_ms(1 << 20), 0.0);
    }
}
