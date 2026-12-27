//! A level's baked light in another colour
//! (docs/apps/studio/design/skybox.md, "The level's light").
//!
//! A lightmap's pages hold numbers of colours, and the colours are in its
//! palettes; what has no page has a colour a corner, in the lightmap's
//! buckets; and moving things ask its probes. All of them are found with
//! where each is, so a build writes others over them where they lie. No
//! light is traced: shadows stay where they were baked.

use map::{RawPointer, ResourceFile, TagId};

use crate::bytes::u32_at;
use crate::geometry::{RawSource, TagView};
use crate::lighting::LightmapLighting;
use crate::structure::{LightmapGroup, load_bucket};
use crate::{Error, Result};

/// Where bytes of a lightmap are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    /// So far into the tag.
    Tag(u32),
    /// So far into the map's file.
    File(u32),
}

/// Every colour of the light baked for a level.
#[derive(Clone, Debug, Default)]
pub struct Baked {
    palettes: Vec<(At, [u32; 256])>,
    /// Colours a corner: where they are, bytes each and which byte is red.
    corners: Vec<(At, usize, bool, Vec<u8>)>,
    probes: Vec<(At, [[f32; 9]; 3])>,
}

/// A probe's coefficients in its bytes, a run for each of red, green and
/// blue.
const COEFFICIENTS: usize = 0xc;
const PROBE: usize = 0xdc;

impl Baked {
    /// The colours of the lightmap in `view`. Raw blocks another file holds
    /// are refused: a level's own are in its map.
    pub fn read(tag: TagId, view: &TagView<'_>, raw: &mut dyn RawSource) -> Result<Baked> {
        let light = LightmapLighting::decode(tag, view)?;
        let mut out = Baked::default();
        for (group, probes) in light.linkage.groups.iter().zip(&light.probes) {
            let place = |pair: usize| {
                let address = u32_at(&group.raw, pair + 4);
                address.checked_sub(view.address()).ok_or(Error::Invalid("a lightmap's array is before it"))
            };

            if !group.palettes.is_empty() {
                let from = place(0x8)?;
                let each = group.palettes.iter().enumerate();
                out.palettes.extend(each.map(|(n, p)| (At::Tag(from + n as u32 * 0x400), *p)));
            }
            if !probes.is_empty() {
                let from = place(0x38)?;
                let each = probes.iter().enumerate();
                out.probes
                    .extend(each.map(|(n, p)| (At::Tag(from + (n * PROBE + COEFFICIENTS) as u32), p.coefficients)));
            }
            out.corners(group, raw)?;
        }
        Ok(out)
    }

    fn corners(&mut self, group: &LightmapGroup, raw: &mut dyn RawSource) -> Result<()> {
        for bucket in &group.buckets {
            let Some(RawPointer { file, offset }) = bucket.block.block else { continue };
            let Some(section) = load_bucket(bucket, raw)? else { continue };
            for stream in &section.vertex_buffers {
                let (stride, red_first) = match stream.type_id {
                    0x2e => (4, false),
                    0x2f => (3, true),
                    _ => continue,
                };
                if usize::from(stream.stride) != stride {
                    return Err(Error::Invalid("lighting stream stride/size mismatch"));
                }
                if file != ResourceFile::Local {
                    return Err(Error::Invalid("a level's baked light is in another file"));
                }
                let at = At::File(offset + section.place(stream).start as u32);
                self.corners.push((at, stride, red_first, section.data(stream).to_vec()));
            }
        }
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.palettes.is_empty() && self.corners.is_empty() && self.probes.is_empty()
    }

    /// Every colour of the pages, or of the corners of a level with none.
    fn colours(&self) -> Vec<[f32; 3]> {
        let word = |c: &u32| {
            let [b, g, r, _] = c.to_le_bytes();
            [r, g, b].map(|v| f32::from(v) / 255.0)
        };
        if !self.palettes.is_empty() {
            return self.palettes.iter().flat_map(|(_, p)| p.iter().map(word)).collect();
        }
        let mut out = Vec::new();
        for (_, stride, red_first, bytes) in &self.corners {
            out.extend(bytes.chunks_exact(*stride).map(|b| {
                let [x, y, z] = [b[0], b[1], b[2]].map(|v| f32::from(v) / 255.0);
                if *red_first { [x, y, z] } else { [z, y, x] }
            }));
        }
        out
    }

