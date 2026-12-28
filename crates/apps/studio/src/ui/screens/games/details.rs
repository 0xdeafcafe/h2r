//! The panes at the right: what the game that is picked needs and where it
//! is, the level of it that is picked, and what the conversion left out.

use std::path::Path;

use dear_imgui_rs::{StyleVar, Ui};

use super::list::{AGAIN, DELETE, OFF, converting, show_in_manager};
use super::{Ask, Games, Keep, again, evolved, levels};
use crate::app::App;
use crate::app::films::size_line;
use crate::app::frame::plural;
use crate::app::games::{Level, LevelState, Reason, Row, State, What};
use crate::app::games_away::Room;
use crate::app::imports::stamp;
use crate::app::store_levels::label;
use crate::ui::file_dialog::NO_WINDOW;
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level as Meant};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::Area;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row as Line;
use crate::ui::kit::things::Banner;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::screens::model::parts::words_in;
use crate::ui::screens::parts::facts::{band, fact};
use crate::ui::shell::Cx;

/// How many reasons the details list before the rest is asked for.
const FEW: usize = 4;
/// How many things a reason lists.
const MOST: usize = 200;

pub(super) fn leaf(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// What the banner over the details says of a game, and what can be done
/// about it.
struct Told {
    level: Meant,
    words: String,
    amount: String,
    bar: Option<Option<f32>>,
    about: String,
    note: String,
    acts: Vec<(Button<'static>, Ask)>,
}

impl Told {
    fn new(level: Meant, words: impl Into<String>, about: impl Into<String>) -> Self {
        Self { level, words: words.into(), amount: String::new(), bar: None, about: about.into(), note: String::new(), acts: Vec::new() }
    }

    fn act(mut self, button: Button<'static>, ask: Ask) -> Self {
        self.acts.push((button, ask));
        self
    }
}

/// Why a conversion stopped, for somebody who does not know how it works.
fn disk_full(why: &str) -> bool {
    let lower = why.to_lowercase();
    lower.contains("no space") || lower.contains("disk full") || lower.contains("os error 28") || lower.contains("os error 112")
}

fn stopped(why: &str) -> String {
    if disk_full(why) {
        return "There is no room left on the disk. The levels already done are kept. Make room, then try again: it goes on from there.".to_owned();
    }
    format!("{}. What was done is kept.", crate::plain::said(why).trim_end_matches('.'))
}

const MAKE: &str = "It is done once, and you can keep working meanwhile. Halo 2's own files are made first, if they were not yet.";
const COPY: &str = "Picks the folder or the disc of Halo for Windows, finds the file there, checks that it is the right one and copies it in beside the level. The levels that need it are tried again after that";
const RUNNING: &str = "It finishes the current level or file before stopping. You can keep working.";

pub(super) fn failed_level<'a>(row: &'a Row, picked: Option<&str>) -> Option<&'a Level> {
    let failed = || row.failed();
    picked.and_then(|stem| failed().find(|level| level.stem.eq_ignore_ascii_case(stem))).or_else(|| failed().next())
}

const PUT_OFF: &str = "Puts this away until ick is opened again. The game stays in the list";

