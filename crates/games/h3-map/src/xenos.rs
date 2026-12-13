//! Xenos 2D tiled surfaces: where a block (or texel) of a Halo 3 texture sits
//! in memory, and the layout of a texture's mip chain.
//!
//! The Xbox 360's GPU stores a 2D texture in 32 x 32 block tiles. A block is
//! one texel of an uncompressed format or one 4 x 4 block of a compressed one.
//! [`tiled_offset`] is the byte offset of a block in a surface of a given
//! pitch; [`untile`] and [`tile`] move a whole surface between that order and
//! plain rows. The mip chain ([`plan_levels`]) is the other half of the layout:
//! each level is its own tiled surface, and the small levels share one tile
//! (the mip tail). `docs/games/h3/bitmaps.md` has the evidence for each rule.
//!
//! The maths is written from the layout, checked against the owner's disc by
//! decoding every Guardian bitmap; no code of any other project is used.

/// Block rows and columns in a tile.
pub const TILE: u32 = 32;

/// Surfaces smaller than this many bytes still take this many: a level's
/// footprint is rounded up to 4 KiB.
pub const SURFACE_ALIGN: usize = 4096;

/// `v` rounded up to a multiple of `to` (a power of two).
pub fn align(v: u32, to: u32) -> u32 {
    (v + to - 1) & !(to - 1)
}

/// The byte offset of block `(x, y)` in a tiled surface `pitch` blocks wide
/// (a multiple of 32), for blocks of `1 << log2_bpb` bytes.
///
/// A tile of 32 x 32 blocks is split in 8 x 16 block groups; the bits of
/// `x` and `y` that pick the group are mixed into address bits 6 to 8 and 11,
/// so the 64 bytes of a row of eight blocks stay together. Tiles are in rows of
/// `pitch / 32`.
pub fn tiled_offset(x: u32, y: u32, pitch: u32, log2_bpb: u32) -> usize {
    let macro_ = ((x >> 5) + (y >> 5) * (pitch >> 5)) << (log2_bpb + 7);
    let micro = ((x & 7) + ((y & 0xe) << 2)) << log2_bpb;
    let offset = macro_ + ((micro & !0xf) << 1) + (micro & 0xf) + ((y & 1) << 4);
    (((offset & !0x1ff) << 3)
        + ((y & 16) << 7)
        + ((offset & 0x1c0) << 2)
        + (((((y & 8) >> 2) + (x >> 3)) & 3) << 6)
        + (offset & 0x3f)) as usize
}

/// The bytes a tiled surface of `width_blocks` x `height_blocks` blocks
/// occupies: pitch and height rounded up to whole tiles.
pub fn surface_bytes(pitch: u32, height_blocks: u32, bpb: usize) -> usize {
    (pitch as usize * align(height_blocks, TILE) as usize * bpb).next_multiple_of(SURFACE_ALIGN)
}

/// Reads a `width` x `height` block image out of a tiled surface of `pitch`
/// blocks starting `base` bytes into `src`, its first block at block `origin`
/// of the surface. Rows come out tight. `None` if `src` is too short for any
/// block.
pub fn untile(src: &[u8], base: usize, origin: (u32, u32), width: u32, height: u32, pitch: u32, bpb: usize) -> Option<Vec<u8>> {
    let log2 = bpb.trailing_zeros();
    debug_assert!(bpb.is_power_of_two());
    let mut out = Vec::with_capacity(width as usize * height as usize * bpb);
    for y in 0..height {
        for x in 0..width {
            let at = base.checked_add(tiled_offset(origin.0 + x, origin.1 + y, pitch, log2))?;
            out.extend_from_slice(src.get(at..at.checked_add(bpb)?)?);
        }
    }
    Some(out)
}

