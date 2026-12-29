//! Halo and Halo 3 on the page (docs/apps/studio-web/web-editor.md, "Halo and
//! Halo 3"): the visitor's discs of them and the levels that are converted, as
//! the page's host tells it (`web/src/halo2/studio/otherGames.ts`,
//! `OthersState`). The game's own runtime converts them into the storage the
//! game reads them from; here they are listed, and open like a disc's maps.

use serde::Deserialize;

use super::shell::DiscMap;
use crate::app::imports_titles::{self as titles, Group};

/// A game whose levels are converted before they open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Game {
    Halo1,
    Halo3,
}

impl Game {
    pub const ALL: [Game; 2] = [Game::Halo1, Game::Halo3];

    /// What the page's host and the store call it.
    pub fn id(self) -> &'static str {
        match self {
            Game::Halo1 => "halo1",
            Game::Halo3 => "halo3",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Game::Halo1 => "Halo",
            Game::Halo3 => "Halo 3",
        }
    }

    fn store(self) -> h1_store::key::Game {
        match self {
            Game::Halo1 => h1_store::key::Game::Halo1,
            Game::Halo3 => h1_store::key::Game::Halo3,
        }
    }
}

/// A level on a disc.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct OnDisc {
    pub stem: String,
    pub bytes: u64,
}

/// One of the games: its disc, and what is on it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Source {
    pub game: Game,
    /// The disc's file, or the folders of loose maps; empty with none.
    pub source: String,
    pub bytes: u64,
    /// A disc the site remembers, which the browser asks for again.
    pub remembered: String,
    /// What is on it, once it is read.
    pub levels: Option<Vec<OnDisc>>,
    /// Why it was not read.
    pub why: String,
}

/// A level the store has, or one that did not convert
/// (`crates/apps/web-runtime/src/shelf.rs`, `Row`).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Converted {
    pub game: Game,
    pub stem: String,
    /// The map file's name without `.map`: `halo1_a10`.
    pub map: String,
    pub kind: String,
    /// The level's own name, when its source has one.
    pub name: String,
    pub opens: bool,
    /// How many of its tags did not convert.
    pub errors: usize,
    /// The first of those, in words.
    pub why: String,
    /// Another once it was converted again.
    pub rev: String,
}

/// What runs.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Job {
    /// The game's id, or empty when it is no one's.
    pub game: String,
    pub doing: String,
    /// The level it is at, by its file's name.
    pub level: String,
    pub done: usize,
    pub of: usize,
    /// It can be stopped.
    pub stops: bool,
}

/// All of it, as it is told each time.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Told {
    pub games: Vec<Source>,
    pub rows: Vec<Converted>,
    pub job: Option<Job>,
    /// How the last conversion ended.
    pub said: String,
    pub failed: bool,
}

/// How a level stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State<'a> {
    /// It opens, without this many of its tags.
    Opens { without: usize, why: &'a str },
    Now,
    Waits,
    Failed(&'a str),
}

/// A level of one of the games: of its disc, or converted before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Level<'a> {
    pub stem: &'a str,
    pub title: String,
    pub group: Group,
    /// The size of its file on the disc, 0 when that is not there.
    pub bytes: u64,
    /// Where it opens from.
    pub path: Option<String>,
    pub state: State<'a>,
}

#[derive(Debug, Default)]
pub struct Others {
    told: Told,
    /// The converted levels that open, as maps beside the disc's.
    maps: Vec<DiscMap>,
    /// Rises when those are others, or converted again.
    rev: u32,
}

/// Where a converted level is, as a path no disc has
/// (`web/src/halo2/studio/otherGames.ts`, `convertedPath`).
const CONVERTED: &str = "/converted/";

/// Whether a map's path is a converted level's.
pub fn is_converted(path: &str) -> bool {
    path.starts_with(CONVERTED)
}

/// The game a converted level's path is of, by its id; none for a map of the
/// disc.
pub fn game_of(path: &str) -> Option<&str> {
    path.strip_prefix(CONVERTED)?.split('/').next()
}

