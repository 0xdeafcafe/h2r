//! What can be done to a film, a screenshot or a clip, from its menu, a
//! key or the Properties pane, and the questions asked before it is.

use std::collections::BTreeSet;
use std::path::PathBuf;

use dear_imgui_rs::Ui;

use super::Captures;
use super::parts::{Thing, counted, leaf};
use crate::app::films::Key;
use crate::app::{Action, App};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::end_at;
use crate::ui::kit::words::paragraph;
use crate::ui::shell::Cx;

const STOP: &str = "Stop the running game?###captures-stop-game";
const DELETE: &str = "Delete###captures-delete";

/// What a part of the page asks the page for.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Ask {
    /// Watch a film, look at a screenshot, play a clip.
    Open(Key),
    /// A film's page, with nothing started.
    Show(PathBuf),
    /// Keep a clip selected on its own film without starting playback.
    InspectClip(Key),
    /// Open the level where a screenshot was taken.
    Level(PathBuf),
    Remove(BTreeSet<Key>),
    /// Its file, outside Studio.
    Reveal(PathBuf),
    /// The name of the clip picked.
    Name(Key),
}

/// The menu of one of them. More may be picked than the one it is on.
pub(super) fn menu(cx: &mut Cx<'_, '_>, key: &Key, thing: &Thing) -> Option<Ask> {
    let ui = cx.ui;
    let mut ask = None;
    let wrong = thing.wrong();
    let (words, icon, does) = match thing {
        Thing::Film(_) => ("Watch", Icon::Play, "Starts it in the game, on its own level"),
        Thing::Shot(_) => ("Open", Icon::Picture, "Shows it large"),
        Thing::Clip(..) => ("Play", Icon::Play, "Plays it in its film, and stops at its end"),
    };
    if MenuRow::new("captures-open", words).icon(icon).does(does).key(Bound::Own("Return")).off(wrong).show(ui) {
        ask = Some(Ask::Open(key.clone()));
    }
    let film = match thing {
        Thing::Shot(s) => s.meta.film.as_ref().map(PathBuf::from).filter(|p| cx.app.films.film(p).is_some()),
        _ => thing.path().map(PathBuf::from),
    };
    let gone = film.is_none().then_some("Its film is not here");
    let film_words = if matches!(thing, Thing::Film(_)) { "Open without playing" } else { "Open its film" };
    if MenuRow::new("captures-film", film_words).icon(Icon::Film).does("Shows its timeline, its clips and who played").off(gone).show(ui) {
        ask = film.map(|path| match thing {
            Thing::Clip(..) => Ask::InspectClip(key.clone()),
            _ => Ask::Show(path),
        });
    }
    if let Thing::Shot(s) = thing {
        let off = (!s.placeable()).then_some(NOWHERE);
        if MenuRow::new("captures-level", "Open the level here").icon(Icon::Level).does("Stands where the picture was taken").off(off).show(ui) {
            ask = Some(Ask::Level(s.path.clone()));
        }
    }
    menu::rule(ui);
    if matches!(thing, Thing::Clip(..)) && MenuRow::new("captures-rename", "Rename").icon(Icon::Label).does("Goes to its name in Properties").key(Bound::Own("F2")).show(ui) {
        ask = Some(Ask::Name(key.clone()));
    }
    if let Some(path) = thing.path()
        && MenuRow::new("captures-reveal", "Show its file").icon(Icon::FolderOpen).does("Shows the file outside Studio").show(ui)
    {
        ask = Some(Ask::Reveal(path.to_owned()));
    }
    let picked = cx.app.films.picked();
    let all = if picked.contains(key) { picked.clone() } else { BTreeSet::from([key.clone()]) };
    let words = if all.len() > 1 { format!("Delete {}", all.len()) } else { "Delete".to_owned() };
    if MenuRow::new("captures-delete", &words).icon(Icon::Delete).does("Files are gone for good. A clip can be put back with Undo").key(Bound::Own("Delete")).danger().show(ui) {
        ask = Some(Ask::Remove(all));
    }
    ask
}

pub(super) const NOWHERE: &str = "The picture does not say its level and where it was taken";
pub(super) const NOT_PLAYING: &str = "Watch the film first";

/// What the owner is asked before files are deleted.
#[derive(Debug)]
pub(super) struct Going {
    keys: BTreeSet<Key>,
    /// It is still to be asked.
    ask: bool,
}

/// `Delete Lockout, 3 Dec 2026, 10:11?`, or how many of each.
fn question(app: &App, keys: &BTreeSet<Key>) -> String {
    let things: Vec<Thing> = keys.iter().filter_map(|k| Thing::at(app, k)).collect();
    let what = match &things[..] {
        [one] => format!("{} ({})", one.name(app), one.path().map(leaf).unwrap_or_default()),
        many => {
            let count = |of: fn(&Thing) -> bool| many.iter().filter(|t| of(t)).count();
            let counts = [
                (count(|t| matches!(t, Thing::Film(_))), "film"),
                (count(|t| matches!(t, Thing::Shot(_))), "screenshot"),
                (count(|t| matches!(t, Thing::Clip(..))), "clip"),
            ];
            counts.into_iter().filter(|c| c.0 > 0).map(|(n, of)| counted(n, of)).collect::<Vec<_>>().join(" and ")
        }
    };
    let stats = if things.iter().any(|t| matches!(t, Thing::Film(_))) { " A film's stats go with it." } else { "" };
    format!("Delete {what}?{stats} This can't be undone.")
}

