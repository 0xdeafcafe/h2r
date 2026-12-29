//! What a level is called. Every place that shows one asks here (the Open
//! level picker, Games, the tabs, Home, the Library), so a level has one
//! name everywhere, whether or not its disc or folder is open.
//!
//! The names somebody's own files give are kept in
//! `<data>/studio/level-names.json` as they are read: the next start has
//! them before it has looked at a single disc.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use cmd_import::{Game, Kind};
use h1_store::key::{Game as StoreGame, split_map_name};
use serde::{Deserialize, Serialize};

use super::App;
use super::imports::{stem_in, store_game};
use super::imports_titles::{evolved_title, known, title_of};
use super::kept::Kept;
use super::map_cards::{Card, shared_map_name};
use super::tags_side::Opened;

const FILE: &str = "level-names.json";

/// The name a map file has in its game's own files.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Named {
    /// The game's key ([`Game::key`]).
    game: String,
    /// The disc image, or the folder of maps.
    path: PathBuf,
    map: String,
    name: String,
}

/// The names read from the files, by the file and by the level.
pub(super) struct LevelNames {
    kept: Kept<Vec<Named>>,
    list: Vec<Named>,
    by_file: HashMap<(PathBuf, String), usize>,
    by_level: HashMap<(String, String), usize>,
    /// The sources whose names were read, once one of them was news.
    read: BTreeSet<PathBuf>,
    news: bool,
    /// Goes up as a name changes.
    rev: u64,
}

impl Default for LevelNames {
    fn default() -> Self {
        Self::with(Kept::named(FILE))
    }
}

/// A level as the store of its game has it: `death island.map` is
/// `death_island` there.
fn level_key(game: &str, map: &str) -> (String, String) {
    let stem = StoreGame::from_dir(game).map_or_else(|| map.to_lowercase(), |store| stem_in(store, map));
    (game.to_owned(), stem)
}

impl LevelNames {
    pub(super) fn at(root: &Path) -> Self {
        Self::with(Kept::at(root, FILE))
    }

    fn with(kept: Kept<Vec<Named>>) -> Self {
        let list = kept.now().clone();
        let mut names = Self { kept, list, by_file: HashMap::new(), by_level: HashMap::new(), read: BTreeSet::new(), news: false, rev: 0 };
        names.index();
        names
    }

    fn index(&mut self) {
        self.by_file = self.list.iter().enumerate().map(|(n, l)| ((l.path.clone(), l.map.to_lowercase()), n)).collect();
        // Of two that name one level the first says it.
        self.by_level = self.list.iter().enumerate().rev().map(|(n, l)| (level_key(&l.game, &l.map), n)).collect();
    }

    /// What the files of the source at `path` call its map `map`.
    pub(super) fn of_file(&self, path: &Path, map: &str) -> Option<&str> {
        let at = self.by_file.get(&(path.to_owned(), map.to_lowercase()))?;
        Some(self.list[*at].name.as_str())
    }

    /// What the files of any source of `game` call its level `map`.
    pub(super) fn of_level(&self, game: &str, map: &str) -> Option<&str> {
        let at = self.by_level.get(&level_key(game, map))?;
        Some(self.list[*at].name.as_str())
    }

    pub(super) fn rev(&self) -> u64 {
        self.rev
    }

    /// The files of the source at `path` were read: they call `map` `name`,
    /// or nothing.
    pub(super) fn put(&mut self, game: &str, path: &Path, map: &str, name: Option<&str>) {
        self.read.insert(path.to_owned());
        if self.of_file(path, map) == name {
            return;
        }
        self.list.retain(|l| l.path != path || !l.map.eq_ignore_ascii_case(map));
        if let Some(name) = name {
            self.list.push(Named { game: game.to_owned(), path: path.to_owned(), map: map.to_owned(), name: name.to_owned() });
        }
        self.index();
        self.news = true;
        self.rev += 1;
    }

