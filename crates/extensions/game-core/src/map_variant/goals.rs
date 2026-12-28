//! The game types a map variant has goals for, in the picker's line
//! (docs/extensions/forge/forge-map-variants-files.md, "The lobby").
//!
//! A goal is a netgame flag, and its type says its game type
//! (`forge_doc::games::goal_games`). The flags are the base map's with the
//! variant's edits, so the line covers what the variant keeps, adds and
//! removes. The picker never waits for a map: a thread reads the base map
//! from its file once ([`super::known`] keeps its placements and each
//! variant's goals), and a line whose goals are not read yet says so.

use std::path::Path;
use std::sync::{Arc, Mutex, TryLockError};
use std::time::Duration;

use forge_doc::MapRows;
use forge_doc::games::{ENGINES, GameSet, goal_games};
use timeline::host_clock::Instant;

use super::known::{self, Installed, Shared};
use crate::lobby_mode::VariantEntry;

/// What the line of a variant says until its goals are read.
pub const READING: &str = "Reading its goals\u{2026}";

/// How often a map that is not ready is looked at again, and for how long.
/// The next picker asks for one given up on.
const NOT_READY: Duration = Duration::from_millis(250);
const GIVE_UP: Duration = Duration::from_secs(60);
/// The browser's one thread cannot sleep: there the next picker asks again.
const CAN_WAIT: bool = !cfg!(target_arch = "wasm32");

/// A variant whose goals are wanted: its file, name and document id.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Wanted {
    file: String,
    name: String,
    id: content_hash::Sha256,
}

/// Adds the game types with goals to the line of each usable variant of
/// the lobby's map `map`, as far as they are read, and has the rest read.
pub fn describe(listed: &mut [VariantEntry], data: &Path, map: Option<u32>, vfs: &Arc<Mutex<vfs::Vfs>>) {
    let Some(base) = map.and_then(crate::map_select::short_name_of) else { return };
    let Some(path) = map.and_then(crate::map_select::selected_path) else { return };
    let state = known::shared();
    let wanted = say(&state, &path, listed);
    if wanted.is_empty() || !known::lock(&state).reading_goals.insert(path.clone()) {
        return;
    }
    let (reader, theirs, data, vfs) = (Arc::clone(&state), path.clone(), data.to_owned(), Arc::clone(vfs));
    let spawned = background::spawn("map-variant-goals", move || {
        let rows = || rows(&theirs, &vfs);
        read(&reader, &theirs, &wanted, rows, |file| load(&data, &base, file));
    });
    if let Err(e) = spawned {
        logging::info!(target: "map_variants", "no thread to read the variants' goals on: {e}");
        known::lock(&state).reading_goals.remove(&path);
    }
}

fn load(data: &Path, base: &str, file: &str) -> Result<forge_doc::ForgeDoc, String> {
    let Installed::Read(installed) = super::installed(base) else {
        return Err(format!("{base} is not hashed yet"));
    };
    forge::files::variants::load(data, base, file, installed.as_ref()).map_err(|e| e.to_string())
}

/// Adds what is known to the lines; the variants whose goals are not.
fn say(state: &Shared, path: &str, listed: &mut [VariantEntry]) -> Vec<Wanted> {
    let known = known::lock(state);
    let mut wanted = Vec::new();
    for entry in listed.iter_mut().filter(|v| v.sentence.is_none()) {
        let Some(id) = entry.id else { continue };
        let said = match known.goals.get(&(path.to_owned(), id)) {
            Some(Some(goals)) => line(*goals),
            // The log says why.
            Some(None) => continue,
            None => {
                wanted.push(Wanted { file: entry.file.clone(), name: entry.name.clone(), id });
                READING.to_owned()
            }
        };
        entry.detail = format!("{} {said}", entry.detail).trim().to_owned();
    }
    wanted
}

