//! Games (docs/apps/studio/design/games.md): every disc and folder of maps
//! there is, in one list ([`list`]). The levels of the one that is picked
//! are under it ([`levels`]) with what its conversion said ([`log`]), and at
//! the right are what it is, where it is and what was left out of it
//! ([`details`]).
//!
//! What is listed, and all that is done to it, is `app::games`', which the
//! agent API's `games.*` and `imports.*` read and set too.

mod details;
mod evolved;
mod levels;
mod list;
mod log;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use dear_imgui_rs::{Key as K, StyleVar, Ui};

use super::model::free;
use crate::app::films::size_line;
use crate::app::frame::plural;
use crate::app::games::{Next, Row, Show, State, What};
use crate::app::games_away::Room;
use crate::app::shell::{LinkPage, Page};
use crate::app::{Action, App};
use crate::ui::file_dialog::FileDialog;
use crate::ui::interact;
use crate::ui::kit::{self, button};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size};
use crate::ui::kit::words::paragraph;
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const LEVELS: &str = "levels";
const LOG: &str = "log";
const FILES: &str = "files";
const DETAILS: &str = "details";
const LEFT_OUT: &str = "left-out";
/// The levels shelf in the desktop drawing.
const LEVELS_H: f32 = crate::ui::kit::things::Grid::two_rows();
/// Under this wide the window has no room for a column at the right: what
/// is there stands under the list, beside its levels.
const NARROW: f32 = size::GAMES_COMPACT;
const TAKE_OFF: &str = "Remove from list###games-take-off-ask";
const START: &str = "Start a level###games-start-ask";
const DELETE: &str = "Delete converted levels###games-delete-ask";
const FOUND: &str = "Look in a folder###games-found-ask";

/// The page is in front, so its keys are the keyboard's.
pub(in crate::ui) fn has_keys(app: &App) -> bool {
    app.front_page() == Page::Link(LinkPage::Games)
}

/// Pick another folder for ick to look in first, for one it can't read.
pub(in crate::ui) fn choose_folder(app: &mut App) {
    if let Some(folder) = FileDialog::new().set_title("Choose the folder your discs and maps are in").pick_folder() {
        app.set_content_folder(folder);
    }
}

/// Pick a folder of games, which is looked in from now on, whole.
pub(in crate::ui) fn look_in(app: &mut App) {
    if let Some(folder) = FileDialog::new().set_title("Choose a folder to look for games in").pick_folder() {
        app.games_add(&folder);
    }
}

fn a_game(title: &str) -> Option<PathBuf> {
    FileDialog::new().set_title(title).add_filter("Disc image or map", &["iso", "xiso", "map", "utoc"]).pick_file()
}

/// A key as it goes down, once.
fn pressed(ui: &Ui, key: K) -> bool {
    ui.is_key_pressed_with_repeat(key, false)
}

/// What Try again does to a game: the levels that failed and no others.
/// One that stopped goes on from where it was.
fn again(row: &Row) -> What {
    What::levels(row.failed().map(|l| l.stem.clone()))
}