fn path_of(row: &Converted) -> String {
    format!("{CONVERTED}{}/{}.map", row.game.id(), row.map)
}

impl Others {
    /// What the page's host told.
    pub fn take(&mut self, told: Told) {
        let same = |a: &Converted, b: &Converted| (&a.map, a.opens, &a.rev) == (&b.map, b.opens, &b.rev);
        let rows = &self.told.rows;
        if rows.len() != told.rows.len() || !rows.iter().zip(&told.rows).all(|(a, b)| same(a, b)) {
            self.rev += 1;
            self.maps = told.rows.iter().filter(|row| row.opens).map(|row| DiscMap {
                path: path_of(row),
                name: row.map.clone(),
                kind: row.kind.clone(),
                scenario: String::new(),
                bytes: told.games.iter().filter(|g| g.game == row.game).flat_map(|g| g.levels.iter().flatten())
                    .find(|l| l.stem.eq_ignore_ascii_case(&row.stem)).map_or(0, |l| l.bytes),
            }).collect();
        }
        self.told = told;
    }

    /// The converted levels that open.
    pub fn maps(&self) -> &[DiscMap] {
        &self.maps
    }

    /// What the converted level of the map file `map` (`halo1_a10`) is called,
    /// as Games lists it.
    pub fn title(&self, map: &str) -> Option<String> {
        let row = self.told.rows.iter().find(|row| row.map.eq_ignore_ascii_case(map))?;
        Some(level(row.game, &row.stem, 0, Some(row), None).title)
    }

    /// Which set of converted levels [`Self::maps`] is.
    pub fn rev(&self) -> u32 {
        self.rev
    }

    pub fn job(&self) -> Option<&Job> {
        self.told.job.as_ref()
    }

    /// The conversion of `game` that runs.
    pub fn converting(&self, game: Game) -> Option<&Job> {
        self.job().filter(|job| job.stops && job.game == game.id())
    }

    /// How the last conversion ended, and whether that is a failure.
    pub fn said(&self) -> Option<(&str, bool)> {
        (!self.told.said.is_empty()).then_some((&self.told.said[..], self.told.failed))
    }

    pub fn source(&self, game: Game) -> Option<&Source> {
        self.told.games.iter().find(|g| g.game == game)
    }

    /// The levels of `game`: those on its disc and those converted before,
    /// the campaign's first and each by its file's name.
    pub fn levels(&self, game: Game) -> Vec<Level<'_>> {
        let on_disc: &[OnDisc] = self.source(game).and_then(|s| s.levels.as_deref()).unwrap_or_default();
        let rows: Vec<&Converted> = self.told.rows.iter().filter(|row| row.game == game).collect();
        let now = self.converting(game).map(|job| job.level.as_str()).filter(|l| !l.is_empty());
        let mut all: Vec<Level<'_>> = Vec::with_capacity(on_disc.len() + rows.len());
        for l in on_disc {
            all.push(level(game, &l.stem, l.bytes, rows.iter().copied().find(|r| r.stem.eq_ignore_ascii_case(&l.stem)), now));
        }
        for r in rows {
            if !on_disc.iter().any(|l| l.stem.eq_ignore_ascii_case(&r.stem)) {
                all.push(level(game, &r.stem, 0, Some(r), now));
            }
        }
        all.sort_by(|a, b| (a.group, a.stem).cmp(&(b.group, b.stem)));
        all
    }
}

