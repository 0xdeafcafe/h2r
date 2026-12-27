//! The pictures of the open level as they are painted, saved or not, for
//! what shows them on a model (docs/apps/studio/design/model.md, "Wrap").

use std::sync::Arc;

use assets::ResourceFiles;
use assets::encode::{Dirty, PixelRect, Planes, encode_tiles};
use assets::resource::ResourceOverlay;
use bitmap_edit::LayerId;
use map::{ResourceFile, TagId};
use tags::PixelFormat;

use crate::app::App;
use crate::app::flat_picture::bitmap_picture_in;
use crate::app::map_pack::Picture;

use crate::app::textures::{plane_data, tight_changes};

/// Bytes over a file's own, each run at its place.
struct Painted(Vec<(u64, Vec<u8>)>);

impl ResourceOverlay for Painted {
    fn apply(&self, offset: u64, buf: &mut [u8]) {
        let end = offset + buf.len() as u64;
        for (at, bytes) in &self.0 {
            let (from, to) = (offset.max(*at), end.min(at + bytes.len() as u64));
            if from < to {
                buf[(from - offset) as usize..(to - offset) as usize].copy_from_slice(&bytes[(from - at) as usize..(to - at) as usize]);
            }
        }
    }

    fn end(&self) -> u64 {
        0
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

    /// [`App::shown_raw_files`] with what was painted on the level's
    /// pictures over them. One that is new, of another size or can't be
    /// written is as it is stored: its save says why.
    pub(crate) fn painted_raw_files(&mut self) -> Result<ResourceFiles, String> {
        self.painted_raw_files_of(|_| true)
    }

    /// The same with the paint of the bitmaps `wanted` alone.
    pub(crate) fn painted_raw_files_of(&mut self, wanted: impl Fn(TagId) -> bool) -> Result<ResourceFiles, String> {
        let mut files = self.shown_raw_files()?;
        let mut painted = self.painted_now();
        painted.retain(|(tag, _)| wanted(*tag));
        let table = self.bump_table();
        let mut over: Vec<(ResourceFile, Vec<(u64, Vec<u8>)>)> = Vec::new();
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
                let Ok((data, depth)) = plane_data(open, info, None, None) else { continue };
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
        for (file, runs) in over {
            files.add_overlay(file, Arc::new(Painted(runs)));
        }
        Ok(files)
    }

    /// Picture `image` of bitmap `id` as it is painted, with what the
    /// numbers of a `P8Bump` one stand for in place of them.
    pub(crate) fn worn_picture(&self, id: TagId, image: usize) -> Result<Picture, String> {
        let open = self.textures.open.get(&id).filter(|o| self.browsing().is_none() && o.bitmap.is_edited());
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

    /// Changes with what is painted on bitmap `id`; 0 while nothing is.
    pub(crate) fn paint_rev(&self, id: TagId) -> u64 {
        let open = self.textures.open.get(&id).filter(|o| self.browsing().is_none() && o.bitmap.is_edited());
        open.map_or(0, |o| o.bitmap.rev())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_painted_is_read_over_the_file_wherever_the_read_starts() {
        let over = Painted(vec![(4, vec![1, 2, 3, 4])]);
        let read = |offset: u64, long: usize| {
            let mut buf = vec![0; long];
            over.apply(offset, &mut buf);
            buf
        };
        assert_eq!(read(0, 10), [0, 0, 0, 0, 1, 2, 3, 4, 0, 0]);
        assert_eq!(read(6, 1), [3]);
        assert_eq!(read(6, 4), [3, 4, 0, 0]);
        assert_eq!(read(8, 2), [0, 0]);
        assert_eq!(over.end(), 0, "it makes no file longer");
    }
}
