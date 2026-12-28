//! The list of games, under the tools that add one and narrow it.

use dear_imgui_rs::{Key as K, MouseButton, Ui};

use super::{Ask, Games, Keep, again, details::failed_level};
use crate::app::App;
use crate::app::films::size_line;
use crate::app::games::{Next, Row, Said, Show, State, What};
use crate::app::games_keep::Keeping;
use crate::app::imports::stamp;
use crate::ui::file_dialog::NO_WINDOW;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level as Meant};
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Column, Pad, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Rows;
use crate::ui::kit::tabs;
use crate::ui::kit::things::{self, Banner, Columns, Dot, Thing};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::Touch;
use crate::ui::shell::Cx;
use cmd_import::Game;

const FIND: &str = "Search games and levels";
const ADD: (&str, &str) = ("Add a game\u{2026}", "Picks a disc image, or one of the .map files of a folder. Dropping it on the window does the same");
const LOOK: (&str, &str) = ("Look in a folder\u{2026}", "Picks a folder and lists the discs and maps in it. Only those you tick are added");
pub(super) use host_shell::words::show_in_manager;

/// The name of a group of rows, and what is true of all of them.
fn group(game: Option<Game>) -> (&'static str, &'static str) {
    const ONCE: &str = "Converted once, then opens like the rest";
    match game {
        Some(Game::Halo2) => ("Halo 2", "Opens as it is, straight from the disc"),
        Some(Game::Halo1) => ("Halo", ONCE),
        Some(Game::Halo3) => ("Halo 3", ONCE),
        Some(Game::CampaignEvolved) => ("Halo: Campaign Evolved", "Browse files or import one level"),
        None => ("Not games", "ick could not read these"),
    }
}

/// How a row stands, by its dot.
pub(super) fn dot(state: &State) -> Dot {
    match state {
        State::Ready | State::InGame | State::Kept => Dot::Good,
        State::Converting(_) => Dot::Busy,
        State::New | State::Next(_) | State::Missing => Dot::Waits,
        State::Part | State::Older | State::Gone | State::Unchecked => Dot::Care,
        State::Failed | State::Stopped(_) => Dot::Bad,
        State::Unread(_) => Dot::Off,
    }
}

impl Games {
    pub(super) fn list_tools(&mut self, cx: &mut Cx<'_, '_>) -> Option<Ask> {
        let ui = cx.ui;
        let off = (!cx.studio.dialogs).then_some(NO_WINDOW);
        let needs = self.rows.iter().filter(|r| r.needs()).count();
        let mut ask = None;
        let find_width = (cx.room[0] * 0.42).clamp(size::FORM_VALUE_MIN, size::GAMES_SEARCH);
        bar::tools(ui, "games-more", cx.room[0], find_width, |end, _| match end {
            bar::End::Left => {
                let compact = self.half.is_some();
                let add = Button::new("games-add", if compact { "Add…" } else { ADD.0 }, ADD.1).tone(Tone::Primary).key(Bound::Own("Cmd+O")).off(off);
                if bar::centred(ui, size::BUTTON, || add.show(ui)) {
                    ask = Some(Ask::Add);
                }
                if !compact {
                    bar::next(ui);
                    if bar::centred(ui, size::BUTTON, || Button::new("games-look", LOOK.0, LOOK.1).off(off).show(ui)) {
                        ask = Some(Ask::Look);
                    }
                }
                if cx.app.content_scan_paused() {
                    bar::next(ui);
                    if bar::centred(ui, size::BUTTON, || Button::new("games-read-again", "Look again", "Lists the games in the folders already chosen").show(ui)) {
                        ask = Some(Ask::Rescan);
                    }
                }
                bar::gap(ui);
                let need = if needs > 0 { format!("Need you {needs}") } else { "Need you".to_owned() };
                let words = [("All", "Every game"), (need.as_str(), "Games that need attention"), ("Ready", "Those with levels that open")];
                let show = &mut cx.app.imports.show;
                let on = Show::ALL.iter().position(|s| s == show).unwrap_or(0);
                if let Some(n) = tabs::switch(ui, "games-show", &words, on) {
                    *show = Show::ALL[n];
                }
                if compact {
                    bar::gap(ui);
                    if bar::centred(ui, size::BUTTON, || Button::new("games-look", LOOK.0, LOOK.1).off(off).show(ui)) {
                        ask = Some(Ask::Look);
                    }
                }
            }
            bar::End::Right => bar::centred(ui, size::SEARCH, || {
                crate::ui::interact::find_here(ui, crate::ui::interact::Panel::Page);
                search(ui, "games-find", Tip::new(FIND, "By a game, a level or the folder it is in"), FIND, &mut cx.app.imports.query, find_width);
            }),
        });
        ask
    }

