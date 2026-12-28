//! Properties of the film, screenshot or clip picked.

mod bounds;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::path::PathBuf;

use dear_imgui_rs::{Key as K, Ui};

use super::command::{Ask, NOWHERE};
use super::parts::{Thing, band, explain, fact, leaf, level, team};
use crate::app::films::{self, ClipRow, FilmRow, Key, ShotRow};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::TextField;
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::layout::{self, Area, Len, Pad};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{self as rows, Row, Table};
use crate::ui::kit::rename::{self, Draft as NameDraft};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::words;
use crate::ui::screens::model::parts::words_in;
use crate::ui::shell::Cx;


#[derive(Default)]
pub(super) struct Side {
    shut: BTreeSet<&'static str>,
    bounds: bounds::Bounds,
    /// A clip's name while it is typed, keyed by its saved title.
    name: Option<NameDraft<(Key, String)>>,
    naming: Option<Key>,
    /// Return the keyboard to the sibling picked by list navigation.
    clip_focus: Option<Key>,
}

/// How much room it takes on the disk.
pub(super) fn bytes(thing: &Thing) -> u64 {
    match thing {
        Thing::Film(f) => f.bytes,
        Thing::Shot(s) => s.bytes,
        Thing::Clip(..) => 0,
    }
}

impl Side {
    pub(super) fn rename(&mut self, key: Key) {
        self.shut.remove("captures-clip-band");
        self.naming = Some(key);
        crate::perf::keep_drawing("film clip rename");
    }

