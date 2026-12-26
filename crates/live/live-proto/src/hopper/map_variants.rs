//! The Forge map variant a playlist entry plays
//! (docs/extensions/forge/forge-map-variants-files.md, "How a pick names a
//! map variant"; docs/live/live-server/admin/live-admin.md, "Map variants on
//! entries").
//!
//! An entry's record names a disc map by level id and has no room for a
//! hash, so the server keeps the map variants beside the file: a table by
//! hopper and entry position, published whole as [`HOPPER_VARIANTS_SET`]
//! and naming the file it goes with ([`VariantsSet::file`]). A table for
//! another file than the one served now says nothing.

use std::collections::BTreeMap;

use content_hash::Sha256;
use serde::{Deserialize, Serialize};

use crate::TitleId;
use crate::maps::MapId;

/// `HopperVariantsSet`: the map variants of a hopper file's entries
/// (server-signed, on [`stream`]). Data: [`VariantsSet`].
pub const HOPPER_VARIANTS_SET: &str = "HopperVariantsSet";

/// Every event type of this module; only the server's own endpoints write
/// them.
pub const KINDS: [&str; 1] = [HOPPER_VARIANTS_SET];

/// The stream a title's table is kept on.
pub fn stream(title: TitleId) -> String {
    format!("hopper-variants-{title}")
}

/// The table: a map variant by (hopper, entry), both 0-based.
pub type Table = BTreeMap<(usize, usize), MapId>;

/// One row of the table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub hopper: usize,
    pub entry: usize,
    pub map_variant: MapId,
}

/// `HopperVariantsSet` data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VariantsSet {
    pub title_id: TitleId,
    /// The SHA-256 of the published file these rows are positions in.
    pub file: String,
    pub entries: Vec<Row>,
}

/// `PUT /v1/titles/{title}/hopper/map-variants`, and the file the playlist
/// editor keeps beside a saved hopper file ([`beside`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VariantsDoc {
    /// The SHA-256 of the hopper file's bytes: as published for the route
    /// (the download envelope), as saved for the editor's file.
    pub file: String,
    pub entries: Vec<Row>,
}

impl VariantsDoc {
    /// `table`, going with the hopper file whose bytes are `file`.
    pub fn of(file: &[u8], table: &Table) -> Self {
        VariantsDoc {
            file: Sha256::of(file).to_string(),
            entries: rows(table),
        }
    }
}

/// A table's rows, by hopper and entry.
pub fn rows(table: &Table) -> Vec<Row> {
    table
        .iter()
        .map(|(&(hopper, entry), &map_variant)| Row {
            hopper,
            entry,
            map_variant,
        })
        .collect()
}

/// The table of `rows`; a position named twice is refused.
pub fn table(rows: &[Row]) -> Result<Table, String> {
    let mut out = Table::new();
    for r in rows {
        if out.insert((r.hopper, r.entry), r.map_variant).is_some() {
            return Err(format!(
                "playlist {} entry {} has two map variants",
                r.hopper + 1,
                r.entry + 1
            ));
        }
    }
    Ok(out)
}

/// The path the playlist editor keeps a hopper file's map variants at:
/// `<file>.map-variants.json` beside it.
pub fn beside(file: &std::path::Path) -> std::path::PathBuf {
    let mut name = file.file_name().unwrap_or_default().to_owned();
    name.push(".map-variants.json");
    file.with_file_name(name)
}

/// The map variants kept [`beside`] the hopper file at `path`, whose bytes
/// are `file`: empty with no such file. One kept for other bytes, or that
/// does not read, is refused in words, since its rows could name entries
/// that have moved.
pub fn read_beside(path: &std::path::Path, file: &[u8]) -> Result<Table, String> {
    let at = beside(path);
    let bytes = match std::fs::read(&at) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Table::new()),
        Err(e) => return Err(format!("{}: {e}", at.display())),
    };
    let doc: VariantsDoc =
        serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", at.display()))?;
    if doc.file != Sha256::of(file).to_string() {
        return Err(format!(
            "{} is for another version of the playlist file: its map variants were not read",
            at.display()
        ));
    }
    table(&doc.entries).map_err(|e| format!("{}: {e}", at.display()))
}