    /// The colour of the open ground: the mean of what is brighter than nine
    /// in ten of its colours and dimmer than the last one in fifty, which is
    /// lamps. None for a level that is dark.
    pub fn open_ground(&self) -> Option<[f32; 3]> {
        let luma = |c: &[f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        let mut all = self.colours();
        // A palette is filled up with black.
        all.retain(|c| luma(c) > 0.0);
        all.sort_by(|a, b| luma(a).total_cmp(&luma(b)));
        let (from, to) = (all.len() * 9 / 10, (all.len() * 98).div_ceil(100));
        let some = all.get(from..to).filter(|s| !s.is_empty())?;
        let sum = some.iter().fold([0.0; 3], |s, c| [s[0] + c[0], s[1] + c[1], s[2] + c[2]]);
        Some(sum.map(|v| v / some.len() as f32))
    }

    /// What to write, and where, for each colour to be `by` times what it
    /// is.
    pub fn times(&self, by: [f32; 3]) -> Vec<(At, Vec<u8>)> {
        let scaled = |v: u8, by: f32| (f32::from(v) * by + 0.5).clamp(0.0, 255.0) as u8;
        let mut out = Vec::with_capacity(self.palettes.len() + self.corners.len() + self.probes.len());
        for (at, palette) in &self.palettes {
            let bytes = palette.iter().flat_map(|c| {
                let [b, g, r, a] = c.to_le_bytes();
                [scaled(b, by[2]), scaled(g, by[1]), scaled(r, by[0]), a]
            });
            out.push((*at, bytes.collect()));
        }
        for (at, stride, red_first, bytes) in &self.corners {
            let mut bytes = bytes.clone();
            for corner in bytes.chunks_exact_mut(*stride) {
                for (n, v) in corner.iter_mut().take(3).enumerate() {
                    *v = scaled(*v, by[if *red_first { n } else { 2 - n }]);
                }
            }
            out.push((*at, bytes));
        }
        for (at, probe) in &self.probes {
            let channels = probe.iter().zip(by);
            out.push((*at, channels.flat_map(|(c, by)| c.iter().flat_map(move |v| (v * by).to_le_bytes())).collect()));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u32 = 0x8000_0000;
    const GROUP: usize = 0x104;
    const PALETTE: usize = 0x200;
    const CORNERS: usize = 0x620;
    const RESOURCES: usize = 0x680;
    const PROBES: usize = 0x700;
    /// Where the bucket's block is in the file.
    const BLOCK: u32 = 0x4000;

    fn put(p: &mut [u8], at: usize, v: u32) {
        p[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn array(p: &mut [u8], pair: usize, count: u32, at: usize) {
        put(p, pair, count);
        put(p, pair + 4, BASE + at as u32);
    }

    /// One bucket's block: a descriptor and `colours`, three bytes each.
    fn block(colours: &[u8]) -> (Vec<u8>, Vec<[u32; 4]>) {
        let mut descriptor = vec![0u8; 0x20];
        descriptor[..2].copy_from_slice(&[0x2f, 3]);
        let (mut area, mut resources) = (Vec::new(), Vec::new());
        for (kind, secondary, bytes) in [(0u32, 0x20u32, &descriptor[..]), (2, 0, colours)] {
            area.extend(b"crsr");
            resources.push([kind | 2 << 8, secondary << 16, bytes.len() as u32, area.len() as u32]);
            area.extend(bytes);
        }
        let mut out = b"hklb".to_vec();
        out.extend((area.len() as u32).to_le_bytes());
        out.extend(1u32.to_le_bytes());
        out.extend(0u32.to_le_bytes());
        out.extend(&area);
        out.extend(b"fklb");
        (out, resources)
    }

    struct Raw(Vec<u8>);

    impl RawSource for Raw {
        fn read_raw(&mut self, pointer: RawPointer, size: u32) -> Result<Vec<u8>> {
            assert_eq!((pointer.offset, size as usize), (BLOCK, self.0.len()));
            Ok(self.0.clone())
        }
    }

    /// A lightmap with one palette, one bucket of coloured corners and one
    /// probe.
    fn lightmap(palette: &[u32], corners: &[u8]) -> (Vec<u8>, Raw) {
        let mut p = vec![0u8; 0x800];
        array(&mut p, 0x80, 1, GROUP);
        array(&mut p, GROUP + 0x8, 1, PALETTE);
        for (i, c) in palette.iter().enumerate() {
            put(&mut p, PALETTE + i * 4, *c);
        }
        put(&mut p, GROUP + 0x1c, u32::MAX);
        array(&mut p, GROUP + 0x38, 1, PROBES);
        for i in 0..27 {
            put(&mut p, PROBES + COEFFICIENTS + i * 4, 1.0f32.to_bits());
        }
        array(&mut p, GROUP + 0x40, 1, CORNERS);
        let (raw, resources) = block(corners);
        let info = CORNERS + 0xc;
        put(&mut p, CORNERS, 3);
        put(&mut p, info, BLOCK);
        put(&mut p, info + 4, raw.len() as u32);
        put(&mut p, info + 8, 8);
        put(&mut p, info + 0xc, raw.len() as u32 - 20);
        array(&mut p, info + 0x10, 2, RESOURCES);
        for (i, r) in resources.iter().enumerate() {
            (0..4).for_each(|k| put(&mut p, RESOURCES + i * 16 + k * 4, r[k]));
        }
        put(&mut p, info + 0x18, 9);
        put(&mut p, info + 0x1c, 0x24);
        put(&mut p, info + 0x20, u32::MAX);
        (p, Raw(raw))
    }

    fn read(palette: &[u32], corners: &[u8]) -> (Baked, Vec<u8>, Vec<u8>) {
        let (tag, mut raw) = lightmap(palette, corners);
        let baked = Baked::read(TagId(9), &TagView::new(&tag, BASE), &mut raw).unwrap();
        (baked, tag, raw.0)
    }

    #[test]
    fn every_baked_colour_is_written_where_it_lies() {
        let (baked, mut tag, mut raw) = read(&[0xff80_4020, 0xffff_ffff], &[200, 100, 50, 10, 20, 30]);
        for (at, bytes) in baked.times([0.5, 1.0, 2.0]) {
            match at {
                At::Tag(from) => tag[from as usize..][..bytes.len()].copy_from_slice(&bytes),
                At::File(from) => raw[(from - BLOCK) as usize..][..bytes.len()].copy_from_slice(&bytes),
            }
        }
        // Read again as the game's own reader has it.
        let view = TagView::new(&tag, BASE);
        let light = LightmapLighting::decode(TagId(9), &view).unwrap();
        let group = &light.linkage.groups[0];
        assert_eq!(group.palettes[0][..2], [0xff40_4040, 0xff80_ffff]);
        assert_eq!(light.probes[0][0].coefficients.map(|c| c[8]), [0.5, 1.0, 2.0]);
        let section = load_bucket(&group.buckets[0], &mut Raw(raw)).unwrap().unwrap();
        assert_eq!(section.data(&section.vertex_buffers[0]), [100, 100, 100, 5, 20, 60]);
    }

    #[test]
    fn the_open_ground_is_what_is_bright_and_no_lamp() {
        let mut palette = [0xff40_4040u32; 256];
        palette[..30].fill(0xffc0_a080);
        // Four lamps, brighter than the ground: with them in the mean its
        // red would be 0.79.
        palette[30..34].fill(0xffff_ffff);
        let found = read(&palette, &[]).0.open_ground().unwrap();
        for (is, ground) in found.into_iter().zip([0xc0u8, 0xa0, 0x80]) {
            assert!((is - f32::from(ground) / 255.0).abs() < 1e-3, "{found:?}");
        }
        assert_eq!(read(&[], &[]).0.open_ground(), None);
    }
}
