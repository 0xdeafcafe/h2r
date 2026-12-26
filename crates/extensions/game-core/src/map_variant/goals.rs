//! The game types a map variant has goals for, in the picker's line
//! (docs/extensions/forge/forge-map-variants-files.md, "The lobby").
//!
//! A goal is a netgame flag, and its type says its game type
//! (`forge_doc::games::goal_games`). The flags are the base map's with the
//! variant's edits, so the line covers what the variant keeps, adds and
//! removes. The base map is read once for a picker, from its file. One
//! that is not ready to read leaves the lines as they are: the picker
//! never waits for a map.

use std::path::Path;
use std::sync::{Arc, Mutex, TryLockError};

use forge_doc::MapRows;
use forge_doc::games::{ENGINES, GameSet, goal_games};

use crate::lobby_mode::VariantEntry;

/// Adds the game types with goals to the line of each usable variant of
/// the lobby's map `map`.
pub fn describe(listed: &mut [VariantEntry], data: &Path, map: Option<u32>, vfs: &Arc<Mutex<vfs::Vfs>>) {
    if !listed.iter().any(|v| v.sentence.is_none()) {
        return;
    }
    let Some(base) = map.and_then(crate::map_select::short_name_of) else { return };
    let Some(path) = map.and_then(crate::map_select::selected_path) else { return };
    let rows = match rows(&path, vfs) {
        Ok(Some(rows)) => rows,
        Ok(None) => return,
        Err(e) => {
            logging::warn!(target: "map_variants", "the goals of {base} could not be read: {e}");
            return;
        }
    };
    let installed = super::installed(&base);
    for entry in listed.iter_mut().filter(|v| v.sentence.is_none()) {
        let goals = forge::files::variants::load(data, &base, &entry.file, installed.as_ref())
            .map_err(|e| e.to_string())
            .and_then(|doc| goal_games(&rows, Some(&doc)).map_err(|e| e.to_string()));
        match goals {
            Ok(goals) => entry.detail = format!("{} {}", entry.detail, line(goals)).trim().to_owned(),
            Err(e) => logging::warn!(target: "map_variants", "the goals of {} could not be read: {e}", entry.name),
        }
    }
}

/// The map file's placements, or `None` while it is not ready to read.
fn rows(path: &str, vfs: &Arc<Mutex<vfs::Vfs>>) -> Result<Option<MapRows>, String> {
    vfs::level_map::as_background_reader(|| {
        {
            let mut v = match vfs.try_lock() {
                Ok(v) => v,
                Err(TryLockError::Poisoned(e)) => e.into_inner(),
                Err(TryLockError::WouldBlock) => return Ok(None),
            };
            if v.resolves_on_use(path) && v.prepare(path) {
                return Ok(None);
            }
        }
        let file = crate::bots_nav_auto::VfsFile::open(Arc::clone(vfs), path).map_err(|e| e.to_string())?;
        let mut map = ::map::Map::from_reader(std::io::BufReader::new(file)).map_err(|e| e.to_string())?;
        forge_doc::rows_of_file(&mut map).map(Some).map_err(|e| e.to_string())
    })
}

/// The sentence for a variant with goals for `games`. Slayer and
/// Juggernaut need none, so a variant with the other five has goals for
/// every game type.
pub fn line(games: GameSet) -> String {
    let needs: Vec<i32> = ENGINES.iter().map(|(i, _)| *i).filter(|i| ![2, 7].contains(i)).collect();
    if games.is_empty() {
        "No goals.".into()
    } else if games == GameSet::of(&needs) {
        "Goals for every game type.".into()
    } else {
        format!("Goals for {games}.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_names_the_game_types_with_goals() {
        assert_eq!(line(GameSet::NONE), "No goals.");
        assert_eq!(line(GameSet::of(&[1, 4])), "Goals for King of the Hill, Capture the Flag.");
        assert_eq!(line(GameSet::of(&[1, 3, 4, 8, 9])), "Goals for every game type.");
        assert_eq!(line(GameSet::of(&[1, 3, 4, 8])).matches(',').count(), 3);
    }
}