    /// Write down what was read. What another window read of other sources
    /// stays.
    pub(super) fn keep(&mut self) -> std::io::Result<()> {
        let read = std::mem::take(&mut self.read);
        if !std::mem::take(&mut self.news) {
            return Ok(());
        }
        let mine = self.list.iter().filter(|l| read.contains(&l.path)).cloned().collect::<Vec<_>>();
        self.kept.change(|file| {
            file.retain(|l| !read.contains(&l.path));
            file.extend(mine);
        })
    }
}

impl App {
    /// What the map file `map` of `game` is called. `own` is what its own
    /// files say, where the caller has read them.
    ///
    /// A shipped level of Halo and Halo 3 goes by the name everybody knows
    /// it by. Then what its files call it, those of another copy of the game
    /// too. A map with no name goes by its file's: a Halo 2 one as it is,
    /// for it has a name once it is read, and another as words.
    pub(super) fn name_in(&self, game: Game, map: &str, own: Option<&str>) -> String {
        if let Some(name) = shared_map_name(map) {
            return name.to_owned();
        }
        let read = || own.or_else(|| self.read_name(game, map));
        match store_game(game) {
            Some(store) => known(store, map).or_else(read).map_or_else(|| title_of(store, map), str::to_owned),
            None => read().unwrap_or(map).to_owned(),
        }
    }

    /// What some source of `game`, or the Map Pack, calls its map `map`.
    fn read_name(&self, game: Game, map: &str) -> Option<&str> {
        let read = self.content.names.of_level(game.key(), map);
        read.or_else(|| self.pack_name(map).filter(|_| game == Game::Halo2))
    }

    fn pack_name(&self, map: &str) -> Option<&str> {
        self.pack_map_named(map).map(|m| m.name.as_str()).or_else(|| content::map_pack::title(map))
    }

    /// The level `stem` of `game`'s tag store.
    pub(crate) fn name_in_store(&self, game: StoreGame, stem: &str) -> String {
        let read = || self.content.names.of_level(game.dir(), stem);
        known(game, stem).or_else(read).map_or_else(|| title_of(game, stem), str::to_owned)
    }

    /// The map file `map` of the source of `kind` at `path`, and its card
    /// while that source is the open one.
    pub(super) fn level_name(&self, kind: Kind, path: &Path, map: &str) -> (String, Option<&Card>) {
        let card = self.open_card(kind, path, map);
        let own = match card {
            Some(card) => Some(card.name.as_str()),
            None if kind == Kind::MapPack => self.pack_name(map),
            None => self.content.names.of_file(path, map),
        };
        (self.name_in(kind.game(), map, own), card)
    }

    /// The level the editor calls `map`: `halo1_bloodgulch` is Halo's Blood
    /// Gulch. A map no game names, such as one of the user's, keeps its own.
    pub(crate) fn name_of_map(&self, map: &str) -> String {
        let bare = map.strip_suffix(".map").unwrap_or(map);
        if let Some((game, stem)) = split_map_name(bare) {
            return self.name_in_store(game, stem);
        }
        // A Halo map that is read from its disc has no prefix.
        if self.loaded_halo1().is_some_and(|open| open.eq_ignore_ascii_case(bare)) {
            return self.name_in(Game::Halo1, bare, self.halo1_card(bare).map(|c| c.name.as_str()));
        }
        let own = self.halo2_card(bare).map(|c| c.name.as_str()).or_else(|| shared_map_name(bare));
        if let Some(name) = own.or_else(|| self.read_name(Game::Halo2, bare)) {
            return name.to_owned();
        }
        // One somebody made has the name they gave it, not its file's.
        let ours = self.packages().iter().find(|p| p.derived && p.map.eq_ignore_ascii_case(bare));
        ours.map_or_else(|| map.to_owned(), |p| p.label())
    }

    /// The level `map` that was opened as `with`: the game is known by it
    /// where the map's name does not say.
    pub(super) fn name_of_opened(&self, map: &str, with: Option<&Opened>) -> String {
        match with {
            Some(Opened::Evolved { map, .. }) => evolved_title(map).unwrap_or_else(|| map.clone()),
            Some(with) if split_map_name(map).is_none() => match with.identity() {
                Some((game, stem)) if game != Game::Halo2 && stem.eq_ignore_ascii_case(map) => self.name_in(game, &stem, None),
                _ => self.name_of_map(map),
            },
            _ => self.name_of_map(map),
        }
    }

