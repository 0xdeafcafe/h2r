//! The environment reverb: `0x21ece0`'s conversion of the listener's sound
//! environment into the `DSI3DL2LISTENER` the sound core sends with
//! `XAudioSetEffectData` (docs/rewrites/sim-sound/sound-instances.md,
//! "Environment reverb").
//!
//! Retail copies the environment's effect records into the sound globals
//! (`0x220790`: record `i` at `+0x2950 + 0x48 * i`, dirty byte at
//! `+0x2a08 + i`) and the per-frame effect update `0x21ee80` converts each
//! dirty one. `0x21ee80` is only called from `0x125b40` and `0x125d60`,
//! which are Rust bodies, so nothing converts them: the I3DL2 send (mix bin
//! 10) had no room to feed. [`environment`] is that conversion, run in the
//! frame service; the host applies it to its mixer's reverb.
//!
//! | Record field | `DSI3DL2LISTENER` word | Conversion (`0x21ece0`) |
//! |---|---|---|
//! | `+0x08` | `lRoom` | dB plus the wet level, `0x12aff0` over -64..0 dB, `* 6400 - 6400` mB |
//! | `+0x0c` | `lRoomHF` | the same |
//! | `+0x10`, `+0x14`, `+0x18` | rolloff, decay time, decay HF ratio | copied |
//! | `+0x1c` | `lReflections` | dB plus the wet level over -64..10 dB, `* 7400 - 6400` mB |
//! | `+0x20` | `flReflectionsDelay` | copied |
//! | `+0x24` | `lReverb` | dB plus the wet level over -64..20 dB, `* 8400 - 6400` mB |
//! | `+0x28` | `flReverbDelay` | copied |
//! | `+0x2c`, `+0x30` | diffusion, density | `* 100` (a fraction to percent) |
//! | `+0x34` | `flHFReference` | copied |
//!
//! The wet level is `0x2197f0` of the global at `0x468834` (1.0): its linear
//! gain in dB, `20 log10` clamped to -64..0.

use guest_layout::points;
use guest_layout::{GuestMemory, MemFault};

/// Sound globals `+0x2950`: the effect records, `0x48` bytes each.
pub const RECORDS: u32 = 0x2950;
pub const RECORD: u32 = 0x48;
/// Sound globals `+0x2a08`: the records' dirty bytes.
pub const DIRTY: u32 = 0x2a08;
/// `[0x468834]`: the wet level, a linear gain.
pub const WET_LEVEL: u32 = 0x0046_8834;
/// Effect 0 is the reverb: `0x44a250` lists the DSP effect indices of the
/// records, 9 (the image's `reverbIndex`) then 8.
pub const REVERB_EFFECT: u32 = 0;

/// `0x2197f0`: a linear gain to dB, clamped to -64..0 (`x <= 0` gives -64).
pub fn gain_db(linear: f32) -> f32 {
    if !(linear > 0.0) {
        return -64.0;
    }
    let db = (f64::from(linear.min(1.0)).log10() * 20.0) as f32;
    if -64.0 > db {
        -64.0
    } else if db > 0.0 {
        0.0
    } else {
        db
    }
}

/// `0x12aff0(value, 0, -64..max)` scaled as `0x21ece0` does: the fraction of
/// the dB range, clamped, times `span`, less 6400, truncated.
fn millibels(value: f32, max: f32, span: f32) -> i32 {
    let fraction = ((value + 64.0) / (max + 64.0)).clamp(0.0, 1.0);
    (fraction * span - 6400.0) as i32
}

/// The twelve dwords of the `DSI3DL2LISTENER` for an effect record's
/// dwords (`record[i]` is the dword at `+4 * i`, so `+0x08` is `[2]`) and a
/// wet level in dB.
pub fn words(record: &[u32; 14], wet_db: f32) -> [u32; 12] {
    let f = |i: usize| f32::from_bits(record[i]);
    [
        millibels(f(2) + wet_db, 0.0, 6400.0) as u32,
        millibels(f(3) + wet_db, 0.0, 6400.0) as u32,
        record[4],
        record[5],
        record[6],
        millibels(f(7) + wet_db, 10.0, 7400.0) as u32,
        record[8],
        millibels(f(9) + wet_db, 20.0, 8400.0) as u32,
        record[10],
        (f(11) * 100.0).to_bits(),
        (f(12) * 100.0).to_bits(),
        record[13],
    ]
}

