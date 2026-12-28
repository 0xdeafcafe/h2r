//! One transparent model for both the Objects row and its hover picture.
//! Crop once after antialiasing so a narrow object fills the available width
//! without stretching it or cutting off its partly covered edge pixels.

use std::collections::HashMap;
use std::sync::Arc;

use tags::repo::TagKey;

use crate::app::art_reads::{MapKey, Reads};
use crate::app::map_pack::Picture;
use crate::app::{App, tag_api};
use super::{assemble, draw};

/// How the picture of a tag stands.
pub(crate) enum Stands {
    Ready(Arc<Picture>),
    /// The worker has it, or it is not asked for yet. The Library's own small
    /// one, if that is here.
    Coming(Option<Arc<Picture>>),
    /// There is none to be had.
    Never,
}

/// The kinds of tag that are drawn as a model: a model, and an object.
pub(super) const MODELS: [&[u8; 4]; 14] =
    [b"mode", b"hlmt", b"weap", b"vehi", b"bipd", b"scen", b"eqip", b"proj", b"bloc", b"mach", b"ctrl", b"crea", b"lifi", b"ssce"];

/// Bounded separately from the native worker's on-disc cache. At most
/// 128 cropped versions of the large preview can be live here at once.
const KEPT: usize = 128;
/// A 20 point row at double density.
const EDGE: u32 = 40;

#[derive(Clone)]
struct Pictures {
    hover: Arc<Picture>,
    icon: Arc<Picture>,
}

#[derive(Default)]
pub(super) struct Cutouts {
    source: (MapKey, u64),
    reads: Reads<TagKey, Picture>,
    ready: HashMap<TagKey, Option<Pictures>>,
    cold: bool,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Called once per visible Objects list. The open-map reader can run
    /// inline, so take at most one new read per frame on that path.
    pub(super) fn start_cutouts(&mut self) {
        let source = (self.art_map(), self.shown_tags().rev());
        let cache = &mut self.object_thumbnails.cutouts;
        if cache.source != source {
            *cache = Cutouts { source, ..Default::default() };
        }
        cache.cold = true;
    }

    /// The caller keeps its kind icon while the model is coming, and
    /// permanently for a group without a model or one that failed to read.
    pub(crate) fn object_cutout(&mut self, key: &TagKey, maps: impl FnOnce(&App) -> Vec<String>) -> Option<Arc<Picture>> {
        self.library_pictures(key, maps).map(|p| p.hover)
    }

    pub(crate) fn object_icon(&mut self, key: &TagKey, maps: impl FnOnce(&App) -> Vec<String>) -> Option<Arc<Picture>> {
        self.library_pictures(key, maps).map(|p| p.icon)
    }

    fn library_pictures(&mut self, key: &TagKey, maps: impl FnOnce(&App) -> Vec<String>) -> Option<Pictures> {
        if !MODELS.contains(&&key.group.0) {
            return None;
        }
        if let Some(known) = self.object_thumbnails.cutouts.ready.get(key) {
            return known.clone();
        }
        let picture = match self.library_model(key, maps) {
            Stands::Ready(picture) => cropped(&picture).map(|crop| Pictures {
                icon: Arc::new(icon(&crop, key.group.0 == *b"weap")),
                hover: Arc::new(crop),
            }),
            Stands::Never => None,
            Stands::Coming(_) => {
                crate::perf::keep_drawing("Object thumbnail");
                return None;
            }
        };
        let ready = &mut self.object_thumbnails.cutouts.ready;
        if ready.len() >= KEPT {
            ready.clear();
        }
        ready.insert(key.clone(), picture.clone());
        picture
    }

    /// Single-map sources lack the palettes' complete-disc worker. Use
    /// the editor's normal background or demand-paged map reader instead.
    pub(super) fn local_model(&mut self, key: &TagKey) -> Stands {
        if !std::mem::take(&mut self.object_thumbnails.cutouts.cold) {
            return Stands::Coming(None);
        }
        let from = self.reads_from();
        let mut reads = std::mem::take(&mut self.object_thumbnails.cutouts.reads);
        let got = reads.get(key, from, || {
            let group = key.group;
            let name = format!("{}:{}", tags::defs::fourcc_text(group), key.path);
            let id = tag_api::find_tag(self.shown_tags(), &name).ok_or("This level has no such object")?;
            let shown = self.shown_map()?;
            Ok(move || {
                let (mut map, mut files) = shown.open()?;
                assemble::model(&mut map, &mut None, &mut files, (group, id), false, draw::LARGE)
            })
        });
        self.object_thumbnails.cutouts.reads = reads;
        match got {
            Some(Ok(picture)) => Stands::Ready(Arc::new(picture)),
            Some(Err(_)) => Stands::Never,
            None => Stands::Coming(None),
        }
    }
}

