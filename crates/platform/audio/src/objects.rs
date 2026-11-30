//! Positioned mix-ins as spatial audio objects, for an output that renders
//! them itself (`spatial_out`, AVAudioEngine's environment node on macOS).
//!
//! Halo 2 positions its world sounds through 3D mix-ins (`docs/platform/dsound/dsound.md`,
//! "Positioned sound"). In the stereo mix each is panned or filtered
//! binaurally into the left/right pair. With objects on
//! ([`crate::Mixer::set_object_slots`]) a playing, positioned mix-in that
//! carries sound gets one of a fixed number of *slots* instead: its mono
//! signal, at the level its crosstalk bins give it, and its direction in the
//! listener's frame go out on that slot's channels, and the output's
//! renderer places it (head-tracked binaural on AirPods, the speakers'
//! virtualiser or a multichannel layout). Everything else (music, UI,
//! first-person sounds, the reverb, mix-ins past the last slot) stays in a
//! stereo *bed*, mixed as before.
//!
//! A wide frame is the bed then each slot's four channels:
//!
//! | channel | carries |
//! |---|---|
//! | 0, 1 | the bed, left and right |
//! | `2 + 4k` | slot `k`'s mono signal |
//! | `3 + 4k ..= 5 + 4k` | slot `k`'s unit direction: right, up, front |
//!
//! The direction travels with the samples, so it goes through the playout
//! queue, its drops and its rate trim exactly as the sound does, and a slot
//! handed to another mix-in never places the old one's tail at the new
//! position. [`downmix`] folds a wide frame back to stereo with the stereo
//! pan law, for the sample tap (meter, recordings) and any stereo consumer.

use crate::dsound::pan_gains;

/// Slots a mixer offers at most.
pub const MAX_OBJECTS: usize = 16;

/// Channels before the first slot: the stereo bed.
pub const BED_CHANNELS: usize = 2;

/// Channels per slot: the signal and a three-component direction.
pub const OBJECT_CHANNELS: usize = 4;

/// How long a slot stays with a mix-in that has gone quiet, in ms: longer
/// than any tail its filters leave and the playout queue holds (150 ms at
/// most), so a slot is not handed over and back while a sound is still
/// draining.
pub const HOLD_MS: u64 = 250;

/// Level of an object's signal against the per-ear level of the stereo
/// path. A spatial renderer keeps a point source's power (an equal-power
/// pan puts a centred source at -3 dB in each ear), where the stereo path
/// puts the crosstalk level in each ear in full; +3 dB matches them.
pub const OBJECT_TRIM: f32 = std::f32::consts::SQRT_2;

/// Channels in one frame for `objects` slots.
pub const fn frame_width(objects: usize) -> usize {
    BED_CHANNELS + OBJECT_CHANNELS * objects
}

/// Slots in a frame `width` channels wide (`None` if no layout has it).
pub const fn slots_of(width: usize) -> Option<usize> {
    if width < BED_CHANNELS || (width - BED_CHANNELS) % OBJECT_CHANNELS != 0 {
        None
    } else {
        Some((width - BED_CHANNELS) / OBJECT_CHANNELS)
    }
}

/// The mono level of a positioned mix-in from the gains its crosstalk bins
/// give each ear (`[front, back]`, each `[left, right]`, the binaural path's
/// inputs) and the front component of its direction. Front and back are
/// weighted as the binaural path weights them (`(1 + front) / 2` front);
/// the two ears are combined by power, so a mono object carries the energy
/// the pair did.
pub fn object_gain([front_gains, back_gains]: [[f32; 2]; 2], front: f32) -> f32 {
    let w = ((1.0 + front) * 0.5).clamp(0.0, 1.0);
    let ear = |e: usize| w * front_gains[e] + (1.0 - w) * back_gains[e];
    let (l, r) = (ear(0), ear(1));
    ((l * l + r * r) * 0.5).sqrt()
}

/// A listener-frame direction (`[right, up, front]`, DirectSound's
/// left-handed axes) as a point `radius` away in AVAudioEngine's
/// right-handed space, where the listener at the origin faces -z with +y
/// up.
pub fn engine_position([right, up, front]: [f32; 3], radius: f32) -> [f32; 3] {
    [right * radius, up * radius, -front * radius]
}

/// One block's object channels while it is mixed: each slot's mono signal
/// and the direction it ended the block at.
#[derive(Debug, Default)]
pub struct ObjectBlock {
    frames: usize,
    /// Slot after slot, `frames` samples each.
    samples: Vec<f32>,
    directions: Vec<[f32; 3]>,
}

/// Straight ahead: where a slot nobody uses points.
pub const AHEAD: [f32; 3] = [0.0, 0.0, 1.0];

impl ObjectBlock {
    /// Clears the block for `slots` slots of `frames` frames.
    pub fn reset(&mut self, slots: usize, frames: usize) {
        self.frames = frames;
        self.samples.clear();
        self.samples.resize(slots * frames, 0.0);
        self.directions.clear();
        self.directions.resize(slots, AHEAD);
    }

