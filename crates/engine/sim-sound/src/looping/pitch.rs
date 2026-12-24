//! The loop track's scale and its overlapping pitch ranges (0x21b1d9 through 0x21b66a).

use crate::events::TICKS_PER_SECOND;
use crate::instances::{FPU_CONTROL, PitchRange, Scale, SoundTag, pitch_range};
use crate::levels::{self, Constants};
use crate::owners::NullOwners;

use super::*;

const EPSILON: f32 = f32::from_bits(0x38d1_b717);

/// The remaining duration at the pitch used by the gestalt's length estimate.
/// A new scale changes how quickly the rest plays out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TrackClock {
    pub(crate) remaining_ms: f64,
    pub(crate) pitch: f32,
    pub(crate) tick: u32,
}

impl TrackClock {
    pub(crate) fn new(
        ms: u32,
        tag: &SoundTag,
        scale: &Scale,
        at: f32,
        draw: f32,
        natural: i16,
        tick: u32,
    ) -> Option<Self> {
        let pitch = relative_pitch(tag, scale, at, draw, natural);
        // A fixed pitch at the reference rate uses the ordinary end tick.
        if ms == 0 || !pitch.is_finite() || (scale.pitch[0] == scale.pitch[1] && pitch == 0.0) {
            return None;
        }
        Some(Self {
            remaining_ms: f64::from(ms),
            pitch,
            tick,
        })
    }

    pub(crate) fn end(self) -> u32 {
        let ms = self.remaining_ms / rate(self.pitch);
        let ticks = ms * 0.001 * f64::from(TICKS_PER_SECOND);
        // A live track with frames remaining needs a phase in which it can
        // hand those frames to the mixer and retain its successor link.
        self.tick
            .saturating_add((ticks.round_ties_even() as u32).max(1))
    }

    fn update(&mut self, pitch: f32, tick: u32) -> Option<u32> {
        if !pitch.is_finite() || pitch == self.pitch {
            return None;
        }
        let elapsed_ms =
            f64::from(tick.saturating_sub(self.tick)) * 1000.0 / f64::from(TICKS_PER_SECOND);
        self.remaining_ms = (self.remaining_ms - elapsed_ms * rate(self.pitch)).max(0.0);
        self.pitch = pitch;
        self.tick = tick;
        Some(if self.remaining_ms > 0.0 {
            self.end()
        } else {
            tick
        })
    }
}

fn rate(cents: f32) -> f64 {
    if cents == 0.0 {
        return 1.0;
    }
    let mut fpu = x87::abi::X87Abi::default();
    x87::abi::ldcw(&mut fpu, FPU_CONTROL);
    x87::abi::ld_f32(&mut fpu, (cents / 1200.0).to_bits());
    crate::environment::exp2(&mut fpu);
    f64::from_bits(x87::abi::st_f64(&fpu, 0).1.value)
}

fn relative_pitch(tag: &SoundTag, scale: &Scale, at: f32, draw: f32, natural: i16) -> f32 {
    let [lo, hi] = scale.pitch;
    let [pitch_lo, pitch_hi] = tag.playback.pitch;
    let lowest = f32::from(lo.min(hi)) + f32::from(pitch_lo.min(pitch_hi));
    // The guest's length estimate is PCM duration divided by the rate of
    // the tag's lowest absolute pitch. The mixer plays PCM at a bend
    // relative to this range's natural pitch, so use the ratio of those rates.
    let bend = scale.pitch_at(at, draw) - f32::from(natural);
    bend - lowest
}

impl Sounds {
    pub(super) fn step_track_clocks(
        &mut self,
        tags: &dyn SoundTags,
        handle: Handle,
        i: usize,
        members: &[Handle],
        tick: u32,
    ) {
        let at = self
            .loops
            .get(handle)
            .expect("live track")
            .track_source(i)
            .scale();
        for &member in members {
            let Some(voice) = self.instances.get_mut(member) else {
                continue;
            };
            let Some(clock) = voice.track_clock.as_mut() else {
                continue;
            };
            if voice.end.is_none_or(|end| end <= tick) {
                continue;
            }
            let Some(tag) = tags.sound(voice.tag) else {
                continue;
            };
            let Some(scale) = tags.scale(tag.scale) else {
                continue;
            };
            let natural =
                tags.range_natural_pitch(voice.selection.range_index(tag.first_range) as u16);
            let pitch = relative_pitch(tag, scale, at, voice.pitch, natural);
            if let Some(end) = clock.update(pitch, tick) {
                voice.end = Some(end);
            }
        }
    }