impl Games {
    /// What the row says over its details; nothing when all is well.
    fn told(&self, app: &mut App, row: &Row, dialogs: bool) -> Option<Told> {
        let id = || row.id.clone();
        let count = row.levels.len();
        let no_window = (!dialogs).then_some(NO_WINDOW);
        let convert = |words, does| Button::new("games-convert", words, does).tone(Tone::Primary).key(Bound::Own("U"));
        let failed = row.failed().count();
        let retry = match failed {
            0 => Button::new("games-retry", "Try again", "Goes on from where it stopped"),
            1 => Button::new("games-retry", "Try again", "Converts the level that failed, and no other"),
            _ => Button::new("games-retry", "Try again", "Converts the levels that failed, and no others"),
        };
        let retry = retry.tone(Tone::Primary).key(Bound::Own("R"));
        let log = Button::new("games-show-log", "Show the log", "What the conversion said").key(Bound::Own("L"));
        Some(match &row.state {
            State::Converting(share) => {
                let on = row.levels.iter().find(|l| l.state == LevelState::Now).map(|l| format!("{} now", l.title));
                let next = self.rows.iter().find(|r| matches!(r.state, State::Next(_))).map(|r| format!("{} next", r.name));
                let mut about = [on, next].into_iter().flatten().collect::<Vec<_>>().join(", then ");
                if !about.is_empty() {
                    about.push('.');
                }
                if let Some(left) = app.games_time_left() {
                    if !about.is_empty() { about.push(' '); }
                    about.push_str(&left);
                    about.push('.');
                }
                let stopping = app.content_progress().is_some_and(|p| p.source == row.id && p.cancelled);
                let title = if stopping { "Stopping conversion" } else { "Converting" };
                let mut told = Told::new(Meant::Info, title, about);
                told.amount = share.map_or_else(String::new, |s| format!("{s}%"));
                (told.bar, told.note) = (Some(share.map(|s| f32::from(s) / 100.0)), RUNNING.to_owned());
                told
            }
            State::Next(after) => Told::new(Meant::Info, format!("Next, when {after} is done"), "One game is converted at a time. You can keep working.")
                .act(Button::new("games-queue-cancel", "Cancel", "Takes this game out of the conversion queue"), Ask::CancelConversion(id())),
            State::New if count == 0 => return None,
            State::New | State::Older if self.put_off.contains(&row.id) => return None,
            State::New => {
                let about = format!("{}. {MAKE}", plural(count, "level", "levels"));
                Told::new(Meant::Info, format!("{} can be converted", row.name), about).act(convert("Convert", "Converts every level of it"), Ask::Convert(id(), What::rest()))
                    .act(Button::new("games-later", "Later", PUT_OFF), Ask::PutOff(id()))
            }
            State::Part => Told::new(Meant::Info, format!("{} of {count} converted", row.open()), MAKE)
                .act(convert("Convert the rest", "Converts those that are not there yet"), Ask::Convert(id(), What::rest())),
            State::Older => {
                let open = if row.open() == count { "Every level opens".to_owned() } else { format!("{} of {count} open", row.open()) };
                let about = format!("{open}. Update makes them again with what this ick has learned. Your own levels stay as they are.");
                Told::new(Meant::Warning, format!("{} was read by an older ick", row.name), about)
                    .act(convert("Update", "Makes its levels again. The ones you have open until then"), Ask::Convert(id(), What::rest()))
                    .act(Button::new("games-not-now", "Not now", PUT_OFF), Ask::PutOff(id()))
            }
            State::Failed => {
                let one = failed_level(row, app.imports.picked.as_deref())?;
                let words = if failed == 1 { format!("{} could not be converted", one.title) } else { format!("{failed} levels could not be converted") };
                let (why, fix) = one.why.as_ref().map_or(("", ""), |(why, fix)| (why.as_str(), fix.as_str()));
                let of = if failed > 1 { format!("{}: ", one.title) } else { String::new() };
                let rest = match row.open() {
                    0 => String::new(),
                    1 => " One level opens.".to_owned(),
                    n if n + 1 == count => format!(" The other {n} open."),
                    n => format!(" {n} of {count} levels open."),
                };
                let (words_alone, does) = levels::leave(false);
                let leave = Button::new("games-leave", words_alone, does);
                let alone = Ask::Alone(one.stem.clone(), false);
                if one.lacks.is_empty() {
                    Told::new(Meant::Error, words, format!("{of}{why} {fix}{rest}"))
                        .act(retry, Ask::Convert(id(), super::again(row)))
                        .act(leave, alone)
                        .act(log, Ask::Show(super::LOG))
                } else {
                    let busy = app.games_copying().map(|_| "ick is looking for it now");
                    let pictures = one.lacks.as_slice() == ["bitmaps.map"];
                    let (action, about) = if pictures {
                        ("Find bitmaps.map…", format!("{of}Its pictures are in a second file, bitmaps.map, which should be in the same folder.{rest}"))
                    } else {
                        ("Find missing files…", format!("{of}{why} {fix}{rest}"))
                    };
                    let copy = Button::new("games-copy-in", action, COPY).tone(Tone::Primary).off(busy.or(no_window));
                    let mut told = Told::new(Meant::Error, words, about).act(copy, Ask::Copy(id())).act(leave, alone);
                    if pictures {
                        told.note = "It is in the MAPS folder of the game’s own CD.".to_owned();
                    }
                    told
                }
            }
            State::Stopped(why) => {
                let mut told = Told::new(Meant::Error, "It stopped before it was done", stopped(why)).act(retry, Ask::Convert(id(), super::again(row)));
                if disk_full(why) {
                    let choose = Button::new("games-keep-elsewhere", "Keep them somewhere else…", "Moves converted levels to a folder on another disk")
                        .off(app.games_keep_off().or(no_window));
                    told = told.act(choose, Ask::Keep(Keep::Choose));
                }
                told.act(log, Ask::Show(super::LOG))
            }
            State::Unchecked => {
                let (words, does) = crate::app::games::Next::Retry.words();
                Told::new(Meant::Warning, "It could not be checked", "ick could not work out what is left to convert. The disc or the folder may be out of reach.")
                    .act(Button::new("games-check", words, does).tone(Tone::Primary), Ask::Do(id(), crate::app::games::Next::Retry))
            }
            State::Gone => {
                let still = match count {
                    0 => String::new(),
                    n => format!(" {} converted from it still open.", plural(n, "level", "levels")),
                };
                Told::new(Meant::Warning, format!("{} is not where it was", row.name), format!("It was at {}.{still}", row.path.display()))
                    .act(Button::new("games-find-it", "Find it\u{2026}", "Says where it is now").tone(Tone::Primary).off(no_window), Ask::Find(id()))
                    .act(Button::new("games-leave-it", "Remove from list\u{2026}", OFF), Ask::TakeOff(id()))
            }
            State::Kept => Told::new(Meant::Info, "Its disc is not here", "Its levels were converted before, and they open. Add the disc to convert them again."),
            State::Unread(why) => Told::new(Meant::Warning, "Not a game ick reads", format!("{}.", why.trim_end_matches('.'))),
            State::InGame => Told::new(Meant::Done, "The game has these levels", "The game plays them. ick does not open them."),
            State::Missing => {
                Told::new(Meant::Info, "Add its Paks folder", "It is in the folder Campaign Evolved is installed in. ick lists its levels and shows what is in them.")
                    .act(
                        Button::new("games-add-paks", "Add\u{2026}", "Picks the Paks folder").tone(Tone::Primary).off(no_window),
                        Ask::Do(id(), crate::app::games::Next::Add),
                    )
            }
            State::Ready => {
                let done = app.content_last_install().is_some_and(|(of, how)| *of == row.id && how.is_ok());
                if !done || row.open() == 0 {
                    return None;
                }
                let left: usize = row.levels.iter().map(|l| l.left_out).sum();
                let about = if left == 0 { String::new() } else { "Some things in it are not in Halo 2, and were left out.".to_owned() };
                Told::new(Meant::Done, format!("{} ready", plural(row.open(), "level", "levels")), about)
                    .act(Button::new("games-open-one", "Open one", "Opens the first of them").tone(Tone::Primary), Ask::Open(id(), None))
                    .act(Button::new("games-what-left", "What was left out", "Lists it, by why"), Ask::Show(super::LEFT_OUT))
            }
        })
    }

