//! A structure BSP a map names but does not store. A campaign map keeps the
//! tags of a BSP only another mission's file loads: 010_jungle lists
//! `010_bsp_intro`, the opening's cliff, in no zone set, with the collision
//! and lighting geometry definitions whole and a segment with no page. The
//! pages are in 005_intro.map, whose definitions are the same byte for byte.

use std::io::{Read, Seek};

use super::models::{starts, whole_span};
use super::{ResourceIndex, SourceSpan};
use crate::map::Resources;
use crate::resource::{Play, ResourceData, ResourceEntry, Segment, Target, Zone};
use crate::{Error, FourCc, H3Map, Result};

/// What a structure's resource is, whichever map holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Owner {
    /// The resource type's GUID: a type's index is each map's own.
    guid: [u8; 16],
    group: FourCc,
    /// The `sbsp`'s path. A lighting tag's differs between two maps that
    /// light the same BSP, so it has none here.
    name: Option<String>,
}

impl Owner {
    /// `None` for a resource no structure BSP or lighting tag owns.
    pub(crate) fn of<R: Read + Seek>(map: &H3Map<R>, zone: &Zone, e: &ResourceEntry) -> Option<Self> {
        let guid = zone.types.get(e.type_index as usize)?.guid;
        let group = map.tag_group(e.parent).ok()?;
        let name = match group {
            g if Some(g) == FourCc::new("sbsp") => Some(map.tag_name(e.parent)?.to_owned()),
            g if Some(g) == FourCc::new("sLdT") => None,
            _ => return None,
        };
        Some(Self { guid, group, name })
    }
}

/// Whether `data` points into a page and `e`'s segment names none.
pub(crate) fn page_left_out(e: &ResourceEntry, play: &Play, data: &ResourceData) -> bool {
    usize::try_from(e.segment).ok().and_then(|i| play.segments.get(i)) == Some(&Segment::parse([0xff; 16]))
        && data.fixups.values().any(|t| !matches!(t, Target::Definition(_)))
}

struct Row {
    owner: Owner,
    file: String,
    index: usize,
    entry: ResourceEntry,
    definitions: Option<(u32, u32)>,
    source: SourceSpan,
    end: usize,
}

/// The structure resources that have their page, of every map scanned.
#[derive(Default)]
pub(super) struct Structures(Vec<Row>);

impl Structures {
    pub(super) fn index<R: Read + Seek>(&mut self, file: &str, map: &H3Map<R>, zone: &Zone, play: &Play) {
        let starts = starts(play);
        for (index, e) in zone.resources.iter().enumerate() {
            let Some(owner) = Owner::of(map, zone, e) else { continue };
            let Some(seg) = usize::try_from(e.segment).ok().and_then(|i| play.segments.get(i)) else { continue };
            let Some((source, end)) = whole_span::<R>(file, play, &starts, seg) else { continue };
            self.0.push(Row {
                owner,
                file: file.to_owned(),
                index,
                entry: *e,
                definitions: zone.definitions,
                source,
                end,
            });
        }
    }
}

impl<R: Read + Seek> ResourceIndex<R> {
    /// The page bytes of the structure resource `owner` whose definition is
    /// `local`'s, from the maps that store them. The definition holds every
    /// buffer's count, layout and offset, so one that differs in a byte is
    /// another resource. `None` when no map has it. Copies that disagree are
    /// an error.
    pub(crate) fn structure(&self, owner: &Owner, local: &ResourceData) -> Result<Option<Vec<u8>>> {
        let mut found: Option<(String, Vec<u8>)> = None;
        for row in &self.structures.0 {
            if row.owner != *owner || usize::try_from(row.entry.words[1]) != Ok(local.definition.len()) {
                continue;
            }
            let origin = format!("{} resource {}", row.file, row.index);
            if !same_definition(&self.structure_definition(row)?, local) {
                continue;
            }
            let bytes = self
                .read(&row.source)?
                .get(row.source.offset..row.end)
                .ok_or_else(|| Error::Page(format!("{origin}: its span is outside its page")))?
                .to_vec();
            match &found {
                Some((first, b)) if *b != bytes => {
                    return Err(Error::Page(format!("{first} and {origin} hold different bytes for one structure")));
                }
                Some(_) => {}
                None => found = Some((origin, bytes)),
            }
        }
        Ok(found.map(|(_, bytes)| bytes))
    }

    fn structure_definition(&self, row: &Row) -> Result<ResourceData> {
        let file = self
            .files
            .get(&row.file)
            .ok_or_else(|| Error::Page(format!("missing resource file {}", row.file)))?;
        let mut mem = file.lock().map_err(|_| Error::Page("resource stream poisoned".into()))?;
        let mem: &mut Resources<R> = &mut mem;
        ResourceData::read_definition(mem, row.definitions, row.index, &row.entry)
    }
}