/// The inverse of [`untile`]: writes `rows` (tight rows of `width` blocks) into
/// `dst` with the first block at block `at` of the surface. `dst` must cover
/// the surface.
pub fn tile(dst: &mut [u8], base: usize, at: (u32, u32), width: u32, pitch: u32, bpb: usize, rows: &[u8]) {
    let log2 = bpb.trailing_zeros();
    for (i, block) in rows.chunks_exact(bpb).enumerate() {
        let (x, y) = (i as u32 % width, i as u32 / width);
        let o = base + tiled_offset(at.0 + x, at.1 + y, pitch, log2);
        dst[o..o + bpb].copy_from_slice(block);
    }
}

/// The packed-mip rule's threshold: the level at which a texture's levels
/// start to share a tile, for one dimension of the base level in texels.
fn packed_from(texels: u32) -> u32 {
    if texels <= 16 { 0 } else { (texels - 1).ilog2() + 1 - 4 }
}

/// How the format counts its blocks: `(block width in texels, bytes per block)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    /// Texels per block edge (4 for compressed formats, else 1).
    pub block: u32,
    /// Bytes per block.
    pub bytes: usize,
}

/// Where a level's blocks are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LevelPlan {
    /// The level, 0 the base.
    pub level: u32,
    /// Its width in texels.
    pub width: u32,
    /// Its height in texels.
    pub height: u32,
    /// The offset of its surface from the start of the chain.
    pub offset: usize,
    /// The surface's pitch in blocks.
    pub pitch: u32,
    /// The block of the surface its first block is at: `(0, 0)` for a level
    /// with a surface of its own, an offset into the mip tail's tile for a
    /// packed one.
    pub at: (u32, u32),
    /// Whether the level is in the mip tail.
    pub packed: bool,
}

impl LevelPlan {
    /// The level's width in blocks.
    pub fn blocks_wide(&self, shape: Shape) -> u32 {
        self.width.div_ceil(shape.block)
    }

    /// The level's height in blocks.
    pub fn blocks_high(&self, shape: Shape) -> u32 {
        self.height.div_ceil(shape.block)
    }
}

/// Mip tail levels this reader places: the first three of the tail. Their
/// positions are checked on the disc; the smaller ones are not read.
pub const TAIL_LEVELS: u32 = 3;

