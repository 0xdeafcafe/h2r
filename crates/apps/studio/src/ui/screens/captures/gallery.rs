//! The library: every film, screenshot and clip as pictures under their
//! days or their levels, and the Show pane that narrows them. What is
//! shown and what is picked are `app::films::gallery`'s.

use std::collections::BTreeSet;

use dear_imgui_rs::{MouseButton, Ui};

use super::parts::{Thing, band, explain, leaf, level};
use super::{Ask, FIND, command, pressed};
use crate::app::App;
use crate::app::films::{Key, Kind, Sort, now_ms};
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::card::{Shot, ShotSize};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Combo, search};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Len, Pad};
use crate::ui::kit::menu;
use crate::ui::kit::row::Row;
use crate::ui::kit::selection::{self, Bounds, Drag, Follow};
use crate::ui::kit::tabs;
use crate::ui::kit::touch;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::screens::model::parts::words_in;
use crate::ui::shell::Cx;

mod nearby;

/// The room between two pictures.
const GAP: f32 = space::LEVEL_CARD_GAP;
/// How many levels and players are listed before the rest is asked for.
const FEW: usize = 12;
/// What each kind is, in the order of `Kind::ALL`.
const KINDS: [&str; 4] = [
    "Films and screenshots",
    "Games recorded as you played them",
    "Pictures taken in the game, in Theater and here",
    "Parts of films, saved in Theater or here",
];
const SORTS: &str = "The order they stand in";

#[derive(Default)]
pub(super) struct Gallery {
    nearby: nearby::Nearby,
    /// The heads and what stands under each, as of this frame.
    groups: Vec<(String, Vec<Key>)>,
    /// The heads that are folded.
    shut: BTreeSet<String>,
    /// How many stand side by side.
    across: usize,
    /// Bring the one picked into sight.
    pub(super) go: bool,
    /// The one with the keyboard's ring.
    ringed: Option<Key>,
    bands: BTreeSet<&'static str>,
    /// Every level is listed, and every player.
    all: [bool; 2],
    sweep: Option<Drag<(Option<Key>, BTreeSet<Key>)>>,
}

impl Gallery {
    pub(super) fn list(&mut self, cx: &mut Cx<'_, '_>, open: Option<&Thing>) -> Option<Ask> {
        self.nearby.draw(cx, open, &mut self.go)
    }

    /// Read the list as the page has it now.
    pub(super) fn read(&mut self, app: &App) {
        let now = now_ms();
        self.groups.clear();
        for item in app.films.items() {
            let head = app.films.heading(&item, now);
            match self.groups.last_mut().filter(|g| g.0 == head) {
                Some(group) => group.1.push(item.key()),
                None => self.groups.push((head, vec![item.key()])),
            }
        }
    }

    /// All of them, in order.
    pub(super) fn keys(&self) -> impl Iterator<Item = &Key> {
        self.groups.iter().flat_map(|g| &g.1)
    }

    /// The one `by` columns and rows from `from`, or the first.
    fn beside(&self, from: Option<&Key>, by: [i32; 2]) -> Option<Key> {
        let open = self.groups.iter().filter(|g| !self.shut.contains(&g.0));
        let rows: Vec<&[Key]> = open.flat_map(|g| g.1.chunks(self.across.max(1))).collect();
        let all: Vec<&Key> = rows.iter().copied().flatten().collect();
        let Some(at) = from.and_then(|f| all.iter().position(|k| *k == f)) else { return all.first().map(|k| (*k).clone()) };
        if by[0] != 0 {
            let to = at.saturating_add_signed(by[0] as isize).min(all.len() - 1);
            return Some(all[to].clone());
        }
        let row = rows.iter().position(|r| r.iter().any(|k| k == all[at]))?;
        let col = rows[row].iter().position(|k| k == all[at])?;
        let to = rows.get(row.checked_add_signed(by[1] as isize)?)?;
        to.get(col).or(to.last()).cloned()
    }