    pub(super) fn step_track_scale(&mut self, handle: Handle, i: usize, rate: f32, tick: u32) {
        let Some(l) = self.loops.get_mut(handle) else {
            return;
        };
        let target = l.source.scale();
        let track = &mut l.tracks[i];
        if !rate.is_finite() || rate.abs() < EPSILON || !target.is_finite() {
            track.scale = None;
            return;
        }
        let Some(primary) = track.primary.and_then(|p| self.instances.get(p)) else {
            return;
        };
        let previous = track.scale.unwrap_or(TrackScale {
            bits: primary.source.0[1],
            tick: primary.start,
        });
        let value = f32::from_bits(previous.bits);
        let limit =
            tick.saturating_sub(previous.tick) as f32 / TICKS_PER_SECOND as f32 * rate.abs();
        let current = value + (target - value).clamp(-limit, limit);
        track.scale = Some(TrackScale {
            bits: current.to_bits(),
            tick,
        });
    }

    /// The broad pitch bounds decide which recordings run. The inner
    /// bounds and the equal-power ramps set each recording's live gain.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn step_pitch_ranges(
        &mut self,
        rng: &mut Rng,
        tags: &dyn SoundTags,
        levels: &dyn Levels,
        handle: Handle,
        i: usize,
        track: &Track,
        track_tag: &TrackTag,
        sound: TagIndex,
        tick: u32,
    ) -> bool {
        let Some(tag) = tags.sound(sound) else {
            return false;
        };
        let Some(scale) = tags.scale(tag.scale) else {
            return false;
        };
        let source = self.loops.get(handle).expect("live track").track_source(i);
        let primary = track.primary.and_then(|p| self.get(p));
        let draw = primary.map_or(f32::from(tag.playback.pitch[0]), |p| p.pitch);
        let pitch = scale.pitch_at(source.scale(), draw);
        let preferred = primary.map_or(-1, |p| i16::from(p.selection.range));
        let Ok(best) = pitch_range(tags, tag, preferred, pitch) else {
            return false;
        };
        let mut first = None;
        let mut primary = None;
        for range in 0..i16::from(tag.range_count) {
            let at = i32::from(tag.first_range) + i32::from(range);
            let Some(bounds) = u16::try_from(at).ok().and_then(|at| tags.range(at)) else {
                continue;
            };
            let old = track.members.iter().find_map(|&member| {
                let voice = self.get(member)?;
                (voice.tag == sound
                    && i16::from(voice.selection.range) == range
                    && voice.phase == Phase::Playing)
                    .then_some((member, voice.end))
            });
            let [low, high] = bounds.natural.map(f32::from);
            if bounds.count <= 0 || !(low <= pitch && pitch <= high) {
                if let Some((member, _)) = old {
                    self.stop(member, tick, 0, &mut NullOwners);
                }
                continue;
            }

            let gain = track_tag.gain + range_gain(bounds, pitch);
            let voice = match old {
                Some((member, end)) if end.is_none_or(|end| end > tick) => {
                    self.instances
                        .get_mut(member)
                        .expect("live track member")
                        .gain = gain;
                    Some(member)
                }
                old => self.play(
                    rng,
                    tags,
                    levels,
                    handle,
                    i,
                    sound,
                    old.map(|(member, _)| member),
                    Some((range, gain)),
                    tick,
                ),
            };
            first = first.or(voice);
            if i32::from(range) == best {
                primary = voice;
            }
        }
        self.set_track(handle, i, track.current, primary.or(first));
        true
    }
}

fn range_gain(range: &PitchRange, pitch: f32) -> f32 {
    let [low, high] = range.natural.map(f32::from);
    let [inner_low, inner_high] = range.playable.map(f32::from);
    let weight = if pitch < inner_low && inner_low - pitch >= EPSILON {
        (pitch - low) / (inner_low - low)
    } else if pitch > inner_high && pitch - inner_high >= EPSILON {
        (high - pitch) / (high - inner_high)
    } else {
        return 0.0;
    };
    let k = &Constants::RETAIL;
    let mut mxcsr = 0x1f80;
    let mut fpu = x87::abi::X87Abi::default();
    x87::abi::ldcw(&mut fpu, FPU_CONTROL);
    levels::push_linear(&mut fpu, &mut mxcsr, k, k.floor);
    let (_, floor) = x87::abi::st_f32(&fpu, 0);
    let floor = f32::from_bits(floor.value);
    let linear = (1.0 - floor) * weight.clamp(0.0, 1.0).sqrt() + floor;
    f32::from_bits(levels::to_decibels(
        &mut fpu,
        &mut mxcsr,
        k,
        linear.to_bits(),
    ))
}