    pub fn slots(&self) -> usize {
        self.directions.len()
    }

    pub fn frames(&self) -> usize {
        self.frames
    }

    /// Slot `k`'s signal and direction, for the mixer to add a mix-in to.
    pub(crate) fn slot_mut(&mut self, k: usize) -> (&mut [f32], &mut [f32; 3]) {
        let n = self.frames;
        (&mut self.samples[k * n..(k + 1) * n], &mut self.directions[k])
    }

    pub fn samples(&self, k: usize) -> &[f32] {
        &self.samples[k * self.frames..(k + 1) * self.frames]
    }

    pub fn direction(&self, k: usize) -> [f32; 3] {
        self.directions[k]
    }

    /// Writes `bed` (interleaved stereo, `frames` frames) and the slots into
    /// `wide` ([`frame_width`] of [`slots`](Self::slots) channels a frame).
    pub fn interleave(&self, bed: &[f32], wide: &mut [f32]) {
        let width = frame_width(self.slots());
        assert_eq!(bed.len(), self.frames * BED_CHANNELS, "bed must match the block");
        assert_eq!(wide.len(), self.frames * width, "wide frame must match the block");
        for (i, frame) in wide.chunks_exact_mut(width).enumerate() {
            frame[0] = bed[2 * i];
            frame[1] = bed[2 * i + 1];
            for k in 0..self.slots() {
                let at = BED_CHANNELS + OBJECT_CHANNELS * k;
                frame[at] = self.samples[k * self.frames + i];
                frame[at + 1..at + 4].copy_from_slice(&self.directions[k]);
            }
        }
    }
}

/// Folds `wide` (frames `width` channels wide, see the module docs) to
/// interleaved stereo in `out`, overwriting it: the bed as it is, and each
/// slot panned by its direction with the stereo pan law, at the level the
/// stereo path would have given it. A `width` of 2 copies.
pub fn downmix(wide: &[f32], width: usize, out: &mut [f32]) {
    let slots = slots_of(width).expect("a wide frame is the bed and whole slots");
    assert_eq!(out.len() * width, wide.len() * BED_CHANNELS, "out must match the frames");
    for (frame, o) in wide.chunks_exact(width).zip(out.chunks_exact_mut(2)) {
        let (mut l, mut r) = (frame[0], frame[1]);
        for k in 0..slots {
            let at = BED_CHANNELS + OBJECT_CHANNELS * k;
            let s = frame[at];
            if s != 0.0 {
                let (pl, pr) = pan_gains(frame[at + 1]);
                let g = s / OBJECT_TRIM;
                l += g * pl;
                r += g * pr;
            }
        }
        o[0] = l;
        o[1] = r;
    }
}

/// Which mix-in holds which slot. Assignment is a pure function of the
/// mixer's state, block by block, so the inline and the deferred render
/// agree and a run is deterministic.
#[derive(Clone, Debug)]
pub struct Slots<K> {
    held: Vec<Option<Held<K>>>,
}

#[derive(Clone, Copy, Debug)]
struct Held<K> {
    key: K,
    /// The clock when it last carried sound.
    active_at: u64,
}

impl<K: Copy + Eq> Slots<K> {
    pub fn new(slots: usize) -> Self {
        Self {
            held: vec![None; slots],
        }
    }

    pub fn len(&self) -> usize {
        self.held.len()
    }

    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    /// Frees every slot.
    pub fn clear(&mut self) {
        self.held.iter_mut().for_each(|h| *h = None);
    }

    /// The slot `key` holds.
    pub fn slot_of(&self, key: K) -> Option<usize> {
        self.held
            .iter()
            .position(|h| h.is_some_and(|h| h.key == key))
    }

    /// One block at clock `now`. `eligible` says whether a key can be an
    /// object at all (a playing, positioned mix-in); `active` lists, in a
    /// fixed order, those carrying sound this block. A held slot is freed
    /// when its key is no longer eligible, or has been quiet for `hold`
    /// frames; then each active key without a slot takes the lowest free
    /// one. Keys left over (every slot busy) get none and stay in the bed.
    pub fn assign(&mut self, now: u64, hold: u64, eligible: impl Fn(K) -> bool, active: &[K]) {
        for slot in &mut self.held {
            if let Some(h) = slot {
                if active.contains(&h.key) {
                    h.active_at = now;
                } else if !eligible(h.key) || now.saturating_sub(h.active_at) >= hold {
                    *slot = None;
                }
            }
        }
        for &key in active {
            if self.slot_of(key).is_some() {
                continue;
            }
            match self.held.iter_mut().find(|h| h.is_none()) {
                Some(free) => {
                    *free = Some(Held {
                        key,
                        active_at: now,
                    })
                }
                None => break,
            }
        }
    }

