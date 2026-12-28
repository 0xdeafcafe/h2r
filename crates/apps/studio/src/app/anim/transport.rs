//! A clip's timeline: where its head is and how it plays, one type for the
//! windows that have one and their tests.

/// The animation's rate: the graph's own 30 Hz.
pub const HZ: f32 = 30.0;

/// The timeline's scrub head and play state (docs/apps/studio/studio-redesign.md,
/// "The animation editor", **Timeline**): a frame position over a clip's
/// frames at [`HZ`], times a speed, optionally looping.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transport {
    /// Where the head is, in frames (fractional while playing).
    pub frame: f32,
    pub playing: bool,
    pub looping: bool,
    /// Playback speed, a multiple of real time ([`Self::SPEEDS`]).
    pub speed: f32,
}

impl Default for Transport {
    fn default() -> Self {
        Self {
            frame: 0.0,
            playing: false,
            looping: false,
            speed: 1.0,
        }
    }
}

impl Transport {
    /// The speeds the timeline offers.
    pub const SPEEDS: [f32; 5] = [0.25, 0.5, 1.0, 2.0, 4.0];

    /// Puts the head on `frame` (held inside the clip) and stops play.
    pub fn scrub(&mut self, frame: f32, frames: usize) {
        let last = frames.saturating_sub(1) as f32;
        self.frame = if frame.is_nan() {
            0.0
        } else {
            frame.clamp(0.0, last)
        };
        self.playing = false;
    }

    /// Plays, or pauses; playing from the end starts again at frame 0.
    pub fn toggle(&mut self, frames: usize) {
        let last = frames.saturating_sub(1) as f32;
        if !self.playing && self.frame >= last {
            self.frame = 0.0;
        }
        self.playing = !self.playing;
    }

    /// One step of the loop (or the stop) of play, one frame at a time.
    pub fn step(&mut self, by: i32, frames: usize) {
        let to = (self.frame.round() + by as f32).clamp(0.0, frames.saturating_sub(1) as f32);
        self.scrub(to, frames);
    }

    /// Moves the head on by `dt` seconds of play. Looping wraps past the
    /// last frame to the start (the last frame is the first again, so the
    /// loop is `frames - 1` long); otherwise play stops on the last.
    pub fn advance(&mut self, dt: f32, frames: usize) {
        if !self.playing {
            return;
        }
        // The head moves with no input: the window keeps drawing.
        crate::perf::keep_animating("animation");
        let last = frames.saturating_sub(1) as f32;
        self.frame += dt * HZ * self.speed;
        if self.frame > last {
            if self.looping && last > 0.0 {
                self.frame %= last;
            } else {
                self.frame = last;
                self.playing = false;
            }
        }
    }
}

#[cfg(test)]
mod transport_tests {
    use super::{HZ, Transport};

    #[test]
    fn scrub_holds_the_head_inside_the_clip_and_stops_play() {
        let mut t = Transport {
            playing: true,
            ..Transport::default()
        };
        t.scrub(3.0, 10);
        assert_eq!((t.frame, t.playing), (3.0, false));
        t.scrub(99.0, 10);
        assert_eq!(t.frame, 9.0);
        t.scrub(-4.0, 10);
        assert_eq!(t.frame, 0.0);
        t.scrub(f32::NAN, 10);
        assert_eq!(t.frame, 0.0);
        t.scrub(5.0, 0);
        assert_eq!(t.frame, 0.0);
    }

    #[test]
    fn play_runs_at_thirty_hertz_times_the_speed_and_stops_on_the_last_frame() {
        let mut t = Transport::default();
        t.advance(1.0, 100);
        assert_eq!(t.frame, 0.0, "a paused head does not move");
        t.toggle(100);
        assert!(t.playing);
        t.advance(0.5, 100);
        assert!((t.frame - 0.5 * HZ).abs() < 1e-4);
        t.speed = 2.0;
        t.advance(0.25, 100);
        assert!((t.frame - (0.5 * HZ + 0.25 * HZ * 2.0)).abs() < 1e-4);
        t.advance(10.0, 100);
        assert_eq!((t.frame, t.playing), (99.0, false));
        // Playing from the end starts again.
        t.toggle(100);
        assert_eq!((t.frame, t.playing), (0.0, true));
    }

    #[test]
    fn loop_wraps_past_the_last_frame_and_keeps_playing() {
        let mut t = Transport {
            looping: true,
            ..Transport::default()
        };
        t.toggle(31);
        // 31 frames: the loop is 30 long. 1.1 s is 33 frames: 3 past.
        t.advance(1.1, 31);
        assert!(t.playing);
        assert!((t.frame - 3.0).abs() < 1e-3, "{}", t.frame);
        // A one-frame clip has no loop to run: it stops.
        let mut one = Transport {
            looping: true,
            ..Transport::default()
        };
        one.toggle(1);
        one.advance(1.0, 1);
        assert_eq!((one.frame, one.playing), (0.0, false));
    }

    #[test]
    fn step_moves_one_frame_and_pauses() {
        let mut t = Transport::default();
        t.toggle(5);
        t.step(1, 5);
        assert_eq!((t.frame, t.playing), (1.0, false));
        t.step(-9, 5);
        assert_eq!(t.frame, 0.0);
        t.step(9, 5);
        assert_eq!(t.frame, 4.0);
    }
}