    /// Keep the names that were read for the next start.
    pub(super) fn keep_level_names(&mut self) {
        if let Err(why) = self.content.names.keep() {
            self.error(format!("The names of the levels could not be kept: {why}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::content_library::{self, Section};
    use crate::app::content_sources::Found;
    use crate::app::games;
    use crate::app::map_cards::Seen;
    use crate::app::map_cards_tests::Temp;

    /// A level of each of three sources, none of them open: the kind, the
    /// source, the map file and what the editor calls it.
    const LEVELS: [(Kind, &str, &str, &str); 3] = [
        (Kind::Halo1Ce, "/discs/custom", "death valley v2", "halo1_death_valley_v2"),
        (Kind::Halo3XboxDlc, "/discs/more", "warehouse", "halo3_warehouse"),
        (Kind::Halo2XboxDlc, "/discs/dlc", "needle", "needle"),
    ];

    /// ick started over `data`, with a look at the sources and nothing of
    /// them read.
    fn started(data: &Path) -> App {
        let mut app = App::new();
        app.set_data_root(data.to_owned());
        let sources = LEVELS.iter().map(|(kind, path, map, _)| games::tests::source(*kind, *path, &[*map])).collect();
        let levels = LEVELS.iter().map(|(kind, path, map, _)| level_sources::Found {
            game: kind.game().key(),
            slug: kind.slug(),
            edition: "",
            path: path.into(),
            levels: vec![level_sources::Level { stem: (*map).to_owned(), mode: level_sources::Mode::Multiplayer }],
        });
        app.set_content_for_shot(Found::for_test(data.join("disc"), cmd_import::Scan { sources, unknown: vec![] }, levels.collect()));
        app
    }

    /// What each place that lists it calls the map file `file`, which the
    /// editor calls `map`.
    fn called(app: &mut App, file: &str, map: &str) -> Vec<(&'static str, String)> {
        let picker = app.level_catalog("");
        let card = picker.tabs.iter().flat_map(|t| &t.groups).flat_map(|g| &g.entries).find(|e| e.stem == file).expect("a card in the picker");
        assert!(card.tooltip().is_some_and(|t| t.contains(&format!("Map file: {file}"))), "{:?}", card.tooltip());
        let mut out = vec![("the picker", card.title.clone()), ("a tab", app.name_of_map(map))];
        drop(picker);
        let library = content_library::items(app, Section::Official).into_iter().find(|i| i.id.ends_with(&format!("#{file}")));
        out.push(("the Library", library.expect("a card in the Library").title));
        let games = app.games_rows();
        out.push(("Games", games.iter().flat_map(|r| &r.levels).find(|l| l.file == file).expect("a level in Games").title.clone()));
        out.push(("Home", app.work_list().into_iter().find(|i| i.map == file).expect("a level on Home").title));
        out
    }

    #[test]
    fn a_level_has_one_name_everywhere_and_the_next_start_has_it_at_once() {
        let t = Temp::new("one-name");
        let data = t.0.join("data");
        read_and_named(&data);
        named("the next, with nothing read", &mut started(&data));
    }

    /// The first start over `data`, which reads what the files say.
    fn read_and_named(data: &Path) {
        let mut app = started(data);
        for (kind, path, map, _) in LEVELS {
            app.remember_level(Opened::Content { slug: kind.slug().to_owned(), path: path.to_owned(), map: map.to_owned() });
        }
        for ((_, path, map, _), name) in LEVELS.into_iter().zip([Some("Death Valley V2"), None, Some("Uplift")]) {
            app.level_seen_for_test(Path::new(path), map, Seen { name: name.map(str::to_owned), picture: None });
        }
        named("the first start", &mut app);
    }

    /// Every place has the name of every level.
    fn named(run: &str, app: &mut App) {
        for ((_, _, file, map), name) in LEVELS.into_iter().zip(["Death Valley V2", "Foundry", "Uplift"]) {
            for (place, says) in called(app, file, map) {
                assert_eq!(says, name, "{place} in {run}");
            }
            let found = app.level_catalog(file);
            assert!(found.tabs.iter().flat_map(|t| &t.groups).flat_map(|g| &g.entries).any(|e| e.stem == file), "{file} is found by its file");
        }
    }

    #[test]
    fn a_level_no_list_has_goes_by_what_its_conversion_wrote_down() {
        let t = Temp::new("store-name");
        let levels = ::content::store::tags_root(&t.0).join("halo3/levels");
        std::fs::create_dir_all(&levels).unwrap();
        let entry = "stem = \"yard_v3\"\nkind = \"multiplayer\"\nsource = \"disc\"\nsandbox = \"halo3\"\nscenario = 'scnr:halo3\\levels\\yard_v3'\n\n[info.names]\nen = \"The Yard\"\n";
        std::fs::write(levels.join("yard_v3.toml"), entry).unwrap();
        let mut app = App::new();
        app.set_data_root(t.0.clone());
        assert_eq!(app.name_of_map("halo3_yard_v3"), "Yard v3");
        app.imports_read(true);
        assert_eq!(app.name_of_map("halo3_yard_v3"), "The Yard");
        let mut next = App::new();
        next.set_data_root(t.0.clone());
        assert_eq!(next.name_of_map("halo3_yard_v3"), "The Yard");
    }

    #[test]
    fn a_level_of_ones_own_goes_by_the_name_it_was_given() {
        let mut app = App::new();
        assert_eq!(app.name_of_map("gulch_two"), "gulch_two");
        app.packages.push(editor_core::packages::PackageEntry {
            dir: "gulch_two".into(),
            name: "Gulch two".into(),
            map: "gulch_two".into(),
            derived: true,
            halo1: None,
            description: None,
            image: None,
            studio_made: true,
            author: None,
            modified: 0,
        });
        assert_eq!(app.name_of_map("gulch_two"), "Gulch two");
        assert_eq!(app.name_of_map("gulch_two.map"), "Gulch two");
    }

    fn names() -> LevelNames {
        LevelNames::with(Kept::named(FILE))
    }

    #[test]
    fn a_level_is_found_by_its_file_and_by_its_game() {
        let mut names = names();
        names.put("halo2", Path::new("/windows"), "needle", Some("Uplift"));
        names.put("halo1", Path::new("/custom"), "death valley v2", Some("Death Valley V2"));
        assert_eq!(names.of_file(Path::new("/windows"), "Needle"), Some("Uplift"));
        assert_eq!(names.of_file(Path::new("/other"), "needle"), None);
        assert_eq!(names.of_level("halo2", "needle"), Some("Uplift"));
        assert_eq!(names.of_level("halo1", "needle"), None, "the same file name in another game is another level");
        assert_eq!(names.of_level("halo1", "death_valley_v2"), Some("Death Valley V2"), "as the store has it");
    }

    #[test]
    fn a_name_that_changed_or_went_away_is_news_and_the_same_again_is_not() {
        let mut names = names();
        let path = Path::new("/maps");
        names.put("halo2", path, "needle", Some("Uplift"));
        let rev = names.rev();
        names.put("halo2", path, "needle", Some("Uplift"));
        assert_eq!(names.rev(), rev);
        names.put("halo2", path, "needle", None);
        assert_eq!((names.of_file(path, "needle"), names.rev()), (None, rev + 1));
    }

    #[test]
    fn the_next_start_has_the_names_and_another_window_loses_none() {
        let dir = tempfile::tempdir().unwrap();
        let (mut a, mut b) = (LevelNames::at(dir.path()), LevelNames::at(dir.path()));
        a.put("halo2", Path::new("/a"), "needle", Some("Uplift"));
        a.keep().unwrap();
        b.put("halo2", Path::new("/b"), "street_sweeper", Some("District"));
        b.keep().unwrap();
        let next = LevelNames::at(dir.path());
        assert_eq!(next.of_level("halo2", "needle"), Some("Uplift"));
        assert_eq!(next.of_file(Path::new("/b"), "street_sweeper"), Some("District"));
    }
}
