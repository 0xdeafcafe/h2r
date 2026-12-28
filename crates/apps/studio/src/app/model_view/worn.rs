//! The pictures of the open level as they are painted, saved or not, for
//! what shows them on a model (docs/apps/studio/design/model.md, "Wrap").

use std::sync::Arc;

use assets::ResourceFiles;
use assets::encode::{Dirty, PixelRect, Planes, encode_tiles};
use assets::resource::ResourceOverlay;
use bitmap_edit::LayerId;
use map::{RawPointer, ResourceFile, TagId};
use scenario_edit::TagMove;
use tags::PixelFormat;

use crate::app::App;
use crate::app::flat_picture::bitmap_picture_in;
use crate::app::map_pack::Picture;
use crate::app::tag_browse::ShownMap;
use crate::app::textures::{AsAsked, Grown, plane_data, tight_changes};

/// Where a raw pointer reaches in its file.
const FARTHEST: u64 = 1 << 30;

/// Bytes at their places in a file.
type Runs = Vec<(u64, Vec<u8>)>;

/// Bytes over a file's own and after them, each run at its place.
struct Painted {
    runs: Runs,
    /// Where the last that lie after them end.
    end: u64,
}

impl ResourceOverlay for Painted {
    fn apply(&self, offset: u64, buf: &mut [u8]) {
        let end = offset + buf.len() as u64;
        for (at, bytes) in &self.runs {
            let (from, to) = (offset.max(*at), end.min(at + bytes.len() as u64));
            if from < to {
                buf[(from - offset) as usize..(to - offset) as usize].copy_from_slice(&bytes[(from - at) as usize..(to - at) as usize]);
            }
        }
    }

    fn end(&self) -> u64 {
        self.end
    }
}

/// What is painted on the open level's pictures as a save writes it, and the
/// pictures that are new.
#[derive(Clone, Default)]
pub(crate) struct Painting {
    grown: Vec<Grown>,
    paint: Vec<(ResourceFile, Runs)>,
}

impl Painting {
    #[cfg(feature = "native")]
    pub(in crate::app) fn is_empty(&self) -> bool {
        self.grown.is_empty() && self.paint.is_empty()
    }

    /// Lays it on `files`, those the level's raw pointers select: new
    /// pictures after everything in the level's own. The answer is the
    /// bitmaps that gained some, whole, naming them there.
    pub(in crate::app) fn lay(self, files: &mut ResourceFiles) -> Result<Vec<TagMove>, String> {
        let Self { grown, paint: mut over } = self;
        let mut put = |file: ResourceFile, run: (u64, Vec<u8>)| match over.iter_mut().find(|(of, _)| *of == file) {
            Some((_, runs)) => runs.push(run),
            None => over.push((file, vec![run])),
        };
        let mut end = 0;
        if !grown.is_empty() {
            end = files.length(ResourceFile::Local).ok_or("the level's own file does not open")?;
        }
        let mut tags = Vec::with_capacity(grown.len());
        for grown in &grown {
            let (tag, patches) = &**grown;
            for p in patches {
                put(p.block.file, (u64::from(p.block.offset) + u64::from(p.offset), p.bytes.clone()));
            }
            let mut bytes = tag.bytes.clone();
            for raw in &tag.raw {
                let at = end.next_multiple_of(u64::from(raw.align.max(1)));
                end = at + raw.bytes.len() as u64;
                if end > FARTHEST {
                    return Err("the level has no room for another picture".to_owned());
                }
                let word = RawPointer { file: ResourceFile::Local, offset: at as u32 }.encode().to_le_bytes();
                let to = raw.pointer as usize;
                bytes.get_mut(to..to + word.len()).ok_or("a new picture's place lies past its bitmap")?.copy_from_slice(&word);
                put(ResourceFile::Local, (at, raw.bytes.clone()));
            }
            tags.push(TagMove { tag: tag.tag, bytes, rebase: tag.rebase.clone(), raw: Vec::new() });
        }
        for (file, runs) in over {
            let end = if file == ResourceFile::Local { end } else { 0 };
            files.add_overlay(file, Arc::new(Painted { runs, end }));
        }
        Ok(tags)
    }
}

impl App {
    /// What was painted on the open level, by a number that changes with
    /// it: none while another map is looked at.
    pub(crate) fn painted_now(&mut self) -> Vec<(TagId, u64)> {
        self.sync_textures();
        if self.browsing().is_some() { Vec::new() } else { self.textures.painted() }
    }

