//! The whole levels in the Library, above the structures (docs/apps/studio/
//! whole-levels.md, "In the Library"): a heading for each game, a row for each
//! level and one for each structure BSP of a level that has several. A row is
//! dragged into the picture as a structure is.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use dear_imgui_rs::TextureId;
use h1_store::key::Game;
use timeline::host_clock::Instant;

use super::open_edges::row_with;
use super::{land, other_games};
use crate::app::map_pack::Picture;
use crate::app::whole_levels::{LevelCard, WholeLevel};
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::feedback::Level as Meant;
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{Row, RowHit, Rows};
use crate::ui::kit::words::thousands;
use crate::ui::shell::Cx;

const DISC: &str = "halo2";
const CAMPAIGN: &str = "halo2-campaign";
/// A level's picture, and the row it stands in.
const PICTURE: [f32; 2] = [42.0, 24.0];
const PITCH: f32 = 28.0;
/// How often the levels of the disc folder are looked over again.
const LOOK: Duration = Duration::from_secs(2);

/// A level of a heading.
#[derive(Clone, Debug, Default)]
struct Level {
    /// As its map is called.
    name: String,
    title: String,
    /// The key and the name of each structure BSP. None while it is not
    /// converted.
    parts: Vec<(String, String)>,
    picture: Option<Arc<Picture>>,
    convert: Option<(String, String)>,
}

#[derive(Clone, Debug, Default)]
struct Group {
    key: String,
    title: String,
    game: Option<Game>,
    levels: Vec<Level>,
}

/// What the list keeps between frames.
#[derive(Default)]
pub(super) struct Whole {
    /// None until somebody folds or opens it.
    open: Option<bool>,
    /// The headings and the levels that are folded, or open, against what
    /// they are at first.
    turned: BTreeSet<String>,
    cards: Vec<LevelCard>,
    looked: Option<Instant>,
    /// What the groups were made of: how many rows, which cards, which words.
    of: Option<(usize, u32, String)>,
    turn: u32,
    groups: Vec<Group>,
}

/// The heading a level is under: its key, its words and its place.
fn heading(game: Option<Game>, campaign: bool) -> (String, String, usize) {
    match game {
        None if campaign => (CAMPAIGN.to_owned(), "Halo 2 campaign".to_owned(), 1),
        None => (DISC.to_owned(), "Halo 2".to_owned(), 0),
        Some(game) => (game.dir().to_owned(), game.label().to_owned(), if game == Game::Halo3 { 2 } else { 3 }),
    }
}

/// `rows` under their headings, and what is not converted after them, as far
/// as all the words of `find` are in their names.
fn groups(rows: &[WholeLevel], cards: &[LevelCard], find: &str) -> Vec<Group> {
    let words: Vec<String> = find.split_whitespace().map(str::to_lowercase).collect();
    let fits = |names: [&str; 3]| {
        let names = names.join(" ").to_lowercase();
        words.iter().all(|w| names.contains(w))
    };
    let mut out: Vec<(usize, Group)> = Vec::new();
    let mut level = |game, campaign, name: &str, title: &str| -> (usize, usize) {
        let (key, words, place) = heading(game, campaign);
        let g = out.iter().position(|(_, g)| g.key == key).unwrap_or_else(|| {
            out.push((place, Group { key, title: words, game, levels: Vec::new() }));
            out.len() - 1
        });
        let levels = &mut out[g].1.levels;
        let n = levels.iter().position(|l| l.name == name).unwrap_or_else(|| {
            levels.push(Level { name: name.to_owned(), title: title.to_owned(), ..Level::default() });
            levels.len() - 1
        });
        (g, n)
    };
    let mut parts = Vec::new();
    for row in rows {
        let card = cards.iter().find(|c| c.level.eq_ignore_ascii_case(&row.recipe.level));
        let campaign = row.game.is_none() && card.is_some_and(|c| c.campaign);
        if !fits([&row.recipe.name, &row.recipe.level, &heading(row.game, campaign).1]) {
            continue;
        }
        let at = level(row.game, campaign, &row.recipe.level, &row.level);
        let name = row.recipe.name.strip_prefix(&row.level).map_or(row.recipe.name.as_str(), |part| part.trim_start_matches([',', ' ']));
        let name = if name.is_empty() { row.level.as_str() } else { name };
        parts.push((at, (row.recipe.key.clone(), name.to_owned()), card.and_then(|c| c.picture.clone())));
    }
    let mut waiting = Vec::new();
    for card in cards.iter().filter(|c| c.convert.is_some() && c.game.is_some()) {
        let here = rows.iter().any(|r| r.recipe.level.eq_ignore_ascii_case(&card.level));
        if !here && fits([&card.title, &card.level, &heading(card.game, false).1]) {
            waiting.push((level(card.game, false, &card.level, &card.title), card));
        }
    }
    for ((g, n), part, picture) in parts {
        let level = &mut out[g].1.levels[n];
        level.parts.push(part);
        level.picture = level.picture.take().or(picture);
    }
    for ((g, n), card) in waiting {
        let level = &mut out[g].1.levels[n];
        (level.picture, level.convert) = (card.picture.clone(), card.convert.clone());
    }
    out.sort_by_key(|(place, _)| *place);
    out.into_iter().map(|(_, group)| group).collect()
}