/// Keeps `table` [`beside`] the hopper file just written at `path` with the
/// bytes `file`; with none to keep, the file an earlier save left goes.
pub fn write_beside(path: &std::path::Path, file: &[u8], table: &Table) -> std::io::Result<()> {
    let at = beside(path);
    if table.is_empty() {
        return match std::fs::remove_file(&at) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let mut json = serde_json::to_vec_pretty(&VariantsDoc::of(file, table))?;
    json.push(b'\n');
    std::fs::write(at, json)
}

/// An entry's map variant as the admin view and `GET /v1/hoppers/pins`
/// show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryVariant {
    pub map_id: MapId,
    /// The variant's id, name and base map; empty when it was deleted.
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub base_map: String,
    /// Published and listed. An entry whose variant is not cannot be played.
    pub available: bool,
}

/// The hash of the game variant in the record slot `slot`: the whole tail of
/// the slot, which every reader of the file has byte for byte.
pub fn record_hash(slot: &[u8]) -> Sha256 {
    Sha256::of(slot.get(super::VARIANT_AT..super::RECORD).unwrap_or_default())
}

/// One playable entry variant as `GET /v1/hoppers/pins` serves it, beside
/// the pins: what lets a ranked session of `hopper_id` take `map_id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HopperVariant {
    /// The hopper's descriptor index, as sessions advertise it.
    pub hopper_id: u32,
    pub entry: u32,
    /// The entry's level id.
    pub map: u32,
    /// The hash of the entry's game variant ([`record_hash`]). With `map`
    /// it tells the entry in the block the game holds, whatever has moved
    /// or left it; an entry of another file does not match.
    pub record: Sha256,
    #[serde(flatten)]
    pub variant: EntryVariant,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_is_its_rows() {
        let t = Table::from([((0, 3), MapId([1; 32])), ((2, 0), MapId([2; 32]))]);
        let r = rows(&t);
        assert_eq!(r[0].hopper, 0);
        assert_eq!(r[0].entry, 3);
        assert_eq!(table(&r).unwrap(), t);
        let twice = [r[0].clone(), r[0].clone()];
        assert_eq!(
            table(&twice).unwrap_err(),
            "playlist 1 entry 4 has two map variants"
        );
    }

    #[test]
    fn the_editors_file_sits_beside_the_hopper_file() {
        assert_eq!(
            beside(std::path::Path::new("/a/multiplayer_hopper.dat")),
            std::path::Path::new("/a/multiplayer_hopper.dat.map-variants.json")
        );
    }

    #[test]
    fn a_kept_table_reads_back_for_its_own_file_only() {
        let dir = std::env::temp_dir().join(format!("map-variants-beside-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("multiplayer_hopper.dat");
        assert_eq!(read_beside(&path, b"a file").unwrap(), Table::new());
        let t = Table::from([((1, 4), MapId([3; 32]))]);
        write_beside(&path, b"a file", &t).unwrap();
        assert_eq!(read_beside(&path, b"a file").unwrap(), t);
        let e = read_beside(&path, b"another").unwrap_err();
        assert!(e.contains("another version of the playlist file"), "{e}");
        std::fs::write(beside(&path), b"{").unwrap();
        assert!(read_beside(&path, b"a file").is_err());
        // An empty table leaves no file, and none is no error.
        write_beside(&path, b"a file", &Table::new()).unwrap();
        assert!(!beside(&path).exists());
        write_beside(&path, b"a file", &Table::new()).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_record_hash_is_its_game_variants_alone() {
        let mut slot = vec![7; crate::hopper::RECORD];
        let hash = record_hash(&slot);
        // The map, the weight and the rest of the head are not in it.
        slot[4] = 9;
        assert_eq!(record_hash(&slot), hash);
        slot[crate::hopper::VARIANT_AT] = 9;
        assert_ne!(record_hash(&slot), hash);
        slot[crate::hopper::VARIANT_AT] = 7;
        *slot.last_mut().unwrap() = 9;
        assert_ne!(record_hash(&slot), hash);
    }

    #[test]
    fn a_served_variant_is_one_flat_object() {
        let v = HopperVariant {
            hopper_id: 2,
            entry: 1,
            map: 50,
            record: Sha256([3; 32]),
            variant: EntryVariant {
                map_id: MapId([1; 32]),
                id: "22".repeat(32),
                name: "Castle".into(),
                base_map: "lockout".into(),
                available: true,
            },
        };
        let json = serde_json::to_value(&v).unwrap();
        assert_eq!(json["map_id"], "01".repeat(32));
        assert_eq!(json["map"], 50);
        assert_eq!(json["record"], "03".repeat(32));
        assert_eq!(serde_json::from_value::<HopperVariant>(json).unwrap(), v);
    }
}