    /// Properties, of the film or the screenshot `open`, or in the library
    /// of what is picked.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, open: Option<&Thing>) -> Option<Ask> {
        let (ui, room) = (cx.ui, cx.room);
        let picked = cx.app.films.picked().len();
        let lead = cx.app.films.selected().cloned();
        let mut ask = None;
        Area::here(ui, room).scroll(ui, "##captures-side", |column| column.put(|_| {
            let thing = match open {
                Some(Thing::Film(film)) => lead.as_ref()
                    .and_then(|key| cx.app.films.clip_at(key))
                    .filter(|clip| clip.root == film.root && clip.clip.film == film.id)
                    .map(|clip| Thing::Clip(clip.clone(), Some(film.clone())))
                    .or_else(|| open.cloned()),
                Some(shot) => Some(shot.clone()),
                None if picked > 1 => return ask = self.many(cx),
                None => lead.as_ref().and_then(|k| Thing::at(cx.app, k)),
            };
            let Some(thing) = thing else {
                words_in(ui, "Pick one to see what it is. Double-click opens it.");
                return;
            };
            ask = self.about(cx, &thing, open.is_none());
            self.last_shot(cx, open, &mut ask);
        }));
        ask
    }

    fn about(&mut self, cx: &mut Cx<'_, '_>, thing: &Thing, library: bool) -> Option<Ask> {
        let mut ask = None;
        if library {
            ask = self.head(cx, thing);
        }
        if let Some(why) = thing.wrong() {
            explain(cx.ui, Level::Warning, why);
        }
        match thing {
            Thing::Film(f) => self.film(cx, f, true).or(ask),
            Thing::Shot(s) => self.shot(cx, s, library).or(ask),
            Thing::Clip(c, film) => {
                self.clip(cx, c, film.as_ref());
                if let Some(f) = film {
                    if library && row(cx.ui, "captures-its-film", Icon::Film, "Open its film", "Shows this clip on its film's timeline", None) {
                        ask = Some(Ask::InspectClip(Key::of_clip(c)));
                    }
                    ask = self.film(cx, f, !library).or(ask);
                }
                ask
            }
        }
    }

    /// Its picture, and the thing it is mostly picked for.
    fn head(&mut self, cx: &mut Cx<'_, '_>, thing: &Thing) -> Option<Ask> {
        let ui = cx.ui;
        let (name, line) = (thing.name(cx.app), thing.line(cx.app, false));
        let shot = crate::ui::kit::card::Shot { id: "captures-head", tip: Tip::new(&name, "Opens it"), note: &line, picture: thing.picture(cx), icon: thing.icon(), off: None };
        let key = cx.app.films.selected().cloned()?;
        let (words, does) = match thing {
            Thing::Film(_) => ("Watch it", "Starts it in the game, on its own level"),
            Thing::Shot(_) => ("Open it", "Shows it large"),
            Thing::Clip(..) => ("Play it", "Plays it in its film, and stops at its end"),
        };
        layout::column(ui, |column| column.inset(Pad::all(space::EDGE), |column| {
            column.gap(space::EDGE);
            let picture = column.put(|width| shot.alone(ui, crate::play::pane_size::letterbox([width; 2], [16, 9])).clicked);
            let button = column.put(|width| {
                Button::new("captures-go", words, does).tone(Tone::Primary).width(width).off(thing.wrong()).show(ui)
            });
            (picture || button).then_some(Ask::Open(key))
        }))
    }

    /// The film's facts, scores and saved clips. Its file has actions on the film page.
    fn film(&mut self, cx: &mut Cx<'_, '_>, f: &FilmRow, file: bool) -> Option<Ask> {
        let ui = cx.ui;
        if band(ui, &mut self.shut, "captures-game", "Game", "") {
            fact(ui, "captures-map", "Level", "Where it was played", &f.map_title(Some(&level(cx.app, &f.map))));
            fact(ui, "captures-type", "Game type", "What was played", f.game_type.as_deref().unwrap_or("Not known"));
            if !f.variant.is_empty() {
                fact(ui, "captures-variant", "Variant", "The name of its rules", &f.variant);
            }
            fact(ui, "captures-length", "Length", "How long the film is", &films::clock(f.seconds()));
            fact(ui, "captures-recorded", "Recorded", "When the game started", &recorded(f.started_ms, films::now_ms()));
        }
        if !f.players.is_empty() && band(ui, &mut self.shut, "captures-who-band", "Players", &f.players.len().to_string()) {
            scores(ui, f);
        }
        let ask = self.siblings(cx, f);
        if file {
            return self.file(ui, "Film", f.path.clone(), &f.root, f.bytes).or(ask);
        }
        ask
    }

    fn siblings(&mut self, cx: &mut Cx<'_, '_>, f: &FilmRow) -> Option<Ask> {
        let ui = cx.ui;
        let clips: Vec<ClipRow> = cx.app.films.clips_of(f).into_iter().cloned().collect();
        let focus = self.clip_focus.take();
        if !band(ui, &mut self.shut, "captures-clips", "Clips in this film", &clips.len().to_string()) {
            return None;
        }
        if clips.is_empty() {
            words_in(ui, "Open the film, mark a start and an end on its timeline, and save it.");
        }
        let mut ask = None;
        let mut jump = None;
        for (n, c) in clips.iter().enumerate() {
            let key = Key::of_clip(c);
            let on = cx.app.films.selected() == Some(&key);
            if on && focus.as_ref() == Some(&key) && cx.focused {
                ui.set_keyboard_focus_here();
            }
            let (id, name, long) = (format!("captures-clip-{n}"), c.title(), films::clock(c.seconds()));
            let wrong = c.problem.as_deref().or(f.retired.as_deref());
            let does = wrong.unwrap_or("Pick it, or double-click or press Return to play it");
            let hit = Row::new(&id, &name).tree(0, None).icon(Icon::Clip).note(&long).does(does).selected(on, cx.focused).show(ui);
            if hit.clicked || hit.opened || (hit.at.right_click(ui) && !cx.app.films.is_picked(&key)) {
                cx.app.films.pick(Some(key.clone()));
            }
            if hit.opened && wrong.is_none() {
                ask = Some(Ask::Open(key.clone()));
            }
            if hit.rename {
                ask = Some(Ask::Name(key.clone()));
            }
            if hit.at.key(ui, K::Delete) {
                ask = Some(Ask::Remove(BTreeSet::from([key.clone()])));
            }
            if let Some(_menu) = menu::context(ui, &id, &hit.at) {
                ask = super::command::menu(cx, &key, &Thing::Clip(c.clone(), Some(f.clone()))).or(ask);
            }
            if cx.focused && crate::ui::kit::focus::owns(ui, hit.at.id)
                && let Some(to) = crate::ui::interact::list_step(ui, Some(n), clips.len(), 6).filter(|to| *to != n)
            {
                jump = Some(Key::of_clip(&clips[to]));
            }
        }
        if let Some(key) = jump {
            cx.app.films.pick(Some(key.clone()));
            self.clip_focus = Some(key);
            crate::perf::keep_drawing("focus the clip picked in Properties");
        }
        ask
    }

    fn shot(&mut self, cx: &mut Cx<'_, '_>, s: &ShotRow, library: bool) -> Option<Ask> {
        let ui = cx.ui;
        let mut ask = None;
        if band(ui, &mut self.shut, "captures-picture", "Picture", "") {
            fact(ui, "captures-pixels", "Size", "In pixels", &format!("{} \u{d7} {}", s.width, s.height));
            fact(ui, "captures-taken", "Taken", "When it was taken", &films::date_line(s.taken_ms));
        }
        if band(ui, &mut self.shut, "captures-where", "Where", "") {
            let map = s.meta.map.as_deref().map_or_else(|| "Not kept with it".into(), |m| level(cx.app, m));
            fact(ui, "captures-map", "Level", "Where it was taken", &map);
            if let Some(c) = &s.meta.camera {
                let [x, y, z] = c.position;
                fact(ui, "captures-at", "Position", "Where the camera stood, in the level's units", &format!("{x:.2}, {y:.2}, {z:.2}"));
                let facing = format!("{:.0}\u{b0} round, {:.0}\u{b0} up", c.yaw.to_degrees(), c.pitch.to_degrees());
                fact(ui, "captures-facing", "Facing", "Where the camera looked", &facing);
                fact(ui, "captures-fov", "Field of view", "How wide the camera saw", &format!("{:.0}\u{b0}", c.fov));
            }
            if let Some(tick) = s.meta.tick {
                fact(ui, "captures-tick", "Tick", "How far into its film it was taken", &tick.to_string());
            }
            let off = (!s.placeable()).then_some(NOWHERE);
            if library && row(ui, "captures-here", Icon::Level, "Open the level here", "Stands where the picture was taken", off) {
                ask = Some(Ask::Level(s.path.clone()));
            }
            if let Some(film) = s.meta.film.as_ref().map(PathBuf::from) {
                let off = cx.app.films.film(&film).is_none().then_some("The film is not here any more");
                if row(ui, "captures-its-film", Icon::Film, &format!("From {}", leaf(&film)), "Opens the film it was taken from", off) {
                    ask = Some(Ask::Show(film));
                }
            }
        }
        self.file(ui, "Picture", s.path.clone(), &s.root, s.bytes).or(ask)
    }

    fn file(&mut self, ui: &Ui, what: &str, path: PathBuf, root: &std::path::Path, bytes: u64) -> Option<Ask> {
        if !band(ui, &mut self.shut, "captures-file-band", "File", "") {
            return None;
        }
        fact(ui, "captures-name", what, "What the file is called", &leaf(&path));
        fact(ui, "captures-folder", "Folder", "The folder of the game that made it", &leaf(root));
        fact(ui, "captures-bytes", "Size", "The room it takes on the disk", &films::size_line(bytes));
        let id = "captures-reveal-file";
        let show = Row::new(id, host_shell::words::show_in_manager()).icon(Icon::FolderOpen).does("Shows the file outside Studio").show(ui);
        if show.clicked {
            return Some(Ask::Reveal(path));
        }
        if let Some(_menu) = menu::context(ui, id, &show.at)
            && MenuRow::new("captures-delete-file", "Delete\u{2026}").icon(Icon::Delete)
                .does("The file is gone for good, once you say so").show(ui)
        {
            return Some(Ask::Remove(BTreeSet::from([Key::from(path)])));
        }
        None
    }

    /// A clip's name and range, which can be changed.
    fn clip(&mut self, cx: &mut Cx<'_, '_>, c: &ClipRow, film: Option<&FilmRow>) {
        let ui = cx.ui;
        if !band(ui, &mut self.shut, "captures-clip-band", "Clip", "") {
            return;
        }
        let key = Key::of_clip(c);
        let title = c.title();
        let target = (key.clone(), title.clone());
        if self.name.as_ref().is_none_or(|draft| draft.of != target) {
            self.name = Some(NameDraft::new(target, &title).unfocused());
        }
        let draft = self.name.as_mut().expect("clip name draft");
        if self.naming.take_if(|asked| *asked == key).is_some() {
            draft.focus();
        }
        let tip = Tip::new("Name", "What the clip is called here and in Theater. Return keeps it, Escape cancels");
        let mut finished = false;
        Property { id: "captures-clip-name", tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
            let field = TextField::new("captures-clip-name-field", tip, "Name", w);
            finished = draft.show_checked(ui, field, |name| cx.app.films.rename_clip(&c.root, &c.clip, name).map(drop)).is_some();
            if !finished && rename::focused(ui) {
                draft.focus();
            }
        });
        if finished {
            self.name = None;
        }
        self.bounds.show(cx.app, ui, c, film);
    }

    /// More than one is picked.
    fn many(&mut self, cx: &mut Cx<'_, '_>) -> Option<Ask> {
        let ui = cx.ui;
        let keys = cx.app.films.picked().clone();
        let things: Vec<Thing> = keys.iter().filter_map(|k| Thing::at(cx.app, k)).collect();
        if !band(ui, &mut self.shut, "captures-many", "Picked", &things.len().to_string()) {
            return None;
        }
        for (id, name, count) in [
            ("captures-many-films", "Films", things.iter().filter(|t| matches!(t, Thing::Film(_))).count()),
            ("captures-many-shots", "Screenshots", things.iter().filter(|t| matches!(t, Thing::Shot(_))).count()),
            ("captures-many-clips", "Clips", things.iter().filter(|t| matches!(t, Thing::Clip(..))).count()),
        ] {
            if count > 0 {
                fact(ui, id, name, "How many are picked", &count.to_string());
            }
        }
        fact(ui, "captures-many-bytes", "Size", "The room they take on the disk", &films::size_line(things.iter().map(bytes).sum()));
        row(ui, "captures-many-delete", Icon::Delete, &format!("Delete all {}\u{2026}", things.len()), "Files are gone for good, once you say so", None).then_some(Ask::Remove(keys))
    }

    /// The picture that was last taken from the film that plays, and what
    /// the game said last.
    fn last_shot(&mut self, cx: &mut Cx<'_, '_>, open: Option<&Thing>, ask: &mut Option<Ask>) {
        let ui = cx.ui;
        let Some(Thing::Film(f)) = open else { return };
        if !cx.app.films.player.film.as_ref().is_some_and(|p| p.path == f.path) {
            return;
        }
        if let Some(note) = cx.app.films.player.note.clone() {
            explain(ui, Level::Warning, &note);
        }
        let Some(path) = cx.app.films.player.last_shot.clone() else { return };
        if row(ui, "captures-last", Icon::Picture, "The picture just taken", "Opens it", None) {
            *ask = Some(Ask::Open(Key::from(path)));
        }
    }
}

