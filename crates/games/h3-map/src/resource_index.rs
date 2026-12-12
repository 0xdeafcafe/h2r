//! The disc's populated bitmap and sound rows. Each record names the raw resource
//! streams containing its bytes. Once indexed, the source's scenario,
//! tag table and resource tables can all be dropped.

use std::collections::HashMap;
use std::io::{Read, Seek};
use std::sync::Mutex;

use crate::map::Resources;
use crate::resource::{Page, PageSource, Play};
use crate::{Error, FourCc, H3Map, Result};

use crate::bitmap::{Bitmap, Image, Level, Location, Span, same_picture, span_slice};
use crate::sound::{Codec, Gestalt, PitchRange, Sound};

struct SourceSpan {
    file: String,
    page: Page,
    offset: usize,
}

struct Samples {
    codec: Codec,
    ranges: Vec<PitchRange>,
    parts: Vec<(SourceSpan, usize)>,
}

struct Record {
    index: usize,
    image: Image,
    low: Option<SourceSpan>,
    high: Option<SourceSpan>,
}

/// One shared index per export. Only raw page reads need the stream lock.
/// Each export worker decompresses and untiles its own requested image.
pub struct ResourceIndex<R> {
    files: HashMap<String, Mutex<Resources<R>>>,
    records: HashMap<String, Vec<Record>>,
    samples: HashMap<String, Vec<Samples>>,
    errors: HashMap<String, String>,
}

impl<R> Default for ResourceIndex<R> {
    fn default() -> Self {
        Self {
            files: HashMap::new(),
            records: HashMap::new(),
            samples: HashMap::new(),
            errors: HashMap::new(),
        }
    }
}

impl<R: Read + Seek> ResourceIndex<R> {
    pub(crate) fn add(&mut self, file: String, mut map: H3Map<R>) -> Result<()> {
        // A shared page may still be readable even when a tag table fails.
        let result = self.index_tags(&file, &mut map);
        self.files.insert(file, Mutex::new(map.into_resources()));
        result
    }

    fn index_tags(&mut self, file: &str, map: &mut H3Map<R>) -> Result<()> {
        let ids = map.tags_of_group(FourCc::new("bitm").expect("fourcc"));
        if !ids.is_empty() {
            let zone = map.zone()?;
            let play = map.play()?;
            for id in ids {
                let Some(name) = map.tag_name(id).map(str::to_owned) else {
                    continue;
                };
                let result = map.read_typed(id).and_then(|tag| Bitmap::read(&tag));
                let bitmap = match result {
                    Ok(b) => b,
                    Err(e) => {
                        self.errors.entry(name).or_insert_with(|| e.to_string());
                        continue;
                    }
                };
                for (i, image) in bitmap.images.iter().enumerate() {
                    let result = bitmap
                        .locate(&zone, &play, id, i)
                        .and_then(|loc| self.insert(file, &play, &name, i, image, loc));
                    match result {
                        Ok(()) | Err(Error::NoData(_)) => {}
                        Err(e) => {
                            self.errors
                                .entry(name.clone())
                                .or_insert_with(|| e.to_string());
                        }
                    }
                }
            }
        }
        let sounds = map.tags_of_group(FourCc::new("snd!").expect("fourcc"));
        if !sounds.is_empty() {
            let zone = map.zone()?;
            let play = map.play()?;
            let gestalt = Gestalt::read(map)?;
            for id in sounds {
                let Some(name) = map.tag_name(id).map(str::to_owned) else {
                    continue;
                };
                let Ok(sound) = map
                    .read_typed(id)
                    .and_then(|tag| gestalt.sound(map, &tag, &name))
                else {
                    continue;
                };
                let Some(e) = zone.resources.get((sound.resource & 0xffff) as usize) else {
                    continue;
                };
                if e.is_empty() || e.parent != id || e.segment < 0 {
                    continue;
                }
                let Some(seg) = play.segments.get(e.segment as usize) else {
                    continue;
                };
                let mut parts = Vec::new();
                let mut valid = true;
                for (page, offset, size) in [
                    (seg.primary_page, seg.primary_offset, seg.size_indices[0]),
                    (
                        seg.secondary_page,
                        seg.secondary_offset,
                        seg.size_indices[1],
                    ),
                ] {
                    if page < 0 && !parts.is_empty() {
                        break;
                    }
                    let Some(&len) = play.sizes.get(size as usize) else {
                        valid = false;
                        break;
                    };
                    let span = Span {
                        page: page as usize,
                        offset: offset as usize,
                    };
                    let Ok(src) = Self::span(file, &play, span) else {
                        valid = false;
                        break;
                    };
                    if offset < 0 || i64::from(offset) + i64::from(len) > i64::from(src.page.size) {
                        valid = false;
                        break;
                    }
                    parts.push((src, len as usize));
                }
                if valid {
                    self.samples.entry(name).or_default().push(Samples {
                        codec: sound.codec,
                        ranges: sound.ranges,
                        parts,
                    });
                }
            }
        }
        Ok(())
    }

    fn span(file: &str, play: &Play, s: Span) -> Result<SourceSpan> {
        let page = *play
            .pages
            .get(s.page)
            .ok_or_else(|| Error::Page(format!("{file}: missing page {}", s.page)))?;
        let file = match play.source(&page)? {
            PageSource::Local => file.to_owned(),
            PageSource::External(name) => name,
        };
        Ok(SourceSpan {
            file,
            page,
            offset: s.offset,
        })
    }

