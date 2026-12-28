//! What Halo 1 and Halo 3 have, as the Library lists it beside the pieces
//! (docs/apps/studio/other-games.md): a game's things by kind, each by its
//! picture, and its levels. A press takes a thing in hand, or converts the
//! player's disc first; a press on a level opens it.

use std::sync::Arc;

use h1_store::key::Game;

use super::land;
use super::pieces::{FEW, Pieces, group, picture};
use crate::app::App;
use crate::app::level_catalog::{OpenWith, What};
use crate::app::map_pack::Picture;
use crate::app::other_games::{Kind, Shelf, Stand, State, Thing, Took};
use crate::theme;
use crate::ui::interact;
use crate::ui::kit::button::Button;
use crate::ui::kit::card::{Card, PICTURE_ROW, Shot};
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::end_at;
use crate::ui::shell::Cx;

const LEVELS: &str = "other-levels";

/// What a search found on a shelf, by kind.
pub(super) struct Found {
    shelf: Arc<Shelf>,
    words: String,
    kinds: Vec<Vec<usize>>,
}

/// A level's card, as `App::level_catalog` has it.
struct LevelCard {
    id: String,
    title: String,
    note: String,
    tip: String,
    picture: Option<Arc<Picture>>,
    does: Result<Press, String>,
    current: bool,
}

#[derive(Clone)]
enum Press {
    Open(OpenWith),
    /// Its source, converted first.
    Convert(String, OpenWith),
}

fn icon(kind: Kind) -> Icon {
    match kind {
        Kind::Characters => Icon::Squad,
        Kind::Vehicles => Icon::Vehicle,
        Kind::Weapons => Icon::Weapon,
        Kind::Equipment => Icon::Package,
        Kind::Scenery => Icon::Scenery,
        Kind::Crates => Icon::Crate,
        Kind::Machines => Icon::Door,
        Kind::Controls => Icon::Settings,
        Kind::Creatures => Icon::Bone,
        Kind::Sounds => Icon::Sound,
    }
}

/// What Place says about a thing in hand that is another game's.
pub(super) struct Known {
    pub name: String,
    pub from: String,
    pub icon: Icon,
}

/// The thing `id` of the shelves read so far.
pub(super) fn known(cx: &Cx<'_, '_>, id: &str) -> Option<Known> {
    [Game::Halo1, Game::Halo3].into_iter().find_map(|game| {
        let thing = cx.app.other_games.held(game)?.get(id)?;
        Some(Known { name: thing.name.clone(), from: from(cx.app, game, &thing.levels), icon: icon(thing.kind) })
    })
}

/// Whose physics the vehicle `id` runs: its own game's, or Halo 2's as a
/// vehicle of its type. Nothing is drawn for a thing with one physics.
pub(super) fn physics(cx: &mut Cx<'_, '_>, id: &str) {
    let Some(p) = cx.app.physics_of(id) else { return };
    let own = format!("{}'s own", p.game.label());
    let note = format!("Halo 2's are those of its {}", crate::app::tag_tree::leaf(&p.halo2.path));
    let does = "How it drives, and what it weighs. A level has one of each vehicle, so every one of this kind changes";
    let tip = Tip::new("Physics", does).note(&note);
    if let Some(n) = land::choice(cx.ui, "thing-physics", tip, &[&own, "Halo 2's"], usize::from(p.on)) {
        match cx.app.set_physics(id, n == 1) {
            Ok(Some(said)) => cx.app.info(said),
            Ok(None) => {}
            Err(why) => cx.app.error(why),
        }
    }
}

/// Where a thing is from: its first level and how many more.
pub(super) fn from(app: &App, game: Game, levels: &[String]) -> String {
    let title = |stem: &str| app.name_in_store(game, stem);
    match levels {
        [] => game.label().to_owned(),
        [one] => title(one),
        [one, more @ ..] => format!("{} and {} more", title(one), more.len()),
    }
}