    pub(super) fn list(&mut self, cx: &mut Cx<'_, '_>) -> Option<Ask> {
        let ui = cx.ui;
        let room = cx.room;
        let mut ask = None;
        Area::here(ui, room).scroll(ui, "##games-list", |column| {
            let kept = column.put(|width| kept(cx, width));
            ask = column.put(|width| said(cx, width)).or(kept);
            if self.shown.is_empty() || self.bare() {
                ask = column.put(|wide| self.nothing(cx, [wide, room[1]])).or(ask.take());
            } else {
                ask = self.rows(cx, column).or(ask.take());
            }
        });
        ask
    }

    fn rows(&mut self, cx: &mut Cx<'_, '_>, column: &mut Column<'_>) -> Option<Ask> {
        let ui = cx.ui;
        let rows = self.rows.clone();
        let shown: Vec<&Row> = self.shown.iter().map(|n| &rows[*n]).collect();
        let sizes: Vec<String> = shown.iter().map(|r| if r.bytes > 0 { size_line(r.bytes) } else { String::new() }).collect();
        let words: Vec<(String, String, String)> = shown.iter().map(|r| (format!("games-row-{}", r.id), r.holds(), r.says())).collect();
        let when: Vec<String> = shown.iter().map(|r| converted_when(cx.app, r)).collect();
        let no_window = (!cx.studio.dialogs).then_some(NO_WINDOW);
        let things: Vec<Thing<'_>> = shown
            .iter()
            .zip(&words)
            .zip(&sizes)
            .zip(&when)
            .map(|(((row, (id, has, state)), size), when)| Thing {
                id,
                icon: if row.disc { Icon::Disc } else { Icon::Folder },
                tip: Tip::new(&row.name, "Shows its levels. Double-click opens the one you had open last").note(when),
                place: &row.place,
                has,
                dot: dot(&row.state),
                state,
                size,
                act: row.next().map(Next::words),
                off: no_window.filter(|_| matches!(row.next(), Some(Next::Add | Next::Find))),
            })
            .collect();
        let wide = column.width();
        let columns = Columns::of(ui, &things, wide);
        self.columns = columns;
        if self.half.is_none() && columns.shows_levels() {
            column.put(|wide| things::heads(ui, &columns, wide));
        }
        let mut ask = None;
        let focused = cx.focused && !self.in_levels;
        column.put(|wide| Rows::default().within(ui, || {
            let mut last = None;
            for (row, thing) in shown.iter().zip(&things) {
                if self.half.is_none() && last != Some(row.game) {
                    let (name, note) = group(row.game);
                    things::group(ui, name, note, wide);
                    last = Some(row.game);
                }
                let on = self.picked().is_some_and(|p| p.id == row.id);
                let hit = thing.show(ui, &columns, wide, on, focused);
                if on && std::mem::take(&mut self.go) {
                    in_sight(ui, &hit.on);
                }
                if hit.on.clicked || (hit.on.asks_menu(ui) && !on) {
                    self.in_levels = false;
                    ask = Some(Ask::Pick(row.id.clone()));
                }
                let twice = hit.on.hovered && ui.is_mouse_double_clicked(MouseButton::Left) && row.open() > 0;
                if twice {
                    ask = Some(Ask::Open(row.id.clone(), None));
                }
                if let Some(next) = row.next().filter(|_| hit.act || hit.on.key(ui, K::Enter)) {
                    ask = Some(Ask::Do(row.id.clone(), next));
                }
                if let Some(_menu) = menu::context(ui, thing.id, &hit.on) {
                    ask = self.row_menu(cx, row).or(ask.take());
                }
            }
            if let Some(back) = put_back(cx, wide) {
                ask = Some(back);
            }
        }));
        ask
    }

