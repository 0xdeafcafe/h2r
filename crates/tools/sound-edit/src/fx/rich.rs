//! Adapts the workbench DSP to the mixer's interleaved stereo stream.
use sound_dsp::{
    DcRemoval, Declick, Deesser, Delay, Gate, HumRemoval, Sweep, SweepKind, Tremolo, Vocoder,
};

use super::Effect;
use super::run::Processor;

#[derive(Clone)]
enum Stage {
    Declick(Declick),
    Hum(HumRemoval),
    Deesser(Deesser),
    Gate(Gate),
    Delay(Delay),
    Sweep(Sweep),
    Tremolo(Tremolo),
    Width(f64),
    Dc(DcRemoval),
    Invert,
    Vocoder(Vocoder),
}

impl Stage {
    fn tick(&mut self, frame: [f32; 2]) -> [f32; 2] {
        match self {
            Self::Declick(fx) => fx.tick(frame),
            Self::Hum(fx) => fx.tick(frame),
            Self::Deesser(fx) => fx.tick(frame),
            Self::Gate(fx) => fx.tick(frame),
            Self::Delay(fx) => fx.tick(frame),
            Self::Sweep(fx) => fx.tick(frame),
            Self::Tremolo(fx) => fx.tick(frame),
            Self::Width(width) => sound_dsp::width(frame, *width),
            Self::Dc(fx) => fx.tick(frame),
            Self::Invert => frame.map(|s| -s),
            Self::Vocoder(fx) => fx.tick(frame),
        }
    }
}

impl Processor for Stage {
    fn process(&mut self, buf: &mut [f32]) {
        for frame in buf.as_chunks_mut::<2>().0 {
            *frame = self.tick(*frame);
        }
    }

    fn position(&mut self, at: u64) {
        match self {
            Self::Delay(stage) => stage.position(at),
            Self::Sweep(stage) => stage.position(at),
            Self::Tremolo(stage) => stage.position(at),
            _ => {}
        }
    }

    fn latency(&self) -> usize {
        usize::from(matches!(self, Self::Declick(_)))
    }
}

pub(super) fn processor(effect: &Effect, rate: u32) -> Option<Box<dyn Processor>> {
    let stage = match *effect {
        Effect::ClickRemoval { threshold } => Stage::Declick(Declick::new(threshold)),
        Effect::HumRemoval { hz, harmonics } => Stage::Hum(HumRemoval::new(hz, harmonics, rate)),
        Effect::Deesser {
            hz,
            threshold_db,
            reduction_db,
        } => Stage::Deesser(Deesser::new(hz, threshold_db, reduction_db, rate)),
        Effect::NoiseGate {
            threshold_db,
            attack_ms,
            release_ms,
        } => Stage::Gate(Gate::new(threshold_db, attack_ms, release_ms, rate)),
        Effect::Chorus {
            rate_hz,
            depth,
            mix,
        } => Stage::Delay(Delay::new(rate_hz, depth, mix, 0.0, true, rate)),
        Effect::Flanger {
            rate_hz,
            depth,
            feedback,
            mix,
        } => Stage::Delay(Delay::new(rate_hz, depth, mix, feedback, false, rate)),
        Effect::Phaser {
            rate_hz,
            depth,
            mix,
        } => Stage::Sweep(Sweep::new(SweepKind::Phaser, rate_hz, depth, mix, rate)),
        Effect::Wah {
            rate_hz,
            depth,
            mix,
        } => Stage::Sweep(Sweep::new(SweepKind::Wah, rate_hz, depth, mix, rate)),
        Effect::Tremolo { rate_hz, depth } => Stage::Tremolo(Tremolo::new(rate_hz, depth, rate)),
        Effect::StereoWidth { width } => Stage::Width(width),
        Effect::Mono => Stage::Width(0.0),
        Effect::DcOffsetRemoval => Stage::Dc(DcRemoval::new(rate)),
        Effect::Invert => Stage::Invert,
        Effect::Vocoder { carrier_hz, mix } => Stage::Vocoder(Vocoder::new(carrier_hz, mix, rate)),
        _ => return None,
    };
    Some(Box::new(stage))
}
