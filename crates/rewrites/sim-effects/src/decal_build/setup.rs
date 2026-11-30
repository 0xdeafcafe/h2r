//! `sprite_rect` `0x17cb00` (docs/rewrites/sim-effects/decal-builder-port.md, "The 18 functions"); lane B adds
//! `setup` and the overlap gate here.

use super::{DecalWorld, Fpu, TagData, Tuning, bitm, deca};

/// What `0x17cb00` writes through its two pointers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpriteRect {
    /// The sprite's texture rectangle: the four words at its `+8`, copied.
    pub rect: [u32; 4],
    /// The four extents of the quad, scaled by the radius over the tag's maximum sprite extent.
    pub extents: [u32; 4],
}

/// `0x17cb00 (edi: the deca tag; eax: rect out; stack: sequence s16, sprite s16, radius f32,
/// extents out) -> al`: the sprite `sprite` of sequence `sequence` of the tag's bitmap.
///
/// `None` (`al` 0) for no bitmap (`-1`), a sequence, sprite or image index not below its
/// count (signed, so a negative index passes), as retail reads them. Otherwise the extents are
/// `(-reg_x, rect_w - reg_x, -reg_y, rect_h - reg_y)` scaled in x by the image's width times
/// `radius / max_sprite_extent` and in y by its height times the same, times, when the tag's
/// flag bit 8 is set, the rectangle's aspect over the image's.
pub fn sprite_rect(
    fpu: &mut Fpu,
    t: &Tuning,
    world: &dyn DecalWorld,
    deca_tag: TagData,
    sequence: i16,
    sprite: i16,
    radius: u32,
) -> Option<SpriteRect> {
    let reference = world.read_u32(deca_tag.0.wrapping_add(deca::BITMAP));
    if reference == u32::MAX {
        return None;
    }
    let bitmap = world.tag_data(reference)?.0;
    let at = |base: u32, offset: u32| base.wrapping_add(offset);

    let sequence = i32::from(sequence);
    if sequence >= world.read_u32(at(bitmap, bitm::SEQUENCE_COUNT)) as i32 {
        return None;
    }
    let sequences = world.read_u32(at(bitmap, bitm::SEQUENCES));
    let sequence_at = at(
        sequences,
        (sequence as u32).wrapping_mul(bitm::SEQUENCE_SIZE),
    );

    let sprite = i32::from(sprite);
    if sprite >= world.read_u32(at(sequence_at, bitm::SPRITE_COUNT)) as i32 {
        return None;
    }
    let sprites = world.read_u32(at(sequence_at, bitm::SPRITES));
    let sprite_at = at(sprites, (sprite as u32).wrapping_shl(5));

    let image = i32::from(world.read_u16(sprite_at) as i16);
    if image >= world.read_u32(at(bitmap, bitm::IMAGE_COUNT)) as i32 {
        return None;
    }
    let images = world.read_u32(at(bitmap, bitm::IMAGES));
    let image_at = at(images, (image as u32).wrapping_mul(bitm::IMAGE_SIZE));

    let word = |offset: u32| world.read_u32(at(sprite_at, offset));
    let rect = [word(8), word(0xc), word(0x10), word(0x14)];
    let (reg_x, reg_y) = (word(0x18), word(0x1c));

    let width = i32::from(world.read_u16(at(image_at, 4)) as i16);
    let height = i32::from(world.read_u16(at(image_at, 6)) as i16);
    let cvt = |v: i32| (v as f32).to_bits();

    // The bitmap's own aspect against the sprite rectangle's, when the tag asks for it.
    let mut aspect = t.unit;
    if world.read_u8(at(deca_tag.0, 1)) & 1 != 0 {
        let w = fpu.sub(rect[1], rect[0]);
        let h = fpu.sub(rect[3], rect[2]);
        let rect_aspect = fpu.div(w, h);
        let image_aspect = fpu.div(cvt(height), cvt(width));
        aspect = fpu.mul(rect_aspect, image_aspect);
    }

    let max_extent = world.read_u32(at(deca_tag.0, deca::MAX_SPRITE_EXTENT));
    let scale = fpu.div(radius, max_extent);
    let sx = fpu.mul(cvt(width), scale);
    let sy = fpu.mul(cvt(height), scale);
    let sy = fpu.mul(sy, aspect);

    let e0 = {
        let v = fpu.sub(t.zero, reg_x);
        fpu.mul(v, sx)
    };
    let e1 = {
        let v = fpu.sub(rect[1], reg_x);
        let v = fpu.sub(v, rect[0]);
        fpu.mul(v, sx)
    };
    let e2 = {
        let v = fpu.sub(t.zero, reg_y);
        fpu.mul(v, sy)
    };
    let e3 = {
        let v = fpu.sub(rect[3], reg_y);
        let v = fpu.sub(v, rect[2]);
        fpu.mul(v, sy)
    };
    Some(SpriteRect {
        rect,
        extents: [e0, e1, e2, e3],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decal_build::{Bsp, BspEdge, BspSurface, CallerWords, GameTime};

    /// A flat guest: tag table at 0x1000, a `deca` at 0x2000, its `bitm` at 0x3000.
    struct Guest(Vec<u8>);

    impl Guest {
        fn set32(&mut self, at: u32, v: u32) {
            self.0[at as usize..at as usize + 4].copy_from_slice(&v.to_le_bytes());
        }
        fn setf(&mut self, at: u32, v: f32) {
            self.set32(at, v.to_bits());
        }
        fn set16(&mut self, at: u32, v: u16) {
            self.0[at as usize..at as usize + 2].copy_from_slice(&v.to_le_bytes());
        }

        /// One image `width` by `height`; one sequence of two sprites, sprite 0 on it with
        /// rectangle (0, .5, 0, .25) and registration (.25, .125); a radius of 2 over a
        /// maximum extent of 4.
        fn new(width: i16, height: i16, aspect_flag: bool) -> Self {
            let mut g = Guest(vec![0; 0x4000]);
            // The tag table: reference 3 is the bitmap at 0x3000.
            g.set32(0x1000 + 3 * 16 + 8, 0x3000);
            g.set32(0x2000 + deca::BITMAP, 3);
            g.0[0x2001] = aspect_flag as u8;
            g.setf(0x2000 + deca::MAX_SPRITE_EXTENT, 4.0);
            g.set32(0x3000 + bitm::SEQUENCE_COUNT, 2);
            g.set32(0x3000 + bitm::SEQUENCES, 0x3100);
            g.set32(0x3000 + bitm::IMAGE_COUNT, 1);
            g.set32(0x3000 + bitm::IMAGES, 0x3400);
            // Sequence 0 at 0x3100: two sprites at 0x3200. Sequence 1 has none.
            g.set32(0x3100 + bitm::SPRITE_COUNT, 2);
            g.set32(0x3100 + bitm::SPRITES, 0x3200);
            g.set32(0x3100 + 0x3c + bitm::SPRITE_COUNT, 0);
            g.set16(0x3200, 0);
            for (i, v) in [0.0f32, 0.5, 0.0, 0.25, 0.25, 0.125]
                .into_iter()
                .enumerate()
            {
                g.setf(0x3200 + 8 + 4 * i as u32, v);
            }
            g.set16(0x3400 + 4, width as u16);
            g.set16(0x3400 + 6, height as u16);
            g
        }
    }

    impl DecalWorld for Guest {
        fn tag_data(&self, reference: u32) -> Option<TagData> {
            Some(TagData(
                self.read_u32(0x1000 + ((reference & 0xffff) << 4) + 8),
            ))
        }
        fn read_u8(&self, addr: u32) -> u8 {
            self.0[addr as usize]
        }
        fn read_u16(&self, addr: u32) -> u16 {
            u16::from_le_bytes(self.0[addr as usize..addr as usize + 2].try_into().unwrap())
        }
        fn read_u32(&self, addr: u32) -> u32 {
            u32::from_le_bytes(self.0[addr as usize..addr as usize + 4].try_into().unwrap())
        }
        fn bsp_surface(&self, _: Bsp, _: u32) -> BspSurface {
            unreachable!()
        }
        fn bsp_edge(&self, _: Bsp, _: u32) -> BspEdge {
            unreachable!()
        }
        fn bsp_vertex(&self, _: Bsp, _: u32) -> [u32; 3] {
            unreachable!()
        }
        fn plane(&self, _: Bsp, _: i32) -> [u32; 4] {
            unreachable!()
        }
        fn sphere_reaches(&self, _: Bsp, _: u32, _: [u32; 3], _: u32) -> bool {
            unreachable!()
        }
        fn game_time(&self) -> GameTime {
            unreachable!()
        }
        fn caller_words(&self) -> CallerWords {
            unreachable!()
        }
        fn shade(&self, _: [u32; 3]) -> [u32; 3] {
            unreachable!()
        }
    }

    fn rect(g: &Guest, seq: i16, sprite: i16) -> Option<SpriteRect> {
        sprite_rect(
            &mut Fpu::retail(),
            &Tuning::RETAIL,
            g,
            TagData(0x2000),
            seq,
            sprite,
            2.0f32.to_bits(),
        )
    }

    fn floats(w: [u32; 4]) -> [f32; 4] {
        w.map(f32::from_bits)
    }

    #[test]
    fn the_extents_are_the_sprite_scaled_by_the_images_size_and_the_radius() {
        let g = Guest::new(64, 32, false);
        let r = rect(&g, 0, 0).unwrap();
        assert_eq!(floats(r.rect), [0.0, 0.5, 0.0, 0.25]);
        // Radius 2 over a maximum extent of 4: a scale of .5, so 32 by 16 pixels.
        assert_eq!(floats(r.extents), [-8.0, 8.0, -2.0, 2.0]);
    }

    #[test]
    fn the_bitmap_aspect_flag_stretches_y_by_the_rectangles_aspect() {
        // A 64 by 64 image, a rectangle twice as wide as it is tall: y doubled.
        let g = Guest::new(64, 64, true);
        let r = rect(&g, 0, 0).unwrap();
        assert_eq!(floats(r.extents), [-8.0, 8.0, -8.0, 8.0]);
        let g = Guest::new(64, 64, false);
        assert_eq!(
            floats(rect(&g, 0, 0).unwrap().extents),
            [-8.0, 8.0, -4.0, 4.0]
        );
    }

    #[test]
    fn a_missing_bitmap_or_an_index_out_of_range_refuses() {
        let mut g = Guest::new(64, 32, false);
        assert!(
            rect(&g, 0, 1).is_some(),
            "sprite 1 is below the count, whatever it holds"
        );
        assert!(rect(&g, 0, 2).is_none(), "two sprites");
        assert!(rect(&g, 2, 0).is_none(), "two sequences");
        assert!(rect(&g, 1, 0).is_none(), "sequence 1 has no sprites");
        // The comparisons are signed: a negative index passes the count test and reads before
        // the table, as retail does.
        assert!(rect(&g, 0, -1).is_some());
        g.set16(0x3200, 1);
        assert!(rect(&g, 0, 0).is_none(), "image 1 of 1");
        g.set32(0x2000 + deca::BITMAP, u32::MAX);
        assert!(rect(&g, 0, 0).is_none(), "no bitmap");
    }
}
