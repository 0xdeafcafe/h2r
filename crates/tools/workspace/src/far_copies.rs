//! The small copies a map keeps of its pictures for far away
//! (docs/formats/tags/low-detail-region.md): one region of the file, read
//! whole when the level starts, and in each image's record where its own
//! copy is, how long, and its format and size. The game draws it until the
//! picture's first size is read.
use std::ops::Range;

use assets::encode::{Painted, Planes, encode_lod, made_level};
use tags::Image;

use crate::build::Cx;
use crate::bumps::Table;

/// An image's small copy in its record: its place in the region, its length,
/// its format, its width, height and depth.
pub(crate) const RECORD: Range<usize> = tags::bitmap_grow::at::LOW_DETAIL;
/// Every copy in the region is at a multiple of this.
const ALIGN: usize = 0x80;
/// A map's header: where the region is, and its length.
const HEADER: usize = 0x158;

/// The map's region, once it is read. A new copy goes after the ones there:
/// two pictures may share one.
#[derive(Default)]
pub(crate) struct Far {
    bytes: Option<Vec<u8>>,
    changed: bool,
}

impl Far {
    fn region(&mut self, cx: &Cx<'_>) -> Result<&mut Vec<u8>, String> {
        if self.bytes.is_none() {
            self.bytes = Some(match (cx.set.low_detail, &cx.set.pinned) {
                (Some(id), _) => {
                    let raw = cx.set.raw.get(id.0);
                    raw.ok_or("the map's far copies are gone")?.bytes.clone()
                }
                (None, Some(pin)) => {
                    let word = |at| u32_at(&pin.header, at);
                    cx.read_prefix(u64::from(word(HEADER)), word(HEADER + 4) as usize)?
                }
                (None, None) => Vec::new(),
            });
        }
        Ok(self.bytes.get_or_insert_default())
    }

    /// The copy of `len` bytes at `from`.
    pub(crate) fn copy(&mut self, cx: &Cx<'_>, from: u32, len: u32) -> Result<Vec<u8>, String> {
        let range = from as usize..from as usize + len as usize;
        let bytes = self.region(cx)?.get(range);
        bytes
            .map(<[u8]>::to_vec)
            .ok_or_else(|| "its copy for far away is not in the map".to_owned())
    }

    /// Lays `copy` after the others and answers where.
    pub(crate) fn lay(&mut self, cx: &Cx<'_>, copy: &[u8]) -> Result<u32, String> {
        let all = self.region(cx)?;
        all.resize(all.len().next_multiple_of(ALIGN), 0);
        let at = u32::try_from(all.len()).map_err(|_| "the map's far copies are full")?;
        all.extend_from_slice(copy);
        self.changed = true;
        Ok(at)
    }

    pub(crate) fn put_back(self, cx: &mut Cx<'_>) {
        let Some(bytes) = self.bytes.filter(|_| self.changed) else {
            return;
        };
        match cx.set.low_detail.and_then(|id| cx.set.raw.get_mut(id.0)) {
            Some(raw) => raw.bytes = bytes,
            None => {
                let raw = cx.set.add_raw(bytes, tag_repo_build::build::RAW_ALIGN);
                cx.set.low_detail = Some(raw);
            }
        }
    }
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// Where the image of `record` has its small copy and how long it is.
pub(crate) fn place(record: &[u8]) -> Option<(u32, u32)> {
    let at = |n: usize| u32_at(record, RECORD.start + n);
    (at(4) > 0).then(|| (at(0), at(4)))
}

/// The pixels of a small copy.
pub(crate) struct Small {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl Small {
    /// The smaller copy of the picture `rgba` (`width` by `height`) that
    /// takes the place of the small one `record` has: the first that is no
    /// larger, as it was `painted` by hand if it was. `None` when it has
    /// none.
    pub(crate) fn of(
        record: &[u8],
        (width, height): (u32, u32),
        rgba: &[u8],
        painted: &[Painted],
    ) -> Option<Small> {
        place(record)?;
        // Its width is after its format, in one word, and its height is next.
        let wide = u32_at(record, RECORD.start + 8) >> 16;
        let high = u32_at(record, RECORD.start + 12) & 0xffff;
        let had = wide.max(high).max(1);
        let level = (0u32..32)
            .find(|&n| (width >> n).max(height >> n) <= had)
            .unwrap_or(0);
        let small = match painted.iter().find(|p| p.level == level) {
            Some(p) => (p.width, p.height, p.rgba.to_vec()),
            None => made_level(width, height, rgba, level),
        };
        let (width, height, rgba) = small;
        Some(Small {
            width,
            height,
            rgba,
        })
    }

    /// Puts it in the map for `image`, whose record is `record`, in the
    /// format the image is kept in now, bumps as numbers into `table`. A copy
    /// cannot have rows with a gap after them, so an image kept that way has
    /// none.
    pub(crate) fn keep(
        self,
        cx: &mut Cx<'_>,
        image: &Image,
        record: &mut [u8],
        table: Option<&Table>,
    ) -> Result<(), String> {
        if image.is_linear() {
            record[RECORD].fill(0);
            return Ok(());
        }
        let side = |n: u32| u16::try_from(n).map_err(|e| e.to_string());
        let mut small = image.clone();
        small.dimensions = [side(self.width)?, side(self.height)?, image.dimensions[2]];
        small.mip_count = 0;
        let planes = Planes {
            width: self.width,
            height: self.height,
            depth: 1,
            planes: &[&self.rgba],
            palette: table,
        };
        let bytes = encode_lod(&small, 0, &planes).map_err(|e| e.to_string())?;
        let mut far = Far::default();
        let at = far.lay(cx, &bytes)?;
        far.put_back(cx);
        let mut said = [at, bytes.len() as u32].map(u32::to_le_bytes).concat();
        let [w, h, _] = small.dimensions;
        for half in [image.wire.format.0, w, h] {
            said.extend_from_slice(&half.to_le_bytes());
        }
        // Its depth stays: it is flat, as it was.
        let from = RECORD.start;
        record[from..from + said.len()].copy_from_slice(&said);
        Ok(())
    }
}