/// What was asked of a row.
enum Did {
    Stand(String),
    Convert(String, String),
}

impl Whole {
    /// Works the groups out again when anything they are made of changed.
    fn follow(&mut self, cx: &mut Cx<'_, '_>, find: &str) {
        if self.looked.is_none_or(|at| at.elapsed() >= LOOK) {
            self.looked = Some(Instant::now());
            self.cards = cx.app.level_cards();
            self.turn += 1;
        }
        let rows = &cx.app.whole_levels().rows;
        let of = (rows.len(), self.turn, find.to_owned());
        if self.of.as_ref() != Some(&of) {
            self.groups = groups(rows, &self.cards, find);
            self.of = Some(of);
        }
    }

    /// Whether `key` is open, which is `first` until it is pressed. A search
    /// opens everything it found.
    fn is_open(&self, key: &str, first: bool, finding: bool) -> bool {
        finding || first != self.turned.contains(key)
    }

    fn turn(&mut self, key: &str) {
        if !self.turned.remove(key) {
            self.turned.insert(key.to_owned());
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, find: &str) {
        let ui = cx.ui;
        let find = find.trim();
        let finding = !find.is_empty();
        let off = cx.app.structures_off();
        let mut open = finding || self.open.unwrap_or(off.is_none());
        if open {
            self.follow(cx, find);
        }
        let found: usize = self.groups.iter().map(|g| g.levels.len()).sum();
        let reading = open && cx.app.whole_levels().is_reading();
        if finding && found == 0 && !reading {
            return;
        }
        let note = if finding { format!("{} found", thousands(found)) } else { "Whole".to_owned() };
        if form::band(ui, "whole-levels", "Levels", &note, &mut open) && !finding {
            self.open = Some(open);
        }
        if !open {
            return;
        }
        if let Some(why) = off {
            land::say(ui, Meant::Info, why);
        }
        let mut did = None;
        let groups = std::mem::take(&mut self.groups);
        for group in &groups {
            self.group(cx, group, finding, off, &mut did);
        }
        self.groups = groups;
        if reading {
            land::say(ui, Meant::Info, "Reading your levels");
            land::progress(ui, None);
            crate::perf::keep_drawing("whole levels");
        } else if found == 0 {
            land::say(ui, Meant::Info, "No level is here to read");
        }
        let notes = &cx.app.whole_levels().notes;
        if let Some(first) = notes.first().filter(|_| !finding && off.is_none()) {
            let words = if notes.len() == 1 { first.clone() } else { format!("{} levels are not listed. {first}", notes.len()) };
            land::say(ui, Meant::Warning, &words);
        }
        let done = match did {
            None => return,
            Some(Did::Stand(key)) => {
                let at = cx.app.session.camera().target;
                cx.app.stand_structure(&key, at)
            }
            Some(Did::Convert(source, stem)) => cx.app.convert_level(&source, &stem),
        };
        if let Err(why) = done {
            cx.app.info(why);
        }
    }

    fn group(&mut self, cx: &mut Cx<'_, '_>, group: &Group, finding: bool, off: Option<&str>, did: &mut Option<Did>) {
        let ui = cx.ui;
        let id = format!("whole-group-{}", group.key);
        let mut open = self.is_open(&id, group.key == DISC, finding);
        if form::band(ui, &id, &group.title, &thousands(group.levels.len()), &mut open) && !finding {
            self.turn(&id);
        }
        if !open {
            return;
        }
        if let Some(game) = group.game {
            other_games::converting(cx, game);
        }
        for level in &group.levels {
            self.level(cx, level, finding, off, did);
        }
    }

    fn level(&mut self, cx: &mut Cx<'_, '_>, level: &Level, finding: bool, off: Option<&str>, did: &mut Option<Did>) {
        let ui = cx.ui;
        let picture = picture(cx, level);
        let id = format!("whole-level-{}", level.name);
        let row = |words| Row::new(&id, words).list().icon(Icon::Level).picture_in(picture, PICTURE).pitch(PITCH);
        if let Some((source, stem)) = &level.convert {
            let does = "It is not converted yet. Press Convert, which is done once, and then drag it in";
            let convert = ["Convert", "Reads this level off your disc once, so that it can stand in a map"];
            let (_, pressed) = row_with(ui, row(&level.title).dim(true).does(does), PITCH, &id, convert);
            if pressed {
                *did = Some(Did::Convert(source.clone(), stem.clone()));
            }
            return;
        }
        if let [(key, _)] = level.parts.as_slice() {
            let does = "All of it as one thing. Drag it into the picture, or double click to stand it in the middle";
            let hit = row(&level.title).does(does).off(off).show(ui);
            return carried(cx, key, &level.title, picture, off, &hit, did);
        }
        let open = self.is_open(&id, false, finding);
        let note = format!("{} BSPs", level.parts.len());
        let hit = row(&level.title).note(&note).does("Shows the parts the game loads it in").show(ui);
        if !finding && (hit.clicked || hit.fold.is_some_and(|to| to != open)) {
            self.turn(&id);
        }
        for (key, name) in level.parts.iter().filter(|_| open) {
            let row = Row::new(key, name).tree(2, None).icon(Icon::Level);
            let hit = row.does("One part of the level. Drag it into the picture").off(off).show(ui);
            carried(cx, key, &format!("{}, {name}", level.title), picture, off, &hit, did);
        }
    }
}

/// A row that can be dragged into the picture, or stood in its middle.
fn carried(cx: &Cx<'_, '_>, key: &str, name: &str, picture: Option<TextureId>, off: Option<&str>, hit: &RowHit, did: &mut Option<Did>) {
    let ui = cx.ui;
    if off.is_none() {
        drag::carry(ui, &hit.at, || Carried { what: Cargo::Structure(key.to_owned()), name: name.to_owned(), icon: Icon::Level, picture, count: 1 });
    }
    let mut stands = hit.opened;
    if let Some(_menu) = menu::context(ui, &format!("menu-{key}"), &hit.at) {
        let does = "Stands it at the camera target";
        stands |= MenuRow::new("whole-place", "Place at view centre").icon(Icon::Add).does(does).off(off).show(ui);
    }
    if stands && off.is_none() {
        *did = Some(Did::Stand(key.to_owned()));
    }
}

fn picture(cx: &mut Cx<'_, '_>, level: &Level) -> Option<TextureId> {
    let ui = cx.ui;
    if !ui.is_rect_visible([ui.content_region_avail()[0], PITCH]) {
        return None;
    }
    cx.studio.map_list.picture(cx.gpu, &format!("whole-level:{}", level.name), level.picture.as_ref()?)
}

/// Draws the list where the Library has it.
pub(super) fn draw(cx: &mut Cx<'_, '_>, state: &mut Whole, find: &str) {
    Rows::default().within(cx.ui, || state.draw(cx, find));
}

#[cfg(test)]
mod tests {
    use super::*;
    use structure_pack::Style;
    use structure_pack::recipe::LevelRow;
    use structure_pack::whole::recipe;