    /// The keys of the library while it has the keyboard.
    pub(super) fn press(&mut self, cx: &mut Cx<'_, '_>) -> Option<Ask> {
        use dear_imgui_rs::Key as K;
        let ui = cx.ui;
        let io = ui.io();
        let films = &mut cx.app.films;
        if io.key_super() || io.key_ctrl() {
            if pressed(ui, K::A) {
                films.pick_all();
            }
            return None;
        }
        for (key, by) in [(K::LeftArrow, [-1, 0]), (K::RightArrow, [1, 0]), (K::UpArrow, [0, -1]), (K::DownArrow, [0, 1])] {
            if ui.is_key_pressed(key)
                && let Some(to) = self.beside(films.selected(), by)
            {
                if io.key_shift() { films.pick_to(to) } else { films.pick(Some(to)) }
                self.go = true;
            }
        }
        if pressed(ui, K::Escape) {
            films.pick(None);
        }
        let lead = films.selected().cloned()?;
        if pressed(ui, K::Enter) {
            return Some(Ask::Open(lead));
        }
        (pressed(ui, K::Delete) || pressed(ui, K::Backspace)).then(|| Ask::Remove(films.picked().clone()))
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) -> Option<Ask> {
        if self.groups.is_empty() {
            self.sweep = None;
            self.nothing(cx);
            return None;
        }
        let (ui, room) = (cx.ui, cx.room);
        let mut ask = None;
        Area::here(ui, room).scroll(ui, "##captures-grid", |column| {
            ask = column.put(|width| self.grid_groups(cx, width));
        });
        ask
    }

    fn grid_groups(&mut self, cx: &mut Cx<'_, '_>, width: f32) -> Option<Ask> {
        let ui = cx.ui;
        let gallery = Area::here(ui, [width, cx.room[1]]);
        let origin = gallery.corners().0;
        let view = selection::window(ui);
        let sweep = self.sweep.take().map(|mut sweep| {
            let follow = sweep.follow(ui);
            (sweep, follow)
        });
        let swept = matches!(&sweep, Some((_, Follow::Box { .. } | Follow::Cancelled)));
        let paint = match &sweep {
            Some((sweep, Follow::Box { point, done })) => {
                if !done {
                    selection::scroll(ui, *point, view);
                }
                let start = [origin[0] + sweep.from[0], origin[1] + sweep.from[1]];
                Some(selection::bounds(start, selection::clamp(*point, view)))
            }
            _ => None,
        };
        let wide = gallery.pad(Pad::all(GAP)).width();
        self.across = (((wide + GAP) / (size::CAPTURE_CARD + GAP)) as usize).max(1);
        let groups = std::mem::take(&mut self.groups);
        let mut first = 0;
        let mut found = Vec::new();
        let mut ask = None;
        let card_height = Shot::pick_height_as(self.card_width(wide), ShotSize::Shelf);
        for (head, keys) in &groups {
            if self.head(ui, head, keys.len()) {
                let rows = keys.len().div_ceil(self.across) as f32;
                let grid = Area::here(ui, [width, GAP + rows * (card_height + GAP)]);
                let (min, max) = grid.corners();
                if selection::pressed(ui, [min, max]) {
                    let point = ui.io().mouse_pos();
                    let from = [point[0] - origin[0], point[1] - origin[1]];
                    self.sweep = Some(Drag::new(ui, from, (cx.app.films.selected().cloned(), cx.app.films.picked().clone())));
                }
                ask = self.grid(cx, keys, first, grid, swept, paint.zip(Some(&mut found))).or(ask);
            }
            first += keys.len();
        }
        self.groups = groups;
        self.go = false;
        if let Some((sweep, follow)) = sweep {
            match follow {
                Follow::Click => {}
                Follow::Waiting => self.sweep = Some(sweep),
                Follow::Cancelled => {
                    cx.app.films.pick_set(sweep.before.1, sweep.before.0);
                    crate::perf::keep_drawing("capture selection");
                }
                Follow::Box { done, .. } => {
                    let picked = sweep.mode.apply(&sweep.before.1, found);
                    cx.app.films.pick_set(picked, sweep.before.0.clone());
                    crate::perf::keep_drawing("capture selection");
                    if !done {
                        self.sweep = Some(sweep);
                        if let Some(rect) = paint {
                            selection::paint(view, rect);
                        }
                    }
                }
            }
        }
        ask
    }

