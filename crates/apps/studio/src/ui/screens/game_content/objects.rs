//! Objects in the open level. Only the preview camera is local to this
//! view. Choosing a placement does not change the editor selection.
use super::preview::Preview;
use crate::app::game_setup::{MatchView, objects::{self, Object}};
use crate::app::{Action, App, Doc};
use crate::ui::kit::{arena::{Arena, Frame, Pin}, bar, button::Tool, feedback, field, icon::Icon, menu::{self, MenuRow}, row::{self, Row}, tips::Tip, tokens::{size, space}, touch::scroll};
use crate::ui::screens::parts::{button, fact, words_in};
use crate::ui::kit::button::Button;
use crate::ui::shell::Cx;
use scenario_edit::geometry::{Camera, Bounds};
use map::TagId;

#[derive(Default)]
pub(super) struct Objects {
    rev: Option<String>,
    rows: Vec<Object>,
    preview: Preview,
    scene: MatchView,
    camera: Camera,
    framed: Option<(TagId, usize)>,
    reveal: bool,
}

pub(super) fn showing(app: &App) -> bool {
    app.game_setup.objects.show.unwrap_or_else(|| app.shown_map_name().is_some() && app.game_setup.content_origin.is_none())
}

fn matches(row: &Object, query: &str) -> bool {
    query.split_whitespace().all(|word| row.name.to_lowercase().contains(word)
        || row.group.to_lowercase().contains(word) || row.path.to_lowercase().contains(word))
}

fn locate(cx: &mut Cx<'_, '_>, p: &objects::Place) {
    cx.actions.extend([Action::Go(crate::app::shell::Dest::Key("world".into())), Action::Select(Some((p.kind, p.index))), Action::FocusSelected]);
}

fn edit(cx: &mut Cx<'_, '_>, id: TagId) {
    cx.actions.push(Action::OpenDoc(Doc::Tag(id)));
}

impl Objects {
    pub(super) fn refresh(&mut self, cx: &mut Cx<'_, '_>) {
        let rev = objects::revision(cx.app);
        if self.rev.as_ref() != Some(&rev) {
            self.preview.reset(cx);
            self.scene.close(cx.gpu);
            self.rows = objects::catalogue(cx.app);
            self.framed = None;
            self.rev = Some(rev);
            self.reveal = true;
        }
        let pick = &mut cx.app.game_setup.objects;
        if pick.place.is_some_and(|n| !self.rows.iter().any(|r| Some(r.id) == pick.id && n < r.places.len())) {
            pick.place = None;
        }
        let query = pick.query.to_lowercase();
        if !self.rows.iter().any(|r| Some(r.id) == pick.id && matches(r, &query)) {
            pick.id = self.rows.iter().find(|r| matches(r, &query)).map(|r| r.id);
            pick.place = None;
            self.reveal = true;
        }
        if let (Some(id), Some(angle)) = (pick.id, pick.angle.take()) {
            self.preview.turn_to(id, angle);
            self.reveal = true;
        }
    }