    /// What was deleted of it and is still on the disk.
    fn deleted(app: &mut App, row: &Row) -> Option<Told> {
        let game = row.store?;
        if app.games_freeing() && row.levels.iter().any(|l| matches!(l.state, LevelState::Deleted { .. })) {
            let mut told = Told::new(Meant::Info, "Making room", "The files of the deleted levels are being removed. You can keep working.");
            told.bar = Some(None);
            return Some(told);
        }
        let held: Vec<String> = row.held().map(|l| l.stem.clone()).collect();
        let (files, it) = match held.len() {
            0 => return None,
            1 => ("Its files", "it"),
            _ => ("Their files", "them"),
        };
        // A line of its own, under the buttons: it comes a moment later, and
        // would move Undo from under the pointer.
        let room = match app.games_room(game, &held) {
            Room::Takes(bytes) => format!("The files take {}", size_line(bytes)),
            Room::Working => "Working out the room they take".to_owned(),
            Room::Unknown => "The room they take is not known".to_owned(),
        };
        let gone = if matches!(row.state, State::Kept | State::Gone) { " The disc is not here, so after that nothing has them back until it is." } else { "" };
        let mut told =
            Told::new(Meant::Info, format!("{} deleted", row.held_words()), format!("{files} go when ick needs the room, and until then Undo has {it} back.{gone}"))
                .act(Button::new("games-undo-delete", "Undo", "Has what was deleted last back, as it was").key(Bound::Own("Z")), Ask::Undelete(row.id.clone(), None))
                .act(
                    Button::new("games-free-room", "Free it now", "Removes the files for good. Converting the levels again has them back").off(app.games_free_off()),
                    Ask::Free(row.id.clone()),
                );
        told.note = room;
        Some(told)
    }