fn same_definition(a: &ResourceData, b: &ResourceData) -> bool {
    a.root == b.root && a.definition == b.definition && a.fixups == b.fixups
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource::{MapSet, ResourceType};
    use crate::testing::{PageSpec, TAG_BASE, pages_blob, tag_map};
    use std::io::Cursor;
    use std::sync::Arc;

    /// The first tag's bytes in [`tag_map`]: 24 bytes of definition, then one
    /// fixup (the word at 4 points at byte 2 of the primary page).
    const DEFINITION: [u8; 24] = *b"one buffer of five bytes";
    const FIXUP: [u8; 8] = [0, 0, 0, 4, 0x40, 0, 0, 2];

    fn map(definition: [u8; 24], group: &[u8; 4], page: &[u8]) -> H3Map<Cursor<Vec<u8>>> {
        let (blob, pages) = pages_blob(&[PageSpec { data: page.to_vec(), deflate: true }], -1);
        let mut file = tag_map(&blob, &pages, &[]);
        let at = |file: &[u8], what: &[u8]| file.windows(what.len()).position(|w| w == what).unwrap();
        let tag = at(&file, b"scenario-bytes-here0123456789abcd");
        file[tag..tag + 24].copy_from_slice(&definition);
        file[tag + 24..tag + 32].copy_from_slice(&FIXUP);
        let code = at(&file, b"scnr");
        file[code..code + 4].copy_from_slice(group);
        H3Map::open(Cursor::new(file)).unwrap()
    }

    fn zone(map: &H3Map<Cursor<Vec<u8>>>) -> Zone {
        Zone {
            types: vec![ResourceType { guid: [7; 16] }],
            resources: vec![ResourceEntry {
                parent: map.tag_id(0).unwrap(),
                salt: 1,
                type_index: 0,
                flags: 2,
                words: [0, 24, -1],
                bits: 1,
                segment: 0,
                root: 0x2000_0000,
                fixups: (1, TAG_BASE + 24),
                definition_fixups: (0, 0),
            }],
            definitions: Some((24, TAG_BASE)),
        }
    }

    fn whole(play: &Play, offset: u8) -> Play {
        let mut raw = [0xff; 16];
        raw[..8].copy_from_slice(&[0, 0, 0xff, 0xff, 0, 0, 0, offset]);
        Play { segments: vec![Segment::parse(raw)], ..play.clone() }
    }

    fn index(copies: &[(&str, [u8; 24], &[u8; 4], &[u8])]) -> ResourceIndex<Cursor<Vec<u8>>> {
        let mut index = ResourceIndex::default();
        for &(file, definition, group, page) in copies {
            let mut m = map(definition, group, page);
            let play = whole(&m.play().unwrap(), 1);
            let zone = zone(&m);
            index.structures.index(file, &m, &zone, &play);
            index.add(file.into(), m).unwrap();
        }
        index
    }

    /// 010_jungle's `010_bsp_intro`: read whole from the map that stores it,
    /// and only from a copy with the same definition.
    #[test]
    fn a_structure_without_its_page_is_read_from_the_map_that_has_it() {
        let read = |group: &[u8; 4], copies: &[(&str, [u8; 24], &[u8; 4], &[u8])]| {
            let mut set = MapSet::new(map(DEFINITION, group, b""));
            let (zone, play) = (zone(&set.main), set.main.play().unwrap());
            let play = Play { segments: vec![Segment::parse([0xff; 16])], ..(*play).clone() };
            set.resources = Some(Arc::new(index(copies)));
            set.read_resource(&zone, &play, 0)
        };
        let bytes = |r: Result<ResourceData>| r.unwrap().bytes(Target::Primary(2), 3).map(<[u8]>::to_vec);
        let mut other = DEFINITION;
        other[0] ^= 1;

        for group in [b"sbsp", b"sLdT"] {
            let good = ("005_intro.map", DEFINITION, group, &b"_abcde"[..]);
            let wrong = ("020_base.map", other, group, &b"_vwxyz"[..]);
            assert_eq!(bytes(read(group, &[wrong, good])).unwrap(), b"cde");
            assert_eq!(bytes(read(group, &[good, good])).unwrap(), b"cde");
            let clash = ("030.map", DEFINITION, group, &b"_abcdf"[..]);
            assert!(matches!(read(group, &[good, clash]), Err(Error::Page(e)) if e.contains("different bytes")));
            assert!(matches!(read(group, &[wrong]), Err(Error::Page(e)) if e.contains("no map of the disc")));
        }
        // A model has its own rules (`model_geometry`): it is not filled here.
        let model = read(b"mode", &[("005_intro.map", DEFINITION, b"mode", &b"_abcde"[..])]).unwrap();
        assert!(model.primary.is_none());
    }
}
