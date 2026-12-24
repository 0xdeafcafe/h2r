//! `GuestLevels`: the table's [`Levels`] while sound tags and class state
//! live in guest memory (docs/engine/sim-sound/sound-instances.md, "Levels").
//!
//! It reads what `0x1251e0` and its callees read, in their order, and
//! hands the inputs to [`sim_sound::levels::level`]. It writes nothing and
//! calls nothing.

use std::cell::Cell;

use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points::{GAME_TIME, GLOBALS_TAG, SOUND_GLOBALS, TAG_ENTRIES};
use sim_sound::feed::{ChannelMix, FlatMix};
use sim_sound::impulse::Selection;
use sim_sound::spatial::SourceSpace;
use sim_sound::instances::{Levels, SourceParams, TagIndex, distance_overrides};
use sim_sound::levels::{Constants, Duck, Ducking, Inputs, level};

/// `[0x51ebd4]`: the sound gestalt; `+0xC` its scale rows (20 bytes a row).
pub const GESTALT: u32 = 0x0051_ebd4;
/// `[0x502118]`: per class, 16 bytes: `+4` the level, `+0xC` flags.
pub const CLASS_STATES: u32 = 0x0050_2118;
/// Globals tag `+0xC0`/`+0xC4`: the sound globals reference; its tag's
/// `+4` holds the classes, `0x5C` bytes a class.
const CLASS_ROW: u32 = 0x5c;
/// Class `+0x28`: the duck rows.
const DUCKS: u32 = 0x28;
/// Sound globals `+0x1f8`: the duck state.
const DUCK_STATE: u32 = 0x1f8;
const SOUND_DRIVER: u32 = 0x0051_ebe4;
const MIX_BIN_PANNER: u32 = 0x2ab4;

/// `0x221810(class)`: the class's row in the sound globals' classes. The
/// class index is the low word sign-extended (`movsx`).
pub fn class_row(m: &dyn GuestMemory, class: i32) -> Result<u32, MemFault> {
    let globals = m.u32(GLOBALS_TAG.base)?;
    let reference = if m.u32(globals.wrapping_add(0xc0))? != 0 { m.u32(globals.wrapping_add(0xc4))? } else { 0 };
    let tag = m.u32(reference.wrapping_add(4))?;
    let entries = m.u32(TAG_ENTRIES.base)?;
    let classes = m.u32(m.u32(entries.wrapping_add((tag & 0xffff) << 4).wrapping_add(8))?.wrapping_add(4))?;
    let class = i32::from(class as i16);
    Ok(classes.wrapping_add((class as u32).wrapping_mul(CLASS_ROW)))
}

pub struct GuestLevels<'a> {
    m: &'a dyn GuestMemory,
    /// Levels a read fault stopped (`sound.level_faults`): each plays at
    /// the floor.
    pub faults: Cell<u64>,
}

impl<'a> GuestLevels<'a> {
    pub fn new(m: &'a dyn GuestMemory) -> Self {
        Self { m, faults: Cell::new(0) }
    }

    /// The tag's definition: `[0x4e3b44] + 16 * (tag & 0xffff) + 8`.
    fn definition(&self, index: u32) -> Result<u32, MemFault> {
        let entries = self.m.u32(TAG_ENTRIES.base)?;
        self.m.u32(entries.wrapping_add((index & 0xffff) << 4).wrapping_add(8))
    }

    fn class_row(&self, class: i32) -> Result<u32, MemFault> {
        class_row(self.m, class)
    }

    fn duck(&self, class_row: u32, index: i32) -> Result<Duck, MemFault> {
        if index == -1 {
            return Ok(Duck::default());
        }
        let at = class_row.wrapping_add(DUCKS).wrapping_add((index as u32) << 4);
        let word = |o: u32| self.m.u32(at.wrapping_add(o));
        Ok(Duck { level: word(0)?, rise: word(4)?, hold: word(8)?, fall: word(0xc)? })
    }