    /// The band over a group. Whether what is under it shows.
    fn head(&mut self, ui: &Ui, head: &str, count: usize) -> bool {
        if head.is_empty() {
            return true;
        }
        let mut open = !self.shut.contains(head);
        if form::band(ui, &format!("captures-head-{head}"), head, &count.to_string(), &mut open) {
            if open { self.shut.remove(head) } else { self.shut.insert(head.to_owned()) };
        }
        open
    }

    /// The pictures of a group, the first of them number `first` of the
    /// page. Only the rows in sight are drawn, and one more each way for
    /// the keyboard to go on to.
    fn grid(&mut self, cx: &mut Cx<'_, '_>, keys: &[Key], first: usize, grid: Area, swept: bool, marked: Option<(Bounds, &mut Vec<Key>)>) -> Option<Ask> {
        let ui = cx.ui;
        let body = grid.pad(Pad::all(GAP));
        let across = self.across;
        let one = self.card_width(body.width());
        let card_height = Shot::pick_height_as(one, ShotSize::Shelf);
        let high = card_height + GAP;
        let origin = body.corners().0;
        let top = ui.window_pos()[1];
        let tall = ui.window_size()[1];
        let rows = keys.len().div_ceil(across);
        if let Some((rect, found)) = marked {
            let hits = selection::tiles(rect, origin, [one, card_height], GAP, across, keys.len());
            found.extend(hits.map(|n| keys[n].clone()));
        }
        if self.go
            && let Some(n) = keys.iter().position(|k| cx.app.films.selected() == Some(k))
        {
            let y = origin[1] + (n / across) as f32 * high;
            let (from, to) = (y - top - GAP, y - top + high);
            if from < 0.0 {
                ui.set_scroll_y((ui.scroll_y() + from).max(0.0));
            } else if to > tall {
                ui.set_scroll_y(ui.scroll_y() + to - tall);
            }
        }
        if top + tall + high < origin[1] || top - high > body.corners().1[1] {
            grid.draw(ui, |_| {});
            return None;
        }
        let visible = selection::rows(top - origin[1], top + tall - origin[1], high, rows);
        let from = visible.start.saturating_sub(1);
        let to = (visible.end + 1).min(rows);
        let cells = vec![Len::Is(one); across];
        let mut ask = None;
        grid.draw(ui, |_| {
            body.draw(ui, |body| {
                layout::column_wide(ui, body.width(), |column| {
                    column.space(from as f32 * high);
                    column.gap(GAP);
                    for (line, keys) in keys.chunks(across).enumerate().take(to).skip(from) {
                        column.put(|width| {
                            layout::across(ui, [width, card_height], &cells, GAP, |n, cell| {
                                if let Some(key) = keys.get(n) {
                                    ask = self.one(cx, key, first + line * across + n, cell.width(), swept).or(ask.take());
                                }
                            });
                        });
                    }
                });
            });
        });
        ask
    }

    fn card_width(&self, width: f32) -> f32 {
        (((width + GAP) / self.across as f32) - GAP).floor().max(1.0)
    }

