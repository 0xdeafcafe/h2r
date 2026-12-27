//! The Forge map variant a playlist entry plays
//! (docs/extensions/forge/forge-map-variants-files.md, "How a pick names a
//! map variant"): an entry plays its map plain, or as one variant of it.
//!
//! The hopper file has no room for a map variant, so the entries' variants
//! are a table saved beside it (`live_proto::hopper::map_variants`):
//! [`table`] reads it out of a working copy and [`give`] puts one back in.
//! In the working copy it is a field of the entry
//! ([`EditRecord::map_variant`]), so a move or a copy of the entry takes it
//! along.

use live_proto::hopper::map_variants::Table;
use live_proto::hopper::{HopperFile, RECORD, VARIANT_AT, defaults};
use live_proto::maps::MapId;

use crate::model::{EditHopper, EditRecord, is_unused, slot_bytes};

/// A map variant an entry can be given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapVariantChoice {
    /// The id the entry keeps: the map the variant builds.
    pub id: MapId,
    pub name: String,
    /// The file stem of the map it is a variant of.
    pub map: String,
    /// Where it was found: the editor's own name for the document.
    pub asset: String,
}

impl MapVariantChoice {
    /// Whether it is a variant of the map with level id `level`.
    pub fn is_of(&self, level: u32) -> bool {
        defaults::map_file(level).is_some_and(|m| m.eq_ignore_ascii_case(&self.map))
    }
}

/// Gives entry `r` the map variant `pick`, or with `None` its map plain. A
/// variant of another map is refused in the words the server refuses it
/// with.
pub fn set(r: &mut EditRecord, pick: Option<&MapVariantChoice>) -> Result<(), String> {
    if let Some(v) = pick
        && !v.is_of(r.id)
    {
        let map = defaults::map_file(r.id).map_or_else(|| r.id.to_string(), str::to_owned);
        return Err(format!(
            "{} is a variant of {}, and the entry's map is {map}",
            v.name, v.map
        ));
    }
    r.map_variant = pick.map(|v| v.id);
    Ok(())
}

/// Gives entry `r` another map, which drops its map variant: that was one
/// of the map it had.
pub fn set_map(r: &mut EditRecord, level: u32) {
    if r.id != level {
        r.id = level;
        r.map_variant = None;
    }
}

/// The levels an entry can be on, by map id and name: the disc's, then the
/// Map Pack's.
pub fn levels() -> impl Iterator<Item = (u32, &'static str)> {
    defaults::RETAIL_MAPS.iter().chain(&defaults::MAP_PACK_MAPS).copied()
}

/// The name of the level with map id `id`.
pub fn level_name(id: u32) -> String {
    levels().find(|(level, _)| *level == id).map_or_else(|| format!("Level {id}"), |(_, name)| name.to_owned())
}

/// The table to save beside the file `hoppers` is written to. A playlist
/// being removed keeps none.
pub fn table(hoppers: &[EditHopper]) -> Table {
    let mut out = Table::new();
    for h in hoppers.iter().filter(|h| !is_unused(h)) {
        for (j, r) in h.records.iter().enumerate() {
            if let Some(id) = r.map_variant {
                out.insert((h.index, j), id);
            }
        }
    }
    out
}

/// Gives the entries of a working copy just loaded the map variants
/// `table` has for them. A row for an entry the file does not have is
/// refused, before any is given.
pub fn give(hoppers: &mut [EditHopper], table: &Table) -> Result<(), String> {
    for &(h, j) in table.keys() {
        if hoppers.get(h).is_none_or(|h| j >= h.records.len()) {
            return Err(format!(
                "playlist {} has no entry {} to give a map variant",
                h + 1,
                j + 1
            ));
        }
    }
    for (&(h, j), id) in table {
        hoppers[h].records[j].map_variant = Some(*id);
    }
    Ok(())
}