    /// Whether a picture is painted on right now.
    pub(in crate::app) fn is_painting(&self) -> bool {
        self.textures.stroke.is_some()
    }

    /// Changes with which images the level's bitmaps have, not with what is
    /// painted on them; 0 while they have the disc's.
    pub(in crate::app) fn grown_now(&self) -> u64 {
        if self.browsing().is_some() { 0 } else { self.textures.grown_rev() }
    }

    /// The shown map as it is once it is saved, to be opened, on a worker
    /// too: what is edited in its tags, what is painted on its pictures, and
    /// the pictures that are new. It is another map when [`App::edits_now`]
    /// changes, and other pixels of the same when [`App::painted_now`] does.
    pub(crate) fn painted_shown_map(&mut self) -> Result<ShownMap, String> {
        let painting = self.painting(|_| true);
        Ok(self.shown_map()?.with_painting(painting))
    }

    /// What [`App::painted_shown_map`] lays on it, for reads that open the
    /// map more than once.
    #[cfg(not(feature = "native"))]
    pub(in crate::app) fn all_painting(&mut self) -> Painting {
        self.painting(|_| true)
    }

    /// [`App::painted_shown_map`] with the pictures that are new and no
    /// other paint: what paint is then laid on, and taken off again.
    pub(in crate::app) fn grown_shown_map(&mut self) -> Result<ShownMap, String> {
        let grown = self.painting(|_| false);
        Ok(self.shown_map()?.with_painting(grown))
    }

    /// The files of [`App::painted_shown_map`] with the paint of the bitmaps
    /// `wanted` alone. The pictures that are new are all in them, at the
    /// places a map that was opened before has them at while
    /// [`App::edits_now`] is what it was.
    pub(crate) fn painted_raw_files_of(&mut self, wanted: impl Fn(TagId) -> bool) -> Result<ResourceFiles, String> {
        let mut files = self.shown_raw_files()?;
        self.painting(wanted).lay(&mut files)?;
        Ok(files)
    }

    /// What is painted on the pictures of the level: one of another size, or
    /// that can't be written, is as it is stored, and its save says why.
    fn painting(&mut self, wanted: impl Fn(TagId) -> bool) -> Painting {
        let mut painted = self.painted_now();
        let grown = if self.browsing().is_some() { Vec::new() } else { self.grown_pictures() };
        painted.retain(|(tag, _)| wanted(*tag) && !grown.iter().any(|g| g.0.tag == *tag));
        let table = self.bump_table();
        let mut over: Vec<(ResourceFile, Runs)> = Vec::new();
        for open in painted.iter().filter_map(|(tag, _)| self.textures.open.get(tag)) {
            for info in &open.images {
                let Some(src) = info.source.as_ref().filter(|_| info.added.is_none() && info.error.is_none()) else { continue };
                let layers = info.layers.iter().filter_map(|id| open.bitmap.layer(*id)).filter(|l| l.is_edited());
                let dirty: Vec<Dirty> = layers
                    .flat_map(|l| tight_changes(l).into_iter().map(move |r| Dirty { face: l.id.face, slice: l.id.slice, rect: PixelRect::new(r.x, r.y, r.w, r.h) }))
                    .collect();
                if dirty.is_empty() || self.textures.reshape.contains_key(&(open.tag, info.index)) {
                    continue;
                }
                let Ok((data, depth)) = plane_data(open, info, AsAsked::default()) else { continue };
                let planes: Vec<&[u8]> = data.iter().map(Vec::as_slice).collect();
                let [width, height] = [0, 1].map(|i| u32::from(src.dimensions[i]));
                let Ok(spans) = encode_tiles(src, &Planes { width, height, depth, planes: &planes, palette: table.as_ref() }, &dirty) else { continue };
                for span in spans {
                    let Some(range) = src.lods.get(span.lod as usize).copied().flatten() else { continue };
                    let run = (u64::from(range.pointer.offset) + span.offset as u64, span.bytes);
                    match over.iter_mut().find(|(file, _)| *file == range.pointer.file) {
                        Some((_, runs)) => runs.push(run),
                        None => over.push((range.pointer.file, vec![run])),
                    }
                }
            }
        }
        Painting { grown, paint: over }
    }