    pub(super) fn details(&mut self, cx: &mut Cx<'_, '_>) -> Option<Ask> {
        let (ui, room) = (cx.ui, cx.room);
        let Some(row) = self.picked().cloned() else {
            feedback::empty(ui, "games-details-none", Icon::Disc, "No game is picked", "Pick one in the list", None, room);
            return None;
        };
        let mut ask = None;
        Area::here(ui, room).scroll(ui, "##games-details", |column| column.put(|_| {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            for told in [self.told(cx.app, &row, cx.studio.dialogs), Self::deleted(cx.app, &row)].into_iter().flatten() {
                let acts: Vec<Button<'_>> = told.acts.iter().map(|a| a.0).collect();
                let banner = Banner { level: told.level, words: &told.words, amount: &told.amount, bar: told.bar, about: &told.about, note: &told.note, acts: &acts };
                ask = banner.show(ui, ui.content_region_avail()[0]).and_then(|n| told.acts.get(n)).map(|a| a.1.clone()).or(ask.take());
            }
            let level = cx.app.imports.picked.clone().and_then(|p| row.level(&p).cloned());
            if !row.path.as_os_str().is_empty() {
                ask = self.place(cx, &row, level.as_ref()).or(ask.take());
            }
            if let Some(level) = &level
                && !(row.state == State::Failed && level.state == LevelState::Failed)
            {
                ask = self.level(cx, &row, level).or(ask.take());
            }
            if row.game == Some(cmd_import::Game::CampaignEvolved) && row.state != State::Missing {
                ask = evolved::draw(cx, &mut self.shut).map(Ask::Evolved).or(ask.take());
            }
            if level.is_none() && row.store.is_some() && row.levels.iter().any(|l| l.left_out > 0) {
                ask = self.few_left_out(cx, &row, None).or(ask.take());
            }
            if matches!(row.state, State::Failed | State::Stopped(_)) {
                ask = self.converted(cx, &row).or(ask.take());
                // With a level picked the key deletes that.
                let key = if row.deletes() && level.is_some() { Bound::None } else { Bound::Own("Backspace") };
                let off = Button::new("games-take-off", "Remove from list…", OFF).key(key).off(cx.app.games_stays(&row));
                if band(ui, &mut self.shut, "games-remove", "Take it away", "") {
                    words_in(ui, "Your source, converted levels and packages stay.");
                    if buttons(ui, &[off]).is_some() {
                        ask = Some(Ask::TakeOff(row.id.clone()));
                    }
                }
            }
        }));
        ask
    }

