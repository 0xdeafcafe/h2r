//! Getting ready (docs/apps/studio/home.md, "Getting ready"): the disc
//! being read, level by level, and what is made of it in the background
//! ([`work`]). A level that is read opens from here.

#[cfg(test)]
mod tests;
mod work;

use std::collections::HashMap;
use std::sync::Arc;

use dear_imgui_rs::{Key, PopupQueryFlags};

use super::home::{Levels, every_level};
use crate::app::getting_ready::{Failure, Level as State, Reading, Stage};
use crate::app::level_catalog::OpenWith;
use crate::app::map_pack::Picture;
use crate::app::shell::{LinkPage, Page};
use crate::app::shortcuts::Command;
use crate::app::{Action, App};
use crate::ui::interact;
use crate::ui::kit::button::Button;
use crate::ui::kit::card::tile::{LevelState, LevelTile, unlit};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Column, Len, Pad, Stick};
use crate::ui::kit::start::{self, Link};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::{keys, words};
use crate::ui::shell::{Cx, Screen, Status};

/// The page.
#[derive(Default)]
pub(in crate::ui::screens) struct GettingReady {
    /// The level the arrows are on, once one was pressed.
    picked: Option<usize>,
    /// How many stand side by side.
    across: usize,
    /// Each picture darkened, beside the one it was made from.
    unlit: HashMap<String, [Arc<Picture>; 2]>,
}

/// A level on the page.
struct Tile {
    stem: String,
    name: String,
    open: OpenWith,
    state: LevelState,
    picture: Option<Arc<Picture>>,
}

/// The game's levels as they stand: the campaign in its order, then the
/// others by name, then any the reader has that no list names.
fn tiles(app: &App, reading: Option<&Reading>) -> Vec<Tile> {
    let state = |stem: &str| match reading.map(|r| r.level(stem)) {
        None | Some(State::Read) => LevelState::Read,
        Some(State::Now(part)) => LevelState::Now(part),
        Some(State::Waiting) => LevelState::Waiting,
    };
    let read = Levels::read(app);
    let mut out: Vec<Tile> = read
        .halo2_in_order()
        .into_iter()
        .map(|level| {
            let stem = level.open.identity().1;
            Tile { name: level.title.clone(), open: level.open.clone(), state: state(&stem), picture: level.picture(app), stem }
        })
        .collect();
    for stem in reading.iter().flat_map(|r| r.order.iter()) {
        if ::tags::repo::store::is_shared_cache(stem) || out.iter().any(|tile| tile.stem.eq_ignore_ascii_case(stem)) {
            continue;
        }
        out.push(Tile {
            stem: stem.clone(),
            name: app.name_of_map(stem),
            open: OpenWith::Select(stem.clone()),
            state: state(stem),
            picture: app.test_level_picture(stem),
        });
    }
    out
}

/// The line under the bar.
fn progress_line(app: &App, reading: &Reading) -> String {
    if reading.of == 0 {
        return "Looking at what is on the disc.".to_owned();
    }
    if reading.both && reading.stage == Stage::Tags {
        return format!("Every level is read. Their tags are being listed, {} of {}.", reading.done, reading.of);
    }
    let read = format!("{} of {} levels read.", reading.levels_read(), reading.of);
    match reading.next() {
        Some(stem) if ::tags::repo::store::is_shared_cache(stem) => format!("{read} What the levels share is next."),
        Some(stem) => format!("{read} {} is next.", app.name_of_map(stem)),
        None => read,
    }
}

/// What the page says, over its levels.
struct Says {
    title: &'static str,
    line: String,
    why: Option<String>,
}

fn says(app: &App, reading: Option<&Reading>, failed: Option<&Failure>) -> Says {
    match (reading, failed) {
        (Some(reading), _) => Says { title: "Reading your Halo 2 disc", line: progress_line(app, reading), why: None },
        (None, Some(failed)) => {
            let (title, line) = match failed.stage {
                Stage::Disc => ("Your disc could not be read to the end", "The levels already read are kept."),
                Stage::Tags => ("The tags could not be listed", "The levels still open. Only the search over every tag is missing."),
            };
            Says { title, line: line.to_owned(), why: Some(failed.why.clone()) }
        }
        (None, None) if app.ready_work.is_left() => {
            let line = "Made of your disc before you need it. Each is made once and kept.".to_owned();
            Says { title: "Getting things ready", line, why: None }
        }
        (None, None) if !app.ready_work.rows().is_empty() => {
            Says { title: "Everything is ready", line: "What is made of your disc is kept for the next time.".to_owned(), why: None }
        }
        (None, None) => Says { title: "Nothing is being read", line: "This page shows your disc the first time it is read.".to_owned(), why: None },
    }
}

/// Open `tile`'s level alone.
fn open(cx: &mut Cx<'_, '_>, tile: &Tile) {
    cx.app.leave_home();
    cx.app.frame.chain.restore(None);
    cx.actions.push(tile.open.clone().action());
}