    /// The inputs of `0x1251e0` for `tag` played with `source`.
    pub fn inputs(&self, tag: TagIndex, source: &SourceParams) -> Result<Inputs, MemFault> {
        let def = self.definition(tag.0)?;
        let class = i32::from(self.m.u8(def.wrapping_add(2))? as i8);
        let scale_row = i32::from(self.m.u8(def.wrapping_add(0xb))? as i8);
        let class_row = self.class_row(class)?;
        let scales = self.m.u32(self.m.u32(GESTALT)?.wrapping_add(0xc))?;
        let scale_at = scales.wrapping_add((scale_row as u32).wrapping_mul(20));
        let state = self.m.u32(CLASS_STATES)?.wrapping_add((class as u32) << 4);
        let ducked = self.m.u8(state.wrapping_add(0xc))? & 1 == 0;
        let ducking = if ducked {
            let at = self.m.u32(SOUND_GLOBALS.base)?.wrapping_add(DUCK_STATE);
            let word = |o: u32| self.m.u32(at.wrapping_add(o));
            let (current, previous) = (word(0)? as i32, word(8)? as i32);
            Some(Ducking {
                current,
                current_time: word(4)?,
                previous,
                previous_time: word(0xc)?,
                current_row: self.duck(class_row, current)?,
                previous_row: self.duck(class_row, previous)?,
            })
        } else {
            None
        };
        Ok(Inputs {
            class_bounds: [self.m.u32(class_row.wrapping_add(0x20))?, self.m.u32(class_row.wrapping_add(0x24))?],
            scale_bounds: [self.m.u32(scale_at)?, self.m.u32(scale_at.wrapping_add(4))?],
            class_level: self.m.u32(state.wrapping_add(4))?,
            ducking,
            offset: source.0[2],
            scale: source.0[1],
        })
    }
}

impl GuestLevels<'_> {
    /// `0x1251e0`'s answer as bits, or the fault that stopped its reads.
    pub fn level_bits(&self, tag: TagIndex, source: &SourceParams) -> Result<u32, MemFault> {
        Ok(level(&Constants::RETAIL, &self.inputs(tag, source)?))
    }
}

/// `0x1293f0`: the common gain reads the cinematic master in linear units.
const MASTER_GAIN: u32 = 0x1e4;

/// `0x2197f0`: convert a linear gain to Halo's bounded decibels.
pub fn gain_db(gain: f32) -> f32 {
    let mut fpu = x87::abi::X87Abi::default();
    x87::abi::ldcw(&mut fpu, sim_sound::instances::FPU_CONTROL);
    let mut mxcsr = 0x1f80;
    f32::from_bits(sim_sound::levels::to_decibels(
        &mut fpu,
        &mut mxcsr,
        &Constants::RETAIL,
        gain.to_bits(),
    ))
}