    fn place(&mut self, cx: &mut Cx<'_, '_>, row: &Row, level: Option<&Level>) -> Option<Ask> {
        let ui = cx.ui;
        if !band(ui, &mut self.shut, "games-place", "Where it is", "") {
            return None;
        }
        let name = if row.disc { leaf(&row.path) } else { row.place.clone() };
        fact(ui, "games-file", if row.disc { "Disc" } else { "Folder" }, "What it is called", &name);
        if let Some(parent) = row.path.parent().filter(|p| row.disc && !p.as_os_str().is_empty()) {
            fact(ui, "games-in", "In", &parent.display().to_string(), &leaf(parent));
        }
        if row.files > 0 {
            fact(ui, "games-files", "Files", "How many files of maps it holds, the menus and the shared ones among them", &row.files.to_string());
        }
        if row.bytes > 0 {
            fact(ui, "games-size", "Size", "The room it takes on the disk", &size_line(row.bytes));
        }
        if let Some(lacks) = level.filter(|l| !l.lacks.is_empty()).or_else(|| row.failed().find(|l| !l.lacks.is_empty())) {
            let words = lacks.lacks.join(", ");
            let tip = Tip::new("Missing", "The files needed to convert this level").note(&words);
            form::Property { id: "games-missing", tip, fixed: true, ..form::Property::default() }.show(ui, |width, _| {
                let fit = crate::ui::kit::words::fit(ui, &words, width);
                crate::ui::kit::words::readout(ui, &fit, Some(t::ERROR));
            });
        }
        let gone = (row.state == State::Gone).then_some("It is not there");
        let off = (!cx.studio.dialogs).then_some(NO_WINDOW).or(converting(&row.state));
        let acts = [
            Button::new("games-reveal-it", show_in_manager(), "Shows it outside ick").off(gone),
            Button::new("games-move-source", "Move…", "Picks the disc or folder at its new location").off(off),
        ];
        buttons(ui, &acts).map(|n| if n == 0 { Ask::Reveal(row.path.clone()) } else { Ask::Find(row.id.clone()) })
    }

    /// The folder the converted levels are in, and the way to another.
    pub(super) fn kept_menu(cx: &mut Cx<'_, '_>) -> Option<Ask> {
        let ui = cx.ui;
        let mut ask = None;
        menu::sub(ui, "games-kept", "Where converted levels are", "The one folder that holds what ick converted of every game", None, || {
            let place = cx.app.games_kept();
            fact(ui, "games-kept-in", "In", "The one folder that holds what ick converted of every game", &place.path.display().to_string());
            let off = cx.app.games_keep_off();
            let no_window = (!cx.studio.dialogs).then_some(NO_WINDOW);
            let reveal = crate::ui::kit::touch::label(show_in_manager(), "games-kept-reveal");
            let gone = (!place.there).then_some("It is not there");
            if MenuRow::from_label(&reveal).icon(Icon::FolderOpen).does("Shows it outside ick").off(gone).show(ui) {
                ask = Some(Ask::Reveal(place.path));
            }
            if MenuRow::from_label("Keep them elsewhere…###games-keep")
                .does("Picks another folder, such as one on a bigger disk, and moves what is there. Each file is copied and checked before it is removed")
                .off(off.or(no_window))
                .show(ui)
            {
                ask = Some(Ask::Keep(Keep::Choose));
            }
            if place.elsewhere && MenuRow::from_label("Keep them with ick again###games-keep-home").does("Moves them back to ick's own folder").off(off).show(ui) {
                ask = Some(Ask::Keep(Keep::Home));
            }
        });
        ask
    }

