//! The levels of the game that is picked, by their pictures.

use std::collections::BTreeSet;

use dear_imgui_rs::{Key as K, MouseButton};

use super::{Ask, Games, pressed};
use crate::app::App;
use crate::app::games::{Level, LevelState, Row, State, What};
use crate::app::imports_titles::Group;
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::Button;
use crate::ui::kit::card::{Shot, Shown};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Pad};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::selection::{self, Drag, Sweep};
use crate::ui::kit::tabs;
use crate::ui::kit::things::{self, Dot, Grid};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::screens::parts::facts::fact;
use crate::ui::shell::{Cx, level_drag};

/// Whose levels are shown, all or those of one way to play.
const GROUPS: [(Option<Group>, &str, &str); 3] = [
    (None, "All", "Every level of it"),
    (Some(Group::Campaign), "Campaign", "The levels of its story"),
    (Some(Group::Multiplayer), "Multiplayer", "The levels people play against each other in"),
];
pub(super) const START: (&str, &str) = ("Start a level from it\u{2026}", "Makes a level of your own that begins as this one. This one stays as it is");
pub(super) const DELETE: (&str, &str) =
    ("Delete it", "Takes the files ick made of it away. The game itself, your own levels and your packages stay, and Undo has it back until ick needs the room");
pub(super) const BACK: (&str, &str) = ("Put it back", "Lists it again as it was. Its files are still there");
pub(super) const SHOWN: &str = "It is open. Open another level first";
pub(super) const SHUT: &str = "It opens once it is converted";
const KEPT: &str = "The ones you had stay open while the new ones are made";

#[derive(Default)]
pub(super) struct Levels {
    /// Which of [`GROUPS`].
    group: usize,
    /// How many stand side by side.
    across: usize,
    /// Bring the one picked into sight.
    pub(super) go: bool,
    /// Conversion picks belong to the game and use each level's stem.
    many: BTreeSet<String>,
    sweep: Option<Drag<BTreeSet<String>>>,
}

/// How a level stands, by its dot and a word that fits under its picture.
pub(super) fn dot(state: LevelState) -> (Dot, &'static str) {
    match state {
        LevelState::Opens => (Dot::Good, "Opens"),
        LevelState::Older => (Dot::Care, "Opens"),
        LevelState::Now => (Dot::Busy, "Now"),
        LevelState::Waits => (Dot::Waits, "Not converted"),
        LevelState::Failed => (Dot::Bad, "Failed"),
        LevelState::Alone => (Dot::Off, "Left alone"),
        LevelState::InGame => (Dot::Good, "In the game"),
        LevelState::Deleted { .. } => (Dot::Off, "Deleted"),
    }
}

impl Levels {
    pub(super) fn clear(&mut self) {
        self.many.clear();
        self.sweep = None;
    }

    pub(super) fn has_conversion_picks(&self) -> bool {
        !self.many.is_empty()
    }

    pub(super) fn picked_conversion(&self, row: &Row, query: &str) -> Option<Ask> {
        let stems: Vec<&str> = self.shown(row, query)
            .filter(|level| self.many.contains(&level.stem) && batchable(row, level))
            .map(|level| level.stem.as_str())
            .collect();
        (!stems.is_empty()).then(|| Ask::Convert(row.id.clone(), What::levels(stems)))
    }