/// Draw what `game` has that fits `find`.
pub(in crate::ui) fn draw(cx: &mut Cx<'_, '_>, find: &str, game: Game) {
    let find = find.trim();
    converting(cx, game);
    match cx.app.other_game(game) {
        Stand::Reading => {
            let w = cx.room[0];
            feedback::message(cx.ui, feedback::Level::Info, &format!("Reading what {} has", game.label()), w);
            feedback::progress(cx.ui, w, None);
            crate::perf::keep_drawing("other games");
        }
        Stand::Missing(why) => missing(cx, game, &why),
        Stand::Here(shelf) => {
            let mut state = std::mem::take(&mut cx.studio.pieces);
            // The rows' pictures keep it in the studio's.
            cx.studio.pieces.turn = state.turn;
            shelf_rows(cx, &mut state, find, game, &shelf);
            state.turn = cx.studio.pieces.turn;
            cx.studio.pieces = state;
        }
    }
}

/// How far the disc is converted, and what waits for it.
fn converting(cx: &mut Cx<'_, '_>, game: Game) {
    let Some(progress) = cx.app.content_progress().filter(|p| p.finished.is_none()) else { return };
    let ours = cx.app.imports_sources(game).iter().any(|s| crate::app::content_sources::source_id(s) == progress.source);
    let wanted = cx.app.other_games.wanted(game).map(str::to_owned);
    if !ours && wanted.is_none() {
        return;
    }
    let (ui, w) = (cx.ui, cx.room[0]);
    let words = match wanted {
        Some(name) => format!("Converting your {} disc for {name}", game.label()),
        None => format!("Converting your {} disc", game.label()),
    };
    feedback::message(ui, feedback::Level::Info, &words, w);
    feedback::progress(ui, w, (progress.total > 0).then(|| progress.done as f32 / progress.total as f32));
    crate::perf::keep_drawing("other games");
}

/// Nothing of the game is at hand.
fn missing(cx: &mut Cx<'_, '_>, game: Game, why: &str) {
    let ui = cx.ui;
    let [x, y] = ui.cursor_screen_pos();
    let w = cx.room[0] - 2.0 * space::ICON;
    ui.set_cursor_screen_pos([x + space::ICON, y + space::WORD]);
    feedback::explain(ui, feedback::Level::Warning, why, w);
    let [_, below] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x + space::ICON, below + space::WORD]);
    if Button::new("other-again", "Look again", "Looks in the disc folder again").show(ui) {
        cx.app.content_rescan();
        cx.app.other_look_again(game);
    }
}

fn shelf_rows(cx: &mut Cx<'_, '_>, state: &mut Pieces, find: &str, game: Game, shelf: &Arc<Shelf>) {
    let fresh = state.other.as_ref().is_none_or(|f| !Arc::ptr_eq(&f.shelf, shelf) || f.words != find);
    if fresh {
        let mut kinds = vec![Vec::new(); Kind::ALL.len()];
        for (n, thing) in shelf.things.iter().enumerate().filter(|(_, t)| t.fits(find)) {
            kinds[thing.kind as usize].push(n);
        }
        state.other = Some(Found { shelf: shelf.clone(), words: find.to_owned(), kinds });
    }
    if let Some(first) = shelf.problems.first() {
        let words = match shelf.problems.len() {
            1 => format!("A level did not read. {first}"),
            n => format!("{n} levels did not read. {first}"),
        };
        feedback::explain(cx.ui, feedback::Level::Warning, &words, cx.room[0]);
    }
    let finding = !find.is_empty();
    let mut any = levels(cx, state, find, game);
    // Taken out while the rows draw: a group's row changes the rest.
    let Some(found) = state.other.take() else { return };
    let mut taken = None;
    for (kind, rows) in Kind::ALL.into_iter().zip(&found.kinds) {
        any |= !rows.is_empty();
        if !group(cx, state, kind.key(), kind.title(), icon(kind), rows.len(), finding) {
            continue;
        }
        let whole = rows.len() <= FEW || state.whole.contains(kind.key());
        for n in rows.iter().take(if whole { rows.len() } else { FEW }) {
            thing_row(cx, game, &shelf.things[*n], &mut taken);
        }
        let all = format!("Show all {}", crate::ui::kit::words::thousands(rows.len()));
        if !whole && Row::new(&format!("{}-all", kind.key()), &all).tree(1, None).dim(true).does("Shows the rest of them here").show(cx.ui).clicked {
            state.whole.insert(kind.key());
        }
    }
    state.other = Some(found);
    if finding && !any {
        feedback::empty(cx.ui, "other-none", Icon::Search, &format!("{} has nothing by that name", game.label()), "Try its tag, or another game", None, [cx.room[0], 5.0 * size::ROW]);
    }
    if let Some(id) = taken {
        match cx.app.other_take(game, &id) {
            Ok(Took::InHand) => {}
            Ok(Took::Brought(said) | Took::Converting(said)) => cx.app.info(said),
            Err(why) => cx.app.info(why),
        }
    }
}

