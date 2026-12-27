//! What follows a map in its file, through a build
//! (docs/tools/scenario-edit/level-document.md, "The build"): the areas of
//! its flags (`game_markers::record`) and what Forge says of its spawners
//! and starting points ([`crate::record`]). A map saved from Studio or
//! made in Forge has them, and the map's own structures have no place for
//! them, so a build that lays the map out again takes the map alone
//! ([`map_of`], [`split`]) and carries them over ([`Tail`]), with what a
//! package's `level` item or a Forge document changes laid over ([`Laid`]).
//!
//! What is laid over wins, flag by flag and property by property: it was
//! made on this map, after what the map was saved with. What it does not
//! name stays the map's.
use std::collections::BTreeMap;
use std::io::{Cursor, Read, Seek, SeekFrom};

use game_markers::Area;
use game_markers::record::{self, Flag, Row};
use map::Map;
use map::scenario_layout::{self as layout, BlockKind};

use crate::record::ForgeRecord;
use crate::{EntryOp, ForgeDoc, Resolved, entry, resolve_following};

/// The map in `file` without what follows it, which nothing that takes a map
/// apart (`map::build::TagSet`) has a place for.
pub fn map_of<R: Read + Seek>(mut file: R) -> map::Result<Map<R>> {
    let len = file.seek(SeekFrom::End(0))?;
    let tail = record::tail_len(&mut file, len);
    Map::from_region(file, 0, len - tail)
}

/// The map in the bytes of `file`, and what follows it.
pub fn split(file: &[u8]) -> (&[u8], &[u8]) {
    let len = file.len() as u64;
    let tail = record::tail_len(&mut Cursor::new(file), len);
    file.split_at((len - tail) as usize)
}

/// What a `level` item or a Forge document changes of what follows the map.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Laid {
    /// Where each row of a list the records name was before the item; none
    /// for one it added.
    pub from: BTreeMap<BlockKind, Vec<Option<u32>>>,
    /// The areas it gives, by flag; none for a flag whose area it takes off.
    pub areas: Vec<(usize, Option<Area>)>,
}

// An area's numbers are finite: `Area::validate` passed.
impl Eq for Laid {}

/// The lists the records name rows of.
pub const LISTS: [BlockKind; 3] =
    [BlockKind::NetgameFlags, BlockKind::NetgameEquipment, BlockKind::StartingLocations];

impl Laid {
    /// Where row `was` of `list` is after the item, if it is still there.
    fn now(&self, list: BlockKind, was: u32) -> Option<u32> {
        let Some(from) = self.from.get(&list) else { return Some(was) };
        from.iter().position(|f| *f == Some(was)).map(|i| i as u32)
    }
}

/// The bytes that follow the map read from `built`, which was made of `base`
/// and what `laid` says. A record of the base that does not read is left
/// out, as the game leaves it, and `skipped` names it.
pub fn of<B: Read + Seek, R: Read + Seek>(
    base: B,
    built: R,
    laid: Option<&Laid>,
    skipped: &mut Vec<String>,
) -> Result<Vec<u8>, String> {
    let (mut tail, unread) = Tail::read(base)?;
    skipped.extend(unread.into_iter().map(|why| format!("{why}, so it has none")));
    if let Some(laid) = laid {
        tail.lay(laid);
    }
    tail.encode(built)
}

/// What follows a map, by the rows of the map it is for.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tail {
    /// Each flag's area and whether its play form shows in a match.
    flags: BTreeMap<u32, (Option<Area>, bool)>,
    pub forge: ForgeRecord,
}

impl Tail {
    /// What follows the map in `file`, and what of it does not read.
    pub fn read<R: Read + Seek>(mut file: R) -> Result<(Self, Vec<String>), String> {
        let mut unread = Vec::new();
        let rows = record::read_tail(&mut file).unwrap_or_else(|e| {
            unread.push(format!("the areas saved with the map do not read ({e})"));
            None
        });
        let forge = ForgeRecord::read_tail(&mut file).unwrap_or_else(|e| {
            unread.push(format!("what Forge saved with the map does not read ({e})"));
            None
        });
        let rows = rows.unwrap_or_default();
        let had = if rows.is_empty() { Vec::new() } else { flags(file)? };
        Ok((Self { flags: placed(&rows, &had), forge: forge.unwrap_or_default() }, unread))
    }