/// The reverb record the sound globals hold, converted, when the environment
/// copy marked it dirty; `None` while no environment has set one.
pub fn environment(m: &dyn GuestMemory) -> Result<Option<[u32; 12]>, MemFault> {
    let globals = m.u32(points::SOUND_GLOBALS.base)?;
    if globals == 0 || m.u8(globals.wrapping_add(DIRTY + REVERB_EFFECT))? == 0 {
        return Ok(None);
    }
    let at = globals.wrapping_add(RECORDS + RECORD * REVERB_EFFECT);
    let mut record = [0u32; 14];
    for (i, word) in record.iter_mut().enumerate() {
        *word = m.u32(at.wrapping_add(4 * i as u32))?;
    }
    let wet = gain_db(f32::from_bits(m.u32(WET_LEVEL)?));
    Ok(Some(words(&record, wet)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const G: u32 = 0x0060_0000;

    fn record(fields: &[(usize, f32)]) -> [u32; 14] {
        let mut r = [0u32; 14];
        for &(i, v) in fields {
            r[i] = v.to_bits();
        }
        r
    }

    #[test]
    fn levels_are_the_clamped_db_fraction_of_the_range() {
        // -10 dB room: 54/64 of 6400 less 6400 = -1000 mB; -64 is the floor.
        let w = words(&record(&[(2, -10.0), (3, -64.0), (7, -27.0), (9, 20.0)]), 0.0);
        assert_eq!(w[0] as i32, -1000);
        assert_eq!(w[1] as i32, -6400);
        // Reflections span -64..10 over 7400: 37/74 of 7400 less 6400 = -2700.
        assert_eq!(w[5] as i32, -2700);
        // Reverb spans -64..20 over 8400: the top is +2000 mB.
        assert_eq!(w[7] as i32, 2000);
        // Past the top clamps; below the floor clamps.
        let w = words(&record(&[(2, 12.0), (7, 40.0), (9, -200.0)]), 0.0);
        assert_eq!((w[0] as i32, w[5] as i32, w[7] as i32), (0, 1000, -6400));
    }

    #[test]
    fn times_and_ratios_copy_and_fractions_become_percent() {
        let w = words(&record(&[(4, 1.5), (5, 2.5), (6, 0.5), (8, 0.007), (10, 0.011), (11, 0.9), (12, 0.25), (13, 5000.0)]), 0.0);
        let f = |i: usize| f32::from_bits(w[i]);
        assert_eq!((f(2), f(3), f(4), f(6), f(8), f(11)), (1.5, 2.5, 0.5, 0.007, 0.011, 5000.0));
        assert_eq!((f(9), f(10)), (90.0, 25.0));
    }

    #[test]
    fn the_wet_level_lowers_every_level_it_is_added_to() {
        assert_eq!(gain_db(1.0), 0.0);
        assert_eq!(gain_db(0.0), -64.0);
        assert!((gain_db(0.5) + 6.0206).abs() < 1e-3);
        let dry = words(&record(&[(2, -10.0)]), 0.0)[0] as i32;
        let wet = words(&record(&[(2, -10.0)]), gain_db(0.5))[0] as i32;
        assert_eq!(dry, -1000);
        assert_eq!(wet, -1602);
    }

    fn guest(dirty: bool) -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(points::SOUND_GLOBALS.base & !0xfff, 0x1000).map(WET_LEVEL & !0xfff, 0x1000).map(G, 0x4000);
        g.put_u32(points::SOUND_GLOBALS.base, G);
        g.put_f32(WET_LEVEL, 1.0);
        g.put_f32(G + RECORDS + 8, -10.0);
        g.put_u8(G + DIRTY, u8::from(dirty));
        g
    }

    #[test]
    fn only_a_dirty_record_is_converted() {
        assert_eq!(environment(&guest(false)).unwrap(), None);
        let w = environment(&guest(true)).unwrap().expect("dirty record");
        assert_eq!(w[0] as i32, -1000);
    }
}