    /// What can be done to a row, on its right-click menu.
    fn row_menu(&self, cx: &mut Cx<'_, '_>, row: &Row) -> Option<Ask> {
        let ui = cx.ui;
        let id = || row.id.clone();
        let mut ask = None;
        if let Some(next) = row.next() {
            let (words, does) = next.words();
            let key = match next {
                Next::Convert | Next::Update => Bound::Own("U"),
                _ => Bound::Own("Return"),
            };
            if MenuRow::new("games-next", words).does(does).icon(icon(next)).key(key).show(ui) {
                ask = Some(Ask::Do(id(), next));
            }
        }
        if row.open() > 0 && row.next() != Some(Next::Open) {
            let (words, does) = Next::Open.words();
            if MenuRow::new("games-open", words).does(does).icon(Icon::Level).show(ui) {
                ask = Some(Ask::Open(id(), None));
            }
        }
        if matches!(row.state, State::Converting(_)) {
            let stopping = cx.app.content_progress().is_some_and(|p| p.source == row.id && p.cancelled);
            if MenuRow::from_label("Cancel###games-convert-cancel")
                .does(crate::app::activity::CANCEL_CONVERT)
                .off(stopping.then_some("The conversion is stopping"))
                .show(ui)
            {
                ask = Some(Ask::CancelConversion(id()));
            }
        }
        if row.converts() && MenuRow::new("games-again", "Convert it again").icon(Icon::Repeat).does(AGAIN).off(converting(&row.state)).show(ui) {
            ask = Some(Ask::Convert(id(), What::all()));
        }
        if row.deletes() && MenuRow::new("games-delete-some", DELETE.0).icon(Icon::Remove).does(DELETE.1).key(Bound::Own("D")).off(cx.app.games_delete_off(row)).show(ui)
        {
            ask = Some(Ask::Delete(id(), Vec::new()));
        }
        let picked = cx.app.imports.picked.as_deref().filter(|_| self.picked().is_some_and(|p| p.id == row.id));
        let missing_files = row.state == State::Failed && failed_level(row, picked).is_some_and(|level| !level.lacks.is_empty());
        if missing_files && MenuRow::from_label("Try again###games-retry")
            .icon(Icon::Repeat)
            .does("Converts only the levels that failed")
            .key(Bound::Own("R"))
            .show(ui)
        {
            ask = Some(Ask::Convert(id(), again(row)));
        }
        let log = if missing_files {
            MenuRow::from_label("Show the log###games-show-log")
        } else {
            MenuRow::new("games-log", "Its log")
        };
        if row.store.is_some() && log.icon(Icon::Console).does("What the last conversion said").key(Bound::Own("L")).show(ui) {
            ask = Some(Ask::Show(super::LOG));
        }
        let nowhere = (row.path.as_os_str().is_empty() || row.state == State::Gone).then_some("It is not there");
        if MenuRow::new("games-reveal", show_in_manager()).icon(Icon::FolderOpen).does("Shows it outside ick").off(nowhere).show(ui) {
            ask = Some(Ask::Reveal(row.path.clone()));
        }
        ask = Self::converted_menu(cx, row).or(ask);
        if row.deletes() {
            ask = Self::kept_menu(cx).or(ask);
        }
        menu::rule(ui);
        let stays = cx.app.games_stays(row);
        if MenuRow::new("games-off", "Remove from list\u{2026}").icon(Icon::Remove).does(OFF).key(Bound::Own("Backspace")).off(stays).show(ui) {
            ask = Some(Ask::TakeOff(id()));
        }
        ask
    }

    /// There is no game at all: what is listed is only what could be added.
    pub(super) fn bare(&self) -> bool {
        self.rows.iter().all(|r| r.state == State::Missing)
    }

    fn nothing(&self, cx: &mut Cx<'_, '_>, room: [f32; 2]) -> Option<Ask> {
        let ui = cx.ui;
        if !self.bare() {
            let act = Some(("Show everything", "Empties the search and shows every game"));
            let needs = cx.app.imports.show == Show::Needs && cx.app.imports.query.is_empty();
            let (words, hint) = if needs {
                ("No games need you", "Every game is ready or can wait")
            } else {
                ("No matching games", "Try a game, level or folder name")
            };
            return feedback::empty(ui, "games-everything", Icon::Search, words, hint, act, room).then_some(Ask::Everything);
        }
        if cx.app.content_scanning() {
            let act = Some(("Cancel", crate::app::activity::CANCEL_LIST));
            return feedback::empty(ui, "games-looking", Icon::Disc, "Looking for your games", "The folder ick was given, and every place you added", act, room)
                .then_some(Ask::CancelScan);
        }
        let hint = "Drop it on this page, or choose it: a disc image, a folder, or loose .map files. It is read where it is and never copied or changed.";
        let downloads = crate::app::games::downloads().is_none().then_some("There is no Downloads folder in your home folder");
        let acts = [
            Button::new("games-first", "Choose\u{2026}", ADD.1).tone(Tone::Primary).off((!cx.studio.dialogs).then_some(NO_WINDOW)),
            Button::new("games-downloads", "Look in Downloads", "Lists the discs and maps in your Downloads folder. Only those you tick are added").off(downloads),
        ];
        Some(match feedback::empty_choices(ui, Icon::Disc, "Add your Halo 2 disc", hint, &acts, room)? {
            0 => Ask::Add,
            _ => Ask::Downloads,
        })
    }
}

