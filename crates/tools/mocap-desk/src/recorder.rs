//! A recording from the press that starts it to the frames it keeps.

/// How a recording runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rules {
    /// Seconds counted before the first frame is kept.
    pub count_in: f64,
    /// The longest take, in seconds. A video file has no limit.
    pub limit: Option<f64>,
    /// Out of sight this long ends the take. A video file goes on.
    pub gone: Option<f64>,
}

impl Rules {
    /// A person in front of a camera.
    pub const CAMERA: Self = Self { count_in: 5.0, limit: Some(30.0), gone: Some(1.0) };
    /// A video: all of it, at once.
    pub const FILE: Self = Self { count_in: 0.0, limit: None, gone: None };
}

/// Why a take ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    Stopped,
    WalkedOut,
    LongEnough,
    /// The video is over, or the camera went away.
    Source,
}

/// What came of a call.
#[derive(Clone, Debug, PartialEq)]
pub enum Did<T> {
    Nothing,
    /// The count is over: frames are kept from here on.
    Started,
    Kept { frames: Vec<T>, why: Ended },
    /// It ended before anybody was seen.
    Empty(Ended),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Idle,
    /// Since when, in seconds.
    Counting(f64),
    Recording(f64),
}

/// One recording at a time. Every time is in seconds on one clock.
#[derive(Clone, Debug)]
pub struct Recorder<T> {
    rules: Rules,
    state: State,
    frames: Vec<T>,
    /// When the person was last seen while it records.
    seen: Option<f64>,
}

impl<T> Default for Recorder<T> {
    fn default() -> Self {
        Self { rules: Rules::CAMERA, state: State::Idle, frames: Vec::new(), seen: None }
    }
}

impl<T> Recorder<T> {
    pub fn state(&self) -> State {
        self.state
    }

    pub fn busy(&self) -> bool {
        self.state != State::Idle
    }

    pub fn recording(&self) -> bool {
        matches!(self.state, State::Recording(_))
    }

    pub fn frames(&self) -> &[T] {
        &self.frames
    }

    pub fn rules(&self) -> Rules {
        self.rules
    }

    /// Start to count, or to record when there is nothing to count. A
    /// recording that runs goes on.
    pub fn begin(&mut self, rules: Rules, now: f64) -> bool {
        if self.busy() {
            return false;
        }
        self.rules = rules;
        self.frames.clear();
        self.seen = None;
        self.state = if rules.count_in > 0.0 { State::Counting(now) } else { State::Recording(now) };
        true
    }

    /// The number on the screen: 5, 4, 3, 2, 1.
    pub fn count(&self, now: f64) -> Option<u32> {
        let State::Counting(since) = self.state else { return None };
        let left = self.rules.count_in - (now - since);
        Some(left.ceil().max(1.0) as u32)
    }

    /// Seconds recorded so far.
    pub fn long(&self, now: f64) -> f64 {
        match self.state {
            State::Recording(since) => (now - since).max(0.0),
            _ => 0.0,
        }
    }

    /// Time went by. Once a frame of the page.
    pub fn tick(&mut self, now: f64) -> Did<T> {
        match self.state {
            State::Counting(since) if now - since >= self.rules.count_in => {
                self.state = State::Recording(now);
                Did::Started
            }
            State::Recording(since) => {
                if self.rules.limit.is_some_and(|limit| now - since >= limit) {
                    return self.end(Ended::LongEnough);
                }
                // Nobody seen yet counts from the start.
                let gone = now - self.seen.unwrap_or(since);
                if self.rules.gone.is_some_and(|most| gone >= most) {
                    return self.end(Ended::WalkedOut);
                }
                Did::Nothing
            }
            _ => Did::Nothing,
        }
    }

    /// The person was seen at `now`. The frame is kept while it records.
    pub fn frame(&mut self, now: f64, frame: T) {
        if self.recording() {
            self.seen = Some(now);
            self.frames.push(frame);
        }
    }

    /// Stop, and keep what there is. A count that is stopped keeps nothing.
    pub fn stop(&mut self) -> Did<T> {
        self.finish(Ended::Stopped)
    }

