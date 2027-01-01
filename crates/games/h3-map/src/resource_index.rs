//! The disc's populated bitmap, sound, render geometry and animation rows. Each record names the raw resource
//! streams containing its bytes. Once indexed, the source's scenario,
//! tag table and resource tables can all be dropped.

mod models;
pub(crate) mod structures;

use std::collections::HashMap;
use std::io::{Read, Seek};
use std::sync::Mutex;

use crate::map::Resources;
use crate::resource::{Page, PageSource, Play};
use crate::{Error, FourCc, H3Map, Result};

use crate::bitmap::{Bitmap, Image, Level, Location, Span, same_picture, span_slice};
use crate::sound::{Codec, Gestalt, PitchRange, Sound};

/// A chunk flag that differs between two maps' rows of one take. 005_intro
/// leaves it clear on 15 marine sounds whose every other field, down to each
/// chunk's offset, size and sample span, is the other missions'.
const MAP_LOCAL_CHUNK_FLAG: u8 = 0x08;

/// Whether two maps' rows describe the same takes: every field but
/// [`MAP_LOCAL_CHUNK_FLAG`].
fn same_takes(a: &[PitchRange], b: &[PitchRange]) -> bool {
    fn shared(ranges: &[PitchRange]) -> Vec<PitchRange> {
        let mut out = ranges.to_vec();
        for chunk in out.iter_mut().flat_map(|r| &mut r.permutations).flat_map(|p| &mut p.chunks) {
            chunk.flags &= !MAP_LOCAL_CHUNK_FLAG;
        }
        out
    }
    let takes = |ranges: &[PitchRange]| ranges.iter().map(|r| r.permutations.len()).sum::<usize>();
    a == b || (a.len() == b.len() && takes(a) == takes(b) && shared(a) == shared(b))
}

#[derive(PartialEq, Eq)]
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
    models: models::Streams,
    graphs: models::Streams,
    structures: structures::Structures,
    errors: HashMap<String, String>,
}

