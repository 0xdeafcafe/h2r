//! Before and after of the thing in front: the game's own beside the
//! package's, and its values, each with its own way back.

use super::parts::Pack;
use crate::app::App;
use crate::app::past::{Drawing, Kind, Sides, Thing};
use crate::app::shell::{Doc, Page};
use crate::ui::kit::bar;
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tokens::{size, space};
use crate::ui::map_list::MapListUi;
use crate::ui::screens::history::icon;
use crate::ui::screens::history::seen::{Names, Seen, has_picture};
use crate::ui::shell::Cx;

mod model;

const NAMES: Names<'static> = Names { sides: ["Halo 2", "The package"], missing: ["Halo 2 has none of its own", "The package takes it out"] };
/// From this width on the values stand beside the picture, and how much of
/// it they take there.
const WIDE: f32 = 760.0;
const VALUES: f32 = 0.38;

#[derive(Default)]
pub(super) struct Compare {
    /// The thing the rest is of.
    of: String,
    seen: Seen,
    model: model::Model,
    view: model::View,
    model_active: bool,
    model_available: bool,
    model_error: Option<(u64, &'static str)>,
}

/// The thing in front.
fn front(app: &App) -> Option<Thing> {
    Some(app.past.holds.things().get(app.changes_front()?)?.thing.clone())
}

impl Compare {
    pub(super) fn toggle_texture(&mut self) {
        if self.model_available {
            self.view = if self.model_active { model::View::Texture } else { model::View::Model };
        }
    }

    /// The line between before and after, moved by a key.
    pub(super) fn nudge(&mut self, by: f32) {
        if self.model_active {
            self.model.nudge(by);
        } else {
            self.seen.nudge(by);
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, pictures: &mut MapListUi, pack: &Pack) {
        let ui = cx.ui;
        let Some(mut thing) = front(cx.app) else {
            self.model.reset(cx.gpu);
            self.model_active = false;
            self.model_available = false;
            feedback::empty(ui, "changes-none-picked", Icon::Picture, "Pick a card", "It is shown here as Halo 2 has it, and as the package makes it", None, cx.room);
            return;
        };
        let of = format!("{}/{}", pack.id, thing.id);
        if self.of != of {
            self.model.reset(cx.gpu);
            *self = Self { of, ..Self::default() };
        }
        let is_texture = thing.kind == Kind::Texture && cx.page == Page::Doc(Doc::Package);
        let texture = if is_texture { cx.app.holds_texture(&thing) } else { None };
        let mut names = NAMES;
        if let Some((_, texture)) = &texture {
            if texture.flat != Sides::None {
                thing.sides = texture.flat.clone();
            }
            names = Names {
                sides: ["Without this package", if texture.source { "Saved texture" } else { &pack.name }],
                missing: [texture.missing_before, "The package has no picture to show"],
            };
        }
        let off = if let Some((generation, texture)) = &texture {
            texture.model.as_ref().err().copied().or_else(|| {
                self.model_error.filter(|(was, _)| was == generation).map(|(_, why)| why)
            })
        } else {
            Some("Reading the texture comparison…")
        };
        let [x, y] = ui.cursor_screen_pos();
        let [w, h] = [(cx.room[0] - 2.0 * space::edge()).max(1.0), cx.room[1]];
        ui.set_cursor_screen_pos([x + space::edge(), y]);
        let page = &mut cx.app.past.page;
        let switch = if is_texture { model::View::width(ui) } else { 0.0 };
        bar::tools(ui, "changes-ways", w, switch, |end, _| match end {
            bar::End::Left if is_texture && self.view.model(off) => self.model.tools(ui, page),
            bar::End::Left => self.seen.ways(ui, page, &thing),
            bar::End::Right if is_texture => self.view.switch(ui, off),
            bar::End::Right => {}
        });
        let mut at = [x + space::edge(), y + size::toolbar()];
        let mut off = off;
        let mut drawn = None;
        if self.view.model(off)
            && let Some((generation, texture)) = &texture
            && let Ok(model) = &texture.model
        {
            match self.model.prepare(cx.gpu, *generation, |device, queue| model.draw(device, queue)) {
                Ok(pictures) => drawn = Some((model.name.as_str(), pictures)),
                Err(why) => {
                    off = Some(why);
                    self.model_error = Some((*generation, why));
                }
            }
        }
        self.model_active = drawn.is_some();
        self.model_available = is_texture && off.is_none();
        let note = if is_texture { off.or(drawn.as_ref().map(|(name, _)| *name)) } else { None };
        if let Some(note) = note {
            ui.set_cursor_screen_pos(at);
            feedback::message(ui, feedback::Level::Info, note, w);
            at[1] += size::row();
        }
        let room = [w, (y + h - at[1] - space::edge()).max(1.0)];
        if drawn.is_none() && !has_picture(&thing) {
            if is_texture && thing.values.is_empty() {
                ui.set_cursor_screen_pos(at);
                feedback::empty(ui, "changes-texture-empty", Icon::Picture, "No texture picture", "The texture is shown here when its image is available", None, room);
                return;
            }
            return self.values(cx, &thing, at, room);
        }
        let aside = w >= WIDE && !thing.values.is_empty();
        let under = if aside { 0.0 } else { self.seen.values_height(&thing, w, room[1]) };
        let picture = if aside { [(w * (1.0 - VALUES)).floor(), room[1]] } else { [w, (room[1] - under).max(60.0)] };
        ui.set_cursor_screen_pos(at);
        if let Some((name, images)) = drawn {
            self.model.draw(ui, cx.app.past.page.way, name, names.sides, images, picture);
        } else if thing.sides == Sides::None && thing.drawing == Drawing::Coming {
            feedback::empty(ui, "changes-drawing", icon(thing.kind), "Drawing it before and after\u{2026}", "The first one takes longest", None, picture);
        } else if let Some(play) = self.seen.compare(cx, pictures, &format!("changes-front/{}", thing.id), &thing, names, picture)
            && let Err(why) = cx.app.holds_play(play)
        {
            cx.app.error(why);
        }
        if aside {
            let left = picture[0] + 2.0 * space::edge();
            self.values(cx, &thing, [at[0] + left, y], [w - left, h - space::edge()]);
        } else if under > 0.0 {
            self.values(cx, &thing, [at[0], at[1] + picture[1]], [w, under]);
        }
    }

    /// The values over `room` from `at`. One that is pressed is the game's
    /// own again.
    fn values(&mut self, cx: &mut Cx<'_, '_>, thing: &Thing, at: [f32; 2], room: [f32; 2]) {
        cx.ui.set_cursor_screen_pos(at);
        let back = self.seen.values(cx.ui, thing, room, Some(usize::MAX));
        if let Some(value) = back.and_then(|n| thing.values.get(n))
            && let Err(why) = cx.app.holds_undo(&value.id)
        {
            cx.app.error(why);
        }
    }
}