impl GuestLevels<'_> {
    fn range_row(&self, gestalt: u32, def: u32, selection: Selection) -> Result<u32, MemFault> {
        let first_range = self.m.u16(def.wrapping_add(8))? as i16;
        let range = i32::from(first_range) + i32::from(selection.range);
        let ranges = self.m.u32(gestalt.wrapping_add(0x24))?;
        Ok(ranges.wrapping_add((range as u32).wrapping_mul(12)))
    }

    /// Signed permutation gain (`0x128eb3` and `0x21c6ef`).
    fn permutation_gain(&self, tag: TagIndex, selection: Selection) -> Result<f32, MemFault> {
        let gestalt = self.m.u32(GESTALT)?;
        let range = self.range_row(gestalt, self.definition(tag.0)?, selection)?;
        let first_perm = self.m.u16(range.wrapping_add(8))? as i16;
        let perm = i32::from(first_perm) + i32::from(selection.permutation);
        let perms = self.m.u32(gestalt.wrapping_add(0x2c))?;
        let gain = self.m.u8(perms.wrapping_add((perm as u32) << 4).wrapping_add(4))?;
        Ok(f32::from(gain as i8))
    }

    /// Channel gain before the final DirectSound clamp (`0x128ca0`).
    pub(super) fn channel_gain(
        &self,
        master_db: f32,
        tag: TagIndex,
        selection: Selection,
        source: &SourceParams,
        drawn_gain: f32,
    ) -> Result<f32, MemFault> {
        let mut inputs = self.inputs(tag, source)?;
        inputs.offset = (source.level_offset() + (drawn_gain + master_db)).to_bits();
        Ok(f32::from_bits(level(&Constants::RETAIL, &inputs)) + self.permutation_gain(tag, selection)?)
    }

    /// `update_channel_for_impulse_sound` (0x128ca0) and
    /// `update_channel_for_looping_sound` (0x21c400) subtract the selected
    /// recording's natural pitch from the pitch at the current source scale.
    fn channel_pitch(&self, def: u32, selection: Selection, scale: f32, draw: f32) -> Result<f32, MemFault> {
        let gestalt = self.m.u32(GESTALT)?;
        let range = self.range_row(gestalt, def, selection)?;
        let bounds_index = self.m.u16(range.wrapping_add(2))? as i16;
        let bounds = self.m.u32(gestalt.wrapping_add(0x1c))?;
        let natural = self.m.u16(bounds.wrapping_add_signed(10 * i32::from(bounds_index)))? as i16;
        let scale_index = self.m.u8(def.wrapping_add(0xb))? as i8;
        let scales = self.m.u32(gestalt.wrapping_add(0xc))?;
        let row = scales.wrapping_add_signed(20 * i32::from(scale_index));
        let pitch = [self.m.u16(row.wrapping_add(8))? as i16, self.m.u16(row.wrapping_add(10))? as i16];
        Ok(sim_sound::instances::Scale { pitch }.pitch_at(scale, draw) - f32::from(natural))
    }

    /// `0x12a1b0`, `0x21fa80` and the panner configured by `0x21e8ee`.
    pub(super) fn channel_mix(
        &self,
        master_db: f32,
        tag: TagIndex,
        selection: Selection,
        source: &SourceParams,
        drawn_gain: f32,
        drawn_pitch: f32,
    ) -> Result<ChannelMix, MemFault> {
        let db = self.channel_gain(master_db, tag, selection, source, drawn_gain)?;
        let def = self.definition(tag.0)?;
        let playback_index = self.m.u16(def + 6)? as i16 as i32;
        let playback = self.m.u32(self.m.u32(GESTALT)? + 4)?
            .wrapping_add((playback_index as u32).wrapping_mul(0x38));
        let defaults = super::guest_tags::distance(self.m, def, playback)?;
        // Ordinary positioned voices use a 3D submix. The stereo speaker
        // send still uses the driver panner, even without a flat mix.
        let flat = match SourceSpace::decode((source.0[0] >> 24) as u8) {
            SourceSpace::World => (source.0[0] >> 16) as u8 > 1,
            SourceSpace::Listener => false,
            _ => true,
        };
        let flat = if flat { Some(self.flat_mix(def, source)?) } else { None };
        let stereo_send_db = if let Some(flat) = flat {
            Some(flat.stereo_send_db())
        } else if matches!(self.m.u8(def + 4)?, 1 | 2) {
            // snd! stereo or codec. A missing panner doesn't invalidate
            // the channel gain or pitch of a positioned voice.
            self.m.u32(SOUND_DRIVER)
                .and_then(|driver| self.m.u32(driver + MIX_BIN_PANNER))
                .and_then(|panner| self.m.f32(panner + 0x18))
                .ok()
        } else {
            None
        };
        Ok(ChannelMix {
            db,
            pitch: self.channel_pitch(def, selection, source.scale(), drawn_pitch)?,
            flat,
            distance: distance_overrides(defaults, source),
            stereo_send_db,
        })
    }

    fn flat_mix(&self, def: u32, source: &SourceParams) -> Result<FlatMix, MemFault> {
        let class = self.class_row(i32::from(self.m.u8(def + 2)? as i8))?;
        let flags = self.m.u16(class + 0xa)?;
        let driver = self.m.u32(SOUND_DRIVER)?;
        let panner = self.m.u32(driver + MIX_BIN_PANNER)?;
        let speakers = flags & (1 << 1) != 0;
        let front_pair = flags & (1 << 3) != 0;
        let ambient = self.m.u8(class + 0x4c)? == 1;
        let side_bins = if !speakers && !front_pair && !ambient {
            let sides = self.m.u32(panner + 0x44)?;
            [self.m.u32(sides)?, self.m.u32(sides + 4)?, self.m.u32(sides + 8)?]
        } else {
            [0; 3]
        };
        let mut panner_gains = [0.0; 12];
        for (i, gain) in panner_gains.iter_mut().enumerate() {
            *gain = self.m.f32(panner + 4 + 4 * i as u32)?;
        }
        Ok(FlatMix {
            speakers,
            front_pair,
            ambient,
            surround: self.m.u8(driver + 1)? != 0,
            untrimmed_stereo: flags & (1 << 9) != 0,
            common_db: if source.0[0] & (1 << 11) != 0 { self.m.f32(class + 0x14)? } else { 0.0 },
            room_db: self.m.f32(class + 0x10)?,
            panner_gains,
            side_bins,
        })
    }
}