/// Long weapons have room for more pixels across the diagonal. Resample
/// the silhouette with coverage, not a few isolated texels of the barrel.
fn icon(crop: &Picture, weapon: bool) -> Picture {
    const SIDE: u32 = EDGE * 4;
    let (w, h) = (crop.width as f32, crop.height as f32);
    let angle = if weapon && w > 2.0 * h { 34.0_f32.to_radians() } else { 0.0 };
    let (sin, cos) = angle.sin_cos();
    let scale = (w * cos + h * sin).max(h * cos + w * sin) / SIDE as f32;
    let mut rgba = vec![0; (SIDE * SIDE * 4) as usize];
    let offset = |n: u32| (n as f32 + 0.5 - SIDE as f32 / 2.0) * scale;
    for y in 0..SIDE {
        for x in 0..SIDE {
            let u = w / 2.0 + offset(x) * cos - offset(y) * sin;
            let v = h / 2.0 + offset(x) * sin + offset(y) * cos;
            if (0.0..w).contains(&u) && (0.0..h).contains(&v) {
                let src = (v as usize * crop.width as usize + u as usize) * 4;
                let dst = ((y * SIDE + x) * 4) as usize;
                rgba[dst..dst + 4].copy_from_slice(&crop.rgba[src..src + 4]);
            }
        }
    }
    draw::resized(&Picture { width: SIDE, height: SIDE, rgba }, [EDGE; 2])
}

pub(super) fn cropped(picture: &Picture) -> Option<Picture> {
    let (width, height) = (picture.width as usize, picture.height as usize);
    let stride = width.checked_mul(4)?;
    if stride == 0 || picture.rgba.len() != stride.checked_mul(height)? {
        return None;
    }
    let (mut left, mut top, mut right, mut bottom) = (width, height, 0, 0);
    for (y, row) in picture.rgba.chunks_exact(stride).enumerate() {
        let pixels = row.as_chunks::<4>().0;
        if let Some(x) = pixels.iter().position(|p| p[3] != 0) {
            left = left.min(x);
            top = top.min(y);
            right = right.max(pixels.iter().rposition(|p| p[3] != 0)? + 1);
            bottom = y + 1;
        }
    }
    if bottom == 0 {
        return None;
    }
    let mut rgba = Vec::with_capacity((right - left) * (bottom - top) * 4);
    for row in picture.rgba[top * stride..bottom * stride].chunks_exact(stride) {
        rgba.extend_from_slice(&row[left * 4..right * 4]);
    }
    Some(Picture { width: (right - left) as u32, height: (bottom - top) as u32, rgba })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_empty_margins_go_and_soft_edges_keep_their_colour() {
        let mut src = Picture { width: 7, height: 6, rgba: vec![0; 7 * 6 * 4] };
        assert!(cropped(&src).is_none());
        let dot = [210, 135, 32, 63];
        for (x, y) in [(1, 2), (3, 3), (4, 2)] {
            let at = (y * 7 + x) * 4;
            src.rgba[at..at + 4].copy_from_slice(&dot);
        }
        let crop = cropped(&src).unwrap();
        assert_eq!([crop.width, crop.height], [4, 2]);
        let clear = [0; 4];
        assert_eq!(crop.rgba, [dot, clear, clear, dot, clear, clear, dot, clear].concat());
        src.rgba.truncate(3);
        assert!(cropped(&src).is_none());
    }

    #[test]
    fn a_long_weapon_uses_the_diagonal_without_rotating_the_hover() {
        let crop = Picture { width: 100, height: 12, rgba: [196, 128, 60, 255].repeat(1200) };
        let row = icon(&crop, true);
        assert_eq!([row.width, row.height], [40, 40]);
        let bounds = cropped(&row).unwrap();
        assert_eq!(bounds.width, 40);
        assert!(bounds.height > 24);
        assert!(cropped(&icon(&crop, false)).unwrap().height < 8);
        let pixels = row.rgba.as_chunks::<4>().0;
        assert!(pixels.iter().any(|p| p[3] > 0 && p[3] < 255));
        assert!(pixels.iter().filter(|p| p[3] != 0).all(|p| p[..3] == [196, 128, 60]));
    }
}