    /// Those of `row` that show: of the way to play that is picked, and
    /// with the words searched for, unless those are the game's own.
    pub(super) fn shown<'a>(&self, row: &'a Row, words: &str) -> impl Iterator<Item = &'a Level> + use<'a> {
        let group = GROUPS[self.group].0.filter(|g| row.levels.iter().any(|l| l.group == *g));
        let words = if row.levels.iter().any(|l| l.fits(words)) { words.to_owned() } else { String::new() };
        row.levels.iter().filter(move |l| group.is_none_or(|g| l.group == g) && l.fits(&words))
    }

    /// The keys while the arrows go through the levels.
    pub(super) fn press(&mut self, cx: &mut Cx<'_, '_>, row: &Row) -> Option<Ask> {
        let ui = cx.ui;
        let all: Vec<&Level> = self.shown(row, &cx.app.imports.query).collect();
        let at = cx.app.imports.picked.as_deref().and_then(|p| all.iter().position(|l| l.stem.eq_ignore_ascii_case(p)));
        let across = self.across.max(1) as isize;
        for (key, by) in [(K::LeftArrow, -1), (K::RightArrow, 1), (K::UpArrow, -across), (K::DownArrow, across)] {
            if !ui.is_key_pressed(key) {
                continue;
            }
            // Left of the first goes back to the games.
            let to = at.map_or(Some(0), |at| at.checked_add_signed(by));
            let Some(level) = to.and_then(|to| all.get(to)) else { return if key == K::LeftArrow { None } else { Some(Ask::Level(cx.app.imports.picked.clone())) } };
            crate::ui::kit::focus::stay(ui);
            self.many.clear();
            self.go = true;
            return Some(Ask::Level(Some(level.stem.clone())));
        }
        if pressed(ui, K::U) && self.has_conversion_picks() {
            return self.picked_conversion(row, &cx.app.imports.query).or_else(|| Some(Ask::Level(cx.app.imports.picked.clone())));
        }
        act(cx, row, all.get(at?)?)
    }
}

/// The keys of the level that is picked, which its buttons in Details show.
pub(super) fn act(cx: &Cx<'_, '_>, row: &Row, level: &Level) -> Option<Ask> {
    let ui = cx.ui;
    if pressed(ui, K::U) && level.state == (LevelState::Deleted { held: true }) {
        return Some(Ask::Undelete(row.id.clone(), Some(level.stem.clone())));
    }
    // On a level it is the level that goes, never the game.
    if row.deletes() && (pressed(ui, K::Delete) || pressed(ui, K::Backspace)) {
        return Some(if level.state.opens() { Ask::Delete(row.id.clone(), vec![level.stem.clone()]) } else { Ask::Level(Some(level.stem.clone())) });
    }
    if pressed(ui, K::U)
        && let Some((_, _, what)) = convert_one(row, level)
    {
        return Some(Ask::Convert(row.id.clone(), what));
    }
    if pressed(ui, K::S) && cx.app.games_start_off(row, &level.stem).is_none() {
        return Some(Ask::Start(row.id.clone(), level.stem.clone()));
    }
    pressed(ui, K::Enter).then(|| Ask::Open(row.id.clone(), Some(level.stem.clone())))
}

/// The file a level is, for its tip: its name is not always the file's.
fn map_file(level: &Level) -> String {
    format!("Map file: {}", level.file)
}

/// A level's picture, from its game's own files. Halo 2's are with the
/// cards of the disc that is open.
pub(super) fn picture(cx: &mut Cx<'_, '_>, row: &Row, level: &Level) -> Option<Shown> {
    let halo2 = row.kind.is_some_and(|k| k.game().key() == "halo2");
    let pic = cx.app.level_picture(&row.path, &level.file).cloned()
        .or_else(|| cx.app.test_level_picture(&level.file).filter(|_| halo2))?;
    let on = cx.studio.map_list.picture(cx.gpu, &format!("games-{}-{}", row.id, level.stem), &pic)?;
    Some((on, [pic.width, pic.height]))
}