/// The levels of a texture's chain from level `first` to `mip_count` (the
/// number of levels below the base) that this reader can place, with their
/// offsets from the start of the chain, which is the base level for
/// `first == 0` and level 1 for `first == 1`.
///
/// - A level has a surface of its own, pitch and height rounded up to whole
///   tiles (for a level below the base, first to the next power of two), until
///   the packed level, `min(from(width), from(height))`, where `from(n)` is 0
///   for `n <= 16` and `log2(n) - 4` rounded up above. From there the levels
///   share one tile, in a surface of the first packed level's pitch: the
///   `i`-th packed level starts at 16 >> i texels along y when the
///   power-of-two width exceeds the power-of-two height, along x otherwise.
/// - A texture with no mip levels is one plain surface: nothing is packed.
/// - Only the first [`TAIL_LEVELS`] packed levels are returned: the smaller
///   ones sit at positions the disc does not settle.
pub fn plan_levels(shape: Shape, width: u32, height: u32, mip_count: u32, first: u32) -> Vec<LevelPlan> {
    let packed_at = if mip_count == 0 { u32::MAX } else { packed_from(width).min(packed_from(height)) };
    let wide = width.next_power_of_two() > height.next_power_of_two();
    let mut out = Vec::new();
    let mut offset = 0usize;
    let mut tail: Option<(usize, u32)> = None;
    for level in first..=mip_count {
        let (w, h) = ((width >> level).max(1), (height >> level).max(1));
        let (bw, bh) = (w.div_ceil(shape.block), h.div_ceil(shape.block));
        let (pw, ph) = if level == 0 {
            (align(bw, TILE), align(bh, TILE))
        } else {
            (align(bw.next_power_of_two(), TILE), align(bh.next_power_of_two(), TILE))
        };
        if level >= packed_at {
            let (base, pitch) = *tail.get_or_insert_with(|| {
                let t = (offset, pw);
                offset += surface_bytes(pw, TILE, shape.bytes);
                t
            });
            let index = level - packed_at;
            if index >= TAIL_LEVELS {
                break;
            }
            let along = (16u32 >> index) / shape.block;
            let at = if wide { (0, along) } else { (along, 0) };
            out.push(LevelPlan { level, width: w, height: h, offset: base, pitch, at, packed: true });
        } else {
            out.push(LevelPlan { level, width: w, height: h, offset, pitch: pw, at: (0, 0), packed: false });
            offset += surface_bytes(pw, ph, shape.bytes);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Offsets of blocks of 1, 2, 4, 8 and 16 bytes, for pitch 64, as the
    /// maths gives them (and as the disc's textures decode: see the doc).
    #[test]
    fn known_offsets() {
        let at = [(0, 0), (1, 0), (8, 0), (0, 1), (0, 2), (0, 8), (0, 16), (31, 31), (32, 0), (0, 32), (33, 35), (63, 31)];
        let want: [[usize; 12]; 5] = [
            [0, 1, 64, 16, 8, 384, 2048, 2431, 512, 1024, 1561, 2943],
            [0, 2, 64, 16, 32, 640, 2048, 2942, 1024, 4096, 5170, 3966],
            [0, 4, 64, 16, 256, 1152, 2048, 3964, 4096, 8192, 12564, 8060],
            [0, 8, 64, 16, 512, 4224, 2048, 8056, 8192, 16384, 25112, 16248],
            [0, 32, 64, 16, 1024, 8320, 2048, 16240, 16384, 32768, 50224, 32624],
        ];
        for (log2, row) in want.iter().enumerate() {
            for (&(x, y), &w) in at.iter().zip(row) {
                assert_eq!(tiled_offset(x, y, 64, log2 as u32), w, "log2 {log2} block ({x},{y})");
            }
        }
    }

    /// No two blocks of a surface share bytes, and 16-byte blocks of one tile
    /// fill exactly its 16 KiB.
    #[test]
    fn offsets_do_not_collide() {
        for log2 in 0..5u32 {
            let bpb = 1usize << log2;
            let mut seen = std::collections::HashSet::new();
            for y in 0..64 {
                for x in 0..64 {
                    let o = tiled_offset(x, y, 64, log2);
                    assert!(seen.insert(o), "log2 {log2}: ({x},{y}) collides");
                    assert!(o + bpb <= surface_bytes(64, 64, bpb), "log2 {log2}: ({x},{y}) outside the surface");
                }
            }
        }
        let tile: std::collections::BTreeSet<usize> = (0..32).flat_map(|y| (0..32).map(move |x| tiled_offset(x, y, 32, 4))).collect();
        assert_eq!(*tile.iter().next_back().unwrap(), 32 * 32 * 16 - 16);
        assert_eq!(tile.len(), 1024);
    }

    /// Tiling then untiling returns the rows, for every block size and for
    /// images that are not a multiple of a tile.
    #[test]
    fn tile_then_untile_round_trips() {
        for log2 in 0..5u32 {
            let bpb = 1usize << log2;
            for &(w, h) in &[(1u32, 1u32), (7, 5), (32, 32), (33, 17), (70, 40), (5, 90)] {
                let pitch = align(w, TILE);
                let rows: Vec<u8> = (0..w as usize * h as usize * bpb).map(|i| (i * 31 + i / 7) as u8).collect();
                let mut surface = vec![0u8; surface_bytes(pitch, h, bpb)];
                tile(&mut surface, 0, (0, 0), w, pitch, bpb, &rows);
                assert_eq!(untile(&surface, 0, (0, 0), w, h, pitch, bpb).unwrap(), rows, "{w}x{h} at {bpb} bytes");
            }
        }
    }

    /// A short buffer is `None`, not a panic or a zero fill.
    #[test]
    fn untile_refuses_a_short_surface() {
        assert!(untile(&[0u8; 100], 0, (0, 0), 32, 32, 32, 4).is_none());
        assert!(untile(&[0u8; 100], usize::MAX - 2, (0, 0), 1, 1, 32, 4).is_none());
    }

    const DXT: Shape = Shape { block: 4, bytes: 8 };
    const TEXEL: Shape = Shape { block: 1, bytes: 2 };

    /// A chain with no mips is one plain surface, even a thin or tiny one.
    #[test]
    fn a_single_level_is_plain() {
        for &(w, h) in &[(1u32, 1u32), (8, 8), (256, 4), (4, 256)] {
            let p = plan_levels(TEXEL, w, h, 0, 0);
            assert_eq!(p.len(), 1);
            assert!(!p[0].packed && p[0].at == (0, 0) && p[0].offset == 0, "{w}x{h}");
        }
    }

    /// 512 x 1024 DXT1, the base kept elsewhere: levels 1 to 4 have surfaces,
    /// 16 x 32 is the first packed level at x = 16 texels (4 blocks), then 8
    /// texels, then 4.
    #[test]
    fn a_tall_chain_packs_from_sixteen_wide() {
        let p = plan_levels(DXT, 512, 1024, 10, 1);
        let plain: Vec<_> = p.iter().filter(|l| !l.packed).map(|l| (l.level, l.offset)).collect();
        // 64x128 blocks 0x10000, 32x64 0x4000, 16x32 -> 32x32 tiles 0x2000 each.
        assert_eq!(plain, [(1, 0), (2, 0x10000), (3, 0x14000), (4, 0x16000)]);
        let tail: Vec<_> = p.iter().filter(|l| l.packed).map(|l| (l.level, l.offset, l.at)).collect();
        assert_eq!(tail, [(5, 0x18000, (4, 0)), (6, 0x18000, (2, 0)), (7, 0x18000, (1, 0))]);
    }

    /// A wide texture packs along y.
    #[test]
    fn a_wide_chain_packs_along_y() {
        let p = plan_levels(DXT, 512, 256, 9, 1);
        let tail: Vec<_> = p.iter().filter(|l| l.packed).map(|l| (l.level, l.at)).collect();
        assert_eq!(tail, [(4, (0, 4)), (5, (0, 2)), (6, (0, 1))]);
    }

    /// The first packed surface of each CTX1 chain ends exactly at the
    /// last occupied block. Raw dimensions would put that block past the end.
    #[test]
    fn packed_axis_uses_power_of_two_extents() {
        for (width, height, mips, end) in [(512, 318, 9, 0xe330), (512, 384, 9, 0xe330), (128, 107, 7, 0x4340)] {
            let levels = plan_levels(DXT, width, height, mips, 1);
            let tail: Vec<_> = levels.iter().filter(|p| p.packed).collect();
            assert_eq!(tail.iter().map(|p| p.at).collect::<Vec<_>>(), [(4, 0), (2, 0), (1, 0)]);
            let p = tail[0];
            let read = |size| untile(&vec![0; size], p.offset, p.at, p.blocks_wide(DXT), p.blocks_high(DXT), p.pitch, DXT.bytes);
            assert!(read(end).is_some(), "{width} x {height}");
            assert!(read(end - 1).is_none(), "{width} x {height}");
        }
    }

    /// A thin texture with mips is packed from level 0: its base is in the tail.
    #[test]
    fn a_thin_chain_with_mips_starts_in_the_tail() {
        let p = plan_levels(DXT, 256, 4, 6, 0);
        assert!(p[0].packed && p[0].level == 0 && p[0].at == (0, 4));
        assert_eq!(p[0].pitch, 64);
    }

    /// Levels below the base round their surface up to powers of two: a
    /// 768-wide texture's 384-wide level has a 128-block pitch.
    #[test]
    fn mip_pitches_are_powers_of_two() {
        let p = plan_levels(DXT, 768, 768, 9, 0);
        assert_eq!(p[0].pitch, 192);
        assert_eq!(p[1].pitch, 128);
        assert_eq!(p[2].pitch, 64);
    }

    #[test]
    fn packed_from_thresholds() {
        assert_eq!([packed_from(1), packed_from(16), packed_from(17), packed_from(32), packed_from(33), packed_from(512), packed_from(1024)], [0, 0, 1, 1, 2, 5, 6]);
    }
}