impl Captures {
    pub(super) fn answer(&mut self, cx: &mut Cx<'_, '_>, ask: Ask) {
        match ask {
            Ask::Open(key) => match Thing::at(cx.app, &key) {
                Some(Thing::Film(f)) => cx.actions.push(Action::OpenFilm(f.path)),
                Some(Thing::Shot(s)) => cx.actions.push(Action::OpenShot(s.path)),
                Some(Thing::Clip(c, _)) => {
                    if let Err(why) = cx.app.open_clip(&c) {
                        cx.app.error(why);
                    }
                }
                None => {}
            },
            Ask::Show(path) => cx.app.show_film(&path),
            Ask::InspectClip(key) => {
                if let Some(path) = cx.app.films.clip_at(&key).and_then(|clip| clip.film_path.clone()) {
                    if self.at != super::At::Film(path.clone()) {
                        cx.app.show_film(&path);
                    }
                    cx.app.films.pick(Some(key));
                    cx.show_pane(super::PROPERTIES);
                } else {
                    cx.app.films.notice = Some("This clip's film is missing".into());
                }
            }
            Ask::Level(path) => {
                let meta = cx.app.films.shot(&path).map(|s| s.meta.clone()).unwrap_or_default();
                if let (Some(map), Some(pose)) = (meta.map, meta.camera) {
                    cx.app.open_level_at(&map, pose);
                }
            }
            Ask::Reveal(path) => cx.actions.push(Action::RevealPath(path.display().to_string())),
            Ask::Name(key) => {
                cx.app.films.pick(Some(key.clone()));
                self.side.rename(key);
                cx.show_pane(super::PROPERTIES);
            }
            Ask::Remove(keys) if keys.iter().any(|k| k.file().is_some()) => self.going = Some(Going { keys, ask: true }),
            Ask::Remove(keys) => self.remove(cx, &keys),
        }
    }

    fn remove(&mut self, cx: &mut Cx<'_, '_>, keys: &BTreeSet<Key>) {
        // The page of a screenshot goes on to the one beside it.
        let next = match &self.at {
            super::At::Shot(path) if keys.contains(&Key::File(path.clone())) => {
                let (before, after) = cx.app.films.shot_neighbours(path);
                Some(after.or(before).map_or(Action::OpenFilms, Action::OpenShot))
            }
            super::At::Film(path) if keys.contains(&Key::File(path.clone())) => Some(Action::OpenFilms),
            _ => None,
        };
        match cx.app.films.delete_all(keys) {
            Ok(_) => {
                let clips = keys.iter().all(|k| k.file().is_none());
                let back = if clips { ". Undo puts it back" } else { "" };
                cx.app.films.notice = Some(format!("Deleted {}{back}", if keys.len() == 1 { "it".into() } else { format!("all {}", keys.len()) }));
                cx.actions.extend(next);
            }
            Err(why) => cx.app.error(why),
        }
    }

    /// The questions, over whichever of its pages is in front.
    pub(super) fn questions(&mut self, cx: &mut Cx<'_, '_>) {
        self.stopping(cx);
        self.deleting(cx);
    }

    /// A film stops the game that runs, once it is said so.
    fn stopping(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some((path, session)) = cx.app.films.confirm_watch.clone() else {
            self.asked = None;
            return;
        };
        if self.asked.as_ref() != Some(&path) {
            self.asked = Some(path.clone());
            ui.open_popup(STOP);
        }
        let mut answer = Some(false);
        if let Some(_dialog) = crate::ui::kit::dialog::auto_dialog(ui, STOP, None) {
            let w = crate::ui::kit::dialog::dialog_width(ui, size::FORM_W);
            let words = format!("The game plays {}, so the one that runs now stops. Where you are in it is lost.", leaf(&path));
            paragraph(ui, &words, t::TEXT, w);
            space_below(ui);
            answer = menu::dialog_foot(ui, "captures-stop", "Stop it and watch", true, None);
            if answer.is_some() {
                ui.close_current_popup();
            }
        }
        match answer {
            Some(true) => cx.app.request_film(&path, Some(session)),
            Some(false) => {
                cx.app.films.confirm_watch = None;
                cx.app.films.pending_clip = None;
            }
            None => return,
        }
        self.asked = None;
    }

    fn deleting(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(going) = &mut self.going else { return };
        if std::mem::take(&mut going.ask) {
            ui.open_popup(DELETE);
        }
        let mut answer = Some(false);
        if let Some(_dialog) = crate::ui::kit::dialog::auto_dialog(ui, DELETE, None) {
            paragraph(ui, &question(cx.app, &going.keys), t::TEXT, crate::ui::kit::dialog::dialog_width(ui, size::FORM_W));
            space_below(ui);
            answer = menu::dialog_foot(ui, "captures-delete", "Delete", true, None);
            if answer.is_some() {
                ui.close_current_popup();
            }
        }
        let Some(yes) = answer else { return };
        if let Some(going) = self.going.take()
            && yes
        {
            self.remove(cx, &going.keys);
        }
    }
}

fn space_below(ui: &Ui) {
    let [x, y] = ui.cursor_screen_pos();
    end_at(ui, [x, y + space::WORD]);
}