    fn row(game: Option<Game>, name: &str, title: &str, parts: &[&str]) -> Vec<WholeLevel> {
        let of = LevelRow { name: name.into(), title: title.into(), style: Style::Human, ground: Vec::new(), built: Vec::new(), rock: Vec::new() };
        let part = |(n, part): (usize, &&str)| WholeLevel { recipe: recipe(&of, n as u32, (parts.len() > 1).then_some(*part)), level: title.into(), game };
        parts.iter().enumerate().map(part).collect()
    }

    fn card(game: Option<Game>, level: &str, title: &str, campaign: bool, convert: bool) -> LevelCard {
        let convert = convert.then(|| ("disc".to_owned(), level.to_owned()));
        LevelCard { level: level.into(), title: title.into(), game, campaign, picture: None, convert }
    }

    fn said(groups: &[Group]) -> Vec<String> {
        groups.iter().map(|g| format!("{}: {}", g.title, g.levels.iter().map(|l| format!("{} {}", l.title, l.parts.len())).collect::<Vec<_>>().join(", "))).collect()
    }

    #[test]
    fn levels_are_under_their_game_and_what_is_not_converted_is_there_too() {
        let mut rows = row(Some(Game::Halo3), "h3_guardian", "Guardian", &["guardian"]);
        rows.extend(row(None, "lockout", "Lockout", &["lockout"]));
        rows.extend(row(None, "03a_oldmombasa", "Outskirts", &["streets", "hotel", "beach"]));
        let cards = [
            card(None, "03a_oldmombasa", "Outskirts", true, false),
            card(Some(Game::Halo3), "h3_blackout", "Blackout", false, true),
            card(Some(Game::Halo3), "h3_guardian", "Guardian", false, true),
        ];
        let all = groups(&rows, &cards, "");
        assert_eq!(said(&all), ["Halo 2: Lockout 1", "Halo 2 campaign: Outskirts 3", "Halo 3: Guardian 1, Blackout 0"]);
        assert_eq!(all[1].levels[0].parts[1].1, "hotel", "a part is named without its level");
        assert!(all[2].levels[0].convert.is_none(), "one that is listed is converted");
        assert!(all[2].levels[1].convert.is_some());
        let found = groups(&rows, &cards, " OUT ");
        assert_eq!(said(&found), ["Halo 2: Lockout 1", "Halo 2 campaign: Outskirts 3", "Halo 3: Blackout 0"]);
        assert_eq!(said(&groups(&rows, &cards, "halo 3 black")), ["Halo 3: Blackout 0"]);
    }

    #[test]
    fn a_heading_is_as_it_was_first_until_it_is_pressed() {
        let mut whole = Whole::default();
        assert!(whole.is_open("a", true, false) && !whole.is_open("a", false, false));
        whole.turn("a");
        assert!(!whole.is_open("a", true, false) && whole.is_open("a", true, true));
        whole.turn("a");
        assert!(whole.is_open("a", true, false));
    }
}