pub(super) const AGAIN: &str = "Makes every level of it again from the start. Your own levels stay as they are";
pub(super) const DELETE: (&str, &str) =
    ("Delete levels\u{2026}", "Picks converted levels to delete, and says how much room that gives back. The game itself, your own levels and your packages stay");
pub(super) const OFF: &str = "Keeps the disc, converted levels and your packages";

pub(super) fn converting(state: &State) -> Option<&'static str> {
    matches!(state, State::Converting(_) | State::Next(_)).then_some("It is being converted, or is about to be")
}

fn icon(next: Next) -> Icon {
    match next {
        Next::Open => Icon::Level,
        Next::Convert => Icon::Download,
        Next::Update | Next::Retry => Icon::Refresh,
        Next::Fix => Icon::Warning,
        Next::Find => Icon::Search,
        Next::Add => Icon::Add,
    }
}

/// When something of `row`'s game was converted last, and by which
/// converter; nothing for one that is not converted.
fn converted_when(app: &App, row: &Row) -> String {
    let Some(game) = row.store.filter(|_| row.open() > 0) else { return String::new() };
    match app.imports_header(game) {
        (Some(by), Some(ms)) => format!("Converted {}, by converter {by}", stamp(ms)),
        (None, Some(ms)) => format!("Converted {}", stamp(ms)),
        _ => String::new(),
    }
}

/// Bring the row at the cursor into the list's sight.
fn in_sight(ui: &Ui, row: &Touch) {
    let at = row.min[1] - ui.window_pos()[1];
    let tall = ui.window_size()[1];
    if at < size::BAND {
        ui.set_scroll_y((ui.scroll_y() + at - size::BAND).max(0.0));
    } else if row.max[1] > ui.window_pos()[1] + tall {
        ui.set_scroll_y(ui.scroll_y() + row.max[1] - ui.window_pos()[1] - tall);
    }
}

/// What came of what was asked for last, over the list.
fn said(cx: &mut Cx<'_, '_>, width: f32) -> Option<Ask> {
    let ui = cx.ui;
    if let Some(place) = cx.app.games_adding() {
        let about = format!("ick is finding out what is in {}.", place.display());
        let acts = [Button::new("games-add-cancel", "Cancel", "Stops looking at this disc or folder")];
        return Banner { level: Meant::Info, words: "Looking at it", amount: "", bar: Some(None), about: &about, note: "", acts: &acts }
            .show(ui, width).map(|_| Ask::CancelScan);
    }
    if let Some(folder) = cx.app.games_looking() {
        let words = format!("Looking in {}", super::details::leaf(folder));
        let acts = [Button::new("games-look-stop", "Cancel", "Stops looking, and adds nothing")];
        let about = "What is there is listed next, to tick what you want. Nothing is added before that.";
        return Banner { level: Meant::Info, words: &words, amount: "", bar: Some(None), about, note: "", acts: &acts }.show(ui, width).map(|_| Ask::LookStop);
    }
    if let Some(files) = cx.app.games_copying() {
        let words = format!("Looking for {files}");
        let about = "Each one found is checked against the levels that use it, then copied in beside them. The levels are tried again after that.";
        Banner { level: Meant::Info, words: &words, amount: "", bar: Some(None), about, note: "", acts: &[] }.show(ui, width);
        return None;
    }
    let off = (!cx.studio.dialogs).then_some(NO_WINDOW);
    let close = Button::new("games-heard", "Close", "Puts this away");
    match cx.app.games_notice().cloned()? {
        Said::NoGame(path, why) => {
            let name = super::details::leaf(&path);
            let words = match why.as_str() {
                "There are no levels on it" | "There are no discs and no .map files in it" => format!("{name} has no Halo levels in it"),
                _ => format!("Could not open {name}"),
            };
            let about = format!("{}. ick reads the discs of Halo 2, Halo and Halo 3, and folders of their .map files.", why.trim_end_matches('.'));
            let acts = [Button::new("games-another", "Choose another\u{2026}", ADD.1).tone(Tone::Primary).off(off), close];
            let banner = Banner { level: Meant::Error, words: &words, amount: "", bar: None, about: &about, note: "", acts: &acts };
            banner.show(ui, width).map(|n| if n == 0 { Ask::Add } else { Ask::Heard })
        }
        Said::Refused(why) | Said::NotCopied(why) => {
            let words = if matches!(cx.app.games_notice(), Some(Said::NotCopied(_))) { "It is still missing" } else { "That did not start" };
            let banner = Banner { level: Meant::Warning, words, amount: "", bar: None, about: &why, note: "", acts: &[close] };
            banner.show(ui, width).map(|_| Ask::Heard)
        }
    }
}

