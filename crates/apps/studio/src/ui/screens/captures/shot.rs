//! A screenshot, as large as there is room for or at its own size.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use dear_imgui_rs::{Key as K, MouseButton};

use super::command::{Ask, NOWHERE};
use super::parts::{Thing, WHOLE, leaf};
use super::pressed;
use crate::app::Action;
use crate::app::films::{Key, ShotRow};
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::easel::{Easel, View};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::shell::{Cell, Cx};

#[derive(Default)]
pub(super) struct Shot {
    /// The screenshot the view is of, whose whole picture is on the GPU.
    of: PathBuf,
    view: View,
}

impl Shot {
    /// One whole picture is on the GPU at a time.
    pub(super) fn follow(&mut self, cx: &mut Cx<'_, '_>, path: Option<&Path>) {
        let path = path.unwrap_or(Path::new(""));
        if self.of != path {
            if !self.of.as_os_str().is_empty() {
                cx.studio.map_list.forget(cx.gpu, WHOLE);
            }
            *self = Self { of: path.to_owned(), view: View::default() };
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, s: &ShotRow) {
        let ui = cx.ui;
        let whole = cx.app.films.pictures.get(&s.path, false).cloned();
        if let Some(Err(why)) = &whole {
            feedback::empty(ui, "captures-unread", Icon::Warning, "The picture can't be read", why, None, cx.room);
            return;
        }
        let picture = match whole {
            Some(Ok(p)) => cx.studio.map_list.picture(cx.gpu, &format!("{WHOLE}{}", s.path.display()), &p),
            // Its small one until it is read.
            _ => Thing::Shot(s.clone()).picture(cx).map(|p| p.0),
        };
        let easel = Easel {
            id: "captures-shot",
            tip: Tip::new("The screenshot", "Drag to move it, scroll to go nearer"),
            picture,
            size: [s.width.max(1), s.height.max(1)],
            around: false,
            grid: None,
        };
        let hit = easel.show(ui, cx.room, &mut self.view, |_| Vec::new());
        if hit.touch.held && !hit.moving {
            self.view.slide(ui.io().mouse_delta());
        }
        if hit.touch.hovered && ui.is_mouse_double_clicked(MouseButton::Left) {
            if self.view.zoom() == 1.0 { self.view.fit() } else { self.view.full() }
        }
    }

    fn beside(&self, cx: &mut Cx<'_, '_>, s: &ShotRow, on: bool) {
        let (before, after) = cx.app.films.shot_neighbours(&s.path);
        let to = if on { after } else { before };
        cx.actions.extend(to.map(Action::OpenShot));
    }

    pub(super) fn press(&mut self, cx: &mut Cx<'_, '_>, s: &ShotRow) -> Option<Ask> {
        let ui = cx.ui;
        let io = ui.io();
        if io.key_super() || io.key_ctrl() {
            return None;
        }
        for (keys, on) in [([K::LeftArrow, K::Comma], false), ([K::RightArrow, K::Period], true)] {
            if keys.into_iter().any(|k| ui.is_key_pressed(k)) {
                self.beside(cx, s, on);
            }
        }
        if pressed(ui, K::F) {
            self.view.fit();
        }
        if pressed(ui, K::Key0) {
            self.view.full();
        }
        for (key, nearer) in [(K::Minus, false), (K::Equal, true)] {
            if ui.is_key_pressed(key) {
                self.view.step(nearer);
            }
        }
        (pressed(ui, K::Delete) || pressed(ui, K::Backspace)).then(|| Ask::Remove(BTreeSet::from([Key::from(s.path.clone())])))
    }

    pub(super) fn tools(&mut self, cx: &mut Cx<'_, '_>, s: &ShotRow) -> Option<Ask> {
        let ui = cx.ui;
        let mut ask = None;
        let right = 2.0 * size::TOOL + bar::NEXT;
        bar::tools(ui, "captures-shot-more", cx.room[0], right, |end, _| match end {
            bar::End::Left => {
                if Tool::new("captures-all", Icon::Back, "All captures", "Goes back to every film, screenshot and clip").show(ui) {
                    cx.actions.push(Action::OpenFilms);
                }
                bar::gap(ui);
                let (before, after) = cx.app.films.shot_neighbours(&s.path);
                let first = before.is_none().then_some("It is the first one");
                if Tool::new("captures-before", Icon::ToStart, "The one before", "In the order the captures stand in").key(Bound::Panel("The capture before")).off(first).show(ui) {
                    self.beside(cx, s, false);
                }
                bar::next(ui);
                let last = after.is_none().then_some("It is the last one");
                if Tool::new("captures-after", Icon::ToEnd, "The one after", "In the order the captures stand in").key(Bound::Panel("The capture after")).off(last).show(ui) {
                    self.beside(cx, s, true);
                }
                bar::gap(ui);
                let off = (!s.placeable()).then_some(NOWHERE);
                if Tool::new("captures-level-here", Icon::Level, "Open the level here", "Stands where the picture was taken").off(off).show(ui) {
                    ask = Some(Ask::Level(s.path.clone()));
                }
                bar::next(ui);
                if Tool::new("captures-file", Icon::FolderOpen, "Show its file", "Shows the file outside Studio").show(ui) {
                    ask = Some(Ask::Reveal(s.path.clone()));
                }
            }
            bar::End::Right => {
                if Tool::new("captures-fit", Icon::Fit, "All of it", "Puts the whole picture in sight").key(Bound::Panel("The whole picture in sight")).show(ui) {
                    self.view.fit();
                }
                bar::next(ui);
                if Tool::new("captures-own", Icon::Scale, "Its own size", "A pixel of the picture is a point of the window").key(Bound::Panel("The picture at its own size")).show(ui) {
                    self.view.full();
                }
            }
        });
        ask
    }

    pub(super) fn cells(&self, s: &ShotRow) -> Vec<Cell> {
        vec![
            Cell { id: "pixels", words: format!("{} \u{d7} {}", s.width, s.height), does: "The size of the picture", acts: false },
            Cell { id: "zoom", words: format!("{:.0}%", self.view.zoom() * 100.0), does: "How near it is. Press for all of it", acts: true },
        ]
    }

    pub(super) fn fit(&mut self) {
        self.view.fit();
    }

    pub(super) fn hint(&self) -> String {
        format!("{}. The arrows go to the ones beside it", leaf(&self.of))
    }
}