impl Games {
    pub(super) fn levels_pane(&mut self, cx: &mut Cx<'_, '_>) -> Option<Ask> {
        let ui = cx.ui;
        let Some(row) = self.picked().cloned() else {
            feedback::empty(ui, "games-levels-none", Icon::Level, "No game is picked", "Pick one in the list to see its levels", None, cx.room);
            return None;
        };
        if row.levels.is_empty() {
            let hint = match row.state {
                State::Unread(_) => "There are no levels in it that ick reads",
                State::Missing => "Add its Paks folder, and they are listed here",
                _ => "They are listed again once it is found",
            };
            feedback::empty(ui, "games-levels-none", Icon::Level, "No levels to show", hint, None, cx.room);
            return None;
        }
        self.levels.many.retain(|stem| row.level(stem).is_some_and(|level| batchable(&row, level)));
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        let tool = dock.top(size::PANE_TOOLS, |bar| self.level_tools(cx, &row, bar)).flatten();
        let words = cx.app.imports.query.clone();
        let levels: Vec<&Level> = self.levels.shown(&row, &words).collect();
        let picked = cx.app.imports.picked.clone();
        let mut ask = None;
        dock.rest().scroll(ui, "##games-levels", |column| {
            let grid = Grid::of(ui, levels.iter().map(|l| l.title.as_str()), column.width());
            self.levels.across = grid.across;
            let canvas = Area::here(ui, [column.width(), grid.height(levels.len())]);
            let (origin, foot) = canvas.corners();
            let [x, y] = origin;
            let (top, tall) = (ui.window_pos()[1], ui.window_size()[1]);
            let view = selection::window(ui);
            let sweep = selection::sweep(ui, &mut self.levels.sweep, origin, view);
            let square = match &sweep {
                Some(Sweep::Box(square)) => Some(square),
                _ => None,
            };
            let rect = |n| grid.bounds(n).map(|[a, b]| [x + a, y + b]);
            if row.by_level() && sweep.is_none() && self.levels.sweep.is_none()
                && selection::pressed(ui, [origin, [view[1][0], foot[1]]])
            {
                let [mx, my] = ui.io().mouse_pos();
                // Presses on a card keep their existing drag-to-open behaviour.
                if !(0..levels.len()).any(|n| selection::overlaps([[mx, my]; 2], rect(n))) {
                    let mut before = self.levels.many.clone();
                    if before.is_empty()
                        && let Some(level) = picked.as_deref().and_then(|stem| row.level(stem)).filter(|l| batchable(&row, l))
                    {
                        before.insert(level.stem.clone());
                    }
                    self.levels.sweep = Some(Drag::new(ui, [mx - x, my - y], before));
                }
            }
            let [[left, upper], [right, lower]] = grid.bounds(0);
            let cells = vec![[right - left, lower - upper]; levels.len()];
            column.inset(Pad::all(space::EDGE), |cards| {
                cards.put(|width| layout::flow(ui, width, [space::EDGE; 2], &cells, |n, cell| {
                    let level = levels[n];
                    let (a, b) = cell.corners();
                    let card_h = cell.height();
                    let on = picked.as_deref().is_some_and(|p| p.eq_ignore_ascii_case(&level.stem));
                    if on && std::mem::take(&mut self.levels.go) {
                        let (from, to) = (a[1] - top, b[1] - top);
                        if from < 0.0 {
                            ui.set_scroll_y((ui.scroll_y() + from).max(0.0));
                        } else if to > tall {
                            ui.set_scroll_y(ui.scroll_y() + to - tall);
                        }
                    }
                    // Out-of-sight cards take no picture, and keep their place.
                    if a[1] >= top + tall + card_h || b[1] <= top - card_h {
                        return;
                    }
                    let selected = match square {
                        Some(square) => square.holds(&level.stem, batchable(&row, level) && selection::overlaps(square.rect, rect(n))),
                        None => on || self.levels.many.contains(&level.stem),
                    };
                    ask = self.card(cx, &row, level, &grid, n, selected, sweep.is_some()).or(ask.take());
                }));
            });
            if let Some(square) = square {
                if square.done {
                    let hits = levels.iter().enumerate().filter(|(n, level)| batchable(&row, level) && selection::overlaps(square.rect, rect(*n))).map(|(_, l)| l.stem.clone());
                    self.levels.many = square.picks(hits);
                    let lead = picked.filter(|p| self.levels.many.contains(p))
                        .or_else(|| levels.iter().find(|l| self.levels.many.contains(&l.stem)).map(|l| l.stem.clone()));
                    self.in_levels = lead.is_some();
                    ask = Some(Ask::Level(lead));
                } else {
                    selection::paint(view, square.rect);
                }
            }
        });
        tool.or(ask)
    }