/// What a part of the page asks the page for. A game is by its row's id.
#[derive(Clone, Debug, PartialEq)]
enum Ask {
    /// Pick a disc or a map file to add.
    Add,
    /// Pick a folder and list what is in it.
    Look,
    /// The same of the folder downloads go in.
    Downloads,
    /// Stop looking in a folder.
    LookStop,
    CancelScan,
    Rescan,
    Pick(String),
    /// Pick a level of the game that is picked, or none.
    Level(Option<String>),
    /// The one thing it needs next.
    Do(String, Next),
    /// A level of it, or the one that was open last.
    Open(String, Option<String>),
    /// Make a level of one's own from this one.
    Start(String, String),
    /// Convert this much of it.
    Convert(String, What),
    CancelConversion(String),
    /// Delete these levels of it, or ask which.
    Delete(String, Vec<String>),
    /// Have back what was deleted of it, or this one level.
    Undelete(String, Option<String>),
    /// Remove the files of what was deleted of it for good.
    Free(String),
    TakeOff(String),
    PutBack,
    Reveal(PathBuf),
    /// Say where it is now.
    Find(String),
    /// Copy in the files its levels lack.
    Copy(String),
    /// The next one that needs somebody.
    NextNeed,
    /// Leave a level that failed alone, or with true count it again.
    Alone(String, bool),
    /// Bring a pane in front.
    Show(&'static str),
    /// Empty the search and show every game.
    Everything,
    /// Put away what was said.
    Heard,
    /// Put away what is offered of a game, until ick is opened again.
    PutOff(String),
    /// Bring the one level of Campaign Evolved in.
    Evolved(evolved::Ask),
    /// What is done with the folder of converted levels.
    Keep(Keep),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Keep {
    /// Pick another folder for them.
    Choose,
    /// Have them in ick's own folder again.
    Home,
    GoOn,
    Stop,
    Leave,
    /// Look whether their folder is there again.
    Look,
    /// Say where their folder is now.
    Find,
}

/// Something that is asked about before it is done.
#[derive(Debug)]
struct Asked {
    id: String,
    name: String,
}

/// A level that is about to be started from another.
#[derive(Debug)]
struct Starting {
    id: String,
    stem: String,
    /// What it is started from.
    from: String,
    /// What it will be called.
    name: String,
    /// Why it did not start.
    why: Option<String>,
}

/// Levels that are about to be deleted.
#[derive(Debug)]
struct Deleting {
    id: String,
    /// Those that are ticked.
    on: BTreeSet<String>,
    /// Why they were not deleted.
    why: Option<String>,
}

#[derive(Default)]
pub(in crate::ui) struct Games {
    /// The games whose offer to convert or update was put away.
    put_off: BTreeSet<String>,
    /// The frame the rest was read in.
    frame: Option<usize>,
    rows: Arc<[Row]>,
    /// Those of them that are listed, by their place in `rows`.
    shown: Vec<usize>,
    /// The one that is picked.
    on: Option<usize>,
    /// The arrows go through its levels, not through the list.
    in_levels: bool,
    /// The measured columns from this frame’s list, shared by drawing and paging.
    columns: crate::ui::kit::things::Columns,
    /// Bring the one picked into the list's sight.
    go: bool,
    levels: levels::Levels,
    log: log::Log,
    /// The bands that are folded, and the reasons that are open.
    shut: BTreeSet<&'static str>,
    reasons: BTreeSet<String>,
    asked: Option<Asked>,
    starting: Option<Starting>,
    deleting: Option<Deleting>,
    /// Half the window's height, while it is [`NARROW`].
    half: Option<f32>,
}

impl Games {
    /// The list as it is now, read once a frame by whichever part draws
    /// first.
    fn ready(&mut self, cx: &mut Cx<'_, '_>) {
        let now = cx.ui.frame_count();
        if self.frame == Some(now) {
            return;
        }
        self.frame = Some(now);
        let [wide, tall] = cx.ui.io().display_size();
        self.half = (wide < NARROW).then(|| (tall * 0.5).floor());
        cx.app.poll_content();
        self.read(cx.app);
        if cx.app.games_adding().is_some() || cx.app.games_looking().is_some() || cx.app.games_copying().is_some() || cx.app.content_scanning() {
            crate::perf::keep_drawing("games");
        }
    }

    fn read(&mut self, app: &mut App) {
        let before = self.picked().map(|r| r.id.clone());
        self.rows = app.games_rows();
        let (show, words) = (app.imports.show, app.imports.query.trim());
        self.shown = (0..self.rows.len()).filter(|n| self.rows[*n].shows(show) && self.rows[*n].fits(words)).collect();
        if self.bare() {
            self.shown.clear();
        }
        let picked = app.games_picked(&self.rows).and_then(|p| self.rows.iter().position(|r| r.id == p.id));
        // With what is picked not in the list, the first that is.
        self.on = picked.filter(|n| self.shown.contains(n)).or(self.shown.first().copied());
        if self.picked().map(|r| &r.id) != before.as_ref() {
            self.go = true;
            self.in_levels = false;
            self.levels.clear();
        }
    }

    fn picked(&self) -> Option<&Row> {
        self.rows.get(self.on?)
    }

    fn row(&self, id: &str) -> Option<&Row> {
        self.rows.iter().find(|r| r.id == id)
    }

    /// The next after the one picked that needs somebody, round the end.
    fn next_need(&self) -> Option<&Row> {
        let from = self.on.map_or(0, |n| n + 1);
        self.rows[from.min(self.rows.len())..].iter().chain(self.rows.iter()).find(|r| r.needs())
    }

    /// The keys of the page, in the part of it that has the keyboard.
    fn keys(&mut self, cx: &mut Cx<'_, '_>, part: &str) {
        let ui = cx.ui;
        if !cx.focused || !free(ui) || ui.is_any_item_active() || ui.io().key_alt() {
            return;
        }
        if let Some(ask) = self.press(cx, part) {
            self.answer(cx, ask);
        }
    }

    fn press(&mut self, cx: &mut Cx<'_, '_>, part: &str) -> Option<Ask> {
        let ui = cx.ui;
        if ui.io().key_super() || ui.io().key_ctrl() {
            return pressed(ui, K::O).then_some(Ask::Add);
        }
        if part == LOG && pressed(ui, K::E) {
            self.log.only = !self.log.only;
            return None;
        }
        if pressed(ui, K::N) {
            return Some(Ask::NextNeed);
        }
        if pressed(ui, K::L) {
            return Some(Ask::Show(LOG));
        }
        if part.is_empty() && pressed(ui, K::Escape) && !cx.app.imports.query.is_empty() && !self.in_levels {
            return Some(Ask::Everything);
        }
        let row = self.picked()?.clone();
        let id = || row.id.clone();
        if part == LEVELS || (self.in_levels && part.is_empty()) {
            let hit = self.levels.press(cx, &row);
            if hit.is_some() {
                return hit;
            }
            if interact::edit_escape(ui) || pressed(ui, K::LeftArrow) {
                self.in_levels = false;
                self.levels.clear();
                return Some(Ask::Level(None));
            }
        } else if part == DETAILS {
            if interact::edit_escape(ui) && self.levels.has_conversion_picks() {
                self.levels.clear();
                return Some(Ask::Level(None));
            }
            if pressed(ui, K::U) && self.levels.has_conversion_picks() {
                return self.levels.picked_conversion(&row, &cx.app.imports.query);
            }
            let level = cx.app.imports.picked.as_deref().and_then(|p| row.level(p));
            if let Some(hit) = level.and_then(|level| levels::act(cx, &row, level)) {
                return Some(hit);
            }
        } else if part.is_empty() {
            let at = self.shown.iter().position(|n| Some(*n) == self.on);
            let page = (cx.room[1] / self.columns.row_height()) as usize;
            if let Some(to) = interact::list_step(ui, at, self.shown.len(), page) {
                self.go = true;
                return Some(Ask::Pick(self.rows[self.shown[to]].id.clone()));
            }
            if ui.is_key_pressed(K::RightArrow) {
                let first = self.levels.shown(&row, &cx.app.imports.query).next()?.stem.clone();
                crate::ui::kit::focus::stay(ui);
                (self.in_levels, self.levels.go) = (true, true);
                return Some(Ask::Level(Some(first)));
            }
            if pressed(ui, K::Enter) {
                return row.next().map(|next| Ask::Do(id(), next));
            }
        }
        if pressed(ui, K::U) && matches!(row.next(), Some(Next::Convert | Next::Update)) {
            return Some(Ask::Convert(id(), What::rest()));
        }
        if pressed(ui, K::R) && matches!(row.state, State::Failed | State::Stopped(_)) {
            return Some(Ask::Convert(id(), again(&row)));
        }
        if pressed(ui, K::D) && row.deletes() {
            return Some(Ask::Delete(id(), Vec::new()));
        }
        if pressed(ui, K::Z) && row.held().next().is_some() {
            return Some(Ask::Undelete(id(), None));
        }
        (pressed(ui, K::Delete) || pressed(ui, K::Backspace)).then(|| Ask::TakeOff(id()))
    }

    fn answer(&mut self, cx: &mut Cx<'_, '_>, ask: Ask) {
        let picker = cx.studio.dialogs;
        match ask {
            Ask::Add => {
                if let Some(path) = picker.then(|| a_game("Choose a disc image, or one of the .map files of a folder")).flatten() {
                    cx.app.games_take(&path);
                }
            }
            Ask::Look => {
                let folder = picker.then(|| FileDialog::new().set_title("Choose a folder to look for games in").pick_folder()).flatten();
                if let Some(folder) = folder {
                    cx.app.games_look_in(&folder);
                }
            }
            Ask::Downloads => {
                if let Some(folder) = crate::app::games::downloads() {
                    cx.app.games_look_in(&folder);
                }
            }
            Ask::LookStop => cx.app.games_look_stop(),
            Ask::CancelScan => cx.app.cancel_content_scan(),
            Ask::Rescan => cx.app.content_rescan(),
            Ask::Pick(id) => {
                cx.app.games_pick(&id);
                self.go = true;
            }
            Ask::Level(stem) => {
                if let Some(id) = self.picked().map(|r| r.id.clone()) {
                    cx.app.games_pick(&id);
                }
                cx.app.imports.picked = stem;
            }
            Ask::Do(id, next) => self.do_next(cx, id, next),
            Ask::Open(id, stem) => self.open(cx, &id, stem),
            Ask::Start(id, stem) => {
                let Some(from) = self.row(&id).and_then(|r| r.level(&stem)).map(|l| l.title.clone()) else { return };
                let name = cx.app.games_start_title(&from);
                self.starting = Some(Starting { id, stem, from, name, why: None });
            }
            Ask::Convert(id, what) => {
                // The one looked at stays in front if another fails meanwhile.
                if self.picked().is_some_and(|r| r.id == id) {
                    cx.app.games_pick(&id);
                }
                if let Err(why) = cx.app.games_convert(&id, what) {
                    cx.app.games.said = Some(crate::app::games::Said::Refused(why));
                }
            }
            Ask::CancelConversion(id) => {
                if let Err(why) = cx.app.games_cancel_conversion(&id) {
                    cx.app.error(why);
                }
            }
            Ask::Delete(id, stems) => self.delete(cx, id, stems),
            Ask::Undelete(id, stem) => {
                let game = self.row(&id).and_then(|r| r.store);
                let done = match (stem, game) {
                    (Some(stem), Some(game)) => cx.app.games_undelete(game, &[stem]),
                    _ => cx.app.games_undo_delete(&id),
                };
                if let Err(why) = done {
                    cx.app.games.said = Some(crate::app::games::Said::Refused(why));
                }
            }
            Ask::Free(id) => {
                if let Err(why) = cx.app.games_free_room(&id) {
                    cx.app.games.said = Some(crate::app::games::Said::Refused(why));
                }
            }
            Ask::TakeOff(id) => {
                let Some(row) = self.row(&id) else { return };
                match cx.app.games_stays(row) {
                    Some(why) => cx.app.info(why.to_owned()),
                    None => self.asked = Some(Asked { id, name: row.name.clone() }),
                }
            }
            Ask::PutBack => cx.app.games_put_back(),
            Ask::Reveal(path) => cx.actions.push(Action::RevealPath(path.display().to_string())),
            Ask::Find(id) => self.find(cx, &id),
            Ask::Copy(id) => {
                let folder = picker.then(|| FileDialog::new().set_title("Choose the folder or the disc of Halo for Windows").pick_folder()).flatten();
                if let Some(folder) = folder
                    && let Err(why) = cx.app.games_copy_in(&id, &folder)
                {
                    cx.app.games.said = Some(crate::app::games::Said::NotCopied(why));
                }
            }
            Ask::NextNeed => match self.next_need().map(|r| r.id.clone()) {
                Some(id) => {
                    (cx.app.imports.show, cx.app.imports.query) = (Show::All, String::new());
                    self.answer(cx, Ask::Do(id, Next::Fix));
                }
                None => cx.app.info("Nothing here needs you"),
            },
            Ask::Alone(stem, back) => {
                if let Some(game) = self.picked().and_then(|r| r.store) {
                    cx.app.games_leave_alone(game, &stem, back);
                }
            }
            Ask::Show(pane) => cx.show_pane(pane),
            Ask::Everything => (cx.app.imports.show, cx.app.imports.query) = (Show::All, String::new()),
            Ask::Heard => cx.app.games.said = None,
            Ask::PutOff(id) => {
                self.put_off.insert(id);
            }
            Ask::Evolved(ask) => evolved::answer(cx, ask),
            Ask::Keep(ask) => {
                let folder = |title: &str| picker.then(|| FileDialog::new().set_title(title).pick_folder()).flatten();
                let done = match ask {
                    Keep::Choose => folder("Choose the folder to keep converted levels in").map_or(Ok(()), |f| cx.app.games_keep_in(Some(&f))),
                    Keep::Home => cx.app.games_keep_in(None),
                    Keep::GoOn => cx.app.games_keep_on(),
                    Keep::Leave => cx.app.games_keep_leave(),
                    Keep::Find => folder("Where are the converted levels now?").map_or(Ok(()), |f| cx.app.games_keep_found(&f)),
                    Keep::Stop => {
                        cx.app.games_keep_stop();
                        Ok(())
                    }
                    Keep::Look => {
                        cx.app.games_keep_look();
                        Ok(())
                    }
                };
                if let Err(why) = done {
                    cx.app.games.said = Some(crate::app::games::Said::Refused(why));
                }
            }
        }
    }

    fn do_next(&mut self, cx: &mut Cx<'_, '_>, id: String, next: Next) {
        let picker = cx.studio.dialogs;
        cx.app.games_pick(&id);
        self.go = true;
        match next {
            Next::Open => self.open(cx, &id, None),
            Next::Convert | Next::Update => self.answer(cx, Ask::Convert(id, What::rest())),
            Next::Fix => {
                let failed = self.row(&id).and_then(|r| r.failed().next()).map(|l| l.stem.clone());
                if failed.is_some() {
                    (cx.app.imports.picked, self.levels.go) = (failed, true);
                }
                cx.show_pane(DETAILS);
            }
            Next::Retry => cx.app.content_rescan(),
            Next::Find => self.find(cx, &id),
            Next::Add => {
                let folder = picker.then(|| FileDialog::new().set_title("Choose the Paks folder of Campaign Evolved").pick_folder()).flatten();
                if let Some(folder) = folder {
                    cx.app.games_add(&folder);
                }
            }
        }
    }

    fn open(&mut self, cx: &mut Cx<'_, '_>, id: &str, stem: Option<String>) {
        let Some(row) = self.row(id).cloned() else { return };
        let Some(stem) = stem.or_else(|| cx.app.games_first(&row)) else { return };
        match cx.app.games_open(&row, &stem) {
            Some(action) => cx.actions.push(action),
            None => cx.app.info(levels::SHUT),
        }
    }

    fn find(&mut self, cx: &mut Cx<'_, '_>, id: &str) {
        let Some(row) = self.row(id).cloned().filter(|_| cx.studio.dialogs) else { return };
        let title = format!("Where is {} now?", row.name);
        let path = if row.disc { a_game(&title) } else { FileDialog::new().set_title(&title).pick_folder() };
        if let Some(path) = path {
            cx.app.games_moved(&row.path, &path);
        }
    }

    /// Delete the levels `stems` of the row `id`. It is asked about first
    /// when none is named, and when they could not come back.
    fn delete(&mut self, cx: &mut Cx<'_, '_>, id: String, stems: Vec<String>) {
        let Some(row) = self.row(&id) else { return };
        if let Some(why) = cx.app.games_delete_off(row) {
            return cx.app.info(why);
        }
        let last = matches!(row.state, State::Kept | State::Gone) || cx.app.games_low_room().is_some();
        if stems.is_empty() || last {
            self.deleting = Some(Deleting { id, on: stems.into_iter().collect(), why: None });
        } else if let Err(why) = cx.app.games_delete(&id, &stems, false) {
            cx.app.games.said = Some(crate::app::games::Said::Refused(why));
        }
    }

    /// Asks which levels go, says how much room that gives back, and says so
    /// when they can't come back.
    fn which(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let row = self.deleting.as_ref().and_then(|d| self.row(&d.id)).cloned();
        let Some((row, game)) = row.and_then(|r| r.store.map(|g| (r, g))) else {
            self.deleting = None;
            return;
        };
        let Some(deleting) = &mut self.deleting else { return };
        let mut want = true;
        let lead = format!("Remove converted levels of *{}*. Your game, levels and packages stay.", row.name);
        crate::ui::kit::dialog::Dialog::new(DELETE).lead(&lead).show(ui, &mut want, |d| {
            let (picked, count, low) = d.body(|| {
                let w = d.width();
                let there: Vec<_> = row.levels.iter().filter(|l| l.state.opens()).collect();
                let free: BTreeSet<String> = there.iter().filter(|l| !cx.app.games_level_shown(game, &l.stem)).map(|l| l.stem.clone()).collect();
                deleting.on.retain(|l| free.contains(l));
                let mut every = !free.is_empty() && deleting.on == free;
                if button::check(ui, "games-delete-all", &Tip::new("All of them", "Ticks every level, or none"), &mut every, false, None) {
                    deleting.on = if every { free.clone() } else { BTreeSet::new() };
                }
                d.well("##games-delete-levels", there.len() as f32 * size::button(), || {
                    let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
                    for level in &there {
                        let words = match cx.app.games_room(game, std::slice::from_ref(&level.stem)) {
                            Room::Takes(bytes) => format!("{}, {}", level.title, size_line(bytes)),
                            _ => level.title.clone(),
                        };
                        let mut on = deleting.on.contains(&level.stem);
                        let shown = (!free.contains(&level.stem)).then_some(levels::SHOWN);
                        let tip = Tip::new(&words, "The room is what no level that stays, and nothing of yours, needs");
                        if button::check(ui, &format!("games-delete-{}", level.stem), &tip, &mut on, false, shown) {
                            if on {
                                deleting.on.insert(level.stem.clone())
                            } else {
                                deleting.on.remove(&level.stem)
                            };
                        }
                    }
                });

                let picked: Vec<String> = deleting.on.iter().cloned().collect();
                let count = plural(picked.len(), "level", "levels");
                let room = match cx.app.games_room(game, &picked) {
                    _ if picked.is_empty() => "No level is ticked.".to_owned(),
                    Room::Takes(bytes) => format!("{count}, {} in all.", size_line(bytes)),
                    Room::Working => format!("{count}. Working out the room that gives back."),
                    Room::Unknown => format!("{count}."),
                };
                // A line of its own, so that nothing moves as the room is known.
                d.note(room);

                let low = cx.app.games_low_room();
                let gone = if matches!(row.state, State::Kept | State::Gone) { " Its disc is not here, and without it they can't be converted again." } else { "" };
                match low {
                    Some(free) => {
                        let words = format!("There is only {} free on the disk, so the files go at once and this can't be undone.{gone}", size_line(free));
                        feedback::explain(ui, feedback::Level::Warning, &words, w);
                    }
                    None => {
                        let gone = gone.replace("without it", "once the files are gone");
                        paragraph(ui, &format!("Undo has them back until ick needs the room.{gone}"), t::TEXT, w);
                    }
                }
                if let Some(why) = &deleting.why {

                    feedback::explain(ui, feedback::Level::Error, why, w);
                }

                (picked, count, low)
            });
            let off = picked.is_empty().then_some("Tick a level first");
            match d.action("games-delete", &format!("Delete {count}"), low.is_some(), off) {
                Some(true) => {
                    deleting.why = cx.app.games_delete(&deleting.id, &picked, low.is_some()).err();
                    deleting.why.is_none()
                }
                picked => picked.is_some(),
            }
        });
        if !want {
            self.deleting = None;
        }
    }

    /// Asks what a level started from another is called.
    fn start(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(starting) = &mut self.starting else { return };
        let mut want = true;
        let lead = format!("Start a new level from *{}* with its lighting. The original stays as it is.", starting.from);
        crate::ui::kit::dialog::Dialog::new(START).lead(&lead).show(ui, &mut want, |d| {
            d.body(|| {
                let tip = Tip::new("Name", "What the new level is called here and in the game");
                if d.input("Name", "games-start-name", tip, "The new level's name", &mut starting.name, starting.why.as_deref()) {
                    starting.why = None;
                }
            });
            let off = starting.name.trim().is_empty().then_some("Give it a name first");
            match d.action("games-start", "Start it", false, off) {
                Some(true) => {
                    starting.why = cx.app.games_start(&starting.id, &starting.stem, &starting.name).err();
                    starting.why.is_none()
                }
                hit => hit.is_some(),
            }
        });
        if !want {
            self.starting = None;
        }
    }

    /// Asks before a game goes off the list.
    fn question(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(asked) = &mut self.asked else { return };
        let mut answer = None;
        crate::ui::kit::dialog::Dialog::new(TAKE_OFF).show(ui, &mut true, |d| {
            d.body(|| d.ask(&format!("Remove {} from the list?", asked.name), "Its disc, converted levels and your packages stay. Add it again to have it back."));
            answer = d.action("games-take-off", "Remove", false, None);
            answer.is_some()
        });
        let Some(yes) = answer else { return };
        if let Some(asked) = self.asked.take()
            && yes
            && let Err(why) = cx.app.games_take_off(&asked.id)
        {
            cx.app.error(why);
        }
    }
}

/// What the folder that was looked in holds, to tick what is wanted of it.
fn found(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let Some(found) = cx.app.games_found() else { return };
    let title = format!("Found in {}", details::leaf(&found.folder));
    let (mut want, mut add) = (true, false);
    crate::ui::kit::dialog::Dialog::new(FOUND).title(&title).show(ui, &mut want, |d| {
        d.body(|| {
            let mut flip = None;
            d.list("##games-found-list", found.held.len(), false, || {
                for (n, held) in found.held.iter().enumerate() {
                    let (id, place) = (format!("games-found-{n}"), held.path.display().to_string());
                    let row = kit::row::Row::new(&id, &held.name).list().tick(held.on).note(held.says()).does(&place).off(held.off());
                    if row.show(ui).clicked {
                        flip = Some(n);
                    }
                }
            });
            if let Some(n) = flip {
                found.flip(n);
            }
        });
        let words = match found.count() {
            0 => "Add".to_owned(),
            n => format!("Add {n}"),
        };
        match d.action("games-found", &words, false, found.add_off()) {
            Some(true) => {
                add = true;
                true
            }
            hit => hit.is_some(),
        }
    });
    if add {
        if let Err(why) = cx.app.games_add_found() {
            cx.app.games.said = Some(crate::app::games::Said::Refused(why));
        }
    } else if !want {
        cx.app.games_look_stop();
    }
}

impl Screen for Games {
    fn id(&self) -> &'static str {
        "games"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Link(LinkPage::Games)
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        interact::panel(cx.ui, interact::Panel::Page);
        self.ready(cx);
        // The API's `imports.view` asks for the log by reading it.
        let log = cx.app.imports.log.is_some();
        if log && !self.log.asked {
            cx.show_pane(LOG);
        }
        self.log.asked = log;
        if let Some(ask) = self.list(cx) {
            self.answer(cx, ask);
        } else {
            self.keys(cx, "");
        }
        self.question(cx);
        self.start(cx);
        self.which(cx);
        found(cx);
    }

    /// A narrow window's panes are kept apart, so that moving one there
    /// leaves the wide window's where they were.
    fn kept_as(&self, _app: &App) -> &'static str {
        if self.half.is_some() { "games-narrow" } else { self.id() }
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        // Without any games there is one invitation to add a disc. The
        // Levels and Details panes would each ask for a game that isn't there.
        if self.frame.is_some() && self.bare() {
            return Vec::new();
        }
        let foot = |id, words, icon| Pane::new(id, words, icon, Place::Foot).size(self.half.unwrap_or(LEVELS_H));
        let side = |id, words, icon| match self.half {
            Some(_) => foot(id, words, icon),
            None => Pane::new(id, words, icon, Place::Right).size(size::RIGHT.0),
        };
        let mut panes = vec![foot(LEVELS, "Levels", Icon::Level)];
        if app.campaign_evolved_scan().is_some() {
            panes.push(foot(FILES, "Files", Icon::Bytes));
        }
        panes.extend([side(DETAILS, "Details", Icon::Info), side(LEFT_OUT, "Left out", Icon::Remove), foot(LOG, "Log", Icon::Console)]);
        panes
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Foot => Some(LEVELS),
            Place::Right => Some(DETAILS),
            _ => None,
        }
    }

    fn note(&self, _app: &App, id: &str) -> Option<String> {
        let row = self.picked()?;
        (id == LEVELS && !row.levels.is_empty()).then(|| format!("in {}", row.name))
    }

    fn pane_title(&self, _app: &App, id: &str) -> Option<String> {
        let row = self.picked()?;
        match id {
            DETAILS => Some(row.name.clone()),
            LEVELS if !row.levels.is_empty() => Some(format!("Levels in {}", row.name)),
            _ => None,
        }
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        self.ready(cx);
        self.keys(cx, id);
        let ask = match id {
            LEVELS => self.levels_pane(cx),
            LOG => self.log_pane(cx),
            FILES => {
                let words = cx.app.imports.query.clone();
                crate::ui::campaign_evolved_scan::draw(cx.ui, cx.app, &words, false);
                None
            }
            DETAILS => self.details(cx),
            LEFT_OUT => self.left_out(cx),
            _ => None,
        };
        if let Some(ask) = ask {
            self.answer(cx, ask);
        }
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        self.ready(cx);
        if let Some(ask) = self.list_tools(cx) {
            self.answer(cx, ask);
        }
    }

    fn status(&self, _app: &App) -> Status {
        let there = |r: &&Row| !matches!(r.state, State::Missing | State::Unread(_));
        let games = self.rows.iter().filter(there).count();
        let levels: usize = self.rows.iter().filter(there).map(|r| r.levels.len()).sum();
        let needs = self.rows.iter().filter(|r| r.needs()).count();
        let mut cells = Vec::new();
        if let Some((name, share)) = self.rows.iter().find_map(|r| match r.state {
            State::Converting(share) => Some((&r.name, share)),
            _ => None,
        }) {
            let words = share.map_or_else(|| format!("Converting {name}"), |n| format!("Converting {name}, {n}%"));
            cells.push(Cell { id: "converting", words, does: "The game being converted", acts: false });
        }
        if needs > 0 {
            let words = if needs == 1 { "1 needs you".to_owned() } else { format!("{needs} need you") };
            cells.push(Cell { id: "needs", words, does: "Goes to the next game that needs attention", acts: true });
        }
        if games > 0 {
            let words = format!("{}, {}", plural(games, "game", "games"), plural(levels, "level", "levels"));
            cells.push(Cell { id: "games", words, does: "Every game in the list, and the levels in them", acts: false });
        }
        let hint = if self.picked().is_some_and(|row| row.state == State::Failed) {
            "Try again does only what failed."
        } else {
            "Drop a disc, a folder or a .map anywhere here to add it."
        };
        Status { hint: hint.to_owned(), cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == "needs" {
            self.answer(cx, Ask::NextNeed);
        }
    }
}

#[cfg(test)]
mod tests;