    /// Follow the rows to where `laid` has them, and lay its areas over.
    pub fn lay(&mut self, laid: &Laid) {
        self.flags = std::mem::take(&mut self.flags)
            .into_iter()
            .filter_map(|(was, said)| Some((laid.now(BlockKind::NetgameFlags, was)?, said)))
            .collect();
        for (at, area) in &laid.areas {
            self.flags.entry(*at as u32).or_default().0 = area.clone();
        }
        self.forge = moved(std::mem::take(&mut self.forge), laid);
    }

    /// Lay what `doc` says over that of its base map, whose rows
    /// `base_counts` counts: its areas and the properties of its Forge
    /// record. Which flags it shows is for the caller to say
    /// ([`Self::show`]), who knows which of them have a play form. Answers
    /// where the document's entries are in the map it builds.
    pub fn lay_document(
        &mut self,
        doc: &ForgeDoc,
        base_counts: &BTreeMap<BlockKind, u32>,
    ) -> crate::Result<Resolved> {
        let resolved = resolve_following(&doc.ops, base_counts, &LISTS)?;
        let areas = entry::last_said(&doc.ops, |edit| match edit {
            EntryOp::Area { area, .. } => Some(area.as_ref()),
            _ => None,
        });
        self.lay(&Laid {
            from: LISTS.iter().filter_map(|&b| Some((b, resolved.was(b)?))).collect(),
            areas: areas
                .into_iter()
                .filter_map(|(end, area)| Some((resolved.index(end)? as usize, area.map(crate::Area::marker_area))))
                .collect(),
        });
        self.forge.lay(&doc.ops, &resolved);
        Ok(resolved)
    }

    /// Flag `flag`'s area.
    pub fn area(&self, flag: u32) -> Option<&Area> {
        self.flags.get(&flag)?.0.as_ref()
    }

    /// Show flag `flag`'s play form in a match, or hide it.
    pub fn show(&mut self, flag: u32, on: bool) {
        self.flags.entry(flag).or_default().1 = on;
    }

    /// The bytes that go after the map in `built`; none when there is
    /// nothing to say.
    pub fn encode<R: Read + Seek>(&self, built: R) -> Result<Vec<u8>, String> {
        let mut out = if self.forge.is_empty() { Vec::new() } else { self.forge.encode() };
        if self.flags.is_empty() {
            return Ok(out);
        }
        let rows = self.rows(&flags(built)?);
        if rows.len() > record::MAX_ROWS {
            return Err(format!("{} flags have an area or are shown, and a map keeps {}", rows.len(), record::MAX_ROWS));
        }
        if !rows.is_empty() {
            out.extend(record::encode(&rows));
        }
        Ok(out)
    }

    /// The rows of the areas record for the flags `now` of the built map.
    fn rows(&self, now: &[Flag]) -> Vec<Row> {
        self.flags
            .iter()
            .filter(|(_, (area, show))| area.is_some() || *show)
            .filter_map(|(&index, (area, show))| {
                let flag = now.get(index as usize)?;
                Some(Row {
                    index,
                    flag_type: flag.flag_type,
                    identifier: flag.identifier,
                    at: flag.at,
                    area: area.clone(),
                    show: *show,
                })
            })
            .collect()
    }
}

/// What `rows` say of the flags `had`, by flag; a row that finds none is
/// left out.
fn placed(rows: &[Row], had: &[Flag]) -> BTreeMap<u32, (Option<Area>, bool)> {
    let (found, _) = record::place_rows(rows, had);
    found.into_iter().map(|(at, row)| (at as u32, (row.area.clone(), row.show))).collect()
}

/// `forge`, which names rows by their place, over the rows as they are now.
fn moved(mut forge: ForgeRecord, laid: &Laid) -> ForgeRecord {
    let spawner = |at: u32| laid.now(BlockKind::NetgameEquipment, at);
    let start = |at: u32| laid.now(BlockKind::StartingLocations, at);
    forge.spare_clips = forge.spare_clips.into_iter().filter_map(|(at, n)| Some((spawner(at)?, n))).collect();
    forge.held_back = forge.held_back.into_iter().filter_map(spawner).collect();
    forge.weights = forge.weights.into_iter().filter_map(|(at, w)| Some((start(at)?, w))).collect();
    forge
}