impl<R> Default for ResourceIndex<R> {
    fn default() -> Self {
        Self {
            files: HashMap::new(),
            records: HashMap::new(),
            samples: HashMap::new(),
            models: models::Streams::default(),
            graphs: models::Streams::default(),
            structures: structures::Structures::default(),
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
        let modes = map.tags_of_group(FourCc::new("mode").expect("fourcc"));
        let graphs = map.tags_of_group(FourCc::new("jmad").expect("fourcc"));
        if !ids.is_empty() || !modes.is_empty() || !graphs.is_empty() {
            let zone = map.zone()?;
            let play = map.play()?;
            if !modes.is_empty() {
                self.models.index(file, map, &modes, &zone, &play, models::GEOMETRY);
            }
            if !graphs.is_empty() {
                self.graphs.index(file, map, &graphs, &zone, &play, models::ANIMATION);
            }
            self.structures.index(file, map, &zone, &play);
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
                if e.parent != id || e.segment < 0 || !crate::sound::sample_resource(&zone, e) {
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
                        valid = (page, offset, size) == (-1, -1, -1);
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
    /// encoded sizes, sample counts and codec must agree as well
    /// ([`same_takes`]).
    pub(crate) fn sound(&self, sound: &Sound) -> Result<Option<Vec<u8>>> {
        let matches = |r: &&Samples| r.codec == sound.codec && same_takes(&r.ranges, &sound.ranges);
        // Without a populated row of its own, the same recording may be there
        // under another path: every take's name, length and chunk the same.
        let rows: Vec<&Samples> = match self.samples.get(&sound.name) {
            Some(rows) => rows.iter().collect(),
            None => self.samples.values().flatten().filter(matches).collect(),
        };
        if rows.is_empty() {
            return Ok(None);
        }
        let mut matching = rows.into_iter().filter(matches);
        let Some(first) = matching.next() else {
            return Err(Error::NoSamples(format!(
                "{}: populated resources have a different codec or permutation layout",
                sound.name
            )));
        };
        // One sound can be catalogued by several levels. Repeated references
        // to the same pages are cheap. Different spans must give identical
        // bytes, independent of the order in which the disc was scanned.
        let bytes = self.sample_bytes(first, &sound.name)?;
        for other in matching {
            if other.parts != first.parts && self.sample_bytes(other, &sound.name)? != bytes {
                return Err(Error::NoSamples(format!(
                    "{}: matching resources disagree on sample bytes",
                    sound.name
                )));
            }
        }
        let mut chunks = sound
            .ranges
            .iter()
            .flat_map(|r| &r.permutations)
            .flat_map(|p| &p.chunks);
        if bytes.is_empty()
            || chunks.any(|c| u64::from(c.offset) + u64::from(c.size) > bytes.len() as u64)
        {
            return Err(Error::Page(format!(
                "{}: indexed sound has incomplete samples",
                sound.name
            )));
        }
        Ok(Some(bytes))
    }

    fn sample_bytes(&self, row: &Samples, name: &str) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        for (source, len) in &row.parts {
            let page = self.read(source)?;
            let part = page
                .get(source.offset..)
                .and_then(|tail| tail.get(..*len))
                .ok_or_else(|| Error::Page(format!("{name}: sample part outside page")))?;
            bytes.extend_from_slice(part);
        }
        Ok(bytes)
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
    fn stripped_geometry_requires_the_explicit_empty_segment() {
        use crate::resource::{ResourceEntry, ResourceType, Segment, Zone};
        let zone = Zone {
            types: vec![ResourceType { guid: models::GEOMETRY }, ResourceType { guid: models::ANIMATION }],
            resources: vec![],
            definitions: None,
        };
        let entry = ResourceEntry {
            parent: crate::TagId(0x1234), salt: 3, type_index: 0, flags: 2, words: [0, 280, 0],
            bits: 1, segment: 0, root: 0x20000000, fixups: (1, 8), definition_fixups: (0, 0),
        };
        let mut play = Play {
            externals: vec![], pages: vec![], segments: vec![Segment::parse([0xff; 16])], sizes: vec![],
        };
        assert!(entry.stripped_geometry(&zone, &play));
        for invalid in [
            ResourceEntry { segment: -1, ..entry },
            ResourceEntry { segment: 1, ..entry },
            ResourceEntry { type_index: 1, ..entry },
            ResourceEntry { flags: 0, ..entry },
            ResourceEntry { bits: 0, ..entry },
        ] {
            assert!(!invalid.stripped_geometry(&zone, &play));
        }
        for byte in 0..16 {
            let mut raw = [0xff; 16];
            raw[byte] = 0;
            play.segments[0] = Segment::parse(raw);
            assert!(!entry.stripped_geometry(&zone, &play));
        }
    }

    #[test]
    fn sound_candidates_must_agree_on_all_bytes_and_cover_the_chunks() {
        use crate::sound::{Chunk, Permutation, XMA2};
        let sound = Sound {
            name: "test".into(),
            flags: 0,
            class: 0,
            codec: Codec {
                sample_rate: 1,
                encoding: 1,
                compression: XMA2,
            },
            playback: None,
            scale: None,
            max_play_time: 0,
            resource: 0,
            ranges: vec![PitchRange {
                name: "range".into(),
                parameters: None,
                required: 1,
                permutations: vec![Permutation {
                    name: "voice".into(),
                    skip_fraction: 0,
                    gain: 0,
                    sample_size: 1,
                    chunks: vec![Chunk {
                        offset: 1,
                        size: 2,
                        flags: 0,
                        buffer_start: 0,
                        buffer_end: 1,
                    }],
                    mouth: Default::default(),
                }],
            }],
        };
        let (blob, pages) = pages_blob(
            &[
                PageSpec {
                    data: vec![0, 1, 2],
                    deflate: false,
                },
                PageSpec {
                    data: vec![0, 1, 2],
                    deflate: true,
                },
                PageSpec {
                    data: vec![0, 1, 3],
                    deflate: false,
                },
            ],
            -1,
        );
        let mut map = H3Map::open(Cursor::new(tag_map(&blob, &pages, &[]))).unwrap();
        let play = map.play().unwrap();
        let mut index = ResourceIndex::default();
        index.add("sounds.map".into(), map).unwrap();
        let row = |page: usize, length: usize| Samples {
            codec: sound.codec,
            ranges: sound.ranges.clone(),
            parts: vec![(
                SourceSpan {
                    file: "sounds.map".into(),
                    page: play.pages[page],
                    offset: 0,
                },
                length,
            )],
        };
        assert!(index.sound(&sound).unwrap().is_none());
        // The same recording under another path stands in for one with no
        // bytes of its own; one with another take does not.
        index.samples.insert("elsewhere".into(), vec![row(0, 3)]);
        assert_eq!(index.sound(&sound).unwrap().unwrap(), [0, 1, 2]);
        let mut renamed = row(0, 3);
        renamed.ranges[0].permutations[0].name = "other".into();
        index.samples.insert("elsewhere".into(), vec![renamed]);
        assert!(index.sound(&sound).unwrap().is_none());
        index.samples.remove("elsewhere");
        let mut wrong = row(2, 3);
        wrong.ranges[0].permutations[0].name = "other".into();
        index
            .samples
            .insert(sound.name.clone(), vec![wrong, row(0, 3), row(1, 3)]);
        assert_eq!(index.sound(&sound).unwrap().unwrap(), [0, 1, 2]);
        // The one flag that is the map's own does not hide a populated copy.
        // Any other difference in a chunk does.
        let chunk = |change: fn(&mut Chunk)| {
            let mut r = row(0, 3);
            change(&mut r.ranges[0].permutations[0].chunks[0]);
            r
        };
        index.samples.insert(sound.name.clone(), vec![chunk(|c| c.flags ^= 0x08)]);
        assert_eq!(index.sound(&sound).unwrap().unwrap(), [0, 1, 2]);
        let others: [fn(&mut Chunk); 3] = [|c| c.flags ^= 0x20, |c| c.size -= 1, |c| c.buffer_end += 1];
        for change in others {
            index.samples.insert(sound.name.clone(), vec![chunk(change)]);
            assert!(matches!(index.sound(&sound), Err(Error::NoSamples(_))));
        }
        for rows in [vec![row(0, 3), row(2, 3)], vec![row(2, 3), row(0, 3)]] {
            index.samples.insert(sound.name.clone(), rows);
            assert!(
                matches!(index.sound(&sound), Err(Error::NoSamples(e)) if e.contains("disagree"))
            );
        }
        index.samples.insert(sound.name.clone(), vec![row(0, 2)]);
        assert!(matches!(index.sound(&sound), Err(Error::Page(_))));
    }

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