/// How a move of the converted levels stands, and that their folder can't
/// be reached.
fn kept(cx: &mut Cx<'_, '_>, width: f32) -> Option<Ask> {
    let ui = cx.ui;
    let off = (!cx.studio.dialogs).then_some(NO_WINDOW);
    let (level, words, amount, bar, about, acts) = match cx.app.games_keeping() {
        Keeping::Still => return None,
        Keeping::Moving { to, far, left, stopping } => {
            let words = if far.clearing { "Removing the converted levels from where they were" } else { "Moving the converted levels" };
            let amount = if far.total == 0 { String::new() } else { format!("{} of {}", size_line(far.done), size_line(far.total)) };
            let share = (far.total > 0).then(|| (far.done as f64 / far.total as f64) as f32);
            let left = left.map_or_else(String::new, |l| format!("{l}. "));
            let about = format!("{left}They go to {}. You can keep working, and they open meanwhile. Nothing is converted or deleted until it is done.", to.display());
            let stop = Button::new("games-keep-stop", "Stop", "Stops after the file it is on. It can go on from there")
                .off(stopping.then_some("It stops after the file it is on"));
            (Meant::Info, words, amount, Some(share), about, vec![(stop, Keep::Stop)])
        }
        Keeping::Paused { to, why, cleared } => {
            let rest = if cleared {
                format!("They are in {} and open from there. Some files are left where they were, and go when you go on.", to.display())
            } else {
                format!("They were going to {}. They still open from where they were, and what was copied is kept.", to.display())
            };
            let (level, about) = why.map_or((Meant::Info, rest.clone()), |why| (Meant::Warning, format!("{}. {rest}", why.trim_end_matches('.'))));
            let mut acts = vec![(Button::new("games-keep-on", "Go on", "Moves the rest, from where it was").tone(Tone::Primary), Keep::GoOn)];
            if !cleared {
                acts.push((Button::new("games-keep-leave", "Leave them where they were", "Removes what was copied. The converted levels stay as they are"), Keep::Leave));
            }
            (level, "Moving the converted levels has stopped", String::new(), None, about, acts)
        }
        Keeping::Away(path) => {
            let about = format!(
                "They are kept in {}. Connect its disk, or say where the folder is now. None of them opens until then, and nothing is converted.",
                path.display()
            );
            let acts = vec![
                (Button::new("games-keep-look", "Look again", "Looks whether the folder is there").tone(Tone::Primary), Keep::Look),
                (Button::new("games-keep-find", "Find it\u{2026}", "Picks the folder they are in now").off(off), Keep::Find),
            ];
            (Meant::Warning, "The converted levels can't be reached", String::new(), None, about, acts)
        }
    };
    let buttons: Vec<Button<'_>> = acts.iter().map(|a| a.0).collect();
    let banner = Banner { level, words, amount: &amount, bar, about: &about, note: "", acts: &buttons };
    banner.show(ui, width).and_then(|n| acts.get(n)).map(|a| Ask::Keep(a.1))
}

/// The end of the list, where some were taken off it.
fn put_back(cx: &Cx<'_, '_>, width: f32) -> Option<Ask> {
    let ui = cx.ui;
    let count = cx.app.games_taken_off();
    if count == 0 {
        return None;
    }
    let words = if count == 1 { "Put back the one you took off".to_owned() } else { format!("Put back the {count} you took off") };
    let button = Button::new("games-put-back", &words, "Lists them again, where ick finds them").tone(Tone::Link);
    layout::column_wide(ui, width, |column| {
        column.inset(Pad::sides(0.0, space::EDGE), |inset| {
            inset.band(size::button(), |line| {
                let area = line.stick(Stick::Top, [button.natural(ui), size::button()]);
                area.draw(ui, |area| button.width(area.width()).show(ui))
            })
        })
    }).flatten().filter(|hit| *hit).map(|_| Ask::PutBack)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn red_is_for_what_went_wrong_alone() {
        assert_eq!(dot(&State::Failed), Dot::Bad);
        assert_eq!(dot(&State::Stopped("no room".into())), Dot::Bad);
        for state in [State::New, State::Older, State::Gone, State::Unread("why".into()), State::Next("Halo 3".into())] {
            assert_ne!(dot(&state), Dot::Bad, "{state:?}");
        }
    }
}
