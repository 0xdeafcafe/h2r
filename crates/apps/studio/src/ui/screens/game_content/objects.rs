//! Objects in the open level. Only the preview camera is local to this
//! view. Choosing a placement does not change the editor selection.
use super::preview::Preview;
use crate::app::game_setup::{MatchView, objects::{self, Object}};
use crate::app::{Action, App, Doc};
use crate::ui::kit::arena::{Arena, Frame, Pin};
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::card::Shot;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::Touch;
use crate::ui::kit::{bar, feedback, field};
use crate::ui::screens::parts::{fact, opens};
use crate::ui::shell::Cx;
use dear_imgui_rs::{Key, MouseButton, Ui};
use scenario_edit::geometry::{Bounds, Camera};
use map::TagId;

pub(super) struct Objects {
    rev: Option<String>,
    rows: Vec<Object>,
    preview: Preview,
    scene: MatchView,
    place_scene: MatchView,
    camera: Camera,
    framed: Option<(TagId, usize)>,
    reveal: bool,
    group: Option<&'static str>,
    alphabetic: bool,
    as_list: bool,
    sections: [bool; 5],
}

impl Default for Objects {
    fn default() -> Self {
        Self {
            rev: None,
            rows: Vec::new(),
            preview: Preview::default(),
            scene: MatchView::default(),
            place_scene: MatchView::default(),
            camera: Camera::default(),
            framed: None,
            reveal: false,
            group: None,
            alphabetic: false,
            as_list: false,
            sections: [true; 5],
        }
    }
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

fn kind(group: &str) -> (&'static str, Icon) {
    match group {
        "Vehicles" => ("Vehicle", Icon::Vehicle),
        "Weapons" => ("Weapon", Icon::Weapon),
        "Characters" => ("Character", Icon::Players),
        "Equipment" => ("Equipment", Icon::Package),
        _ => ("Scenery", Icon::Ground),
    }
}

impl Objects {
    pub(super) fn refresh(&mut self, cx: &mut Cx<'_, '_>) {
        let rev = objects::revision(cx.app);
        if self.rev.as_ref() != Some(&rev) {
            self.preview.reset(cx);
            self.scene.close(cx.gpu);
            self.place_scene.close(cx.gpu);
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
        let visible = |r: &&Object| self.group.is_none_or(|group| r.group == group) && matches(r, &query);
        if !self.rows.iter().filter(visible).any(|r| Some(r.id) == pick.id) {
            pick.id = self.rows.iter().find(visible).map(|r| r.id);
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
        let pick = &cx.app.game_setup.objects;
        let Some(row) = self.rows.iter().find(|r| Some(r.id) == pick.id) else { return };
        let in_level = pick.place.is_some();
        let empty = row.places.is_empty().then_some("There are no placements of this object in the open level");
        let (kind, icon) = kind(row.group);
        let edit_words = format!("Edit {}…", if kind == "Scenery" { "object".to_owned() } else { kind.to_lowercase() });
        let tag = Button::new("object-tag", &edit_words, "Opens this object's settings").icon(icon);
        let model = Button::new("object-model", "Edit model…", "Opens the model used by this object").icon(Icon::Volume)
            .off(row.model.is_none().then_some("The object has no readable model"));
        let tools = tag.natural(ui) + model.natural(ui) + bar::NEXT;
        bar::tools(ui, "content-view-options", cx.room[0], tools, |end, _| match end {
            bar::End::Left => {
                let views = [("Model", "Turns the model"), ("In level", empty.unwrap_or("Shows its place in the open level"))];
                let view = crate::ui::kit::tabs::named(ui, "object-preview-view", &["object-view", "object-in-level"], &views, usize::from(in_level));
                if let Some(view) = view.filter(|&view| view == 0 || empty.is_none()) {
                    cx.app.game_setup.objects.place = (view == 1).then_some(0);
                }
                bar::gap(ui);
                if Tool::new("content-view-fit", Icon::Fit, "Fit", "Shows the whole model from this angle").key(Bound::Panel("Fit the preview")).show(ui) {
                    self.preview.fit(row.id);
                    self.framed = None;
                }
                if !in_level {
                    self.preview.controls(cx, row.id, row.model);
                }
            }
            bar::End::Right => {
                if bar::centred(ui, size::BUTTON, || tag.show(ui)) { edit(cx, row.id); }
                bar::next(ui);
                if bar::centred(ui, size::BUTTON, || model.show(ui)) && let Some(id) = row.model {
                    edit(cx, id);
                }
            }
        });
    }

    pub(super) fn list(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        let query = &mut cx.app.game_setup.objects.query;
        let searched = dock.top(size::SEARCH, |bar| {
            field::search(ui, "object-search", Tip::new("Find content", "Searches names, kinds and tags in the open level"), "Find content", query, bar.width())
        });
        if searched == Some(true) {
            self.reveal = true;
        }
        let filter = query.to_lowercase();
        let type_count = cx.app.game_content_cached().len().to_string();
        dock.rest().scroll(ui, "##objects", |column| column.put(|_| {
            let count = self.rows.iter().filter(|r| matches(r, &filter)).count().to_string();
            let [objects, .., levels] = &mut self.sections;
            let all = Row::new("content-collection-0", "Objects").tree(0, Some(*objects)).icon(Icon::FolderOpen)
                .note(&count).selected(self.group.is_none(), cx.focused).does("Shows objects of every kind").show(ui);
            if let Some(open) = all.fold { *objects = open; }
            if all.clicked {
                self.group = None;
                cx.show_pane(super::OBJECTS_PANE);
            }
            let mut last = "";
            if *objects {
                for row in self.rows.iter().filter(|r| matches(r, &filter)) {
                    if row.group == last { continue; }
                    last = row.group;
                    let id = format!("object-kind-{last}");
                    let count = self.rows.iter().filter(|r| r.group == last && matches(r, &filter)).count().to_string();
                    let hit = Row::new(&id, last).tree(1, None).icon(kind(last).1)
                        .note(&count).selected(self.group == Some(last), cx.focused).does("Shows objects of this kind").show(ui);
                    if hit.clicked || hit.opened {
                        self.group = Some(last);
                        cx.show_pane(super::OBJECTS_PANE);
                    }
                }
            }
            let types = Row::new("content-collection-1", "Game types").tree(0, None).icon(Icon::Script)
                .note(&type_count).does("Browse rules, presets and their uses in playlists").show(ui);
            if types.clicked || types.opened { cx.app.game_setup.objects.show = Some(false); }
            for (page, name, icon) in [("skulls", "Skull sets", Icon::Skull), ("campaigns", "Campaigns", Icon::Flag)] {
                let hit = Row::new(page, name).tree(0, None).icon(icon).does("Opens this collection in its own tab").show(ui);
                if hit.clicked || hit.opened { cx.actions.push(Action::Go(crate::app::shell::Dest::Key(page.into()))); }
            }
            if let Some(row) = self.rows.iter().find(|r| Some(r.id) == cx.app.game_setup.objects.id && !r.places.is_empty())
                && let Some(map) = cx.app.shown_map_name().map(str::to_owned)
                && opens(ui, "object-levels", "In these levels", "", levels)
            {
                let name = cx.app.name_of_map(&map);
                let count = row.places.len().to_string();
                let hit = Row::new("object-current-level", &name).list().icon(Icon::Level).note(&count)
                    .does("Shows the object in this level").show(ui);
                if hit.clicked || hit.opened { cx.app.game_setup.objects.place = Some(0); }
            }
        }));
    }

    fn shelf_tools(&mut self, ui: &Ui, bar: Area) {
        bar::pane_tools(ui, bar.width(), 2.0 * size::TOOL + bar::NEXT, |end| match end {
            bar::End::Left => {
                bar::said(ui, "Sort by");
                bar::next(ui);
                let choices = ["Kind", "Name"];
                let at = usize::from(self.alphabetic);
                let tip = Tip::new("Sort by", "Puts the objects in kind or name order");
                if let Some(choice) = field::Combo::new("objects-sort", tip, choices[at], size::DIALOG_LABEL).bar().choose(ui, &choices, at) {
                    self.alphabetic = choice == 1;
                }
            }
            bar::End::Right => {
                if Tool::new("objects-list-view", Icon::List, "List", "Shows objects in compact rows").switch(self.as_list).show(ui) { self.as_list = true; }
                bar::next(ui);
                if Tool::new("objects-grid-view", Icon::Grid, "Pictures", "Shows a grid of object pictures").switch(!self.as_list).show(ui) { self.as_list = false; }
            }
        });
    }

    pub(super) fn shelf(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        dock.top(size::PANE_TOOLS, |bar| self.shelf_tools(ui, bar));
        let words = cx.app.game_setup.objects.query.to_lowercase();
        let mut rows: Vec<_> = self.rows.iter()
            .filter(|r| self.group.is_none_or(|group| r.group == group) && matches(r, &words)).collect();
        if self.alphabetic { rows.sort_by_cached_key(|r| r.name.to_lowercase()); }
        dock.rest().scroll(ui, "##objects-shelf", |column| {
            let mut draw = |row: &Object, width| {
                let id = format!("object-{}", row.id.0);
                let selected = cx.app.game_setup.objects.id == Some(row.id);
                let help = format!("Pick to turn the model. Return opens its tag. {}", row.path);
                let (name, icon) = kind(row.group);
                let picture = self.preview.thumb(cx, row.id);
                let count = row.places.len().to_string();
                let (hit, opened) = if self.as_list {
                    let at = Row::new(&id, &row.name).list().picture(picture).does(&help).note(&count).selected(selected, cx.focused).show(ui);
                    (at.at, at.opened)
                } else {
                    let shot = Shot { id: &id, tip: Tip::new(&row.name, &help).note(&count), note: name, picture: picture.map(|tex| (tex, [96; 2])), icon, off: None };
                    let at = shot.pick(ui, width, selected, "");
                    let opened = at.return_pressed(ui) || at.hovered && ui.is_mouse_double_clicked(MouseButton::Left);
                    (at, opened)
                };
                if selected && std::mem::take(&mut self.reveal) { ui.set_scroll_here_y(0.5); }
                if hit.clicked || hit.focused && (ui.is_key_pressed(Key::UpArrow) || ui.is_key_pressed(Key::DownArrow)) {
                    cx.app.game_setup.objects.id = Some(row.id);
                    cx.app.game_setup.objects.place = None;
                }
                if opened { edit(cx, row.id); }
                object_menu(cx, row, &id, &hit);
            };
            if self.as_list {
                for row in rows {
                    column.put(|width| draw(row, width));
                }
            } else {
                let width = column.width().min(size::LEVEL_CARD);
                let cells = vec![[width, Shot::pick_height(width)]; rows.len()];
                column.put(|wide| layout::flow(ui, wide, [space::EDGE; 2], &cells, |n, cell| draw(rows[n], cell.width())));
            }
        });
    }

    pub(super) fn counts(&self, app: &App) -> (usize, usize) {
        let count = self.rows.iter().find(|r| Some(r.id) == app.game_setup.objects.id).map_or(0, |row| row.places.len());
        (count, usize::from(count > 0))
    }
}

fn object_menu(cx: &mut Cx<'_, '_>, row: &Object, id: &str, hit: &Touch) {
    let ui = cx.ui;
    if let Some(_menu) = menu::context(ui, id, hit) {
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

impl Objects {
    pub(super) fn about(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let pick = &cx.app.game_setup.objects;
        let Some(row) = self.rows.iter().find(|r| Some(r.id) == pick.id) else { return };
        let active = pick.place.unwrap_or(0);
        let level = cx.app.shown_map_name().map(|name| cx.app.name_of_map(name)).unwrap_or_default();
        let Some(p) = row.places.get(active) else {
            feedback::empty(ui, "placements-none", Icon::Level, "No placements in this level", "Select an object placed in the open level", None, cx.room);
            return;
        };
        let count = row.places.len();
        Area::here(ui, cx.room).scroll(ui, "##placed-objects", |column| {
            let [_, selected, position, other, _] = &mut self.sections;
            if column.put(|_| opens(ui, "object-placement", &level, &count.to_string(), selected)) {
                column.band(size::LEVEL_CARD, |area| {
                    let scale = ui.io().display_framebuffer_scale();
                    let points = area.size();
                    let pixels = [0, 1].map(|i| (points[i] * scale[i]).round().clamp(1.0, 8192.0) as u32);
                    let camera = Camera { target: p.position, distance: 6.0, ..Camera::default() };
                    let picture = self.place_scene.draw(cx.app, cx.studio, cx.gpu, camera, pixels, None).map(|tex| (tex, pixels));
                    let id = format!("placement-{active}");
                    let photo = Shot { id: &id, tip: Tip::new(&p.name, "Frames this position. Double-click or press Return to select it in the level editor"), note: "", icon: Icon::Level, picture, off: None };
                    let hit = photo.alone(ui, points);
                    if hit.clicked { cx.app.game_setup.objects.place = Some(active); }
                    if hit.return_pressed(ui) || hit.hovered && ui.is_mouse_double_clicked(MouseButton::Left) { locate(cx, p); }
                });
                let shown = format!("{} of {count}", active + 1);
                let locate_button = Button::new("object-locate", "Show in level", "Selects this placement in the level editor");
                column.band(size::PANE_TOOLS, |bar| bar::pane_tools(ui, bar.width(), locate_button.natural(ui), |end| match end {
                    bar::End::Left => {
                        let off = (count < 2).then_some("There is one placement");
                        if Tool::new("placement-previous", Icon::Back, "Previous placement", "Frames the previous placement in the level").off(off).show(ui) {
                            cx.app.game_setup.objects.place = Some((active + count - 1) % count);
                        }
                        bar::next(ui);
                        bar::said(ui, &shown);
                        bar::next(ui);
                        if Tool::new("placement-next", Icon::Forward, "Next placement", "Frames the next placement in the level").off(off).show(ui) {
                            cx.app.game_setup.objects.place = Some((active + 1) % count);
                        }
                    }
                    bar::End::Right => {
                        if bar::centred(ui, size::BUTTON, || locate_button.show(ui)) { locate(cx, p); }
                    }
                }));
            }
            if column.put(|_| opens(ui, "object-position", "Position", "", position)) {
                column.put(|_| {
                    for (axis, value) in ["X", "Y", "Z"].into_iter().zip(p.position) {
                        fact(ui, axis, axis, "Position in the level", &format!("{value:.2}"));
                    }
                    fact(ui, "object-facing", "Facing", "Horizontal angle in the level", &format!("{:.1}°", p.facing));
                });
            }
            if count > 1 && column.put(|_| opens(ui, "object-other-placements", "Other placements", "", other)) {
                column.put(|_| {
                    for (i, p) in row.places.iter().enumerate().filter(|(i, _)| *i != active) {
                        let id = format!("placement-{i}");
                        let hit = Row::new(&id, &p.name).list().icon(Icon::Level)
                            .does("Frames this position. Double-click or press Return to select it in the level editor").show(ui);
                        if hit.clicked { cx.app.game_setup.objects.place = Some(i); }
                        if hit.opened { locate(cx, p); }
                    }
                });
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