    pub(super) fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let pick = &mut cx.app.game_setup.objects;
        let Some(row) = self.rows.iter().find(|r| Some(r.id) == pick.id) else { return };
        let empty = row.places.is_empty().then_some("There are no placements of this object in the open level");
        if Tool::new("object-view", Icon::Level, if pick.place.is_some() { "Model" } else { "In level" },
            "Switches between the model and its place in the level").off(empty).show(ui) {
            pick.place = if pick.place.is_some() { None } else { Some(0) };
        }
        bar::gap(ui);
        if Tool::new("object-tag", Icon::Settings, "Edit tag", "Opens this object's settings").show(ui) {
            edit(cx, row.id);
        }
        bar::next(ui);
        if Tool::new("object-model", Icon::Open, "Edit model", "Opens the model used by this object")
            .off(row.model.is_none().then_some("The object has no readable model")).show(ui)
            && let Some(id) = row.model {
            edit(cx, id);
        }
    }

    pub(super) fn list(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let [w, h] = cx.room;
        let query = &mut cx.app.game_setup.objects.query;
        if field::search(ui, "object-search", Tip::new("Find an object", "Searches names, kinds and tags in the open level"), "Find an object", query, w) {
            self.reveal = true;
        }
        let filter = query.to_lowercase();
        let height = (h - size::SEARCH - 2.0 * size::BAND - space::EDGE).max(1.0);
        scroll(ui, "##objects", [w, height], || {
            let mut last = "";
            for row in self.rows.iter().filter(|r| matches(r, &filter)) {
                if last != row.group {
                    row::group(ui, row.group);
                    last = row.group;
                }
                let selected = cx.app.game_setup.objects.id == Some(row.id);
                let id = format!("object-{}", row.id.0);
                let count = row.places.len().to_string();
                let picture = if ui.is_rect_visible([ui.content_region_avail()[0], size::row()]) {
                    self.preview.thumb(cx, row.id)
                } else { None };
                let help = format!("Pick to turn the model. Return opens its tag. {}", row.path);
                let hit = Row::new(&id, &row.name).list().picture(picture).does(&help).note(&count).selected(selected, cx.focused).show(ui);
                if selected && std::mem::take(&mut self.reveal) {
                    ui.set_scroll_here_y(0.5);
                }
                if hit.clicked || hit.at.focused && (ui.is_key_pressed(dear_imgui_rs::Key::UpArrow) || ui.is_key_pressed(dear_imgui_rs::Key::DownArrow)) {
                    cx.app.game_setup.objects.id = Some(row.id);
                    cx.app.game_setup.objects.place = None;
                }
                if hit.opened { edit(cx, row.id); }
                if let Some(_menu) = menu::context(ui, &id, &hit.at) {
                    if MenuRow::new("object-edit", "Edit tag").does("Opens this object's settings").show(ui) {
                        edit(cx, row.id);
                    }
                    if let Some(model) = row.model && MenuRow::new("object-edit-model", "Edit model").does("Opens its model").show(ui) {
                        edit(cx, model);
                    }
                    if let Some(first) = row.places.first() && MenuRow::new("object-first", "Show in level").does("Frames the first placement in the editor").show(ui) {
                        locate(cx, first);
                    }
                }
            }
        });
        for (page, name) in [("skulls", "Skull sets"), ("campaigns", "Campaigns")] {
            let hit = Row::new(page, name).list().icon(Icon::Flag).does("Opens this collection in its own tab").show(ui);
            if hit.clicked || hit.opened { cx.actions.push(Action::Go(crate::app::shell::Dest::Key(page.into()))); }
        }
    }

    pub(super) fn about(&self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let pick = &cx.app.game_setup.objects;
        let Some(row) = self.rows.iter().find(|r| Some(r.id) == pick.id) else { return };
        let active = pick.place;
        let level = cx.app.shown_map_name().map(|name| cx.app.name_of_map(name)).unwrap_or_default();
        scroll(ui, "##placed-objects", cx.room, || {
            row::group(ui, &level);
            if row.places.is_empty() {
                words_in(ui, "No placements in this level.");
            }
            for (i, p) in row.places.iter().enumerate() {
                let id = format!("placement-{i}");
                let hit = Row::new(&id, &p.name).list().icon(Icon::Level).selected(active == Some(i), cx.focused)
                    .does("Frames this position. Double-click or press Return to select it in the level editor").show(ui);
                if hit.clicked { cx.app.game_setup.objects.place = Some(i); }
                if hit.opened { locate(cx, p); }
                if active == Some(i) {
                    for (axis, value) in ["X", "Y", "Z"].into_iter().zip(p.position) {
                        fact(ui, axis, axis, "Position in the level", &format!("{value:.2}"));
                    }
                    fact(ui, "object-facing", "Facing", "Horizontal angle in the level", &format!("{:.1}°", p.facing));
                    if button(ui, Button::new("object-locate", "Show in level", "Selects this placement in the level editor")) {
                        locate(cx, p);
                    }
                }
            }
        });
    }

    pub(super) fn document(&mut self, cx: &mut Cx<'_, '_>) {
        let pick = &mut cx.app.game_setup.objects;
        let Some(row) = self.rows.iter().find(|r| Some(r.id) == pick.id) else {
            let (title, hint) = if self.rows.is_empty() {
                ("No objects here", "Open a level to browse its objects")
            } else { ("No matching object", "Try another name or kind") };
            feedback::empty(cx.ui, "objects-none", Icon::Level, title, hint, None, cx.room);
            return;
        };
        let Some((n, p)) = pick.place.and_then(|n| Some((n, row.places.get(n)?))) else {
            pick.place = None;
            self.framed = None;
            return self.preview.draw(cx, row.id, &row.name, row.model);
        };
        let room = cx.room;
        let scale = cx.ui.io().display_framebuffer_scale();
        let px = [0, 1].map(|i| (room[i] * scale[i]).round().clamp(1.0, 8192.0) as u32);
        let aspect = px[0] as f32 / px[1] as f32;
        let fit = || {
            let mut bounds = Bounds::EMPTY;
            for place in &row.places { bounds.add(place.position); }
            Camera::frame_play(&bounds, aspect)
        };
        if self.framed != Some((row.id, n)) {
            self.camera = Camera { target: p.position, distance: 6.0, ..fit() };
            self.framed = Some((row.id, n));
        }
        let Some(picture) = self.scene.draw(cx.app, cx.studio, cx.gpu, self.camera, px, None) else {
            feedback::empty(cx.ui, "object-no-view", Icon::Level, "Level picture unavailable", "Use Show in level to select this position", None, room);
            return;
        };
        let pins: Vec<_> = row.places.iter().enumerate().filter_map(|(i, place)| {
            Some(Pin { index: i, at: self.camera.project(place.position, aspect)?, selected: i == n, team: None, name: &place.name })
        }).collect();
        let scene = Arena { picture, caption: &row.name, pins: &pins, objectives: row.places.len() };
        match scene.show(cx.ui, room) {
            Some(Frame::All) => self.camera = if row.places.len() == 1 { Camera { target: p.position, distance: 6.0, ..fit() } } else { fit() },
            Some(Frame::Next) => cx.app.game_setup.objects.place = Some((n + 1) % row.places.len()),
            Some(Frame::One(i)) => { self.framed = None; cx.app.game_setup.objects.place = Some(i); }
            Some(Frame::Move { turn: [x, y], nearer }) => { self.camera.orbit(x, y); self.camera.zoom(nearer.recip()); }
            None => {}
        }
    }
}