    fn one(&mut self, cx: &mut Cx<'_, '_>, key: &Key, n: usize, wide: f32, swept: bool) -> Option<Ask> {
        let ui = cx.ui;
        let thing = Thing::at(cx.app, key)?;
        let picture = thing.picture(cx);
        let name = thing.name(cx.app);
        let by_day = matches!(cx.app.films.sort, Sort::Newest | Sort::Oldest);
        let line = thing.line(cx.app, by_day);
        let does = thing.wrong().unwrap_or(match &thing {
            Thing::Film(_) => "Double-click to watch it. Drag a box to pick captures.",
            Thing::Shot(_) => "Double-click to look closely. Drag a box to pick captures.",
            Thing::Clip(..) => "Double-click to play it. Drag a box to pick captures.",
        });
        let id = format!("captures-item-{n}");
        let shot = Shot { id: &id, tip: Tip::new(&name, does).note(&line).key(Bound::Own("Return")), note: &line, picture, icon: thing.icon(), off: None };
        let picked = cx.app.films.is_picked(key);
        let on = shot.pick_as(ui, wide, picked, &thing.tag(), ShotSize::Shelf);
        if swept {
            return None;
        }
        if matches!(thing, Thing::Clip(..)) && crate::ui::kit::rename::requested(ui, &on) {
            return Some(Ask::Name(key.clone()));
        }
        let io = ui.io();
        let films = &mut cx.app.films;
        // The keyboard's ring picks as it goes.
        let came = on.focused && self.ringed.as_ref() != Some(key);
        if on.focused {
            self.ringed = Some(key.clone());
        }
        if came || on.clicked {
            if io.key_shift() {
                films.pick_to(key.clone());
            } else if on.clicked && (io.key_super() || io.key_ctrl()) {
                films.pick_also(key.clone());
            } else {
                films.pick(Some(key.clone()));
            }
        }
        if on.asks_menu(ui) && !films.is_picked(key) {
            films.pick(Some(key.clone()));
        }
        let mut ask = None;
        if let Some(_menu) = menu::context(ui, &id, &on) {
            ask = command::menu(cx, key, &thing);
        }
        if (on.hovered && ui.is_mouse_double_clicked(MouseButton::Left)) || on.key(ui, dear_imgui_rs::Key::Enter) {
            ask = Some(Ask::Open(key.clone()));
        }
        if on.key(ui, dear_imgui_rs::Key::Delete) {
            ask = Some(Ask::Remove(cx.app.films.picked().clone()));
        }
        ask
    }

    /// Why there is nothing here, and what would put something here.
    fn nothing(&self, cx: &mut Cx<'_, '_>) {
        let films = &mut cx.app.films;
        let narrowed = films.only.any() || !films.search.trim().is_empty();
        let (icon, words, hint) = if !films.scanned {
            (Icon::Film, "Reading your films", "Films and screenshots are looked for in every folder Studio knows")
        } else if narrowed {
            (Icon::Search, "Nothing here fits", "Try a level, a player or a game type, or show everything")
        } else if films.kind == Kind::Clips {
            (Icon::Clip, "No clip is saved yet", "Open a film, set where the clip starts and ends on its timeline, and save it")
        } else {
            (Icon::Film, "Nothing is captured yet", "The game records what you play and keeps the pictures you take in it")
        };
        let act = narrowed.then_some(("Show everything", "Empties the search and shows every level, player and folder"));
        if feedback::empty(cx.ui, "captures-everything", icon, words, hint, act, cx.room) {
            films.search.clear();
            films.only = Default::default();
        }
    }