    /// What a conversion that went wrong left, and the two ways to do it
    /// again.
    fn converted(&mut self, cx: &mut Cx<'_, '_>, row: &Row) -> Option<Ask> {
        let ui = cx.ui;
        let game = row.store.filter(|_| row.converts())?;
        if !band(ui, &mut self.shut, "games-did", "Converted", "") {
            return None;
        }
        if let Some(ms) = cx.app.imports_header(game).1 {
            fact(ui, "games-did-when", "When", &format!("The last time something of {} was converted", label(game)), &stamp(ms));
        }
        fact(ui, "games-did-opens", "Opens", "How many of its levels open", &format!("{} of {}", row.open(), plural(row.levels.len(), "level", "levels")));
        let stopped = matches!(row.state, State::Stopped(_));
        let none = (row.failed().next().is_none() && !stopped).then_some("No level of it failed");
        let does = if stopped { "Goes on from where it stopped" } else { "Converts the levels that failed, and no others" };
        let all = format!("Do all {} again", row.levels.len());
        let acts = [
            Button::new("games-try-failed", "Try again", does).key(Bound::Own("R")).off(none),
            Button::new("games-do-all", &all, AGAIN).off(converting(&row.state)),
        ];
        buttons(ui, &acts).map(|n| Ask::Convert(row.id.clone(), if n == 0 { again(row) } else { What::all() }))
    }

    /// When it was converted, how much of it, and the way to do it again.
    pub(super) fn converted_menu(cx: &mut Cx<'_, '_>, row: &Row) -> Option<Ask> {
        let ui = cx.ui;
        let game = row.store?;
        if row.kind.is_none() || matches!(row.state, State::New | State::Gone) {
            return None;
        }
        let mut ask = None;
        menu::sub(ui, "games-converted", "Converted", "What was converted and what opens", None, || {
            if let Some(ms) = cx.app.imports_header(game).1 {
                fact(ui, "games-when", "When", &format!("The last time something of {} was converted", label(game)), &stamp(ms));
            }
            fact(ui, "games-opens", "Opens", "How many of its levels open", &format!("{} of {}", row.open(), plural(row.levels.len(), "level", "levels")));
            if MenuRow::from_label("Do all again###games-all-again").icon(Icon::Repeat).does(AGAIN).off(converting(&row.state)).show(ui) {
                ask = Some(Ask::Convert(row.id.clone(), What::all()));
            }
            let delete = crate::ui::kit::touch::label(DELETE.0, "games-delete-some");
            if row.deletes() && MenuRow::from_label(&delete).icon(Icon::Remove).does(DELETE.1).key(Bound::Own("D")).off(cx.app.games_delete_off(row)).show(ui) {
                ask = Some(Ask::Delete(row.id.clone(), Vec::new()));
            }
        });
        ask
    }

    /// The level that is picked.
    fn level(&mut self, cx: &mut Cx<'_, '_>, row: &Row, level: &Level) -> Option<Ask> {
        let ui = cx.ui;
        if !band(ui, &mut self.shut, "games-level-band", &level.title, "") {
            return None;
        }
        fact(ui, "games-level-state", "State", "Whether it opens", level.state.words());
        if let Some((why, fix)) = &level.why {
            words_in(ui, &format!("{why} {fix}"));
        }
        let shut = cx.app.games_open(row, &level.stem).is_none().then_some("It opens once it is converted");
        let mut acts = vec![(
            Button::new("games-level-open", "Open", "Opens the level").tone(Tone::Primary).key(Bound::Own("Return")).off(shut),
            Ask::Open(row.id.clone(), Some(level.stem.clone())),
        )];
        let start = cx.app.games_start_off(row, &level.stem);
        acts.push((Button::new("games-level-start", levels::START.0, levels::START.1).key(Bound::Own("S")).off(start), Ask::Start(row.id.clone(), level.stem.clone())));
        if !level.state.opens() && let Some((words, does, what)) = levels::convert_one(row, level) {
            let button = Button::new("games-level-convert", words, does).key(levels::convert_key(level));
            acts.push((button, Ask::Convert(row.id.clone(), what)));
        }
        if matches!(level.state, LevelState::Failed | LevelState::Alone) {
            let alone = level.state == LevelState::Alone;
            let (words, does) = levels::leave(alone);
            acts.push((Button::new("games-level-leave", words, does), Ask::Alone(level.stem.clone(), alone)));
        }
        if level.state == (LevelState::Deleted { held: true }) {
            let back = Button::new("games-level-back", levels::BACK.0, levels::BACK.1).key(Bound::Own("U"));
            acts.push((back, Ask::Undelete(row.id.clone(), Some(level.stem.clone()))));
        }
        let shown: Vec<Button<'_>> = acts.iter().map(|a| a.0).collect();
        let ask = buttons(ui, &shown).map(|n| acts.swap_remove(n).1);
        if level.left_out > 0 {
            return self.few_left_out(cx, row, Some(level)).or(ask);
        }
        ask
    }