/// `0x1269f0` updates the clock and cinematic master. `0x221900` then
/// advances class volume transitions by that frame's elapsed seconds.
pub(super) fn mix_frame(m: &mut dyn GuestMemory) -> Result<Option<f32>, MemFault> {
    let g = m.u32(SOUND_GLOBALS.base)?;
    if g == 0 || m.u8(g + 0x78)? == 0 || m.u8(g + 0x79)? == 0 || m.u8(g + 0x7a)? == 0 {
        return Ok(None);
    }
    // The frame itself resumes the sound clock once game time releases its
    // pause (0x125b98..0x125bf4), even without a sound_set_paused call.
    let mut paused = m.u8(g + 0x7b)? != 0;
    if paused {
        let game_time = m.u32(GAME_TIME.base)?;
        paused = m.u8(game_time)? != 0 && m.u8(game_time + 1)? != 0;
        if !paused {
            let now = super::clock::system_time(m)?;
            m.set_u8(g + 0x7b, 0)?;
            m.set_u32(g + 0x80, now)?;
        }
    }
    if !paused {
        let now = super::clock::system_time(m)?;
        let elapsed_ms = now.wrapping_sub(m.u32(g + 0x80)?) as i32;
        let seconds = elapsed_ms as f32 * 0.001;
        let clock = m.u32(g + 0x84)?.wrapping_add(elapsed_ms as u32);
        m.set_u32(g + 0x80, now)?;
        m.set_u32(g + 0x84, clock)?;
        m.set_f32(g + 0x1e0, seconds)?;
        for offset in [0x1fc, 0x204] {
            let time = m.f32(g + offset)? + seconds;
            m.set_f32(g + offset, time)?;
        }
        advance_master(m, g, elapsed_ms, seconds)?;
    }
    let seconds = m.f32(g + 0x1e0)?;
    if seconds > 0.0 {
        let states = m.u32(CLASS_STATES)?;
        if states != 0 {
            advance_classes(m, states, seconds)?;
        }
    }
    Ok(Some(gain_db(m.f32(g + MASTER_GAIN)?)))
}

fn advance_master(m: &mut dyn GuestMemory, g: u32, elapsed_ms: i32, seconds: f32) -> Result<(), MemFault> {
    let cinematic = m.u32(0x004e_6948)?;
    if cinematic == 0 || m.u8(cinematic + 0x1120)? == 0 || m.u32(cinematic + 8)? != 1 {
        return m.set_f32(g + MASTER_GAIN, 1.0);
    }
    let current = m.f32(g + MASTER_GAIN)?;
    if m.u8(cinematic + 0x1121)? != 0 {
        let mut delay = m.u32(g + 0x1e8)? as i32;
        if delay == -1 {
            delay = (m.f32(g + 0x1ec)? * 1000.0) as i32;
        }
        if delay > 0 {
            delay = delay.wrapping_sub(elapsed_ms).max(0);
        }
        m.set_u32(g + 0x1e8, delay as u32)?;
        if delay == 0 {
            let step = seconds / m.f32(g + 0x1f0)?.max(0.001);
            m.set_f32(g + MASTER_GAIN, current + (-current).max(-step).min(step))?;
        }
    } else if !cinematic_barrier(m)? {
        let step = seconds / m.f32(g + 0x1f4)?.max(0.001);
        m.set_f32(g + MASTER_GAIN, current + (1.0 - current).max(-step).min(step))?;
        m.set_u32(g + 0x1e8, u32::MAX)?;
    }
    Ok(())
}

/// `0x12be90`: a script-side transition still holds the cinematic fade.
fn cinematic_barrier(m: &dyn GuestMemory) -> Result<bool, MemFault> {
    engine::sim_seats::input::cinematic_barrier(|a| m.u8(a), |a| m.u32(a))
}

