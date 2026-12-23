//! The sky draw site and the shared texaccum resource.

use crate::GuestRead;
use crate::layout::object_nodes::{TEXACCUM_HEADER, TEXACCUM_TARGET, texaccum_bound};
/// The separate sky-model renderer, called by 0x0003ede0.
pub const SKY_INDEXED_RETURN: u32 = 0x0004_c97b;

/// The two views of the same texaccum resource. The layer-1 attachment
/// comes from 0x0001dcf0(1); engine texture 3 uses 0x0001dcc0(1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Texaccum {
    pub surface: Option<u32>,
    pub texture: u32,
    pub size: (u32, u32),
}

impl Texaccum {
    pub fn read(mem: &dyn GuestRead) -> Option<Self> {
        if !texaccum_bound(mem) {
            return None;
        }
        let w = mem.read_u32(TEXACCUM_TARGET + 0x80)?;
        let h = mem.read_u32(TEXACCUM_TARGET + 0x84)?;
        if w == 0 || h == 0 {
            return None;
        }
        Some(Self {
            surface: (mem.read_u32(TEXACCUM_TARGET + 0x78)? as i32 > 0)
                .then_some(TEXACCUM_TARGET + 0x18),
            texture: TEXACCUM_HEADER,
            size: (w, h),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Mem;

    #[test]
    fn texaccum_surface_is_distinct_from_its_sampled_header() {
        let mut mem = Mem::default();
        mem.w(TEXACCUM_TARGET + 0x88, 1);
        mem.w(TEXACCUM_TARGET + 0x94, 0);
        mem.w(TEXACCUM_TARGET + 0x80, 640);
        mem.w(TEXACCUM_TARGET + 0x84, 480);
        mem.w(TEXACCUM_TARGET + 0x78, 1);
        let target = Texaccum::read(&mem).unwrap();
        assert_eq!(target.size, (640, 480));
        assert_eq!(target.surface, Some(TEXACCUM_TARGET + 0x18));
        assert_eq!(target.texture, TEXACCUM_HEADER);
        mem.w(TEXACCUM_TARGET + 0x78, 0);
        assert_eq!(Texaccum::read(&mem).unwrap().surface, None);
        mem.w(TEXACCUM_TARGET + 0x94, 1 << 8);
        assert_eq!(Texaccum::read(&mem), None);
    }
}