/// One thing, by its picture.
fn thing_row(cx: &mut Cx<'_, '_>, game: Game, thing: &Thing, taken: &mut Option<String>) {
    let ui = cx.ui;
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0];
    let ready = thing.state == State::Ready;
    let shown = ready && thing.kind != Kind::Sounds && ui.is_rect_visible([w, PICTURE_ROW]);
    let picture = if shown { picture(cx, &thing.id) } else { None };
    let place = from(cx.app, game, &thing.levels);
    let (note, does) = match &thing.state {
        State::Ready if thing.kind == Kind::Characters => {
            (place, format!("{}. Copies it into the level's package, for Squads to put down", thing.key.path))
        }
        State::Ready => (place, format!("{}. Each press in the picture puts one down", thing.key.path)),
        State::OnDisc(_) => (
            format!("{place} \u{b7} on your disc"),
            format!("{}. Converts your {} disc first, which is done once", thing.key.path, game.label()),
        ),
        State::Broken(_) => ("did not convert".to_owned(), thing.key.path.clone()),
    };
    let off = match &thing.state {
        State::Broken(why) => Some(why.as_str()),
        _ => None,
    };
    let selected = cx.app.world.piece.as_deref() == Some(thing.id.as_str());
    let hit = Card { id: &thing.id, tip: Tip::new(&thing.name, &does), note: &note, picture, icon: icon(thing.kind), selected, off }.child(ui, w, 1);
    if ready {
        drag::carry(ui, &hit, || Carried {
            what: Cargo::Tag { path: thing.key.path.clone(), class: String::from_utf8_lossy(&thing.key.group.0).into_owned() },
            name: thing.name.clone(),
            icon: icon(thing.kind),
            picture,
            count: 1,
        });
    }
    if let Some(_menu) = menu::context(ui, &format!("other-{}", thing.id), &hit) {
        let words = match (&thing.state, thing.kind) {
            (State::OnDisc(_), _) => "Convert and take",
            (_, Kind::Characters) => "Copy into the package",
            _ => "Place this",
        };
        if MenuRow::new("other-take", words).does(&does).icon(Icon::Add).off(off).show(ui) {
            *taken = Some(thing.id.clone());
        }
        if MenuRow::new("other-path", "Copy path").does("Copies the tag's path").icon(Icon::Copy).show(ui) {
            interact::set_system_text(ui, &thing.key.path);
        }
    }
    end_at(ui, [x, y + PICTURE_ROW]);
    if hit.clicked && off.is_none() {
        *taken = Some(thing.id.clone());
    }
}

