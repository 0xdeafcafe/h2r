//! A sound made as it plays: the sound editor's mixer behind the audition's
//! output (`app::mixes`). A clip that is whole already plays as a
//! [`Playback`](super::Playback).
use std::collections::VecDeque;
use std::f64::consts::PI;

use audio::sink::AudioSink;

use super::Playback;

/// What is played: frames of left and right, asked for a block at a time on
/// the audio thread.
pub trait Source: Send {
    /// Frames a second.
    fn rate(&self) -> u32;

    /// The next frames, interleaved, into `out`. How many; none at its end.
    /// It never gives frames from both sides of a jump at once.
    fn pull(&mut self, out: &mut [f32]) -> usize;

    /// The place of the next frame it gives.
    fn at(&self) -> u64;
}

/// Source frames asked for at once.
const BLOCK: usize = 256;
/// Source frames on each side of a place that make the sound there.
const REACH: usize = 12;

/// One source frame and its place.
#[derive(Clone, Copy, Default)]
struct Frame {
    sides: [f32; 2],
    place: u64,
}

/// Feeds a [`Source`] to a sink at the sink's rate and keeps
/// [`Playback::TARGET_MS`] of it queued.
pub struct Streaming {
    source: Box<dyn Source>,
    /// Source frames for one of the sink's.
    step: f64,
    /// What the filter reads: the frame at [`REACH`] is the one before
    /// `past`, how far on from it the next one out is.
    held: VecDeque<Frame>,
    past: f64,
    ended: bool,
    /// The places of the frames that are with the sink, the one being heard
    /// first.
    queued: VecDeque<u64>,
    /// The last place heard.
    last: u64,
    block: Vec<f32>,
}

impl Streaming {
    pub fn new(source: Box<dyn Source>, sink_rate: u32) -> Self {
        let place = source.at();
        Streaming {
            step: f64::from(source.rate().max(1)) / f64::from(sink_rate.max(1)),
            source,
            held: std::iter::repeat_n(Frame { place, ..Frame::default() }, REACH).collect(),
            past: 0.0,
            ended: false,
            queued: VecDeque::new(),
            last: place,
            block: Vec::new(),
        }
    }

    /// Has at least `want` source frames held, unless it has ended.
    fn fill(&mut self, want: usize) {
        while !self.ended && self.held.len() < want {
            let at = self.source.at();
            self.block.resize(BLOCK * 2, 0.0);
            let frames = self.source.pull(&mut self.block).min(BLOCK);
            let (block, _) = self.block.as_chunks::<2>();
            let made = block[..frames].iter().enumerate();
            self.held.extend(made.map(|(i, &sides)| Frame { sides, place: at + i as u64 }));
            if frames == 0 {
                self.ended = true;
                let place = self.held.back().map_or(at, |f| f.place);
                self.held.extend(std::iter::repeat_n(Frame { place, ..Frame::default() }, REACH));
            }
        }
    }

    /// The next frame at the sink's rate.
    fn next(&mut self) -> Option<Frame> {
        self.fill(2 * REACH + self.step.ceil() as usize + 1);
        if self.done() {
            return None;
        }
        let here = self.held[REACH];
        let frame = if self.step == 1.0 && self.past == 0.0 {
            here
        } else {
            Frame { sides: self.between(), ..here }
        };
        self.past += self.step;
        let gone = self.past.floor();
        self.past -= gone;
        self.held.drain(..(gone as usize).min(self.held.len()));
        Some(frame)
    }

    /// The sound `past` the frame at [`REACH`]: a Hann-windowed sinc, cut
    /// lower when the sink is the slower of the two.
    fn between(&self) -> [f32; 2] {
        let cut = (1.0 / self.step).min(1.0);
        let mut out = [0.0f64; 2];
        let mut whole = 0.0;
        for (i, frame) in self.held.iter().take(2 * REACH).enumerate() {
            let x = i as f64 - REACH as f64 - self.past;
            let sinc = if x.abs() < 1e-9 { cut } else { (PI * x * cut).sin() / (PI * x) };
            let window = (PI * x / (2.0 * REACH as f64)).cos().powi(2);
            let w = if x.abs() < REACH as f64 { sinc * window } else { 0.0 };
            whole += w;
            for (o, s) in out.iter_mut().zip(frame.sides) {
                *o += w * f64::from(s);
            }
        }
        out.map(|o| if whole == 0.0 { 0.0 } else { (o / whole) as f32 })
    }

    /// Every frame is with the sink: what is held is the silence after the
    /// last one.
    pub fn done(&self) -> bool {
        self.ended && self.held.len() <= 2 * REACH
    }

    /// Top the sink's queue up; the frames written.
    pub fn feed(&mut self, sink: &mut dyn AudioSink) -> usize {
        self.step = f64::from(self.source.rate().max(1)) / f64::from(sink.sample_rate().max(1));
        let target = (u64::from(sink.sample_rate()) * u64::from(Playback::TARGET_MS) / 1000) as usize;
        let want = target.saturating_sub(sink.queued_frames()).min(sink.free_frames());
        let mut out = Vec::with_capacity(want * 2);
        for _ in 0..want {
            let Some(frame) = self.next() else { break };
            out.extend(frame.sides);
            self.queued.push_back(frame.place);
        }
        let written = if out.is_empty() { 0 } else { sink.write(&out) };
        // A sink takes what it said it had room for; what it did not is lost.
        for _ in written..out.len() / 2 {
            self.queued.pop_back();
        }
        written
    }

    /// The place being heard.
    pub fn position(&mut self, sink: &dyn AudioSink) -> u64 {
        while self.queued.len() > sink.queued_frames() {
            self.last = self.queued.pop_front().unwrap_or(self.last);
        }
        self.queued.front().copied().unwrap_or(self.last)
    }
}

#[cfg(test)]
#[path = "audition_stream_tests.rs"]
mod tests;
