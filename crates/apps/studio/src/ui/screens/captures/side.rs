//! The panes beside the page: Properties, what the film, screenshot or
//! clip picked is and what can be done with it, and beside an open one the
//! list of the others.

use std::collections::BTreeSet;
use std::path::PathBuf;

use dear_imgui_rs::{Key as K, StyleVar, Ui};

use super::command::{Ask, NOWHERE};
use super::parts::{Thing, band, fact, leaf, level, team};
use crate::app::App;
use crate::app::films::{self, ClipRow, FilmRow, Key, ShotRow};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::card::{Card, PICTURE_ROW};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::TextField;
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::space;
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::screens::model::parts::{Draft, words_in};
use crate::ui::shell::Cx;

/// How wide a picture at a pane's top is for its height.
const WIDE: f32 = 9.0 / 16.0;

#[derive(Default)]
pub(super) struct Side {
    shut: BTreeSet<&'static str>,
    draft: Draft,
    /// A clip's name while it is typed: it is given once.
    name: Option<(ClipRow, String)>,
    naming: Option<Key>,
    /// Bring the one that is open into the list's sight.
    pub(super) go: bool,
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
        scroll(ui, "##captures-side", room, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            // A clip picked on an open film's timeline is over the film.
            let clip = lead.as_ref().filter(|k| k.file().is_none()).and_then(|k| Thing::at(cx.app, k));
            let thing = match open {
                Some(Thing::Film(_)) => clip.or_else(|| open.cloned()),
                Some(shot) => Some(shot.clone()),
                None if picked > 1 => return ask = self.many(cx),
                None => lead.as_ref().and_then(|k| Thing::at(cx.app, k)),
            };
            let Some(thing) = thing else {
                words_in(ui, "Pick one to see what it is. Double-click opens it.");
                return;
            };
            ask = self.about(cx, &thing, open.is_none());
            if let Some(Thing::Film(film)) = open
                && matches!(thing, Thing::Clip(..))
            {
                ask = self.film(cx, film, true).or(ask.take());
            }
            self.last_shot(cx, open, &mut ask);
        });
        self.settle(cx.app, ui);
        ask
    }

    fn about(&mut self, cx: &mut Cx<'_, '_>, thing: &Thing, library: bool) -> Option<Ask> {
        let mut ask = None;
        if library {
            ask = self.head(cx, thing);
        }
        if let Some(why) = thing.wrong() {
            said(cx.ui, Level::Warning, why);
        }
        match thing {
            Thing::Film(f) => self.film(cx, f, true).or(ask),
            Thing::Shot(s) => self.shot(cx, s, library).or(ask),
            Thing::Clip(c, film) => {
                self.clip(cx, c);
                if library && let Some(f) = film {
                    ask = self.film(cx, f, false).or(ask);
                    if row(cx.ui, "captures-its-film", Icon::Film, "Open its film", "Shows its timeline, its clips and who played", None) {
                        ask = Some(Ask::Show(f.path.clone()));
                    }
                }
                ask
            }
        }
    }

    /// Its picture, and the thing it is mostly picked for.
    fn head(&mut self, cx: &mut Cx<'_, '_>, thing: &Thing) -> Option<Ask> {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let w = (ui.content_region_avail()[0] - 2.0 * space::EDGE).max(1.0);
        let (name, line) = (thing.name(cx.app), thing.line(cx.app, false));
        let shot = crate::ui::kit::card::Shot { id: "captures-head", tip: Tip::new(&name, "Opens it"), note: &line, picture: thing.picture(cx), icon: thing.icon(), off: None };
        ui.set_cursor_screen_pos([x + space::EDGE, y + space::EDGE]);
        let key = cx.app.films.selected().cloned()?;
        let mut ask = shot.alone(ui, [w, (w * WIDE).round()]).clicked.then(|| Ask::Open(key.clone()));
        let (words, does) = match thing {
            Thing::Film(_) => ("Watch it", "Starts it in the game, on its own level"),
            Thing::Shot(_) => ("Open it", "Shows it large"),
            Thing::Clip(..) => ("Play it", "Plays it in its film, and stops at its end"),
        };
        ui.set_cursor_screen_pos([x + space::EDGE, ui.item_rect_max()[1] + space::EDGE]);
        if Button::new("captures-go", words, does).tone(Tone::Primary).width(w).off(thing.wrong()).show(ui) {
            ask = Some(Ask::Open(key));
        }
        end_at(ui, [x, ui.item_rect_max()[1] + space::EDGE]);
        ask
    }

    /// A film, with its clips and its file when it is the thing picked and
    /// not a clip's film.
    fn film(&mut self, cx: &mut Cx<'_, '_>, f: &FilmRow, own: bool) -> Option<Ask> {
        let ui = cx.ui;
        let mut ask = None;
        if band(ui, &mut self.shut, "captures-game", "Game", "") {
            fact(ui, "captures-map", "Level", "Where it was played", &f.map_title(Some(&level(cx.app, &f.map))));
            fact(ui, "captures-type", "Game type", "What was played", f.game_type.as_deref().unwrap_or("Not known"));
            if !f.variant.is_empty() {
                fact(ui, "captures-variant", "Variant", "The name of its rules", &f.variant);
            }
            fact(ui, "captures-length", "Length", "How long the film is", &films::clock(f.seconds()));
            fact(ui, "captures-recorded", "Recorded", "When the game started", &films::date_line(f.started_ms));
        }
        if !f.players.is_empty() && band(ui, &mut self.shut, "captures-who-band", "Players", &f.players.len().to_string()) {
            let mut players = f.players.clone();
            players.sort_by(|a, b| b.score.cmp(&a.score).then(a.name.cmp(&b.name)));
            for (n, p) in players.iter().enumerate() {
                let (id, of, score) = (format!("captures-who-{n}"), team(p.team), p.score.to_string());
                Row::new(&id, &p.name).icon(Icon::Players).of(&of).note(&score).does("The score at the end of the game").show(ui);
            }
        }
        if !own {
            return None;
        }
        let clips: Vec<ClipRow> = cx.app.films.clips_of(f).into_iter().cloned().collect();
        if band(ui, &mut self.shut, "captures-clips", "Clips", &clips.len().to_string()) {
            if clips.is_empty() {
                words_in(ui, "Open the film, mark a start and an end on its timeline, and save it.");
            }
            for (n, c) in clips.iter().enumerate() {
                let key = Key::of_clip(c);
                let (id, name, long) = (format!("captures-clip-{n}"), c.title(), films::clock(c.seconds()));
                let on = cx.app.films.selected() == Some(&key);
                let does = c.problem.as_deref().unwrap_or("Double-click to play it in its film");
                let hit = Row::new(&id, &name).icon(Icon::Clip).note(&long).does(does).selected(on, cx.focused).show(ui);
                if hit.clicked {
                    cx.app.films.pick(Some(key.clone()));
                }
                if hit.opened {
                    ask = Some(Ask::Open(key.clone()));
                }
                if hit.rename {
                    ask = Some(Ask::Name(key.clone()));
                }
                if hit.at.key(ui, K::Delete) {
                    ask = Some(Ask::Remove(BTreeSet::from([key.clone()])));
                }
                if let Some(_menu) = menu::context(ui, &id, &hit.at) {
                    ask = super::command::menu(cx, &key, &Thing::Clip(c.clone(), Some(f.clone()))).or(ask.take());
                }
            }
        }
        self.file(ui, f.path.clone(), &f.root, f.bytes).or(ask)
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
        self.file(ui, s.path.clone(), &s.root, s.bytes).or(ask)
    }

    fn file(&mut self, ui: &Ui, path: PathBuf, root: &std::path::Path, bytes: u64) -> Option<Ask> {
        if !band(ui, &mut self.shut, "captures-file-band", "File", "") {
            return None;
        }
        fact(ui, "captures-name", "Name", "What the file is called", &leaf(&path));
        fact(ui, "captures-folder", "Folder", "The folder of the game that made it", &leaf(root));
        fact(ui, "captures-bytes", "Size", "The room it takes on the disk", &films::size_line(bytes));
        if row(ui, "captures-reveal-file", Icon::FolderOpen, "Show its file", "Shows the file outside Studio", None) {
            return Some(Ask::Reveal(path));
        }
        row(ui, "captures-delete-file", Icon::Delete, "Delete\u{2026}", "The file is gone for good, once you say so", None).then(|| Ask::Remove(BTreeSet::from([Key::from(path)])))
    }

    /// A clip's name and range, which can be changed.
    fn clip(&mut self, cx: &mut Cx<'_, '_>, c: &ClipRow) {
        let ui = cx.ui;
        if !band(ui, &mut self.shut, "captures-clip-band", "Clip", "") {
            return;
        }
        let mut words = self.name.as_ref().filter(|n| n.0.is(&c.root, &c.clip)).map_or_else(|| c.title(), |n| n.1.clone());
        let tip = Tip::new("Name", "What the clip is called here and in Theater");
        let mut typed = false;
        let mut cancelled = false;
        Property { id: "captures-clip-name", tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
            if self.naming.take_if(|key| *key == Key::of_clip(c)).is_some() {
                ui.set_keyboard_focus_here();
            }
            typed = TextField::new("captures-clip-name-field", tip, "Name", w).show(ui, &mut words);
            cancelled = crate::ui::kit::rename::finish(ui, true) == Some(false);
        });
        if cancelled {
            self.name.take_if(|n| n.0.is(&c.root, &c.clip));
        } else if typed {
            self.name = Some((c.clone(), words));
        }
        let tps = f32::from(c.tps.max(1));
        let [from, to] = [c.clip.from_tick, c.clip.to_tick].map(|t| t as f32 / tps);
        let long = c.film_path.as_deref().and_then(|p| cx.app.films.film(p)).map_or(to, |f| f.seconds() as f32);
        let ends = [("captures-clip-from", "Start", "Where in the film it starts", from, [0.0, to]), ("captures-clip-to", "End", "Where in the film it ends", to, [from, long])];
        for (n, (id, name, does, now, between)) in ends.into_iter().enumerate() {
            let tip = Tip::new(name, does);
            let mut set = None;
            let field = format!("{id}-field");
            Property { id, tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
                set = self.draft.number(ui, &field, tip, now, w, |f| f.step(0.1, 2).unit("s").ends(between));
            });
            if let Some(at) = set {
                let at = (f64::from(at) * f64::from(tps)).round() as u64;
                let (a, b) = if n == 0 { (at, c.clip.to_tick) } else { (c.clip.from_tick, at) };
                if let Err(why) = cx.app.films.trim_clip(&c.root, &c.clip, a, b) {
                    cx.app.error(why);
                }
            }
        }
        fact(ui, "captures-clip-long", "Length", "How long it plays", &films::clock(c.seconds()));
    }

    /// Gives a clip the name that was typed, once its field is left.
    fn settle(&mut self, app: &mut App, ui: &Ui) {
        if ui.is_any_item_active() {
            return;
        }
        let Some((clip, words)) = self.name.take() else { return };
        if words.trim() != clip.title()
            && let Err(why) = app.films.rename_clip(&clip.root, &clip.clip, &words)
        {
            app.error(why);
        }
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
            said(ui, Level::Warning, &note);
        }
        let Some(path) = cx.app.films.player.last_shot.clone() else { return };
        if row(ui, "captures-last", Icon::Picture, "The picture just taken", "Opens it", None) {
            *ask = Some(Ask::Open(Key::from(path)));
        }
    }

    /// The others, in the library's order, beside the one that is open.
    pub(super) fn list(&mut self, cx: &mut Cx<'_, '_>, keys: &[Key], open: Option<&Thing>) -> Option<Ask> {
        let (ui, room) = (cx.ui, cx.room);
        let here = open.and_then(Thing::path).map(|p| Key::File(p.to_owned()));
        let mut ask = None;
        scroll(ui, "##captures-list", room, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            if keys.is_empty() {
                words_in(ui, "Nothing here fits what All captures is narrowed to.");
                return;
            }
            let [x, y] = ui.cursor_screen_pos();
            let w = ui.content_region_avail()[0];
            if std::mem::take(&mut self.go)
                && let Some(n) = keys.iter().position(|k| Some(k) == here.as_ref())
            {
                ui.set_scroll_y((n as f32 * PICTURE_ROW - (room[1] - PICTURE_ROW) * 0.5).max(0.0));
            }
            let above = ((ui.window_pos()[1] - y) / PICTURE_ROW).max(0.0) as usize;
            let seen = (room[1] / PICTURE_ROW) as usize + 3;
            for (n, key) in keys.iter().enumerate().skip(above.saturating_sub(1)).take(seen + 1) {
                let Some(thing) = Thing::at(cx.app, key) else { continue };
                let (id, name, line) = (format!("captures-near-{n}"), thing.name(cx.app), thing.line(cx.app, false));
                let picture = thing.picture(cx).map(|p| p.0);
                ui.set_cursor_screen_pos([x, y + n as f32 * PICTURE_ROW]);
                let selected = Some(key) == here.as_ref() || cx.app.films.selected() == Some(key);
                let card = Card { id: &id, tip: Tip::new(&name, "Opens it, and starts nothing").note(&line), note: &line, picture, icon: thing.icon(), selected, off: None };
                let on = card.row(ui, w);
                if on.clicked {
                    ask = match &thing {
                        Thing::Film(f) => Some(Ask::Show(f.path.clone())),
                        Thing::Shot(_) => Some(Ask::Open(key.clone())),
                        Thing::Clip(c, _) => c.film_path.clone().map(Ask::Show),
                    };
                }
                if let Some(_menu) = menu::context(ui, &id, &on) {
                    ask = super::command::menu(cx, key, &thing).or(ask.take());
                }
            }
            end_at(ui, [x, y + keys.len() as f32 * PICTURE_ROW]);
        });
        ask
    }
}

/// Something to do, as a row of the pane.
fn row(ui: &Ui, id: &str, icon: Icon, words: &str, does: &str, off: Option<&str>) -> bool {
    Row::new(id, words).icon(icon).does(does).off(off).show(ui).clicked
}

/// Words that stand out, in the pane's edges.
fn said(ui: &Ui, level: Level, words: &str) {
    let [x, y] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
    feedback::explain(ui, level, words, ui.content_region_avail()[0] - space::EDGE);
    end_at(ui, [x, ui.cursor_screen_pos()[1] + space::ICON]);
}