/// Every netgame flag of the map in `file`, as an areas record finds it.
fn flags<R: Read + Seek>(file: R) -> Result<Vec<Flag>, String> {
    read_flags(file).map_err(|e| format!("reading the map's flags: {e}"))
}

fn read_flags<R: Read + Seek>(file: R) -> map::Result<Vec<Flag>> {
    let mut map = Map::from_reader(file)?;
    let Some(scenario) = map.scenario() else { return Ok(Vec::new()) };
    let scenario = scenario.location.ok_or(map::Error::NoTagData)?.file_offset()?;
    let def = layout::block(BlockKind::NetgameFlags);
    let head = map.read_file_range(scenario + u64::from(def.offset), 8)?;
    let word = |b: &[u8], at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    let (count, address) = (word(&head, 0), word(&head, 4));
    if count == 0 {
        return Ok(Vec::new());
    }
    let size = count.checked_mul(def.stride).ok_or(map::Error::Limit)?;
    let at = map.file_offset(address, size)?;
    let rows = map.read_file_range(at, u64::from(size))?;
    let half = |b: &[u8], at: usize| i16::from_le_bytes([b[at], b[at + 1]]);
    let float = |b: &[u8], at: usize| f32::from_bits(word(b, at));
    let flag = |b: &[u8]| Flag { flag_type: half(b, 0x10), identifier: half(b, 0x14), at: [0, 4, 8].map(|at| float(b, at)) };
    Ok(rows.chunks_exact(def.stride as usize).map(flag).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flag(x: f32) -> Flag {
        Flag { flag_type: 11, identifier: 0, at: [x, 0.0, 0.0] }
    }

    fn row(index: u32, x: f32, radius: f32, show: bool) -> Row {
        let f = flag(x);
        Row { index, flag_type: 11, identifier: 0, at: f.at, area: Some(Area::sphere(radius)), show }
    }

    fn said(rows: &[Row]) -> Vec<(u32, Option<Area>, f32, bool)> {
        rows.iter().map(|r| (r.index, r.area.clone(), r.at[0], r.show)).collect()
    }

    #[test]
    fn the_maps_areas_stay_with_their_flags_and_the_levels_lie_over_them() {
        let had = [flag(0.0), flag(1.0), flag(2.0), flag(3.0)];
        let rows = [row(0, 0.0, 1.0, true), row(1, 1.0, 1.5, false), row(2, 2.0, 2.0, false), row(3, 3.0, 3.0, true)];
        // Nothing said: a flag that was moved keeps its area, at its new place.
        let mut now = had;
        now[2].at[0] = 9.0;
        let over = |laid: &Laid, now: &[Flag]| {
            let mut tail = Tail { flags: placed(&rows, &had), ..Tail::default() };
            tail.lay(laid);
            tail.rows(now)
        };
        let kept = over(&Laid::default(), &now);
        assert_eq!(kept.len(), 4);
        assert_eq!((kept[2].at[0], &kept[2].area), (9.0, &rows[2].area));

        // Flag 1 is gone, one is new, and the level says three areas.
        let laid = Laid {
            from: [(BlockKind::NetgameFlags, vec![Some(0), Some(2), Some(3), None])].into(),
            areas: vec![(1, Some(Area::sphere(7.0))), (2, None), (3, Some(Area::sphere(8.0)))],
        };
        let now = [flag(0.0), flag(2.0), flag(3.0), flag(4.0)];
        assert_eq!(
            said(&over(&laid, &now)),
            [
                (0, Some(Area::sphere(1.0)), 0.0, true),
                (1, Some(Area::sphere(7.0)), 2.0, false),
                (2, None, 3.0, true),
                (3, Some(Area::sphere(8.0)), 4.0, false),
            ]
        );
    }

    #[test]
    fn what_forge_says_follows_the_rows_it_names() {
        let forge = ForgeRecord { spare_clips: [(0, 2), (1, 3)].into(), held_back: [1].into(), ..ForgeRecord::default() };
        let laid = Laid { from: [(BlockKind::NetgameEquipment, vec![None, Some(1)])].into(), areas: Vec::new() };
        let now = moved(forge.clone(), &laid);
        assert_eq!((now.spare_clips, now.held_back), ([(1, 3)].into(), [1].into()));
        assert_eq!(moved(forge.clone(), &Laid::default()), forge);
    }
}