    /// The key in each slot.
    pub fn keys(&self) -> impl Iterator<Item = Option<K>> + '_ {
        self.held.iter().map(|h| h.map(|h| h.key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widths_and_slots() {
        assert_eq!(frame_width(0), 2);
        assert_eq!(frame_width(MAX_OBJECTS), 66);
        assert_eq!(slots_of(66), Some(16));
        assert_eq!(slots_of(2), Some(0));
        assert_eq!(slots_of(5), None);
        assert_eq!(slots_of(1), None);
    }

    #[test]
    fn object_gain_matches_the_per_ear_level() {
        // Halo's 3D routing: every crosstalk bin at the same level.
        let g = [[0.5, 0.5], [0.5, 0.5]];
        for front in [-1.0, 0.0, 1.0] {
            assert!((object_gain(g, front) - 0.5).abs() < 1e-6);
        }
        // Straight ahead only the front pair counts, behind only the back.
        let split = [[0.8, 0.8], [0.2, 0.2]];
        assert!((object_gain(split, 1.0) - 0.8).abs() < 1e-6);
        assert!((object_gain(split, -1.0) - 0.2).abs() < 1e-6);
        assert!((object_gain(split, 0.0) - 0.5).abs() < 1e-6);
        // Uneven ears keep their power.
        let uneven = [[1.0, 0.0], [1.0, 0.0]];
        assert!((object_gain(uneven, 1.0) - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
    }

    #[test]
    fn engine_space_faces_minus_z() {
        assert_eq!(engine_position([0.0, 0.0, 1.0], 2.0), [0.0, 0.0, -2.0]);
        assert_eq!(engine_position([1.0, 0.0, 0.0], 1.0), [1.0, 0.0, 0.0]);
        assert_eq!(engine_position([0.0, 1.0, 0.0], 1.0), [0.0, 1.0, 0.0]);
        assert_eq!(engine_position([0.0, 0.0, -1.0], 1.0), [0.0, 0.0, 1.0]);
    }

    #[test]
    fn interleave_then_downmix_pans_each_slot() {
        let mut b = ObjectBlock::default();
        b.reset(2, 3);
        {
            let (s, d) = b.slot_mut(0);
            s.fill(OBJECT_TRIM * 0.5);
            *d = [1.0, 0.0, 0.0]; // hard right
        }
        let bed = [0.1, -0.1, 0.2, -0.2, 0.3, -0.3];
        let mut wide = vec![0.0; 3 * frame_width(2)];
        b.interleave(&bed, &mut wide);
        assert_eq!(&wide[..frame_width(2)], &[0.1, -0.1, OBJECT_TRIM * 0.5, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
        let mut out = vec![0.0; 6];
        downmix(&wide, frame_width(2), &mut out);
        let (pl, pr) = pan_gains(1.0);
        for i in 0..3 {
            assert!((out[2 * i] - (bed[2 * i] + 0.5 * pl)).abs() < 1e-6);
            assert!((out[2 * i + 1] - (bed[2 * i + 1] + 0.5 * pr)).abs() < 1e-6);
        }
        // A plain stereo frame copies.
        let mut same = vec![0.0; 6];
        downmix(&bed, 2, &mut same);
        assert_eq!(same, bed);
    }

    #[test]
    fn a_slot_goes_to_the_first_sound_and_stays_while_it_plays() {
        let mut s = Slots::<u32>::new(2);
        let all = |_| true;
        s.assign(0, 100, all, &[7, 3]);
        assert_eq!((s.slot_of(7), s.slot_of(3)), (Some(0), Some(1)));
        // A third sound waits in the bed while both play.
        s.assign(10, 100, all, &[7, 3, 9]);
        assert_eq!(s.slot_of(9), None);
        // 7 goes quiet: it keeps its slot for the hold, then 9 takes it.
        s.assign(50, 100, all, &[3, 9]);
        assert_eq!((s.slot_of(7), s.slot_of(9)), (Some(0), None));
        s.assign(110, 100, all, &[3, 9]);
        assert_eq!((s.slot_of(7), s.slot_of(9), s.slot_of(3)), (None, Some(0), Some(1)));
    }

    #[test]
    fn a_stopped_or_unpositioned_mix_in_frees_its_slot_at_once() {
        let mut s = Slots::<u32>::new(1);
        s.assign(0, 1000, |_| true, &[1]);
        assert_eq!(s.slot_of(1), Some(0));
        s.assign(1, 1000, |k| k != 1, &[2]);
        assert_eq!((s.slot_of(1), s.slot_of(2)), (None, Some(0)));
        s.clear();
        assert_eq!(s.keys().collect::<Vec<_>>(), vec![None]);
    }

    #[test]
    fn assignment_is_the_same_for_the_same_history() {
        let run = || {
            let mut s = Slots::<u32>::new(3);
            let mut seen = Vec::new();
            for t in 0..40u64 {
                let active: Vec<u32> = (0..6).filter(|k| (t / (k + 2) as u64) % 2 == 0).collect();
                s.assign(t * 10, 30, |_| true, &active);
                seen.push(s.keys().collect::<Vec<_>>());
            }
            seen
        };
        assert_eq!(run(), run());
    }
}
