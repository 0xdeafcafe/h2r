//! The lens `0x0002fb70` reads, through the extraction's reader. The view
//! records and the projection are `engine::view_records` and
//! `engine::view_projection`; this reads the lens globals for callers that
//! hold a [`GuestRead`] and not guest memory (the menu's model widgets,
//! `crate::ui::UiModel::with_lens`).

use engine::view_projection::{Lens, guest as lens};

use super::read::{at, f32_at, ptr_at, required, u8_at, u16_at, u32_at};
use super::Decline;
use crate::GuestRead;

/// The lens globals `engine::view_projection::terms` takes.
pub fn read_lens(mem: &dyn GuestRead) -> Result<Lens, Decline> {
    let f32_read = |addr: u32| required!(f32_at, mem, addr);
    let override_lens = match ptr_at(mem, lens::CAMERA_OVERRIDE) {
        Some(o) => {
            required!(u8_at, mem, at(o, 1).ok_or(Decline::Layout)?)? != 0
                && required!(u16_at, mem, at(o, 2).ok_or(Decline::Layout)?)? != u16::MAX
                && required!(u32_at, mem, at(o, 8).ok_or(Decline::Layout)?)? == 3
        }
        None => false,
    };
    let display_flag = match ptr_at(mem, lens::DISPLAY) {
        Some(d) => required!(u8_at, mem, at(d, 5).ok_or(Decline::Layout)?)? != 0,
        None => false,
    };
    Ok(Lens {
        extent_min: f32_read(lens::EXTENT_MIN)?,
        one: f32_read(lens::ONE)?,
        half: f32_read(lens::HALF)?,
        offset_scale: f32_read(lens::OFFSET_SCALE)?,
        anamorphic: f32_read(lens::ANAMORPHIC)?,
        anamorphic_tan: f32_read(lens::ANAMORPHIC_TAN)?,
        widescreen: required!(u8_at, mem, lens::WIDESCREEN)? != 0,
        display_flag,
        override_lens,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Mem;

    fn f(v: f32) -> u32 {
        v.to_bits()
    }

    /// The lens globals as the guest holds them: the override's own test
    /// (byte `+1`, word `+2`, kind `+8`), the display flag and the
    /// widescreen byte.
    #[test]
    fn the_lens_reads_the_globals_the_projection_takes() {
        let mut m = Mem::default();
        for (addr, v) in [
            (lens::EXTENT_MIN, f(-1.0)),
            (lens::ONE, f(1.0)),
            (lens::HALF, f(0.5)),
            (lens::OFFSET_SCALE, f(1.0)),
            (lens::ANAMORPHIC, f(4.0 / 3.0)),
            (lens::ANAMORPHIC_TAN, f(2.0)),
            (lens::CAMERA_OVERRIDE, 0),
            (lens::DISPLAY, 0),
            (lens::WIDESCREEN & !3, 1 << ((lens::WIDESCREEN & 3) * 8)),
        ] {
            m.w(addr, v);
        }
        let k = read_lens(&m).unwrap();
        assert_eq!((k.extent_min, k.one, k.half, k.offset_scale), (-1.0, 1.0, 0.5, 1.0));
        assert_eq!((k.anamorphic, k.anamorphic_tan), (4.0 / 3.0, 2.0));
        assert!(k.widescreen && !k.display_flag && !k.override_lens);

        // The display settings' byte `+5` is the flag.
        m.w(lens::DISPLAY, 0x7000);
        m.w(0x7004, 1 << 8);
        assert!(read_lens(&m).unwrap().display_flag);

        // A set byte `+1`, a word `+2` not `0xffff` and a kind `+8` of 3.
        m.w(lens::CAMERA_OVERRIDE, 0x7100);
        m.w(0x7100, 1 << 8);
        m.w(0x7108, 3);
        assert!(read_lens(&m).unwrap().override_lens);
        m.w(0x7100, 1 << 8 | 0xffff << 16);
        assert!(!read_lens(&m).unwrap().override_lens, "a word of 0xffff skips");
        m.w(0x7100, 1 << 8 | 7 << 16);
        assert!(read_lens(&m).unwrap().override_lens);
    }
}