    /// The kinds and the order, and the search at the right.
    pub(super) fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        bar::tools(ui, "captures-more", cx.room[0], size::SHELF_SEARCH + bar::NEXT + size::TOOL, |end, _| match end {
            bar::End::Left => {
                let films = &mut cx.app.films;
                let words = Kind::ALL.map(|k| format!("{} {}", k.name(), films.count(k)));
                let kinds: Vec<(&str, &str)> = words.iter().map(String::as_str).zip(KINDS).collect();
                let on = Kind::ALL.iter().position(|k| *k == films.kind).unwrap_or(0);
                if let Some(n) = tabs::switch(ui, "captures-kind", &kinds, on) {
                    films.kind = Kind::ALL[n];
                }
                bar::gap(ui);
                bar::word(ui, "Order");
                let names = Sort::ALL.map(Sort::name);
                let on = Sort::ALL.iter().position(|s| *s == films.sort).unwrap_or(0);
                if let Some(n) = Combo::new("captures-order", Tip::new("Order", SORTS), names[on], size::CAPTURE_ORDER).bar().choose(ui, &names, on) {
                    films.sort = Sort::ALL[n];
                    self.go = true;
                }
            }
            bar::End::Right => {
                bar::centred(ui, size::SEARCH, || {
                    let tip = Tip::new(FIND, "By level, player, game type, variant, date, file or clip");
                    search(ui, "captures-find", tip, FIND, &mut cx.app.films.search, size::SHELF_SEARCH);
                });
                bar::next(ui);
                let reading = cx.app.films.scanning().then_some("It is reading them");
                if Tool::new("captures-refresh", Icon::Refresh, "Look again", "Reads every folder of films and screenshots again").off(reading).show(ui) {
                    let root = cx.app.data_root();
                    cx.app.films.rescan(&root);
                    touch::acted("rescan");
                }
            }
        });
    }

    /// The Show pane: what the pictures are narrowed to.
    pub(super) fn narrow(&mut self, cx: &mut Cx<'_, '_>) -> Option<Ask> {
        let (ui, room) = (cx.ui, cx.room);
        let mut ask = None;
        Area::here(ui, room).scroll(ui, "##captures-show", |column| column.put(|_| {
            self.problems(cx);
            let facets = cx.app.films.facets();
            let only = cx.app.films.only.clone();
            if only.any() {
                let all = facets.roots.iter().map(|r| r.1).sum::<usize>();
                let words = format!("{} of {all}", self.keys().count());
                let row = Row::new("captures-only", &words).icon(Icon::Filter).trail(Icon::Close, "Show everything", "Shows every level, player and folder");
                if row.does("How many are shown").show(ui).trail {
                    cx.app.films.only = Default::default();
                }
            }
            if band(ui, &mut self.bands, "captures-levels", "Levels", &facets.maps.len().to_string()) {
                let maps: Vec<(String, String, usize)> = facets.maps.iter().map(|(m, n)| (m.clone(), level(cx.app, m), *n)).collect();
                if maps.is_empty() {
                    words_in(ui, "None of these says its level.");
                }
                let shown = if self.all[0] { maps.len() } else { FEW };
                for (n, (map, name, count)) in maps.iter().enumerate().filter(|(n, m)| *n < shown || only.map.as_ref() == Some(&m.0)) {
                    let on = only.map.as_ref() == Some(map);
                    if pick_row(ui, &format!("captures-level-{n}"), name, *count, Icon::Level, on, "Shows only what was captured on it") {
                        cx.app.films.only.map = (!on).then(|| map.clone());
                    }
                }
                more(ui, "captures-levels-all", maps.len(), &mut self.all[0]);
            }
            if band(ui, &mut self.bands, "captures-players", "Players", &facets.players.len().to_string()) {
                if facets.players.is_empty() {
                    words_in(ui, "None of these films says who played.");
                }
                let shown = if self.all[1] { facets.players.len() } else { FEW };
                for (n, (name, count)) in facets.players.iter().enumerate().filter(|(n, p)| *n < shown || only.player.as_ref() == Some(&p.0)) {
                    let on = only.player.as_ref() == Some(name);
                    if pick_row(ui, &format!("captures-player-{n}"), name, *count, Icon::Players, on, "Shows only the films this player is in, and their clips") {
                        cx.app.films.only.player = (!on).then(|| name.clone());
                    }
                }
                more(ui, "captures-players-all", facets.players.len(), &mut self.all[1]);
            }
            if band(ui, &mut self.bands, "captures-folders", "Folders", &facets.roots.len().to_string()) {
                for (n, (root, count)) in facets.roots.iter().enumerate() {
                    let on = only.root.as_ref() == Some(root);
                    let (id, name, count) = (format!("captures-folder-{n}"), leaf(root), count.to_string());
                    let path = root.display().to_string();
                    let row = Row::new(&id, &name).icon(Icon::Folder).note(&count).does(&path).selected(on, cx.focused);
                    let hit = row.trail_on_hover(Icon::FolderOpen, host_shell::words::show_in_manager(), "Opens the folder outside Studio").show(ui);
                    if hit.clicked {
                        cx.app.films.only.root = (!on).then(|| root.clone());
                    }
                    if hit.trail {
                        ask = Some(Ask::Reveal(root.clone()));
                    }
                }
            }
        }));
        ask
    }

    /// The lists of clips that could not be read.
    fn problems(&self, cx: &Cx<'_, '_>) {
        let ui = cx.ui;
        for (root, why) in &cx.app.films.clip_problems {
            let words = format!("The clips in {} can't be read: {why}", leaf(root));
            explain(ui, Level::Warning, &words);
        }
    }

    /// What the status bar counts.
    pub(super) fn count(&self, app: &App) -> (String, String) {
        let picked = app.films.picked();
        let things = picked.iter().filter_map(|k| Thing::at(app, k));
        let bytes: u64 = things.map(|t| super::side::bytes(&t)).sum();
        let shown = format!("{} shown", self.keys().count());
        let size = if bytes > 0 { format!(", {}", crate::app::films::size_line(bytes)) } else { String::new() };
        let of = if picked.is_empty() { String::new() } else { format!("{} picked{size}", picked.len()) };
        (shown, of)
    }
}

