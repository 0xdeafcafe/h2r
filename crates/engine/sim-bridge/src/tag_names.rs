//! The loaded map's tag paths for the simulation.
//!
//! The game holds no tag path (its tag entries carry a group, a datum and a
//! data address); the names are in the map file. A game's turret detach
//! (`sim_objects::detach_rules`) names its turrets, and the weapons they
//! become, by path, so the host that reads the map's tag index
//! (`game-rules`' `map_tags`, from the map's served bytes before each game start
//! and on a snapshot load: `game_core::loaded_map::publish_tags`) installs the paths here
//! and the unit update's host ([`crate::sim_units`]) asks.

use std::sync::Mutex;

/// One tag by its path: the path as kept (lower case, `\` for the
/// separator), its group's four bytes and its full salted datum.
type Named = (String, [u8; 4], u32);

static NAMES: Mutex<Vec<Named>> = Mutex::new(Vec::new());

fn kept(path: &str) -> String {
    path.replace('/', "\\").to_ascii_lowercase()
}

/// Installs the loaded map's tags `(path, group, datum)`, replacing the last
/// map's.
pub fn set(tags: impl IntoIterator<Item = (String, [u8; 4], u32)>) {
    let all = tags.into_iter().map(|(p, g, d)| (kept(&p), g, d)).collect();
    *NAMES.lock().unwrap_or_else(|e| e.into_inner()) = all;
    sim_objects::detach_rules::set_paths(path_of);
}

/// The path of the tag `datum` (the full salted datum), if the map names it.
pub fn path_of(datum: u32) -> Option<String> {
    let all = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    all.iter().find(|(_, _, d)| *d == datum).map(|(p, _, _)| p.clone())
}

/// The datum of the tag at `path` in the group the four bytes `group` name
/// (read in either byte order), if the map holds one.
pub fn datum_of(path: &str, group: [u8; 4]) -> Option<u32> {
    let path = kept(path);
    let mut reversed = group;
    reversed.reverse();
    let all = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    all.iter().find(|(p, g, _)| *p == path && (*g == group || *g == reversed)).map(|(_, _, d)| *d)
}

#[cfg(test)]
mod tests {
    use super::*;

    // One test: the names are a process static.
    #[test]
    fn a_path_names_its_datum_by_group_in_either_byte_order() {
        set([
            ("Halo3/Objects/Turret".to_string(), *b"vehi", 0x1000_0001),
            ("halo3\\objects\\turret".to_string(), *b"paew", 0x1000_0002),
        ]);
        assert_eq!(path_of(0x1000_0001).as_deref(), Some("halo3\\objects\\turret"));
        assert_eq!(datum_of("HALO3\\objects\\turret", *b"vehi"), Some(0x1000_0001));
        // `weap` kept reversed (`paew`) still answers to `weap`.
        assert_eq!(datum_of("halo3/objects/turret", *b"weap"), Some(0x1000_0002));
        assert_eq!(datum_of("halo3\\objects\\other", *b"weap"), None);
        assert_eq!(path_of(8), None);
        set([]);
        assert_eq!(path_of(0x1000_0001), None);
    }
}
