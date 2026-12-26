//! Echo and reverb. The reverb is the game mixer's own (`audio::reverb`), so
//! a room sounds here as one does in the game.
use audio::{I3dl2Listener, Reverb};

use super::run::Processor;

#[derive(Clone)]
pub(crate) struct Echo {
    line: Vec<[f32; 2]>,
    at: usize,
    feedback: f32,
    mix: f32,
}

impl Echo {
    pub fn new(delay_ms: f64, feedback: f64, mix: f64, rate: u32) -> Self {
        let frames = (delay_ms * f64::from(rate) / 1000.0).round() as usize;
        Echo {
            line: vec![[0.0; 2]; frames.max(1)],
            at: 0,
            feedback: feedback as f32,
            mix: mix as f32,
        }
    }
}

impl Processor for Echo {
    fn process(&mut self, buf: &mut [f32]) {
        for frame in buf.as_chunks_mut::<2>().0 {
            let line = &mut self.line[self.at];
            for (s, d) in frame.iter_mut().zip(line) {
                let (x, late) = (*s, *d);
                *s = x + self.mix * late;
                let back = x + self.feedback * late;
                *d = if back.abs() < 1e-20 { 0.0 } else { back };
            }
            self.at = (self.at + 1) % self.line.len();
        }
    }
}

#[derive(Clone)]
pub(crate) struct Room {
    reverb: Reverb,
    mix: f32,
    send: Vec<f32>,
    wet: Vec<f32>,
}

impl Room {
    pub fn new(decay_s: f64, pre_delay_ms: f64, damping: f64, mix: f64, rate: u32) -> Self {
        let room = I3dl2Listener {
            room: 0,
            room_hf: 0,
            room_rolloff: 0.0,
            decay_time: decay_s as f32,
            decay_hf_ratio: (1.0 - 0.9 * damping) as f32,
            reflections: -300,
            reflections_delay: (pre_delay_ms / 1000.0) as f32,
            reverb: 0,
            reverb_delay: 0.011,
            diffusion: 100.0,
            density: 100.0,
            hf_reference: 5000.0,
        };
        Room {
            reverb: Reverb::new(rate, room),
            mix: mix as f32,
            send: Vec::new(),
            wet: Vec::new(),
        }
    }
}

impl Processor for Room {
    fn process(&mut self, buf: &mut [f32]) {
        self.send.clear();
        self.send
            .extend(buf.as_chunks::<2>().0.iter().map(|[l, r]| 0.5 * (l + r)));
        self.wet.clear();
        self.wet.resize(buf.len(), 0.0);
        self.reverb.process(&self.send, &mut self.wet);
        for (s, w) in buf.iter_mut().zip(&self.wet) {
            *s += self.mix * w;
        }
    }
}