fn pick_row(ui: &Ui, id: &str, name: &str, count: usize, icon: Icon, on: bool, does: &str) -> bool {
    Row::new(id, name).icon(icon).note(&count.to_string()).does(does).selected(on, false).show(ui).clicked
}

/// The row that lists the rest, when there is more.
fn more(ui: &Ui, id: &str, count: usize, all: &mut bool) {
    if count <= FEW {
        return;
    }
    let words = if *all { "Show fewer".to_owned() } else { format!("{} more", count - FEW) };
    if Row::new(id, &words).icon(if *all { Icon::Opened } else { Icon::Closed }).does("Lists all of them, or the first few").show(ui).clicked {
        *all = !*all;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(n: u32) -> Key {
        Key::File(format!("/{n}").into())
    }

    #[test]
    fn the_arrows_go_over_the_rows_and_past_a_fold() {
        let group = |head: &str, of: std::ops::Range<u32>| (head.to_owned(), of.map(key).collect::<Vec<_>>());
        let mut all = Gallery { groups: vec![group("a", 0..5), group("b", 5..6), group("c", 6..9)], across: 3, ..Gallery::default() };
        let to = |all: &Gallery, from: u32, by| all.beside(Some(&key(from)), by);
        assert_eq!(all.beside(None, [1, 0]), Some(key(0)), "with none picked, the first");
        assert_eq!(to(&all, 2, [1, 0]), Some(key(3)), "on to the next row");
        assert_eq!(to(&all, 8, [1, 0]), Some(key(8)), "the last stays");
        assert_eq!(to(&all, 1, [0, 1]), Some(key(4)));
        assert_eq!(to(&all, 4, [0, 1]), Some(key(5)), "a shorter row has its last");
        assert_eq!(to(&all, 5, [0, -1]), Some(key(3)));
        assert_eq!(to(&all, 0, [0, -1]), None);
        all.shut.insert("b".into());
        assert_eq!(to(&all, 4, [0, 1]), Some(key(7)), "what is folded is passed by");
    }
}