/// The game's levels, two across. Whether any fits.
fn levels(cx: &mut Cx<'_, '_>, state: &mut Pieces, find: &str, game: Game) -> bool {
    let cards = level_cards(cx, find, game);
    if !group(cx, state, LEVELS, "Levels", Icon::Level, cards.len(), !find.is_empty()) {
        return !cards.is_empty();
    }
    let ui = cx.ui;
    let [x, mut y] = ui.cursor_screen_pos();
    let w = ((ui.content_region_avail()[0] - 3.0 * space::ICON) * 0.5).floor();
    let mut pressed = None;
    for pair in cards.chunks(2) {
        for (n, card) in pair.iter().enumerate() {
            ui.set_cursor_screen_pos([x + space::ICON + n as f32 * (w + space::ICON), y + space::ICON]);
            let shown = ui.is_rect_visible([w, Shot::height(w)]);
            let own = card.picture.as_ref().filter(|_| shown);
            let picture = own.and_then(|p| Some((cx.studio.map_list.picture(cx.gpu, &format!("other-level:{}", card.id), p)?, [p.width, p.height])));
            let off = card.does.as_ref().err().map(String::as_str);
            let hit = Shot { id: &card.id, tip: Tip::new(&card.title, &card.tip), note: &card.note, picture, icon: Icon::Level, off }.show(ui, w);
            if hit.clicked && !card.current {
                pressed = card.does.as_ref().ok().cloned();
            }
        }
        y += Shot::height(w) + space::ICON;
    }
    end_at(ui, [x, y + space::ICON]);
    match pressed {
        Some(Press::Open(open)) => cx.actions.push(open.action()),
        Some(Press::Convert(source, open)) => match cx.app.content_install(&source) {
            Ok(_) => {
                cx.app.open_after_install(open);
                cx.app.info(format!("Converting your {} disc. The level opens when it is done.", game.label()));
            }
            Err(why) => cx.app.info(why),
        },
        None => {}
    }
    true
}

fn level_cards(cx: &Cx<'_, '_>, find: &str, game: Game) -> Vec<LevelCard> {
    let catalog = cx.app.level_catalog(&find.to_lowercase());
    let Some(mut tab) = catalog.tabs.into_iter().find(|t| t.key == game.dir()) else { return Vec::new() };
    tab.merge_duplicates();
    let card = |e: crate::app::level_catalog::Entry<'_>| {
        let does = match &e.what {
            What::Open(open) => Ok(Press::Open(open.clone())),
            What::ImportOpen { id, open } => Ok(Press::Convert(id.clone(), open.clone())),
            What::Locked(why) => Err(why.clone()),
            What::Unsupported(why) => Err((*why).to_owned()),
            // A source's own card and a package are not levels to open.
            What::Import { .. } | What::Package(_) => return None,
        };
        let tip = match &does {
            Ok(Press::Open(_)) => "Opens this level in place of the one that is open",
            Ok(Press::Convert(..)) => "Converts its disc first, then opens it in place of this level",
            Err(_) => "It cannot be opened",
        };
        let note = if e.current { "open".to_owned() } else { e.line.clone() };
        Some(LevelCard { title: e.title.clone(), note, tip: tip.to_owned(), picture: e.picture.cloned(), current: e.current, id: e.id, does })
    };
    tab.groups.into_iter().flat_map(|g| g.entries).filter_map(card).collect()
}

/// Under a search of one game: how many of the others' things fit too. The
/// game to list, once its row is pressed.
pub(in crate::ui) fn elsewhere(cx: &mut Cx<'_, '_>, find: &str, not: Option<Game>) -> Option<Game> {
    let find = find.trim();
    if find.is_empty() {
        return None;
    }
    let mut to = None;
    for game in Game::ALL.into_iter().filter(|g| Some(*g) != not) {
        let Some(shelf) = cx.app.other_games.held(game) else { continue };
        let count = shelf.things.iter().filter(|t| t.fits(find)).count();
        if count == 0 {
            continue;
        }
        let words = format!("{} has {} by that name", game.label(), crate::ui::kit::words::thousands(count));
        let id = format!("other-in-{}", game.dir());
        let row = Row::new(&id, &words).icon(Icon::Forward).does("Lists that game's");
        if row.show(cx.ui).clicked {
            to = Some(game);
        }
    }
    to
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thing_says_the_level_it_is_from_by_its_name() {
        let app = App::new();
        let of = |stems: &[&str]| from(&app, Game::Halo1, &stems.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
        assert_eq!(of(&["bloodgulch"]), "Blood Gulch");
        assert_eq!(of(&["bloodgulch", "a30", "b30"]), "Blood Gulch and 2 more");
        assert_eq!(of(&[]), "Halo 1");
    }

    #[test]
    fn a_kinds_place_in_the_list_is_its_own() {
        for (n, kind) in Kind::ALL.into_iter().enumerate() {
            assert_eq!(kind as usize, n);
            assert_eq!(Kind::of_key(kind.key()), Some(kind));
        }
    }
}