    /// The biggest reasons things were left out, of a level or all of them.
    fn few_left_out(&mut self, cx: &mut Cx<'_, '_>, row: &Row, level: Option<&Level>) -> Option<Ask> {
        let ui = cx.ui;
        let reasons = left_out_of(cx.app, row, level);
        let count: usize = reasons.iter().map(|r| r.of.len()).sum();
        let words = level.map_or_else(|| "Left out".to_owned(), |l| format!("Left out of {}", l.title));
        if !band(ui, &mut self.shut, "games-few", &words, &thousands(count)) {
            return None;
        }
        for (n, reason) in reasons.iter().take(FEW).enumerate() {
            reason_row(ui, &format!("games-few-{n}"), reason, None);
        }
        let link = Button::new("games-reasons", "All the reasons", "Lists each, and what it is true of").tone(Tone::Link);
        let width = ui.content_region_avail()[0];
        let note = "Halo 2 has no such thing";
        let note_width = ui.calc_text_size(note)[0].ceil();
        let shows_note = !reasons.is_empty()
            && reasons.iter().take(FEW).all(|reason| !reason.error)
            && link.natural(ui) + note_width + 2.0 * space::EDGE <= width;
        let mut ask = None;
        bar::pane_tools(ui, width, if shows_note { note_width } else { 0.0 }, |end| match end {
            End::Left if link.show(ui) => ask = Some(Ask::Show(super::LEFT_OUT)),
            End::Right if shows_note => bar::said(ui, note),
            _ => {}
        });
        ask
    }