fn advance_classes(m: &mut dyn GuestMemory, states: u32, seconds: f32) -> Result<(), MemFault> {
    for class in 0..54 {
        let row = states + 16 * class;
        let target = m.f32(row)?;
        let remaining = m.f32(row + 8)?;
        let (level, time) = if remaining > seconds {
            let current = m.f32(row + 4)?;
            (current + (target - current) * (seconds / remaining), remaining - seconds)
        } else {
            (target, 0.0)
        };
        m.set_f32(row + 4, level)?;
        m.set_f32(row + 8, time)?;
    }
    Ok(())
}

impl Levels for GuestLevels<'_> {
    fn level(&self, tag: TagIndex, source: &SourceParams) -> f32 {
        let k = Constants::RETAIL;
        match self.inputs(tag, source) {
            Ok(inputs) => f32::from_bits(level(&k, &inputs)),
            Err(_) => {
                self.faults.set(self.faults.get() + 1);
                f32::from_bits(k.floor)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const TAG: TagIndex = TagIndex(0xe100_0003);
    const ENTRIES: u32 = 0x0060_0000;
    const SOUND: u32 = 0x0060_1000;
    const GLOBALS: u32 = 0x0060_2000;
    const CLASSES_TAG: u32 = 0x0060_3000;
    const CLASSES: u32 = 0x0060_4000;
    const GESTALT_AT: u32 = 0x0060_5000;
    const SCALES: u32 = 0x0060_6000;
    const STATES: u32 = 0x0060_7000;
    const SOUND_STATE: u32 = 0x0060_8000;
    const CLASS: u32 = 5;

    #[test]
    fn channel_gain_includes_the_live_class_duck_master_and_signed_permutation() {
        let mut g = guest();
        let ranges = GESTALT_AT + 0x100;
        let perms = GESTALT_AT + 0x200;
        g.put_u32(GESTALT_AT + 0x24, ranges)
            .put_u32(GESTALT_AT + 0x2c, perms)
            .put_u16(SOUND + 8, 2)
            .put_u16(ranges + 3 * 12 + 8, 4)
            .put_u8(perms + 6 * 16 + 4, (-7_i8) as u8);
        let selection = Selection { range: 1, permutation: 2, chunk: 0 };
        let mut source = SourceParams::default();
        source.0[2] = (-1.0_f32).to_bits();
        let state = STATES + CLASS * 16;
        g.put_u8(state + 0xc, 1);
        // -7 scale bound, -3 class, -1 source, -2 draw, -6 master, -7 permutation.
        assert!((GuestLevels::new(&g).channel_gain(-6.0, TAG, selection, &source, -2.0).unwrap() + 26.0).abs() < 0.001);
        g.put_f32(state, -9.0).put_f32(state + 8, 2.0);
        advance_classes(&mut g, STATES, 1.0).unwrap();
        // Halfway to -9, the class contributes -6. A half-amplitude master is -6.0206 dB.
        assert!((GuestLevels::new(&g).channel_gain(gain_db(0.5), TAG, selection, &source, -2.0).unwrap() + 29.0206).abs() < 0.001);
        g.put_u8(state + 0xc, 0);
        let duck = CLASSES + CLASS * CLASS_ROW + DUCKS + 16;
        // Duck 1 is coming in (current 1, previous -1 from `guest`), so it
        // fades in alone (`0x127010` takes the one-duck branch only when
        // both slots hold the same duck) and is halfway through its rise.
        g.put_f32(duck, -8.0).put_f32(duck + 4, 1.0);
        // The duck adds -4 dB.
        assert!((GuestLevels::new(&g).channel_gain(-6.0, TAG, selection, &source, -2.0).unwrap() + 33.0).abs() < 0.001);
    }

    #[test]
    fn pitch_follows_the_live_scale_relative_to_the_selected_recording() {
        let mut g = guest();
        let ranges = GESTALT_AT + 0x100;
        let bounds = GESTALT_AT + 0x400;
        g.put_u32(GESTALT_AT + 0x1c, bounds)
            .put_u32(GESTALT_AT + 0x24, ranges)
            .put_u16(SOUND + 8, 2)
            .put_u16(ranges + 3 * 12 + 2, 4)
            .put_u16(bounds + 4 * 10, (-300_i16) as u16)
            .put_u16(SCALES + 2 * 20 + 8, (-900_i16) as u16)
            .put_u16(SCALES + 2 * 20 + 10, 1500);
        let selection = Selection { range: 1, permutation: 2, chunk: 0 };
        let reader = GuestLevels::new(&g);
        for (scale, expected) in [(0.0, -580.0), (0.25, 20.0), (1.0, 1820.0), (0.0, -580.0)] {
            assert_eq!(reader.channel_pitch(SOUND, selection, scale, 20.0).unwrap(), expected);
        }
    }

    #[test]
    fn a_positioned_weapon_uses_its_channel_and_ramp_with_no_flat_panner() {
        use crate::sim_sound::mixer_feed::{distance_db, millibels};
        let mut g = guest();
        let playback = GESTALT_AT + 0x300;
        g.put_u32(GESTALT_AT + 4, playback)
            .put_f32(playback, 3.0)
            .put_f32(playback + 4, 45.0)
            .put_u32(GESTALT_AT + 0x1c, GESTALT_AT + 0x400)
            .put_u32(GESTALT_AT + 0x24, GESTALT_AT + 0x100)
            .put_u32(GESTALT_AT + 0x2c, GESTALT_AT + 0x200)
            .put_u8(SOUND + 2, 4) // weapon_fire
            .put_u32(SOUND_STATE + DUCK_STATE, u32::MAX)
            .put_u8(GESTALT_AT + 0x200 + 4, (-2_i8) as u8);
        let selection = Selection { range: 0, permutation: 0, chunk: 0 };
        let reader = GuestLevels::new(&g);
        for (distance, expected) in [(2.0_f32, -600), (10.0, -1804)] {
            let mut source = source(1.0, -1.0);
            source.0[0] = 1 << 24;
            source.0[3] = distance.to_bits();
            let mix = reader.channel_mix(0.0, TAG, selection, &source, -3.0, 0.0).unwrap();
            assert_eq!(mix.flat, None);
            assert_eq!(millibels(mix.db + distance_db([0.0, 0.0, distance], mix.distance, false)), expected);
        }
    }

    #[test]
    fn a_positioned_codec_reads_the_live_stereo_send_without_a_flat_mix() {
        const DRIVER: u32 = 0x0060_9000;
        const PANNER: u32 = DRIVER + 0x3000;
        let mut g = guest();
        g.put_u32(GESTALT_AT + 4, GESTALT_AT + 0x300)
            .put_u32(GESTALT_AT + 0x1c, GESTALT_AT + 0x400)
            .put_u32(GESTALT_AT + 0x24, GESTALT_AT + 0x100)
            .put_u32(GESTALT_AT + 0x2c, GESTALT_AT + 0x200)
            .put_u8(SOUND + 4, 2);
        let selection = Selection { range: 0, permutation: 0, chunk: 0 };
        let mut source = source(1.0, 0.0);
        source.0[0] = 1 << 24;
        let mix = |g: &FakeGuest| {
            GuestLevels::new(g).channel_mix(0.0, TAG, selection, &source, 0.0, 0.0).unwrap()
        };
        let before = mix(&g);
        assert_eq!((before.flat, before.stereo_send_db), (None, None));
        g.put_u32(SOUND_DRIVER, DRIVER)
            .put_u32(DRIVER + MIX_BIN_PANNER, PANNER);
        for trim in [-3.0, -9.0] {
            g.put_f32(PANNER + 0x18, trim);
            assert_eq!(mix(&g), ChannelMix { stereo_send_db: Some(trim), ..before });
        }
    }

    #[test]
    fn the_cinematic_master_holds_then_fades_in_linear_gain() {
        const CINEMATIC: u32 = 0x0070_0000;
        let mut g = guest();
        g.map(CINEMATIC, 0x2000)
            .put_u32(0x004e_6948, CINEMATIC)
            .put_u8(CINEMATIC + 0x1120, 1)
            .put_u8(CINEMATIC + 0x1121, 1)
            .put_u32(CINEMATIC + 8, 1)
            .put_f32(SOUND_STATE + MASTER_GAIN, 1.0)
            .put_u32(SOUND_STATE + 0x1e8, 200)
            .put_f32(SOUND_STATE + 0x1f0, 1.0);
        advance_master(&mut g, SOUND_STATE, 100, 0.1).unwrap();
        assert_eq!(g.f32(SOUND_STATE + MASTER_GAIN), Ok(1.0));
        advance_master(&mut g, SOUND_STATE, 500, 0.5).unwrap();
        assert_eq!(g.f32(SOUND_STATE + MASTER_GAIN), Ok(0.5));
        g.put_u8(CINEMATIC + 0x1120, 0);
        advance_master(&mut g, SOUND_STATE, 1, 0.001).unwrap();
        assert_eq!(g.f32(SOUND_STATE + MASTER_GAIN), Ok(1.0));
    }

    #[test]
    fn gameplay_resumes_a_paused_weapon_gain_at_two_and_ten_world_units() {
        use crate::sim_sound::clock::TICK_COUNT_IMPORT;
        use crate::sim_sound::mixer_feed::{distance_db, millibels};

        let mut g = guest();
        let game_time = GESTALT_AT + 0x300;
        let ticks = game_time + 0x20;
        g.put_u32(GAME_TIME.base, game_time)
            .put_u8(game_time, 1)
            .put_u8(game_time + 1, 1)
            .put_u32(TICK_COUNT_IMPORT, ticks)
            .put_u32(ticks, 5000)
            .put_u32(0x004e_6948, 0)
            .put_u8(SOUND_STATE + 0x78, 1)
            .put_u8(SOUND_STATE + 0x79, 1)
            .put_u8(SOUND_STATE + 0x7a, 1)
            .put_u8(SOUND_STATE + 0x7b, 1)
            .put_u32(SOUND_STATE + 0x80, 100)
            .put_f32(SOUND_STATE + MASTER_GAIN, 0.0)
            .put_u32(SOUND_STATE + DUCK_STATE, u32::MAX)
            .put_u32(GESTALT_AT + 0x24, GESTALT_AT + 0x100)
            .put_u32(GESTALT_AT + 0x2c, GESTALT_AT + 0x200)
            .put_u8(SOUND + 2, 4) // weapon_fire
            .put_f32(CLASSES + 4 * CLASS_ROW + 0x24, -4.0)
            .put_f32(SCALES + 2 * 20, 0.0)
            .put_u8(GESTALT_AT + 0x200 + 4, (-2_i8) as u8);
        assert_eq!(mix_frame(&mut g).unwrap(), Some(-64.0));
        assert_eq!(g.u32(SOUND_STATE + 0x80), Ok(100));

        // Either game-time byte clearing resumes the clock, without charging
        // the time spent paused to the duck. The gameplay master returns to 1.
        for cleared in [0, 1] {
            let mut resumed = g.clone();
            resumed.put_u8(game_time + cleared, 0);
            let master = mix_frame(&mut resumed).unwrap().unwrap();
            assert_eq!(master, 0.0);
            assert_eq!(resumed.u8(SOUND_STATE + 0x7b), Ok(0));
            assert_eq!(resumed.u32(SOUND_STATE + 0x80), Ok(5000));
            assert_eq!(resumed.f32(SOUND_STATE + DUCK_STATE + 4), Ok(0.5));
            let selection = Selection { range: 0, permutation: 0, chunk: 0 };
            let db = GuestLevels::new(&resumed)
                .channel_gain(master, TAG, selection, &source(0.0, -1.0), -3.0)
                .unwrap();
            // Source -1, draw -3 and permutation -2. At 10 units the
            // [3,45] weapon ramp times 3/10 is 1/4, another -12.0412 dB.
            for (distance, expected_mb) in [(2.0, -600), (10.0, -1804)] {
                let mb = millibels(db + distance_db([0.0, 0.0, distance], [3.0, 45.0], false));
                assert_eq!(mb, expected_mb);
            }
        }
    }

    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        for page in [TAG_ENTRIES.base, GLOBALS_TAG.base, SOUND_GLOBALS.base, GESTALT, CLASS_STATES] {
            g.map(page & !0xfff, 0x1000);
        }
        g.map(ENTRIES, 0x9000);
        g.put_u32(TAG_ENTRIES.base, ENTRIES)
            .put_u32(ENTRIES + 3 * 16 + 8, SOUND)
            .put_u32(ENTRIES + 7 * 16 + 8, CLASSES_TAG)
            .put_u32(GLOBALS_TAG.base, GLOBALS)
            .put_u32(GLOBALS + 0xc0, 1)
            .put_u32(GLOBALS + 0xc4, GLOBALS + 0x100)
            .put_u32(GLOBALS + 0x104, 7)
            .put_u32(CLASSES_TAG + 4, CLASSES)
            .put_u32(GESTALT, GESTALT_AT)
            .put_u32(GESTALT_AT + 0xc, SCALES)
            .put_u32(CLASS_STATES, STATES)
            .put_u32(SOUND_GLOBALS.base, SOUND_STATE)
            .put_u8(SOUND + 2, CLASS as u8)
            .put_u8(SOUND + 0xb, 2);
        let row = CLASSES + CLASS * CLASS_ROW;
        g.put_u32(row + 0x20, (-6.0f32).to_bits())
            .put_u32(row + 0x24, (-2.0f32).to_bits())
            .put_u32(SCALES + 2 * 20, (-1.0f32).to_bits())
            .put_u32(SCALES + 2 * 20 + 4, 0)
            .put_u32(STATES + CLASS * 16 + 4, (-3.0f32).to_bits())
            .put_u32(SOUND_STATE + DUCK_STATE, 1)
            .put_u32(SOUND_STATE + DUCK_STATE + 4, 0.5f32.to_bits())
            .put_u32(SOUND_STATE + DUCK_STATE + 8, u32::MAX);
        let duck = row + DUCKS + 16;
        g.put_u32(duck, (-10.0f32).to_bits()).put_u32(duck + 4, 1.0f32.to_bits());
        g
    }

    fn source(scale: f32, offset: f32) -> SourceParams {
        let mut s = SourceParams::default();
        s.0[1] = scale.to_bits();
        s.0[2] = offset.to_bits();
        s
    }

    #[test]
    fn it_reads_the_class_scale_row_state_and_duck_of_the_tag() {
        let g = guest();
        let levels = GuestLevels::new(&g);
        let i = levels.inputs(TAG, &source(0.25, -1.5)).unwrap();
        assert_eq!(i.class_bounds, [(-6.0f32).to_bits(), (-2.0f32).to_bits()]);
        assert_eq!(i.scale_bounds, [(-1.0f32).to_bits(), 0]);
        assert_eq!(i.class_level, (-3.0f32).to_bits());
        let d = i.ducking.unwrap();
        assert_eq!((d.current, d.previous), (1, -1));
        assert_eq!(d.current_row.level, (-10.0f32).to_bits());
        assert_eq!(d.previous_row, Duck::default());
        assert_eq!((i.scale, i.offset), (0.25f32.to_bits(), (-1.5f32).to_bits()));
    }

    #[test]
    fn a_class_flagged_bit_0_reads_no_ducking() {
        let mut g = guest();
        g.put_u8(STATES + CLASS * 16 + 0xc, 1);
        let levels = GuestLevels::new(&g);
        assert_eq!(levels.inputs(TAG, &source(0.0, 0.0)).unwrap().ducking, None);
    }

    #[test]
    fn the_level_adds_the_duck_class_level_and_offset_to_the_mix() {
        let g = guest();
        let levels = GuestLevels::new(&g);
        // Scale 0: the low bound, -1 + -6 = -7 dB; duck -10 * 0.5; class -3; offset -1.5.
        let level = levels.level(TAG, &source(0.0, -1.5));
        assert!((level - (-7.0 - 5.0 - 3.0 - 1.5)).abs() < 1e-4, "{level}");
        assert_eq!(levels.faults.get(), 0);
    }

    #[test]
    fn an_unmapped_tag_counts_a_fault_and_plays_at_the_floor() {
        let mut g = guest();
        g.put_u32(ENTRIES + 3 * 16 + 8, 0x0100_0000);
        let levels = GuestLevels::new(&g);
        assert_eq!(levels.level(TAG, &source(0.0, 0.0)), -64.0);
        assert_eq!(levels.faults.get(), 1);
    }
}