    /// The video is over, or the camera went away.
    pub fn source_ended(&mut self) -> Did<T> {
        self.finish(Ended::Source)
    }

    fn finish(&mut self, why: Ended) -> Did<T> {
        match self.state {
            State::Idle => Did::Nothing,
            State::Counting(_) => {
                self.throw_away();
                Did::Nothing
            }
            State::Recording(_) => self.end(why),
        }
    }

    fn end(&mut self, why: Ended) -> Did<T> {
        self.state = State::Idle;
        let frames = std::mem::take(&mut self.frames);
        if frames.is_empty() { Did::Empty(why) } else { Did::Kept { frames, why } }
    }

    /// Stop and keep nothing. Whether there was anything to stop.
    pub fn throw_away(&mut self) -> bool {
        self.frames.clear();
        self.seen = None;
        std::mem::take(&mut self.state) != State::Idle
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counted() -> Recorder<u32> {
        let mut r = Recorder::default();
        assert!(r.begin(Rules::CAMERA, 10.0));
        r
    }

    #[test]
    fn it_counts_five_to_one_and_then_records() {
        let mut r = counted();
        assert_eq!([10.0, 10.9, 11.0, 14.5, 14.99].map(|now| r.count(now)), [Some(5), Some(5), Some(4), Some(1), Some(1)]);
        r.frame(12.0, 1);
        assert_eq!(r.frames(), [] as [u32; 0], "nothing is kept while it counts");
        assert_eq!(r.tick(14.9), Did::Nothing);
        assert_eq!(r.tick(15.0), Did::Started);
        assert_eq!(r.count(15.0), None);
        r.frame(15.1, 2);
        assert_eq!(r.frames(), [2]);
        assert!(!r.begin(Rules::CAMERA, 15.2), "a recording that runs goes on");
    }

    #[test]
    fn stop_keeps_it_and_escape_does_not() {
        let mut r = counted();
        r.tick(15.0);
        r.frame(15.1, 7);
        assert_eq!(r.stop(), Did::Kept { frames: vec![7], why: Ended::Stopped });
        assert!(!r.busy());
        r.begin(Rules::CAMERA, 20.0);
        r.tick(25.0);
        r.frame(25.1, 8);
        assert!(r.throw_away());
        assert!(r.frames().is_empty() && !r.busy());
        assert_eq!(r.stop(), Did::Nothing);
    }

    #[test]
    fn a_count_that_is_stopped_makes_no_take() {
        let mut r = counted();
        assert_eq!(r.stop(), Did::Nothing);
        assert!(!r.busy());
    }

    #[test]
    fn walking_out_ends_it_and_a_blink_does_not() {
        let mut r = counted();
        r.tick(15.0);
        r.frame(15.1, 1);
        assert_eq!(r.tick(15.9), Did::Nothing);
        r.frame(16.0, 2);
        assert_eq!(r.tick(16.9), Did::Nothing);
        assert_eq!(r.tick(17.0), Did::Kept { frames: vec![1, 2], why: Ended::WalkedOut });
    }

    #[test]
    fn nobody_at_all_leaves_no_take() {
        let mut r = counted();
        r.tick(15.0);
        assert_eq!(r.tick(16.0), Did::Empty(Ended::WalkedOut));
    }

    #[test]
    fn a_long_take_ends_by_itself() {
        let mut r = counted();
        r.tick(15.0);
        for n in 0..60 {
            r.frame(15.0 + f64::from(n) * 0.5, n);
        }
        assert!(matches!(r.tick(45.0), Did::Kept { why: Ended::LongEnough, frames } if frames.len() == 60));
    }

    #[test]
    fn a_video_starts_at_once_and_runs_to_its_end() {
        let mut r = Recorder::default();
        r.begin(Rules::FILE, 0.0);
        assert!(r.recording());
        r.frame(1.0, 1);
        assert_eq!(r.tick(500.0), Did::Nothing, "a gap and a long video are fine");
        assert_eq!(r.source_ended(), Did::Kept { frames: vec![1], why: Ended::Source });
    }
}