fn recorded(ms: u64, now: u64) -> String {
    let day = films::day_heading(ms, now);
    if matches!(day.as_str(), "Today" | "Yesterday") {
        let (.., hour, minute) = films::local_time(ms);
        format!("{day} at {hour:02}:{minute:02}")
    } else {
        films::date_line(ms)
    }
}

fn scores(ui: &Ui, film: &FilmRow) {
    use dear_imgui_rs::TableColumnWidth::{Fixed, Stretch};

    let Some(table) = Table::data(ui, "##captures-scores", 3, [0.0; 2]) else { return };
    table.column("Player", Some(Stretch(1.0)));
    table.column("Team", Some(Fixed(size::FILM_TEAM)));
    table.column("Score", Some(Fixed(size::FILM_SCORE)));
    table.head(&[2]);

    let mut players: Vec<_> = film.players.iter().collect();
    players.sort_by(|a, b| b.score.cmp(&a.score).then(a.name.cmp(&b.name)));
    for player in players {
        table.row(size::TABLE_ROW);
        table.cell(0);
        let room = [ui.content_region_avail()[0], size::ICON];
        layout::across(ui, room, &[Len::Is(size::ICON), Len::REST], space::ICON, |n, cell| {
            if n == 0 {
                icon::draw(ui, Icon::Players, cell.corners().0);
            } else {
                words::body(ui, words::fit(ui, &player.name, cell.width()));
                crate::ui::kit::tips::last(ui, &Tip::new(&player.name, "Played in this film"));
            }
        });
        table.cell(1);
        words::body(ui, team(player.team));
        table.cell(2);
        rows::cell_right(ui, &player.score.to_string());
    }
}

/// Something to do, as a row of the pane.
fn row(ui: &Ui, id: &str, icon: Icon, words: &str, does: &str, off: Option<&str>) -> bool {
    Row::new(id, words).icon(icon).does(does).off(off).show(ui).clicked
}
