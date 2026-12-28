//! What the level's scripts call by name and the picture of a cutscene
//! needs (docs/apps/studio/cinematics.md, "Halo 2's own cutscenes"): the
//! named objects of every type, people too, each with where the level puts
//! it and what it is, and the words of the cutscene titles. Read from the
//! scenario tag: the editor's own placements have no people among them.

use std::io::{Read, Seek};

use hs::cinematic::level::{self, Title};
use map::scenario_layout::BLOCKS;
use map::{Map, TagId};
use scenario_edit::geometry::Vec3;
use tags::StringId;
use tags::localization::{Language, Localization};

use super::elements;

/// The scenario's object names: a name, the type of what it is, and which
/// of its placements.
const NAMES: (usize, usize) = (0x48, 0x24);
const NAME_LEN: usize = 32;
/// The people placed in the level, and what each can be.
const PEOPLE: Block = Block { object_type: PERSON, rows: (0x60, 0x54), palette: (0x68, 0x28) };
const PERSON: i16 = 0;
/// The `unic` tag the cutscene titles have their words in.
const TITLE_WORDS: usize = 0x200;
/// As much of the scenario as this reads.
fn need() -> usize {
    let lists = blocks().flat_map(|b| [b.rows.0, b.palette.0]);
    lists.chain([NAMES.0, level::TITLES.0, TITLE_WORDS]).max().unwrap_or_default() + 8
}

/// Where the placements of a type are in the scenario, and their palette.
#[derive(Clone, Copy, Debug)]
struct Block {
    object_type: i16,
    rows: (usize, usize),
    palette: (usize, usize),
}

/// An object of the level the scripts call by name.
#[derive(Clone, Debug, PartialEq)]
pub struct Named {
    pub name: String,
    /// The tag it is. None where its placement names none.
    pub object: Option<TagId>,
    pub position: Vec3,
    /// Which way it faces, radians.
    pub yaw: f32,
    /// It is somebody.
    pub person: bool,
}

/// A cutscene title of the level.
#[derive(Clone, Debug, PartialEq)]
pub struct TitleWords {
    pub name: String,
    /// What the screen says, in English.
    pub text: String,
    /// The fade in, the time from the start to the fade out, and the fade
    /// out, seconds.
    pub seconds: [f32; 3],
}

impl TitleWords {
    /// How long it is up, and how long it comes and goes: ticks.
    pub fn ticks(&self) -> [u32; 3] {
        let of = |s: f32| if s.is_finite() { (s.max(0.0) * hs::cinematic::TICKS_PER_SECOND as f32).round() as u32 } else { 0 };
        let [come, until, go] = self.seconds.map(of);
        [(until + go).max(1), come.min(until + go), go.min(until + go)]
    }
}

fn word(e: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(e.get(at..at + 4)?.try_into().ok()?))
}

fn half(e: &[u8], at: usize) -> Option<i16> {
    Some(i16::from_le_bytes(e.get(at..at + 2)?.try_into().ok()?))
}

fn real(e: &[u8], at: usize) -> Option<f32> {
    word(e, at).map(f32::from_bits).filter(|v| v.is_finite())
}

/// An object name: the name, the type of what it is, and which placement.
fn name(e: &[u8]) -> Option<(String, i16, usize)> {
    let text = e.get(..NAME_LEN)?;
    let end = text.iter().position(|b| *b == 0).unwrap_or(NAME_LEN);
    let index = usize::try_from(half(e, NAME_LEN + 2)?).ok()?;
    (end > 0).then(|| (String::from_utf8_lossy(&text[..end]).into_owned(), half(e, NAME_LEN).unwrap_or(-1), index))
}

/// The placement `row` as the object `name`, with the palette of its type.
fn placed(name: String, row: &[u8], palette: &[Vec<u8>], person: bool) -> Option<Named> {
    let kind = half(row, 0).and_then(|i| palette.get(usize::try_from(i).ok()?));
    let object = kind.and_then(|p| word(p, 4)).map(TagId).filter(|id| *id != TagId::NULL);
    let position = [real(row, 8)?, real(row, 12)?, real(row, 16)?];
    Some(Named { name, object, position, yaw: real(row, 20)?, person })
}

fn blocks() -> impl Iterator<Item = Block> {
    let of = |b: &map::scenario_layout::BlockDef| {
        let palette = b.palette.as_ref()?;
        Some(Block {
            object_type: b.object_type?,
            rows: (b.offset as usize, b.stride as usize),
            palette: (palette.offset as usize, palette.stride as usize),
        })
    };
    std::iter::once(PEOPLE).chain(BLOCKS.iter().filter_map(of))
}

