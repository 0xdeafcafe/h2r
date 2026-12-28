//! The captures beside an open film or screenshot.

use std::collections::BTreeSet;
use std::hash::{DefaultHasher, Hash, Hasher};

use dear_imgui_rs::{Key as K, ListClipper, MouseButton};

use super::super::parts::Thing;
use super::super::{Ask, FIND, command, pressed};
use crate::app::Action;
use crate::app::films::{Films, Item, Key, Kind, local_time};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::touch::{end_at, scroll, tight};
use crate::ui::kit::{focus, form, keys, menu, pane};
use crate::ui::screens::model::parts::words_in;
use crate::ui::shell::Cx;

const LIST: &str = "##captures-list";
const FIND_ID: &str = "captures-near-find";
const REFRESH: &str = "captures-near-refresh";
const ROW_PITCH: f32 = 22.0;
const HEADS: [(&str, Kind); 3] = [
    ("captures-near-films", Kind::Films),
    ("captures-near-shots", Kind::Shots),
    ("captures-near-clips", Kind::Clips),
];

#[derive(Default)]
pub(super) struct Nearby {
    search: String,
    folded: [bool; HEADS.len()],
    ringed: Option<Key>,
    focus: Option<Key>,
    mounted: bool,
}

impl Nearby {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, open: Option<&Thing>, go: &mut bool) -> Option<Ask> {
        let ui = cx.ui;
        let [wide, high] = cx.room;
        let top = ui.cursor_screen_pos()[1];
        bar::pane_tools(ui, wide, size::TOOL, |end| match end {
            bar::End::Left => {
                if Button::new("captures-all", "All captures", "Goes back to the full gallery and its filters")
                    .icon(Icon::Back).key(Bound::Focused("Return")).show(ui)
                {
                    cx.actions.push(Action::OpenFilms);
                }
            }
            bar::End::Right => {
                let reading = cx.app.films.scanning().then_some("Studio is reading the capture folders");
                if Tool::new(REFRESH, Icon::Refresh, "Refresh", "Reads every folder of films and screenshots again")
                    .key(Bound::Focused("Return")).off(reading).show(ui)
                {
                    let root = cx.app.data_root();
                    cx.app.films.rescan(&root);
                }
            }
        });
        let mut changed = false;
        pane::inset(ui, wide, |width| {
            let tip = Tip::new(FIND, "By level, player, game type, variant, date, file or clip");
            changed = search(ui, FIND_ID, tip, FIND, &mut self.search, width);
        });

