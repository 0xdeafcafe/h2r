//! The page's `AudioContext`, as what [`super::Output`] plays into.

use std::collections::VecDeque;

use audio::sink::{AudioSink, SinkStats};
use wasm_bindgen::JsValue;
use web_sys::{AudioBufferSourceNode, AudioContext, AudioScheduledSourceNode};

use super::SoundError;

/// How far ahead the first block is put, seconds: a time that has passed is
/// not played.
const LEAD: f64 = 0.02;
/// The most the context holds at once, seconds.
const HELD: f64 = 1.0;

/// The context, and the blocks it has yet to play.
pub(super) struct Sink {
    context: AudioContext,
    pub(super) rate: u32,
    /// When the blocks that follow each other began, on the context's clock,
    /// and the frames of them. Counted from there, so no gap opens between
    /// two of them.
    began: f64,
    frames: u64,
    /// Each block and when it ends, the first one first.
    blocks: VecDeque<(f64, AudioBufferSourceNode)>,
    /// Why the last block was not taken.
    pub(super) wrong: Option<String>,
}

impl Sink {
    pub(super) fn open() -> Result<Self, SoundError> {
        let context = AudioContext::new().map_err(|e| SoundError::Failed(format!("no audio output: {}", words(&e))))?;
        let rate = (context.sample_rate() as u32).max(1);
        Ok(Sink { context, rate, began: 0.0, frames: 0, blocks: VecDeque::new(), wrong: None })
    }

    /// It is held until the person has pressed something. Refused, it stays
    /// silent, and the place heard stays where it is.
    pub(super) fn resume(&self) {
        let _ = self.context.resume();
    }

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
    pub(super) fn clear(&mut self) {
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