    fn level_tools(&mut self, cx: &mut Cx<'_, '_>, row: &Row, bar: Area) -> Option<Ask> {
        let ui = cx.ui;
        let count = |g: Option<Group>| row.levels.iter().filter(|l| g.is_none_or(|g| l.group == g)).count();
        let some: Vec<usize> = (0..GROUPS.len()).filter(|n| count(GROUPS[*n].0) > 0).collect();
        let making = matches!(row.state, State::Converting(_)) && row.open() > 0;
        let note = if bar.width() <= size::LEVEL_NOTE {
            ""
        } else if making {
            KEPT
        } else if row.open() > 0 {
            "Double-click a level to open it"
        } else if row.by_level() {
            "Drag a box around the levels to convert"
        } else {
            ""
        };
        let convert = self.levels.picked_conversion(row, &cx.app.imports.query);
        let count_picks = match &convert {
            Some(Ask::Convert(_, what)) => what.levels.len(),
            _ => 0,
        };
        let words = format!("Convert {count_picks} picked");
        let button = Button::new("games-convert-picked", &words, "Converts or updates the picked levels together").key(Bound::Own("U"));
        let note_w = if convert.is_some() { button.natural(ui) } else { ui.calc_text_size(note)[0].ceil() };
        let mut asked = false;
        bar::pane_tools(ui, bar.width(), note_w, |end| match end {
            End::Left => {
                let words: Vec<String> = some.iter().map(|n| format!("{} {}", GROUPS[*n].1, count(GROUPS[*n].0))).collect();
                let tabs: Vec<(&str, &str)> = words.iter().map(String::as_str).zip(some.iter().map(|n| GROUPS[*n].2)).collect();
                let on = some.iter().position(|n| *n == self.levels.group).unwrap_or(0);
                if let Some(n) = tabs::switch(ui, "games-group", &tabs, on) {
                    (self.levels.group, self.levels.go) = (some[n], true);
                    self.levels.clear();
                }
            }
            End::Right if convert.is_some() => asked = button.show(ui),
            End::Right => bar::said(ui, note),
        });
        if asked { convert } else { None }
    }

    fn card(&mut self, cx: &mut Cx<'_, '_>, row: &Row, level: &Level, grid: &Grid, n: usize, selected: bool, sweeping: bool) -> Option<Ask> {
        let ui = cx.ui;
        let id = format!("games-level-{n}");
        let (dot, words) = dot(level.state);
        let does = match (&level.why, level.state) {
            (Some((why, _)), _) => why.as_str(),
            (_, LevelState::InGame) => "The game plays it. ick does not open it",
            (_, LevelState::Deleted { held: true }) => "It was deleted, and it can be put back as it was",
            (_, LevelState::Waits | LevelState::Deleted { .. }) => SHUT,
            _ => "Double-click opens it, and so does letting it go on the tabs over the page",
        };
        let picture = picture(cx, row, level);
        let file = map_file(level);
        let card = things::Level { id: &id, tip: Tip::new(&level.title, does).note(&file), picture, icon: Icon::Level, dot, state: words };
        let hit = card.show(ui, grid, selected);
        if sweeping {
            return None;
        }
        level_drag::carry(ui, &hit, &level.title, picture.map(|p| p.0), || {
            let shut = if level.state == LevelState::InGame { "The game plays it. ick does not open it" } else { SHUT };
            cx.app.games_open(row, &level.stem).ok_or_else(|| shut.to_owned())
        });
        let open = || Ask::Open(row.id.clone(), Some(level.stem.clone()));
        let on = cx.app.imports.picked.as_deref().is_some_and(|p| p.eq_ignore_ascii_case(&level.stem));
        let mut ask = None;
        if hit.clicked || (hit.asks_menu(ui) && !on) {
            self.levels.many.clear();
            self.in_levels = true;
            ask = Some(Ask::Level(Some(level.stem.clone())));
        }
        if (hit.hovered && ui.is_mouse_double_clicked(MouseButton::Left)) || hit.key(ui, K::Enter) {
            ask = Some(open());
        }
        if let Some(_menu) = menu::context(ui, &id, &hit) {
            let shut = cx.app.games_open(row, &level.stem).is_none().then_some(SHUT);
            if MenuRow::new("games-level-open", "Open").icon(Icon::Level).does("Opens the level").key(Bound::Own("Return")).off(shut).show(ui) {
                ask = Some(open());
            }
            let off = cx.app.games_start_off(row, &level.stem);
            if MenuRow::new("games-level-start", START.0).icon(Icon::New).key(Bound::Own("S")).does(START.1).off(off).show(ui) {
                ask = Some(Ask::Start(row.id.clone(), level.stem.clone()));
            }
            if let Some((words, does, what)) = convert_one(row, level) {
                if MenuRow::new("games-level-convert", words).icon(Icon::Repeat).does(does).key(convert_key(level)).show(ui) {
                    ask = Some(Ask::Convert(row.id.clone(), what));
                }
            }
            if level.state == (LevelState::Deleted { held: true })
                && MenuRow::new("games-level-back", BACK.0).icon(Icon::Repeat).does(BACK.1).key(Bound::Own("U")).show(ui)
            {
                ask = Some(Ask::Undelete(row.id.clone(), Some(level.stem.clone())));
            }
            if MenuRow::new("games-level-left-out", "What was left out").icon(Icon::Remove).does("Lists what the conversion left out of it").show(ui) {
                ask = Some(Ask::Show(super::LEFT_OUT));
            }
            let alone = level.state == LevelState::Alone;
            if alone || level.state == LevelState::Failed {
                let (words, does) = leave(alone);
                if MenuRow::new("games-level-alone", words).icon(Icon::Remove).does(does).show(ui) {
                    ask = Some(Ask::Alone(level.stem.clone(), alone));
                }
            }
            if row.deletes() && level.state.opens() {
                menu::rule(ui);
                let off = delete_off(cx.app, row, level);
                if MenuRow::new("games-level-delete", DELETE.0).icon(Icon::Remove).does(DELETE.1).key(Bound::Own("Backspace")).off(off).show(ui) {
                    ask = Some(Ask::Delete(row.id.clone(), vec![level.stem.clone()]));
                }
            }
            menu::sub(ui, "games-level-details-more", "Level details", "Shows its map file and preview", None, || {
                fact(ui, "games-level-file", "Map file", "What the game calls it", &level.file);
                if let Some(picture) = picture {
                    let shot = Shot { id: "games-level-picture", tip: Tip::new(&level.title, "Opens it"), note: "", picture: Some(picture), icon: Icon::Level, off: None };
                    if shot.alone(ui, size::LEVEL_DETAILS).clicked {
                        ui.close_current_popup();
                        ask = Some(open());
                    }
                }
            });
        }
        ask
    }
}