        let here = open.map(|thing| match thing {
            Thing::Film(film) => Key::File(film.path.clone()),
            Thing::Shot(shot) => Key::File(shot.path.clone()),
            Thing::Clip(clip, _) => Key::of_clip(clip),
        });
        let groups = self.groups(&mut cx.app.films);
        let first = !std::mem::replace(&mut self.mounted, true);
        let follow = (*go || first).then(|| cx.app.films.selected().or(here.as_ref())).flatten().cloned();
        // A first visit can arrive before the first scan has finished.
        *go = cx.app.films.scanning()
            && follow.as_ref().is_some_and(|key| groups.iter().all(|group| !group.contains(key)));
        let rest = (top + high - ui.cursor_screen_pos()[1]).max(1.0);
        let mut ask = None;
        let mut ringed = None;
        scroll(ui, LIST, [wide, rest], || tight(ui, || {
            if changed {
                ui.set_scroll_y(0.0);
            }
            if groups.iter().all(Vec::is_empty) {
                let words = if !self.search.trim().is_empty() {
                    "No captures match this search."
                } else if cx.app.films.scanning() {
                    "Reading your captures."
                } else {
                    "There are no captures yet."
                };
                words_in(ui, words);
            }
            for (n, ((id, kind), keys)) in HEADS.into_iter().zip(&groups).enumerate() {
                if keys.is_empty() {
                    continue;
                }
                if follow.as_ref().is_some_and(|key| keys.contains(key)) {
                    self.folded[n] = false;
                }
                let mut expanded = !self.folded[n];
                form::band(ui, id, kind.name(), &keys.len().to_string(), &mut expanded);
                self.folded[n] = !expanded;
                if expanded {
                    let mut clip = ListClipper::new(keys.len()).items_height(row_pitch()).begin(ui);
                    for key in [follow.as_ref(), self.focus.as_ref(), self.ringed.as_ref()].into_iter().flatten() {
                        if let Some(at) = keys.iter().position(|k| k == key) {
                            clip.include_item_by_index(at);
                        }
                    }
                    for at in clip.iter() {
                        let key = &keys[at];
                        if let Some(thing) = Thing::at(cx.app, key) {
                            if let Some(new) = self.row(cx, key, &thing, here.as_ref(), follow.as_ref(), &mut ringed) {
                                ask = Some(new);
                            }
                        }
                    }
                }
            }
        }));
        self.focus = None;
        if ask.is_none() && cx.focused && let Some(key) = &ringed {
            let shown: Vec<_> = groups.iter().zip(self.folded).filter(|(_, folded)| !folded)
                .flat_map(|(keys, _)| keys).collect();
            if let Some(at) = shown.iter().position(|shown| *shown == key)
                && let Some(to) = crate::ui::interact::list_step(ui, Some(at), shown.len(), (rest / row_pitch()) as usize)
                && to != at
            {
                let key = shown[to].clone();
                cx.app.films.pick(Some(key.clone()));
                self.focus = Some(key);
                keys::take();
                crate::perf::keep_drawing("focus capture row");
            }
        }
        self.ringed = ringed;
        ask
    }

    /// Run the library's query over each kind, then restore its controls.
    /// `All` in the library contains films and screenshots. Clips have their own view.
    fn groups(&mut self, films: &mut Films) -> [Vec<Key>; HEADS.len()] {
        let kind = std::mem::replace(&mut films.kind, Kind::All);
        let only = std::mem::take(&mut films.only);
        std::mem::swap(&mut films.search, &mut self.search);
        let (mut video, mut shots) = (Vec::new(), Vec::new());
        for item in films.items() {
            match item {
                Item::Film(_) => video.push(item.key()),
                Item::Shot(_) => shots.push(item.key()),
                Item::Clip(..) => {}
            }
        }
        films.kind = Kind::Clips;
        let clips = films.items().iter().map(Item::key).collect();
        films.kind = kind;
        films.only = only;
        std::mem::swap(&mut films.search, &mut self.search);
        [video, shots, clips]
    }

    fn row(
        &self, cx: &mut Cx<'_, '_>, key: &Key, thing: &Thing, here: Option<&Key>, follow: Option<&Key>, ringed: &mut Option<Key>,
    ) -> Option<Ask> {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let pitch = row_pitch();
        let visible = ui.is_rect_visible_with_size([ui.content_region_avail()[0], pitch]);
        let picture = visible.then(|| thing.picture(cx)).flatten().map(|p| p.0);
        let (id, name, note) = (row_id(key), thing.name(cx.app), note(thing));
        let selected = cx.app.films.is_picked(key) || (cx.app.films.selected().is_none() && here == Some(key));
        let move_focus = cx.focused && self.focus.as_ref() == Some(key);
        if move_focus {
            ui.set_keyboard_focus_here();
        }
        let hit = Row::new(&id, &name)
            .list().icon(thing.icon()).picture(picture).note(&note).selected(selected, cx.focused)
            .does(thing.wrong().unwrap_or("Return opens it. Double-click to play a film or clip.")).show(ui);
        focus::row(ui);
        if (follow == Some(key) || move_focus) && !visible {
            ui.set_scroll_here_y(0.5);
        }
        end_at(ui, [x, y + pitch]);

        let on = hit.at;
        let owns = focus::owns(ui, on.id);
        if owns {
            *ringed = Some(key.clone());
        }
        let io = ui.io();
        let keyed = owns && !io.key_alt() && !io.key_ctrl() && !io.key_super()
            && !crate::ui::interact::text_active(ui);
        let clicked = hit.clicked && on.hovered && ui.is_mouse_released(MouseButton::Left);
        if hit.clicked || (keyed && pressed(ui, K::Space))
            || (on.focused && self.focus.is_none() && self.ringed.as_ref() != Some(key))
            || (on.asks_menu(ui) && !selected)
        {
            cx.app.films.pick(Some(key.clone()));
        }
        if let Some(_menu) = menu::context(ui, &id, &on) {
            return command::menu(cx, key, thing);
        }
        if hit.rename && matches!(thing, Thing::Clip(..)) {
            return Some(Ask::Name(key.clone()));
        }
        if keyed && (pressed(ui, K::Delete) || pressed(ui, K::Backspace)) {
            return Some(Ask::Remove(BTreeSet::from([key.clone()])));
        }
        let double = on.hovered && ui.is_mouse_double_clicked(MouseButton::Left);
        if double && thing.wrong().is_none() {
            return Some(Ask::Open(key.clone()));
        }
        if clicked || (keyed && (pressed(ui, K::Enter) || pressed(ui, K::KeypadEnter))) {
            return Some(match thing {
                Thing::Film(film) => Ask::Show(film.path.clone()),
                Thing::Shot(_) => Ask::Open(key.clone()),
                Thing::Clip(..) => Ask::InspectClip(key.clone()),
            });
        }
        None
    }
}

fn row_pitch() -> f32 {
    ROW_PITCH.max(size::row())
}

fn note(thing: &Thing) -> String {
    match thing {
        Thing::Shot(shot) if shot.taken_ms == 0 => "Time unknown".into(),
        Thing::Shot(shot) => {
            let (.., hour, minute) = local_time(shot.taken_ms);
            format!("{hour:02}:{minute:02}")
        }
        _ => thing.tag(),
    }
}

/// The same ID when a row moves, its group folds, or its title changes.
fn row_id(key: &Key) -> String {
    let mut hash = DefaultHasher::new();
    std::mem::discriminant(key).hash(&mut hash);
    match key {
        Key::File(path) => path.hash(&mut hash),
        Key::Clip { root, film, from, to } => (root, film, from, to).hash(&mut hash),
    }
    format!("captures-near-{:016x}", hash.finish())
}

#[cfg(test)]
mod tests;