fn level<'a>(game: Game, stem: &'a str, bytes: u64, row: Option<&'a Converted>, now: Option<&str>) -> Level<'a> {
    let name = row.map(|r| r.name.as_str()).filter(|n| !n.is_empty());
    let kind = row.map(|r| r.kind.as_str()).filter(|k| !k.is_empty());
    let title = titles::known(game.store(), stem).or(name).map_or_else(|| titles::title_of(game.store(), stem), str::to_owned);
    let state = match row {
        _ if now.is_some_and(|n| n.eq_ignore_ascii_case(stem)) => State::Now,
        None => State::Waits,
        Some(r) if r.opens => State::Opens { without: r.errors, why: &r.why },
        Some(r) => State::Failed(&r.why),
    };
    let path = row.filter(|r| r.opens).map(path_of);
    Level { stem, title, group: titles::group_of(game.store(), stem, kind), bytes, path, state }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(job: &str) -> Told {
        serde_json::from_str(&format!(
            r#"{{"games":[
                {{"game":"halo1","source":"halo.iso","bytes":9,"remembered":"","levels":[{{"stem":"bloodgulch","bytes":3}},{{"stem":"a10","bytes":7}},{{"stem":"b30","bytes":8}}],"why":""}},
                {{"game":"halo3","source":"","bytes":0,"remembered":"h3.iso","levels":null,"why":""}}],
               "rows":[
                {{"game":"halo1","stem":"a10","map":"halo1_a10","kind":"campaign","name":"","opens":true,"errors":2,"why":"a shader","rev":"1.1"}},
                {{"game":"halo1","stem":"my_map","map":"halo1_my_map","kind":"multiplayer","name":"Mine","opens":true,"errors":0,"why":"","rev":"1.1"}},
                {{"game":"halo1","stem":"b30","map":"halo1_b30","kind":"","name":"","opens":false,"errors":1,"why":"no room","rev":"1.1"}}],
               "job":{job},"said":"","failed":false}}"#
        ))
        .unwrap()
    }

    #[test]
    fn a_games_levels_are_its_discs_and_those_converted_before() {
        let mut others = Others::default();
        others.take(told("null"));
        let levels = others.levels(Game::Halo1);
        let seen: Vec<_> = levels.iter().map(|l| (l.stem, l.title.as_str(), l.group, l.state)).collect();
        assert_eq!(seen, [
            ("a10", "Pillar of Autumn", Group::Campaign, State::Opens { without: 2, why: "a shader" }),
            ("b30", "The Silent Cartographer", Group::Campaign, State::Failed("no room")),
            ("bloodgulch", "Blood Gulch", Group::Multiplayer, State::Waits),
            ("my_map", "Mine", Group::Multiplayer, State::Opens { without: 0, why: "" }),
        ]);
        assert_eq!(levels[0].path.as_deref(), Some("/converted/halo1/halo1_a10.map"));
        assert_eq!((levels[1].path.as_deref(), levels[3].bytes), (None, 0));
        assert!(others.levels(Game::Halo3).is_empty());
    }

    #[test]
    fn the_level_a_conversion_is_at_says_so() {
        let mut others = Others::default();
        others.take(told(r#"{"game":"halo1","doing":"Converting","level":"bloodgulch","done":0,"of":2,"stops":true}"#));
        let levels = others.levels(Game::Halo1);
        assert_eq!(levels.iter().find(|l| l.stem == "bloodgulch").unwrap().state, State::Now);
        assert!(others.converting(Game::Halo1).is_some() && others.converting(Game::Halo3).is_none());
    }

    #[test]
    fn only_levels_that_open_are_maps_and_they_change_with_a_conversion() {
        let mut others = Others::default();
        others.take(told("null"));
        assert_eq!(others.maps().iter().map(|m| m.file()).collect::<Vec<_>>(), ["halo1_a10.map", "halo1_my_map.map"]);
        assert!(others.maps().iter().all(|m| is_converted(&m.path)));
        assert_eq!(others.maps().iter().map(|m| game_of(&m.path)).collect::<Vec<_>>(), [Some("halo1"), Some("halo1")]);
        assert_eq!(game_of("/maps/zanzibar.map"), None);
        assert_eq!(others.title("halo1_a10").as_deref(), Some("Pillar of Autumn"));
        assert_eq!(others.title("halo1_my_map").as_deref(), Some("Mine"));
        assert_eq!(others.title("coagulation"), None);
        let was = others.rev();
        others.take(told("null"));
        assert_eq!(others.rev(), was, "the same levels");
        let mut again = told("null");
        again.rows[0].rev = "2.1".to_owned();
        others.take(again);
        assert_eq!(others.rev(), was + 1, "one was converted again");
        others.take(Told::default());
        assert!(others.maps().is_empty());
    }
}