/// The tile `by` places on from `from`, or back, where there is one.
fn step(from: Option<usize>, forward: bool, by: usize, count: usize) -> Option<usize> {
    let Some(from) = from.filter(|n| *n < count) else {
        return (count > 0).then_some(0);
    };
    let to = if forward { from + by } else { from.checked_sub(by).unwrap_or(from) };
    Some(if to < count { to } else { from })
}

impl GettingReady {
    fn keys(&mut self, cx: &mut Cx<'_, '_>, tiles: &[Tile]) {
        let ui = cx.ui;
        let io = ui.io();
        let over = ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP);
        if over || !cx.focused || keys::steering() || io.want_text_input() || ui.is_any_item_active() {
            return;
        }
        if io.key_super() || io.key_ctrl() || io.key_alt() || io.key_shift() {
            return;
        }
        if interact::page_escape(ui) {
            cx.actions.push(Action::ShowHome);
            return;
        }
        if [Key::Enter, Key::KeypadEnter].into_iter().any(|key| ui.is_key_pressed_with_repeat(key, false))
            && let Some(tile) = self.picked.and_then(|n| tiles.get(n)).filter(|tile| tile.state == LevelState::Read)
        {
            open(cx, tile);
            return;
        }
        for (key, forward, by) in [(Key::LeftArrow, false, 1), (Key::RightArrow, true, 1), (Key::UpArrow, false, self.across), (Key::DownArrow, true, self.across)] {
            if ui.is_key_pressed(key) {
                self.picked = step(self.picked, forward, by, tiles.len());
            }
        }
    }

    /// The picture `tile` shows in its state, on the GPU.
    fn shown(&mut self, cx: &mut Cx<'_, '_>, tile: &Tile) -> Option<crate::ui::kit::card::Shown> {
        let lit = tile.picture.as_ref()?;
        let pic = if tile.state == LevelState::Waiting {
            let held = self.unlit.get(&tile.stem).filter(|[from, _]| Arc::ptr_eq(from, lit)).map(|[_, dark]| dark.clone());
            held.unwrap_or_else(|| {
                let dark = Arc::new(Picture { width: lit.width, height: lit.height, rgba: unlit(&lit.rgba) });
                self.unlit.insert(tile.stem.clone(), [lit.clone(), dark.clone()]);
                dark
            })
        } else {
            self.unlit.remove(&tile.stem);
            lit.clone()
        };
        let texture = cx.studio.map_list.picture(cx.gpu, &format!("ready-{}", tile.stem), &pic)?;
        Some((texture, [pic.width, pic.height]))
    }

    fn page(&mut self, cx: &mut Cx<'_, '_>, col: &mut Column<'_>, tiles: &[Tile], reading: Option<&Reading>, says: &Says) {
        let ui = cx.ui;
        col.band(size::READY_TITLE_LINE, |row| {
            let _title = words::push_title_at(ui, size::READY_TITLE);
            row.draw(ui, |_| words::body(ui, says.title));
        });
        if let Some(reading) = reading {
            col.space(space::LEVEL_CARD_GAP);
            col.put(|width| feedback::progress_labelled(ui, [width, size::READY_BAR], reading.share(), t::ACCENT, ""));
        }
        col.space(space::READY_WORDS);
        col.band(size::BODY_LINE, |row| {
            const ONCE: &str = "Only the first time";
            let once = reading.is_some_and(|r| r.first);
            let side = if once { ui.calc_text_size(ONCE)[0].ceil() } else { 0.0 };
            let parts = row.columns(&[Len::REST, Len::Is(side)], space::LEVEL_CARD_GAP);
            parts[0].draw(ui, |area| words::body(ui, words::fit(ui, &says.line, area.width())));
            if once {
                parts[1].draw(ui, |_| words::muted(ui, ONCE));
            }
        });
        if let Some(why) = &says.why {
            col.space(space::READY_WORDS);
            col.put(|width| words::paragraph(ui, why, t::DIM, width));
            col.space(space::LEVEL_CARD_GAP);
            if col.put(|_| Button::new("ready-again", "Try again", "Reads the disc again").show(ui)) {
                cx.app.read_again();
            }
        }
        // The levels lead while they are read, and the work once they are.
        if reading.is_none() {
            work::show(ui, cx.app, col);
        }
        if !tiles.is_empty() {
            col.space(space::READY_LEVELS);
            let mut pressed = None;
            col.put(|width| {
                let shown: Vec<_> = tiles.iter().map(|tile| self.shown(cx, tile)).collect();
                self.across = layout::tile_columns(width, LevelTile::SIZE[0], space::READY_TILES[0], tiles.len());
                layout::flow(ui, width, space::READY_TILES, &vec![LevelTile::SIZE; tiles.len()], |n, _| {
                    let tile = &tiles[n];
                    let id = format!("ready-{}", tile.stem);
                    let card = LevelTile { id: &id, name: &tile.name, picture: shown[n], state: tile.state, picked: self.picked == Some(n) };
                    if card.show(ui) {
                        pressed = Some(n);
                    }
                });
            });
            if let Some(n) = pressed {
                self.picked = Some(n);
                open(cx, &tiles[n]);
            }
        }
        if reading.is_some() {
            work::show(ui, cx.app, col);
        }
        col.space(space::READY_LISTS);
        let none = !tiles.iter().any(|tile| tile.state == LevelState::Read);
        col.beside(&[Len::REST, Len::REST], space::READY_LISTS, |n, list| {
            if n == 0 {
                heading(list, ui, "You can already");
                let off = none.then_some("No level is read yet");
                if row(list, ui, &Link::new("ready-open", Icon::Level, Tip::new("Open a level that is read", "Shows every level there is to open")).off(off)) {
                    every_level(cx.app);
                }
                let new = Tip::new("Make a new level", "Choose a starter and where to save it").key(Bound::Shell(Command::Row("new-map")));
                if row(list, ui, &Link::new("ready-new", Icon::New, new)) {
                    cx.app.dialogs.new_map.get_or_insert_default();
                }
                let home = Tip::new("Go to Home", "The disc is still read").key(Bound::Shell(Command::Home));
                if row(list, ui, &Link::new("ready-home", Icon::Home, home)) {
                    cx.actions.push(Action::ShowHome);
                }
            } else if reading.is_some() {
                heading(list, ui, "When it is done");
                for (id, icon, name, does) in [
                    ("ready-search", Icon::Search, "Search every tag in the game", "The Library lists them all"),
                    ("ready-uses", Icon::Vehicle, "Find where a thing is used", "Every tag and level that uses it"),
                    ("ready-closes", Icon::Home, "This tab closes by itself", "Home comes forward if it was in front"),
                ] {
                    row(list, ui, &Link::new(id, icon, Tip::new(name, does)).off(Some("When every level is read")));
                }
            }
        });
    }
}