    /// Picture `image` of bitmap `id` as it is painted, saved or not, with
    /// what the numbers of a `P8Bump` one stand for in place of them.
    pub(crate) fn worn_picture(&self, id: TagId, image: usize) -> Result<Picture, String> {
        let open = self.textures.open.get(&id).filter(|o| self.browsing().is_none() && (o.bitmap.is_edited() || o.grown()));
        let edited = open.and_then(|o| Some((o.bitmap.layer(LayerId::new(image as u32, 0, 0))?, o.images.get(image)?.source.as_ref()?.format)));
        let (mut picture, format) = match edited {
            // The canvas has what they stand for.
            Some((l, _)) => return Ok(Picture { width: l.canvas.width(), height: l.canvas.height(), rgba: l.canvas.to_rgba() }),
            None => {
                let (mut map, mut files) = (self.open_shown_map()?, self.shown_raw_files()?);
                bitmap_picture_in(&mut map, &mut files, id, image)?
            }
        };
        if let Some(table) = self.bump_table().filter(|_| format == PixelFormat::P8Bump) {
            picture.rgba.chunks_exact_mut(4).for_each(|p| p.copy_from_slice(&table[usize::from(p[0])]));
        }
        Ok(picture)
    }

    /// Changes with what is painted on bitmap `id` and with its images; 0
    /// while both are the disc's.
    pub(crate) fn paint_rev(&self, id: TagId) -> u64 {
        let open = self.textures.open.get(&id).filter(|o| self.browsing().is_none() && (o.bitmap.is_edited() || o.grown()));
        open.map_or(0, |o| o.bitmap.rev() + 1)
    }
}

#[cfg(test)]
mod tests {
    use scenario_edit::MovedRaw;

    use super::*;

    #[test]
    fn a_new_picture_lies_after_the_level_s_own_and_its_bitmap_names_it_there() {
        let mut files = ResourceFiles::new();
        files.set_bytes(ResourceFile::Local, vec![9; 10].into());
        let raw = |bytes: Vec<u8>, pointer| MovedRaw { bytes, align: 8, pointer };
        let tag = TagMove { tag: TagId(5), bytes: vec![0; 12], rebase: vec![8], raw: vec![raw(vec![1; 3], 0), raw(vec![2; 4], 4)] };
        let painting = Painting { grown: vec![Arc::new((tag, Vec::new()))], paint: vec![(ResourceFile::Local, vec![(1, vec![7])])] };
        let tags = painting.lay(&mut files).unwrap();
        assert_eq!(tags.len(), 1);
        assert_eq!((tags[0].tag, &tags[0].rebase[..], tags[0].raw.len()), (TagId(5), &[8][..], 0));
        // The first multiples of 8 after the ten bytes, and after the three.
        assert_eq!(tags[0].bytes, [16, 0, 0, 0, 24, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(files.length(ResourceFile::Local), Some(28));
        assert_eq!(files.read(ResourceFile::Local, 0, 28).unwrap(), [vec![9, 7], vec![9; 8], vec![0; 6], vec![1; 3], vec![0; 5], vec![2; 4]].concat());
    }

    #[test]
    fn with_nothing_new_the_level_s_own_is_as_long_as_it_was() {
        let mut files = ResourceFiles::new();
        files.set_bytes(ResourceFile::Local, vec![9; 4].into());
        let painting = Painting { grown: Vec::new(), paint: vec![(ResourceFile::Local, vec![(3, vec![7])])] };
        assert!(painting.lay(&mut files).unwrap().is_empty());
        assert_eq!(files.length(ResourceFile::Local), Some(4));
        assert_eq!(files.read(ResourceFile::Local, 0, 4).unwrap(), [9, 9, 9, 7]);
    }

    #[test]
    fn what_is_painted_is_read_over_the_file_wherever_the_read_starts() {
        let over = Painted { runs: vec![(4, vec![1, 2, 3, 4])], end: 0 };
        let read = |offset: u64, long: usize| {
            let mut buf = vec![0; long];
            over.apply(offset, &mut buf);
            buf
        };
        assert_eq!(read(0, 10), [0, 0, 0, 0, 1, 2, 3, 4, 0, 0]);
        assert_eq!(read(6, 1), [3]);
        assert_eq!(read(6, 4), [3, 4, 0, 0]);
        assert_eq!(read(8, 2), [0, 0]);
        assert_eq!(over.end(), 0);
    }
}