/// The start of the scenario tag, as much as this needs of it.
fn header<R: Read + Seek>(map: &mut Map<R>) -> Result<Vec<u8>, String> {
    let at = map.scenario().ok_or("the map has no scenario")?.location.ok_or("the scenario has no tag data")?;
    let need = need();
    if (at.size as usize) < need {
        return Err("the scenario header is truncated".to_owned());
    }
    let offset = at.file_offset().map_err(|e| e.to_string())?;
    map.read_file_range(offset, need as u64).map_err(|e| e.to_string())
}

/// Every named object of the level that is placed.
pub fn objects<R: Read + Seek>(map: &mut Map<R>) -> Result<Vec<Named>, String> {
    let header = header(map)?;
    let names: Vec<_> = elements(map, &header, NAMES)?.1.iter().filter_map(|e| name(e)).collect();
    let mut found = Vec::new();
    for block in blocks() {
        let mine = |t: i16| t == block.object_type;
        if !names.iter().any(|(_, t, _)| mine(*t)) {
            continue;
        }
        let (_, rows) = elements(map, &header, block.rows)?;
        let (_, palette) = elements(map, &header, block.palette)?;
        found.extend(names.iter().filter(|(_, t, _)| mine(*t)).filter_map(|(name, t, index)| {
            placed(name.clone(), rows.get(*index)?, &palette, *t == PERSON)
        }));
    }
    Ok(found)
}

/// The level's cutscene titles by name, with their words.
pub fn titles<R: Read + Seek>(map: &mut Map<R>) -> Result<Vec<TitleWords>, String> {
    let header = header(map)?;
    let (_, rows) = elements(map, &header, level::TITLES)?;
    let rows: Vec<Title> = rows.iter().filter_map(|e| Title::parse(e)).collect();
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let words = word(&header, TITLE_WORDS + 4).map(TagId).filter(|id| *id != TagId::NULL);
    let words = words.ok_or("the level names no words for its titles")?;
    let said = Localization::read(map).map_err(|e| e.to_string())?;
    let unic = said.unic(map, words).map_err(|e| e.to_string())?;
    let strings = map.strings();
    let title = |t: &Title| {
        let id = StringId(t.name_id);
        Some(TitleWords {
            name: id.resolve(strings).ok().flatten()?.to_owned(),
            text: said.text_in(&unic, id, Language::English).ok().flatten().unwrap_or_default(),
            seconds: t.seconds,
        })
    };
    Ok(rows.iter().filter_map(title).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enough_of_the_level_is_read_for_every_list_that_is_looked_in() {
        for block in blocks() {
            assert!(block.rows.0 + 8 <= need() && block.palette.0 + 8 <= need(), "type {}", block.object_type);
        }
        assert!(TITLE_WORDS + 8 <= need());
    }

    #[test]
    fn a_name_leads_to_its_placement_and_what_it_is() {
        let mut row = vec![0; NAMES.1];
        row[..5].copy_from_slice(b"guide");
        row[34..36].copy_from_slice(&2i16.to_le_bytes());
        let (guide, kind, index) = name(&row).unwrap();
        assert_eq!((guide.as_str(), kind, index), ("guide", PERSON, 2));
        // One of nothing that is placed.
        row[34..36].copy_from_slice(&(-1i16).to_le_bytes());
        assert_eq!(name(&row), None);

        let mut palette = vec![vec![0; 0x28]; 2];
        palette[1][4..8].copy_from_slice(&0xe123_0007u32.to_le_bytes());
        let mut at = vec![0; PEOPLE.rows.1];
        at[..2].copy_from_slice(&1i16.to_le_bytes());
        for (i, v) in [1.0f32, 2.0, 3.0, 0.5].into_iter().enumerate() {
            at[8 + 4 * i..12 + 4 * i].copy_from_slice(&v.to_le_bytes());
        }
        let him = placed(guide, &at, &palette, true).unwrap();
        assert_eq!((him.object, him.position, him.yaw), (Some(TagId(0xe123_0007)), [1.0, 2.0, 3.0], 0.5));
        at[..2].copy_from_slice(&9i16.to_le_bytes());
        assert_eq!(placed("x".into(), &at, &palette, true).unwrap().object, None);
    }

    #[test]
    fn a_title_is_up_for_what_the_level_says() {
        let title = |seconds| TitleWords { name: "one".into(), text: "One".into(), seconds };
        assert_eq!(title([1.0, 4.0, 2.0]).ticks(), [180, 30, 60]);
        assert_eq!(title([0.0, 0.0, 0.0]).ticks(), [1, 0, 0]);
    }

    #[test]
    fn each_type_has_one_block() {
        let mut types: Vec<i16> = blocks().map(|b| b.object_type).collect();
        types.sort_unstable();
        let count = types.len();
        types.dedup();
        assert_eq!(types.len(), count);
    }
}