    /// A matching tag name alone is insufficient. Permutation layout,
    /// encoded sizes, sample counts and codec must agree as well.
    pub(crate) fn sound(&self, sound: &Sound) -> Result<Option<Vec<u8>>> {
        let Some(rows) = self.samples.get(&sound.name) else {
            return Ok(None);
        };
        let Some(row) = rows
            .iter()
            .find(|r| r.codec == sound.codec && r.ranges == sound.ranges)
        else {
            return Err(Error::NoSamples(format!(
                "{}: populated resources have a different codec or permutation layout", sound.name
            )));
        };
        let mut bytes = Vec::new();
        for (source, len) in &row.parts {
            let page = self.read(source)?;
            let part = page
                .get(source.offset..)
                .and_then(|tail| tail.get(..*len))
                .ok_or_else(|| Error::Page(format!("{}: sample part outside page", sound.name)))?;
            bytes.extend_from_slice(part);
        }
        Ok(Some(bytes))
    }

    fn insert(
        &mut self,
        file: &str,
        play: &Play,
        name: &str,
        index: usize,
        image: &Image,
        loc: Location,
    ) -> Result<()> {
        let source = |s: Span| Self::span(file, play, s);
        let record = Record {
            index,
            image: image.clone(),
            low: loc.low.map(source).transpose()?,
            high: loc.high.map(source).transpose()?,
        };
        self.records
            .entry(name.to_owned())
            .or_default()
            .push(record);
        Ok(())
    }

    fn read(&self, source: &SourceSpan) -> Result<Vec<u8>> {
        let file = self
            .files
            .get(&source.file)
            .ok_or_else(|| Error::Page(format!("missing resource file {}", source.file)))?;
        source.page.read(|offset, size| {
            file.lock()
                .map_err(|_| Error::Page("resource stream poisoned".into()))?
                .read(offset, size)
        })
    }

    fn decode(&self, record: &Record) -> Result<Vec<Level>> {
        let bytes = |span: &SourceSpan| self.read(span).map(|b| (b, span.offset));
        let low = record.low.as_ref().map(bytes).transpose()?;
        let high = record.high.as_ref().map(bytes).transpose()?;
        fn pixels(source: &Option<(Vec<u8>, usize)>) -> Result<Option<&[u8]>> {
            source
                .as_ref()
                .map(|(data, offset)| span_slice(data, *offset))
                .transpose()
        }
        record.image.levels(pixels(&low)?, pixels(&high)?)
    }

    pub(crate) fn levels(
        &self,
        name: &str,
        index: usize,
        image: &Image,
    ) -> Result<Option<Vec<Level>>> {
        let mut error = None;
        for record in self.records.get(name).into_iter().flatten() {
            if index != record.index || !same_picture(image, &record.image) {
                continue;
            }
            match self.decode(record) {
                Ok(levels) => return Ok(Some(levels)),
                Err(e) => {
                    error.get_or_insert(e);
                }
            }
        }
        if let Some(e) = error {
            return Err(e);
        }
        if let Some(e) = self.errors.get(name) {
            return Err(Error::Invalid(format!("{name}: {e}")));
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bitmap::{Format, Kind};
    use crate::testing::{PageSpec, pages_blob, shared_map, tag_map};
    use std::io::Cursor;

    #[test]
    fn populated_rows_are_keyed_by_path_image_and_layout_and_read_their_own_pages() {
        let image = Image {
            width: 2,
            height: 2,
            depth: 1,
            kind: Kind::D2,
            format: Format::A8,
            more_flags: 0,
            curve: 0,
            flags: 0,
            mip_count: 0,
            low_offset: 0,
            low_size: 4,
            high_offset: 0,
            high_size: 0,
            interleaved: (-1, 0),
        };
        let (local, mut rows) = pages_blob(
            &[PageSpec {
                data: vec![7; 4],
                deflate: false,
            }],
            -1,
        );
        let (external, more) = pages_blob(
            &[PageSpec {
                data: vec![90, 1, 2, 3, 4],
                deflate: true,
            }],
            0,
        );
        rows.extend(more);
        let mut tags =
            H3Map::open(Cursor::new(tag_map(&local, &rows, &[r"maps\shared.map"]))).unwrap();
        let play = tags.play().unwrap();
        let raw = H3Map::open(Cursor::new(shared_map(&external))).unwrap();
        let mut index = ResourceIndex::default();
        index.add("source.map".into(), tags).unwrap();
        let loc = |page, offset| Location {
            low: Some(Span { page, offset }),
            high: None,
        };
        index
            .insert("source.map", &play, "plate", 0, &image, loc(0, 0))
            .unwrap();
        index
            .insert("source.map", &play, "plate", 1, &image, loc(1, 1))
            .unwrap();
        assert!(index.levels("other", 0, &image).unwrap().is_none());
        assert!(index.levels("plate", 2, &image).unwrap().is_none());
        let mut wrong = image.clone();
        wrong.width += 1;
        assert!(index.levels("plate", 0, &wrong).unwrap().is_none());
        assert!(matches!(
            index.levels("plate", 1, &image),
            Err(Error::Page(_))
        ));
        index.add("shared.map".into(), raw).unwrap();
        assert_eq!(
            index.levels("plate", 0, &image).unwrap().unwrap()[0].data,
            [7; 4]
        );
        assert_eq!(
            index.levels("plate", 1, &image).unwrap().unwrap()[0].data,
            [1, 2, 3, 4]
        );
    }
}