    pub(super) fn left_out(&mut self, cx: &mut Cx<'_, '_>) -> Option<Ask> {
        let (ui, room) = (cx.ui, cx.room);
        let row = self.picked().cloned();
        let level = row.as_ref().and_then(|r| r.level(cx.app.imports.picked.as_deref()?).cloned());
        let reasons = row.as_ref().map(|r| left_out_of(cx.app, r, level.as_ref())).unwrap_or_default();
        if reasons.is_empty() {
            let of = level.as_ref().map(|l| &l.title).or(row.as_ref().map(|r| &r.name));
            let words = of.map_or_else(|| "No game is picked".to_owned(), |of| format!("Nothing was left out of {of}"));
            feedback::empty(ui, "games-nothing-left", Icon::Done, &words, "What Halo 2 has no such thing for is listed here", None, room);
            return None;
        }
        let mut ask = None;
        Area::here(ui, room).scroll(ui, "##games-left-out", |column| column.put(|_| crate::ui::kit::row::Rows::default().within(ui, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            let of = level.as_ref().map(|l| &l.title).or(row.as_ref().map(|r| &r.name)).cloned().unwrap_or_default();
            words_in(ui, &format!("{of}: what the conversion could not write, and what Halo 2 has no such thing for."));
            if level.is_some() && buttons(ui, &[Button::new("games-left-all", "Of every level", "Shows what was left out of all of them").tone(Tone::Link)]).is_some() {
                ask = Some(Ask::Level(None));
            }
            for error in [true, false] {
                let some: Vec<&Reason> = reasons.iter().filter(|r| r.error == error).collect();
                let (id, words) = if error { ("games-left-failed", "Could not be written") } else { ("games-left-none", "Halo 2 has no such thing") };
                let count: usize = some.iter().map(|r| r.of.len()).sum();
                if some.is_empty() || !band(ui, &mut self.shut, id, words, &thousands(count)) {
                    continue;
                }
                for (n, reason) in some.into_iter().enumerate() {
                    let open = self.reasons.contains(&reason.why);
                    if reason_row(ui, &format!("{id}-{n}"), reason, Some(open)) {
                        if open {
                            self.reasons.remove(&reason.why)
                        } else {
                            self.reasons.insert(reason.why.clone())
                        };
                    }
                    if open {
                        for (m, (kind, name)) in reason.of.iter().take(MOST).enumerate() {
                            Line::new(&format!("{id}-{n}-{m}"), last(name)).tree(1, None).note(kind).dim(true).does(name).show(ui);
                        }
                        if reason.of.len() > MOST {
                            words_in(ui, &format!("And {} more. The log has them all.", thousands(reason.of.len() - MOST)));
                        }
                    }
                }
            }
        })));
        ask
    }
}

/// The last part of a tag's name.
fn last(name: &str) -> &str {
    name.rsplit(['\\', '/']).next().unwrap_or(name)
}

fn left_out_of(app: &mut App, row: &Row, level: Option<&Level>) -> std::sync::Arc<[Reason]> {
    let Some(game) = row.store else { return Default::default() };
    let stems: Vec<String> = level.map_or_else(|| row.levels.iter().map(|l| l.stem.clone()).collect(), |l| vec![l.stem.clone()]);
    app.games_left_out(game, &stems)
}

fn reason_row(ui: &Ui, id: &str, reason: &Reason, open: Option<bool>) -> bool {
    let count = thousands(reason.of.len());
    let row = Line::new(id, &reason.why).note(&count).does(if open.is_some() { "Lists what it is true of" } else { "" });
    let row = row.tree(0, open);
    let hit = row.show(ui);
    open.is_some() && (hit.clicked || hit.fold.is_some())
}

/// Buttons in the pane's edges. The one pressed.
pub(super) fn buttons(ui: &Ui, all: &[Button<'_>]) -> Option<usize> {
    let gap = space::FIELD;
    let _spacing = ui.push_style_var(StyleVar::ItemSpacing([gap, 0.0]));
    let wide = all.iter().map(|button| button.natural(ui)).sum::<f32>() + gap * all.len().saturating_sub(1) as f32;
    let field = size::LABEL_W + space::WORD;
    let indent = if wide + field <= ui.content_region_avail()[0] { field } else { 0.0 };
    form::layout::action_row(ui, indent, |group| {
        let mut hit = None;
        for (n, button) in all.iter().enumerate() {
            if group.show(*button) {
                hit = Some(n);
            }
        }
        hit
    })
}

/// `6,655`.
fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_disk_says_so_and_that_what_was_done_is_kept() {
        for why in ["write tags/halo3/a.tag: No space left on device (os error 28)", "There is not enough space on the disk. (os error 112)"] {
            assert!(stopped(why).starts_with("There is no room left on the disk."), "{why}");
        }
        assert_eq!(stopped("the disc could not be read."), "the disc could not be read. What was done is kept.");
    }

    #[test]
    fn counts_and_names_read_as_words() {
        assert_eq!([7, 6_655, 1_234_567].map(thousands), ["7", "6,655", "1,234,567"]);
        assert_eq!(last(r"halo3\objects\glass"), "glass");
    }
}