fn batchable(row: &Row, level: &Level) -> bool {
    row.by_level() && conversion(level.state).is_some_and(|(_, _, again)| !again)
}

/// Why `level`, which opens, can't be deleted now, if it can't.
pub(super) fn delete_off(app: &App, row: &Row, level: &Level) -> Option<&'static str> {
    let shown = row.store.is_some_and(|g| app.games_level_shown(g, &level.stem));
    app.games_delete_off(row).or(shown.then_some(SHOWN))
}

/// The way to convert `level` of `row` by itself, in words, what it does,
/// and what is asked for; none for one that is not converted, or not alone.
pub(super) fn convert_one(row: &Row, level: &Level) -> Option<(&'static str, &'static str, What)> {
    if !row.by_level() {
        return None;
    }
    let (label, tip, again) = conversion(level.state)?;
    Some((label, tip, What { again, ..What::levels([level.stem.as_str()]) }))
}

fn conversion(state: LevelState) -> Option<(&'static str, &'static str, bool)> {
    Some(match state {
        LevelState::Waits | LevelState::Deleted { held: false } => ("Convert it", "Converts this level, and leaves the rest", false),
        LevelState::Older => ("Update it", "Makes this level again with what this ick has learned", false),
        LevelState::Failed | LevelState::Alone => ("Try again", "Converts this level again, and leaves the rest", false),
        LevelState::Opens => ("Convert it again", "Makes this level again from the start. The one you have opens until then", true),
        LevelState::Now | LevelState::InGame | LevelState::Deleted { held: true } => return None,
    })
}

/// Its key, but for one that opens: that is asked for on purpose.
pub(super) fn convert_key(level: &Level) -> Bound {
    if level.state == LevelState::Opens { Bound::None } else { Bound::Own("U") }
}

/// What leaves a level that failed out of the count, or takes it back in.
pub(super) fn leave(alone: bool) -> (&'static str, &'static str) {
    if alone {
        ("Count it again", "It is red again until it is converted")
    } else {
        ("Leave it out", "It stays in the list, in grey, and the game does not need you for it")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_level_from_an_older_ick_still_says_that_it_opens() {
        assert_eq!(dot(LevelState::Older), (Dot::Care, "Opens"));
        assert_eq!(dot(LevelState::Alone).0, Dot::Off, "one left alone is not red");
    }
}