/// Reads the goals of `wanted` on the map at `path`, whose placements
/// `rows` answers (`None` while the map is not ready), and keeps them all
/// at once: a picker showing them fills in once.
fn read(
    state: &Shared,
    path: &str,
    wanted: &[Wanted],
    rows: impl Fn() -> Result<Option<MapRows>, String>,
    load: impl Fn(&str) -> Result<forge_doc::ForgeDoc, String>,
) {
    let kept = known::lock(state).rows.get(path).cloned();
    let since = Instant::now();
    let rows = loop {
        if let Some(rows) = kept {
            break Ok(rows);
        }
        match rows() {
            Ok(Some(rows)) => break Ok(Arc::new(rows)),
            Ok(None) if CAN_WAIT && since.elapsed() < GIVE_UP => std::thread::sleep(NOT_READY),
            Ok(None) => {
                logging::warn!(target: "map_variants", "the goals on {path} are not read: the map is not ready");
                known::lock(state).reading_goals.remove(path);
                return;
            }
            Err(e) => break Err(e),
        }
    };
    let goals: Vec<_> = wanted
        .iter()
        .map(|w| {
            let goals = rows
                .clone()
                .and_then(|rows| goal_games(&rows, Some(&load(&w.file)?)).map_err(|e| e.to_string()))
                .inspect_err(|e| logging::warn!(target: "map_variants", "the goals of {} could not be read: {e}", w.name));
            ((path.to_owned(), w.id), goals.ok())
        })
        .collect();
    let mut known = known::lock(state);
    if let Ok(rows) = rows {
        known.rows.insert(path.to_owned(), rows);
    }
    known.goals.extend(goals);
    known.reading_goals.remove(path);
    known.changes += 1;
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
    use forge_doc::FlagRow;

    fn entry(name: &str) -> VariantEntry {
        VariantEntry {
            file: name.into(),
            name: name.into(),
            sentence: None,
            detail: "By Editor.".into(),
            id: Some(content_hash::Sha256::of(name.as_bytes())),
            suggested_for: None,
            ground: false,
            waves: false,
        }
    }

    fn doc() -> forge_doc::ForgeDoc {
        forge_doc::ForgeDoc {
            format: forge_doc::FORMAT,
            builder: forge_doc::BuilderVersions::CURRENT,
            base: forge_doc::MapRef { map: "fixture".into(), sha256: content_hash::Sha256::of(b"an invented map") },
            sources: vec![],
            title: "Castle".into(),
            author: "Editor".into(),
            description: String::new(),
            recipes: vec![],
            imports: vec![],
            ops: vec![],
            expect: None,
            waves: None,
        }
    }

    #[test]
    fn a_line_says_its_goals_are_being_read_until_they_are() {
        let state = Shared::default();
        let mut listed = vec![entry("Castle"), VariantEntry { sentence: Some("No.".into()), ..entry("Old") }];
        let wanted = say(&state, "maps/fixture", &mut listed);
        assert_eq!(wanted.len(), 1, "one that cannot be used is not read");
        assert_eq!(listed[0].detail, format!("By Editor. {READING}"));

        // Not ready the first time; then a map with one hill.
        let asked = std::cell::Cell::new(0);
        let rows = || {
            asked.set(asked.get() + 1);
            let flags = vec![FlagRow { kind: 11, team: 0, identifier: 0 }];
            Ok((asked.get() > 1).then(|| MapRows { flags, ..MapRows::default() }))
        };
        read(&state, "maps/fixture", &wanted, rows, |_| Ok(doc()));
        assert_eq!((asked.get(), known::lock(&state).changes), (2, 1));
        let mut listed = vec![entry("Castle")];
        assert!(say(&state, "maps/fixture", &mut listed).is_empty());
        assert_eq!(listed[0].detail, "By Editor. Goals for King of the Hill.");

        // Another variant of the map does not read the map again.
        let mut listed = vec![entry("Keep")];
        let wanted = say(&state, "maps/fixture", &mut listed);
        read(&state, "maps/fixture", &wanted, || panic!("the map is kept"), |_| Err("gone".into()));
        let mut listed = vec![entry("Keep")];
        assert!(say(&state, "maps/fixture", &mut listed).is_empty());
        assert_eq!(listed[0].detail, "By Editor.", "goals that cannot be read are left out");
    }

    #[test]
    fn the_line_names_the_game_types_with_goals() {
        assert_eq!(line(GameSet::NONE), "No goals.");
        assert_eq!(line(GameSet::of(&[1, 4])), "Goals for King of the Hill, Capture the Flag.");
        assert_eq!(line(GameSet::of(&[1, 3, 4, 8, 9])), "Goals for every game type.");
        assert_eq!(line(GameSet::of(&[1, 3, 4, 8])).matches(',').count(), 3);
    }
}