/// What the server would refuse of the entries' map variants: two entries
/// of one playlist with the same map and game variant must have the same
/// map variant, so a host can tell which was drawn.
pub fn conflicts(base: &HopperFile, hoppers: &[EditHopper]) -> Vec<String> {
    let mut out = Vec::new();
    for h in hoppers.iter().filter(|h| !is_unused(h)) {
        if h.records.iter().all(|r| r.map_variant.is_none()) {
            continue;
        }
        let mut drawn: Vec<(u32, Vec<u8>, usize)> = Vec::new();
        for (j, r) in h.records.iter().enumerate() {
            // An entry whose slot cannot be built has its own error.
            let Ok(slot) = slot_bytes(base, r) else {
                continue;
            };
            let game = &slot[VARIANT_AT..RECORD];
            match drawn.iter().find(|(id, g, _)| *id == r.id && g == game) {
                Some(&(_, _, first)) if h.records[first].map_variant != r.map_variant => {
                    out.push(format!(
                        "Playlist {}: entries {} and {} have the same map and game variant, so \
                         they must have the same map variant",
                        h.index + 1,
                        first + 1,
                        j + 1
                    ));
                }
                Some(_) => {}
                None => drawn.push((r.id, game.to_vec(), j)),
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::sample;
    use crate::model::{self, ApplyError, apply, load};

    fn castle() -> MapVariantChoice {
        MapVariantChoice {
            id: MapId([1; 32]),
            name: "Castle".into(),
            map: "midship".into(),
            asset: "item:mine:0".into(),
        }
    }

    /// The sample's third playlist, whose first entry's map is Midship.
    fn at_midship(f: &HopperFile) -> Vec<EditHopper> {
        let m = load(f);
        assert_eq!(m[2].records[0].id, defaults::MIDSHIP);
        m
    }

    #[test]
    fn an_entry_takes_a_variant_of_its_own_map_only() {
        let f = sample();
        let mut m = at_midship(&f);
        set(&mut m[2].records[0], Some(&castle())).unwrap();
        assert_eq!(table(&m), Table::from([((2, 0), castle().id)]));
        assert_eq!(
            set(&mut m[2].records[1], Some(&castle())).unwrap_err(),
            "Castle is a variant of midship, and the entry's map is 21"
        );
        // The same map again keeps it; another one drops it.
        set_map(&mut m[2].records[0], defaults::MIDSHIP);
        assert!(!table(&m).is_empty());
        set_map(&mut m[2].records[0], defaults::LOCKOUT);
        assert!(table(&m).is_empty());
    }

    #[test]
    fn a_variant_moves_and_is_copied_with_its_entry() {
        let f = sample();
        let mut m = at_midship(&f);
        set(&mut m[2].records[0], Some(&castle())).unwrap();
        model::move_record_to(&mut m[2], 0, 3);
        model::duplicate_record(&mut m[2], 3);
        assert_eq!(
            table(&m),
            Table::from([((2, 3), castle().id), ((2, 4), castle().id)])
        );
        model::clear_playlist(&mut m[2]);
        assert!(table(&m).is_empty(), "a removed playlist has none");
    }

    #[test]
    fn a_map_variant_changes_no_byte_of_the_file() {
        let f = sample();
        let mut m = at_midship(&f);
        set(&mut m[2].records[0], Some(&castle())).unwrap();
        assert_ne!(m, load(&f), "it is an edit all the same");
        assert_eq!(apply(&f, &m).unwrap().image(), f.image());
    }

    #[test]
    fn like_entries_have_the_same_map_variant() {
        let f = sample();
        let mut m = at_midship(&f);
        model::duplicate_record(&mut m[2], 0);
        set(&mut m[2].records[0], Some(&castle())).unwrap();
        let said = "Playlist 3: entries 1 and 2 have the same map and game variant, so they must \
                    have the same map variant";
        assert_eq!(conflicts(&f, &m), [said]);
        assert_eq!(
            apply(&f, &m).unwrap_err(),
            ApplyError::Invalid(vec![said.into()])
        );
        set(&mut m[2].records[1], Some(&castle())).unwrap();
        assert!(conflicts(&f, &m).is_empty());
        assert!(apply(&f, &m).is_ok());
    }

    #[test]
    fn a_table_goes_back_onto_the_file_it_was_read_from() {
        let f = sample();
        let mut m = load(&f);
        let t = Table::from([((2, 0), castle().id)]);
        give(&mut m, &t).unwrap();
        assert_eq!(table(&m), t);
        let bad = Table::from([((0, 0), castle().id), ((0, 90), castle().id)]);
        let mut fresh = load(&f);
        assert_eq!(
            give(&mut fresh, &bad).unwrap_err(),
            "playlist 1 has no entry 91 to give a map variant"
        );
        assert!(table(&fresh).is_empty(), "nothing was given");
    }
}
