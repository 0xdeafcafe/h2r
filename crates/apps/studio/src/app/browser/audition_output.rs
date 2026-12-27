//! The audio output of the page, by the names of the native window's
//! (`app/audition/output.rs`). The page has one thread: what plays is handed
//! to an `AudioContext` a block at a time, topped up once a frame
//! ([`Output::pump`]), and the context plays the blocks end to end.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::Arc;

use audio::sink::{AudioSink, SinkStats};
use wasm_bindgen::JsValue;
use web_sys::{AudioBufferSourceNode, AudioContext, AudioScheduledSourceNode};

use super::stream::{self, Streaming};
use super::{Now, Playback, SoundError};

/// How far ahead the first block is put, seconds: a time that has passed is
/// not played.
const LEAD: f64 = 0.02;
/// The most the context holds at once, seconds.
const HELD: f64 = 1.0;

/// The context, and the blocks it has yet to play.
struct Sink {
    context: AudioContext,
    rate: u32,
    /// When the blocks that follow each other began, on the context's clock,
    /// and the frames of them. Counted from there, so no gap opens between
    /// two of them.
    began: f64,
    frames: u64,
    /// Each block and when it ends, the first one first.
    blocks: VecDeque<(f64, AudioBufferSourceNode)>,
    /// Why the last block was not taken.
    wrong: Option<String>,
}

impl Sink {
    /// When the last block ends.
    fn end(&self) -> f64 {
        self.began + self.frames as f64 / f64::from(self.rate)
    }

    fn put(&mut self, samples: &[f32]) -> Result<usize, JsValue> {
        let (frames, _) = samples.as_chunks::<2>();
        if frames.is_empty() {
            return Ok(0);
        }
        let now = self.context.current_time();
        if self.end() < now {
            self.began = now + LEAD;
            self.frames = 0;
        }
        let buffer = self.context.create_buffer(2, frames.len() as u32, self.rate as f32)?;
        for side in 0..2 {
            let one: Vec<f32> = frames.iter().map(|f| f[side]).collect();
            buffer.copy_to_channel(&one, side as i32)?;
        }
        let block = self.context.create_buffer_source()?;
        block.set_buffer(Some(&buffer));
        block.connect_with_audio_node(&self.context.destination())?;
        block.start_with_when(self.end())?;
        self.frames += frames.len() as u64;
        self.blocks.push_back((self.end(), block));
        Ok(frames.len())
    }

    /// Stops the blocks that have yet to play.
    fn clear(&mut self) {
        for (_, block) in self.blocks.drain(..) {
            // One that has ended is stopped already.
            let _ = AudioScheduledSourceNode::stop(&block);
        }
        self.began = 0.0;
        self.frames = 0;
    }
}

impl AudioSink for Sink {
    fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn queued_frames(&self) -> usize {
        let left = (self.end() - self.context.current_time()).max(0.0) * f64::from(self.rate);
        // The time put before the first block is not sound.
        (left.round() as u64).min(self.frames) as usize
    }

    fn free_frames(&self) -> usize {
        ((HELD * f64::from(self.rate)) as usize).saturating_sub(self.queued_frames())
    }

    fn write(&mut self, samples: &[f32]) -> usize {
        self.put(samples).unwrap_or_else(|e| {
            self.wrong = Some(words(&e));
            0
        })
    }

    fn stats(&self) -> SinkStats {
        SinkStats::default()
    }

    fn maintain(&mut self) {
        let now = self.context.current_time();
        while self.blocks.front().is_some_and(|(end, _)| *end < now) {
            self.blocks.pop_front();
        }
    }
}

fn words(e: &JsValue) -> String {
    e.as_string().unwrap_or_else(|| format!("{e:?}"))
}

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
        let context = AudioContext::new().map_err(|e| SoundError::Failed(format!("no audio output: {}", words(&e))))?;
        let rate = (context.sample_rate() as u32).max(1);
        let sink = Sink { context, rate, began: 0.0, frames: 0, blocks: VecDeque::new(), wrong: None };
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
        // It is held until the person has pressed something. Refused, it
        // stays silent, and the place heard stays where it is.
        let _ = state.sink.context.resume();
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
