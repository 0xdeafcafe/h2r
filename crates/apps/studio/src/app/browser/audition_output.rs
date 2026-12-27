//! The audio output of the page, by the names of the native window's
//! (`app/audition/output.rs`). The page has one thread: what plays is handed
//! to an `AudioContext` a block at a time, topped up once a frame
//! ([`Output::pump`]), and the context plays the blocks end to end.

use std::cell::RefCell;
use std::sync::Arc;

use audio::sink::AudioSink;

use super::stream::{self, Streaming};
use super::{Now, Playback, SoundError};

#[cfg(target_arch = "wasm32")]
#[path = "audition_sink.rs"]
mod sink;
/// The same names where the page is checked on a computer of its own, with no
/// browser to play in.
#[cfg(not(target_arch = "wasm32"))]
mod sink {
    use audio::sink::{AudioSink, SinkStats};

    use super::SoundError;

    #[derive(Default)]
    pub(super) struct Sink {
        pub(super) rate: u32,
        pub(super) wrong: Option<String>,
    }

    impl Sink {
        pub(super) fn open() -> Result<Self, SoundError> {
            Err(SoundError::Failed("no audio output: there is no browser here".into()))
        }

        pub(super) fn resume(&self) {}

        pub(super) fn clear(&mut self) {}
    }

    impl AudioSink for Sink {
        fn sample_rate(&self) -> u32 {
            self.rate
        }

        fn queued_frames(&self) -> usize {
            0
        }

        fn free_frames(&self) -> usize {
            0
        }

        fn write(&mut self, _: &[f32]) -> usize {
            0
        }

        fn stats(&self) -> SinkStats {
            SinkStats::default()
        }
    }
}

use sink::Sink;

struct State {
    sink: Sink,
    now: Option<Now>,
    /// The place being heard ([`Output::position`]).
    position: u64,
    /// Counts what was asked to play, so who asked knows whether it is still
    /// theirs.
    turn: u64,
}

/// The page's audio.
pub struct Output(RefCell<State>);

impl Output {
    /// The browser's own output. It is opened by the first play, which a
    /// click or a key asks for: a browser starts none before one.
    pub fn device() -> Result<Self, SoundError> {
        let sink = Sink::open()?;
        Ok(Self(RefCell::new(State { sink, now: None, position: 0, turn: 0 })))
    }

    /// The context's rate, Hz.
    pub fn rate(&self) -> u32 {
        self.0.borrow().sink.rate
    }

    pub fn name(&self) -> &'static str {
        "browser"
    }

    /// Play `samples` (stereo at [`Self::rate`]) from frame `from`,
    /// replacing what plays.
    pub fn play(&self, samples: Arc<[f32]>, from: usize) {
        self.play_looped(samples, from, None);
    }

    /// [`Self::play`], repeating frames `region` until stopped.
    pub fn play_looped(&self, samples: Arc<[f32]>, from: usize, region: Option<(usize, usize)>) {
        self.begin(from as u64, |_| Now::Clip(Playback::looped(samples, from, region)));
    }

    /// Play what `source` makes, replacing what plays: its turn, for
    /// [`Self::heard`].
    pub fn stream(&self, source: Box<dyn stream::Source>) -> u64 {
        self.begin(source.at(), |rate| Now::Stream(Streaming::new(source, rate)))
    }

    fn begin(&self, from: u64, now: impl FnOnce(u32) -> Now) -> u64 {
        let state = &mut *self.0.borrow_mut();
        state.sink.clear();
        state.sink.resume();
        state.now = Some(now(state.sink.rate));
        state.position = from;
        state.turn += 1;
        state.turn
    }

    /// The place of the stream of `turn` being heard; `None` once it has
    /// ended, or something else plays.
    pub fn heard(&self, turn: u64) -> Option<u64> {
        let state = self.0.borrow();
        (state.now.is_some() && state.turn == turn).then_some(state.position)
    }

    pub fn stop(&self) {
        let state = &mut *self.0.borrow_mut();
        state.now = None;
        state.sink.clear();
    }

    pub fn playing(&self) -> bool {
        self.0.borrow().now.is_some()
    }

    /// The frame being heard, at [`Self::rate`].
    pub fn position(&self) -> u64 {
        self.0.borrow().position
    }

    /// Tops up what plays: once a frame. Why it stopped, if it could not go
    /// on.
    pub(super) fn pump(&self) -> Result<(), SoundError> {
        let State { sink, now, position, .. } = &mut *self.0.borrow_mut();
        sink.maintain();
        if let Some(playing) = now {
            let (at, ended) = playing.step(sink);
            *position = at;
            if ended {
                *now = None;
            }
        }
        match sink.wrong.take() {
            Some(why) => {
                *now = None;
                sink.clear();
                Err(SoundError::Failed(format!("the sound stopped: {why}")))
            }
            None => Ok(()),
        }
    }
}