fn heading(list: &mut Column<'_>, ui: &dear_imgui_rs::Ui, name: &str) {
    list.band(size::READY_HEADING, |row| {
        let _bold = words::push_bold(ui);
        row.stick(Stick::Left, [row.width(), size::BODY_LINE]).draw(ui, |_| words::body(ui, name));
    });
    list.band(1.0, |rule| {
        rule.paint(t::LINE);
    });
}

fn row(list: &mut Column<'_>, ui: &dear_imgui_rs::Ui, link: &Link<'_>) -> bool {
    list.band(size::READY_ROW, |row| row.stick(Stick::Left, [row.width(), start::LINK]).draw(ui, |row| link.show(ui, row.width())))
        .flatten()
        .unwrap_or(false)
}

/// How tall the page is, to stand in the middle of its room.
fn height(ui: &dear_imgui_rs::Ui, width: f32, tiles: usize, reading: bool, work: usize, says: &Says) -> f32 {
    let bar = if reading { space::LEVEL_CARD_GAP + size::READY_BAR } else { 0.0 };
    let why = says.why.as_ref().map_or(0.0, |why| {
        let lines = words::wrap_lines(ui, why, width).len() as f32;
        space::READY_WORDS + lines * size::BODY_LINE + space::LEVEL_CARD_GAP + size::BUTTON
    });
    let levels = if tiles == 0 { 0.0 } else { space::READY_LEVELS + layout::flow_height(width, space::READY_TILES, &vec![LevelTile::SIZE; tiles]) };
    let lists = space::READY_LISTS + size::READY_HEADING + 1.0 + 3.0 * size::READY_ROW;
    size::READY_TITLE_LINE + bar + space::READY_WORDS + size::BODY_LINE + why + levels + work::height(work) + lists
}

impl Screen for GettingReady {
    fn id(&self) -> &'static str {
        "getting-ready"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Link(LinkPage::GettingReady)
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        interact::panel(ui, interact::Panel::Page);
        let reading = cx.app.reading();
        let failed = cx.app.reading_failed().cloned();
        let tiles = tiles(cx.app, reading.as_ref());
        let says = says(cx.app, reading.as_ref(), failed.as_ref());
        self.keys(cx, &tiles);
        let room = Area::here(ui, cx.room).paint(t::DOCUMENT);
        room.scroll(ui, "##getting-ready", |col| {
            interact::panel(ui, interact::Panel::Page);
            let width = size::READY.min(col.width() - 2.0 * space::READY_LISTS).max(LevelTile::SIZE[0]);
            let tall = height(ui, width, tiles.len(), reading.is_some(), cx.app.ready_work.rows().len(), &says);
            let over = ((room.height() - tall) * 0.5).floor().max(space::READY_LISTS);
            col.gap(0.0);
            col.space(over);
            let side = ((col.width() - width) * 0.5).floor().max(0.0);
            col.inset(Pad::sides(side, 0.0), |col| {
                col.gap(0.0);
                self.page(cx, col, &tiles, reading.as_ref(), &says);
            });
            col.space(space::READY_LISTS);
        });
    }

    fn status(&self, app: &App) -> Status {
        let hint = match (app.reading(), app.reading_failed()) {
            (Some(_), _) => "The arrow keys pick a level. Return opens one that is read.",
            (None, Some(_)) => "Try again reads what is missing.",
            (None, None) => "Escape goes to Home.",
        };
        Status { hint: hint.to_owned(), cells: Vec::new() }
    }
}
