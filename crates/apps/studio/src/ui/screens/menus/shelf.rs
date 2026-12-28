//! The screens and the HUDs to look at: the one picked as large as there is
//! room for, as it moves, and the others a player meets in the same place in
//! a column beside it, or under it where the page is narrow. With no HUD to
//! begin with, every HUD there is stands as a picture to open.

use std::sync::Arc;

use dear_imgui_rs::{Key, MouseButton, TextureId};

use super::pictures::{Pictures, Small};
use super::{Rows, full_name, no_disc, walk};
use crate::app::Action;
use crate::app::map_pack::Picture;
use crate::app::menus::MenusAction;
use crate::app::menus::places::{Place, name_of};
use crate::app::pieces::Front;
use crate::app::ui_screens::scene::Step;
use crate::ui::kit::button::Tool;
use crate::ui::kit::flat::{Flat, Hit, View};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tile::Plate;
use crate::ui::kit::tips::{self, Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, scroll, still};
use crate::ui::kit::{bar, feedback, flat, row, words};
use crate::ui::screens::{hud, model};
use crate::ui::shell::Cx;

/// What the GPU has the large picture as.
const KEY: &str = "menus-shown";
/// The narrowest useful column of names beside the preview.
const COLUMN: f32 = 164.0;
/// The HUDs there are to show are looked up again after this many seconds.
const AGAIN: f64 = 2.0;
/// And while there are none, as their map is read.
const SOON: f64 = 0.25;
/// How wide the pictures are at the least where they have the page.
const WIDE: f32 = 220.0;
const GAP: f32 = space::WORD;

/// Protect a 4:3 picture at actual size when there is room. On a
/// portrait canvas keep the names below, leaving at least one visible.
fn layout([w, h]: [f32; 2]) -> ([f32; 2], [f32; 2], bool) {
    let line = size::row();
    let beside = w >= 640.0 + COLUMN
        || (w >= 3.0 * COLUMN && w > h * 1.25 && h < 480.0 + size::PANE_TOOLS + line);
    if beside {
        let column = (w - 640.0).clamp(COLUMN, 224.0);
        ([w - column, h], [column, h], true)
    } else {
        let under = (h - 480.0).clamp(size::PANE_TOOLS + line, size::PANE_TOOLS + 5.0 * line).min(h * 0.4).floor();
        ([w, h - under], [w, under], false)
    }
}

/// Keep the selection off the picture, with the full name on hover.
pub(super) fn tools(cx: &mut Cx<'_, '_>, front: Option<&Front>) {
    let ui = cx.ui;
    let room = cx.room[0];
    let full = front.map(|front| format!("{}  /  {}", Place::of(front).words().0, name_of(front))).unwrap_or_default();
    let shown = if room > 360.0 { words::fit_middle(ui, &full, room - 300.0) } else { String::new() };
    let right = if shown.is_empty() { 0.0 } else { ui.calc_text_size(&shown)[0].ceil() + 2.0 * space::icon() };
    bar::tools(ui, "menus-more", room, right, |end, _| match end {
        bar::End::Left => {
            super::views(cx);
            super::verbs(cx);
        }
        bar::End::Right if !shown.is_empty() => {
            let _skip = crate::ui::kit::touch::passed_by(ui);
            bar::stated(ui, "menus-current", &Tip::new(&full, "The selected screen and where it appears"), &shown);
        }
        _ => {}
    });
}

#[derive(Default)]
pub(super) struct Shelf {
    pub view: View,
    /// The page of the HUDs was come to with none of them picked: they have it
    /// to themselves until one is.
    hud_list: bool,
    /// The page of the HUDs alone was in front in the last frame.
    alone: bool,
    /// The picks there were when the last was seen, and what it was.
    picks: u32,
    seen: Option<Front>,
    /// Bring the one picked into sight.
    reveal: bool,
    /// The large picture that is shown, by its number. It stays while the next
    /// one is on its way.
    shown: Option<(Front, u64, Arc<Picture>)>,
    /// How far the scene behind a menu of the game is.
    pub step: Option<Step>,
    /// The HUDs that draw something, and when they were looked up.
    huds: Option<(f64, u32, Vec<Front>)>,
}

impl Shelf {
    fn open_level(cx: &mut Cx<'_, '_>) {
        let act = ("Open a level", "Choose a level on Home to see and edit its HUD", Bound::Own("Return"));
        let pressed = feedback::empty_keyed(cx.ui, "menus-open-level", Icon::Level, "This HUD needs a level",
            "Open a campaign or multiplayer level that contains it.", Some(act), cx.room);
        if (pressed || cx.focused && model::free(cx.ui) && cx.ui.is_key_pressed(Key::Enter))
            && let Err(why) = cx.app.open_page("home")
        {
            cx.app.error(why);
        }
    }

    /// What the page has large: nothing while the HUDs have it.
    pub(super) fn front(&self, cx: &Cx<'_, '_>) -> Option<Front> {
        if self.hud_list { None } else { cx.app.menus_picked() }
    }

    fn follow(&mut self, cx: &mut Cx<'_, '_>) {
        let alone = hud::alone(cx.app, cx.page);
        let front = cx.app.menus_picked();
        if alone && !self.alone {
            self.hud_list = !front.as_ref().is_some_and(Front::is_hud);
        } else if cx.app.menus.picks != self.picks || !alone {
            self.hud_list = false;
        }
        (self.alone, self.picks) = (alone, cx.app.menus.picks);
        if front != self.seen {
            self.view.fit();
            self.reveal = true;
            self.seen = front;
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, rows: &Rows, pictures: &mut Pictures) {
        self.follow(cx);
        let mut front = self.front(cx);
        if front.is_none() && !self.hud_list {
            // The first one a player meets.
            front = rows.iter().find_map(|(_, rows)| rows.first()).map(|row| row.front.clone());
            match &front {
                Some(front) => cx.actions.push(Action::Menus(MenusAction::Pick(front.clone()))),
                None => {
                    let why = no_disc(cx.app);
                    feedback::empty(cx.ui, "menus-none", Icon::Picture, "There are no screens", &why, None, cx.room);
                    return;
                }
            }
        }
        let place = front.as_ref().map_or(Place::Hud, Place::of);
        let others = self.fronts(cx, rows, place);
        let [x, y] = cx.ui.cursor_screen_pos();
        let room = cx.room;
        let Some(front) = front else {
            if others.is_empty() {
                if cx.app.loaded_map().is_none() {
                    return Self::open_level(cx);
                }
                let why = cx.app.menus_huds_why().map(str::to_owned);
                let hint = why.unwrap_or_else(|| if cfg!(feature = "native") { "Open a disc or a level to see its HUDs" } else { "Open a map on Home to see its HUDs" }.to_owned());
                feedback::empty(cx.ui, "menus-no-huds", Icon::Picture, "There is no HUD to show", &hint, None, room);
                return;
            }
            let across = ((room[0] / (WIDE + GAP)) as usize).max(1);
            return self.gallery(cx, pictures, &others, room, across);
        };
        let (large, rest, beside) = layout(room);
        cx.room = large;
        self.hero(cx, &front);
        cx.room = room;
        cx.ui.set_cursor_screen_pos(if beside { [x + large[0], y] } else { [x, y + large[1]] });
        self.neighbours(cx, pictures, &front, &others, rest);
        end_at(cx.ui, [x, y + room[1]]);
    }

    /// The one that is open, at the moment it is at: its pieces are taken
    /// hold of at rest.
    pub(super) fn moment(&mut self, cx: &mut Cx<'_, '_>, front: &Front) {
        self.hero(cx, front);
    }

    /// The one picked.
    fn hero(&mut self, cx: &mut Cx<'_, '_>, front: &Front) {
        if self.shown.as_ref().is_some_and(|(of, ..)| of != front) {
            self.shown = None;
        }
        if cx.app.menus_needs_level(front) {
            self.shown = None;
            self.step = None;
            return Self::open_level(cx);
        }
        let (ui, room) = (cx.ui, cx.room);
        let corner = ui.cursor_screen_pos();
        let walks = cx.app.menus.walk.on;
        self.step = front.is_menu().then(|| {
            cx.app.sync_ui_level();
            cx.app.menu_scene_step()
        });
        if self.step.is_some_and(|step| step != Step::Done) {
            crate::perf::keep_drawing("menu scene");
        }
        let foot = if walks { size::PANE_TOOLS } else { 0.0 };
        let area = [room[0], (room[1] - foot).max(1.0)];
        let mut why = "Reading it from the disc".to_owned();
        let mut frames = Vec::new();
        let mut cells = Vec::new();
        match cx.app.menus_seen(front) {
            Some(Ok(seen)) => {
                frames = seen.frames;
                cells = seen.cells;
                self.shown = Some((front.clone(), seen.id, seen.picture));
            }
            Some(Err(detail)) => {
                why = "This picture could not be drawn. Point here for details.".to_owned();
                if ui.is_mouse_hovering_rect(corner, [corner[0] + area[0], corner[1] + area[1]]) {
                    crate::ui::kit::tips::tooltip_data_now(ui, &[detail]);
                }
                self.shown = None;
            }
            // Only reuse an earlier pose of this same screen.
            None => crate::perf::keep_drawing("menus"),
        }
        let picture: Option<TextureId> = self.shown.as_ref().and_then(|(_, _, picture)| cx.studio.map_list.picture(cx.gpu, KEY, picture));
        let wide = self.shown.as_ref().map_or([640.0, 480.0], |(_, _, p)| [p.width as f32, p.height as f32]);
        // The one size whose corner is the menu's own: elsewhere the menu
        // stands in the middle of a wider window.
        let lit = cx.app.menus_lit_button(front).filter(|_| wide == [640.0, 480.0]);
        let safe = cx.app.menus.safe;
        let mut marked: Vec<flat::Frame<'_>> = frames
            .iter()
            .zip(&cells)
            .filter(|_| safe || cells.len() > 1)
            .map(|((name, at), whole)| {
                let sheet = cells.len() > 1;
                flat::Frame { name: if sheet { name } else { "" }, at: if safe { *at } else { *whole }, below: sheet.then_some(*whole) }
            })
            .collect();
        marked.extend(lit.iter().map(|(name, at)| flat::Frame { name, at: *at, below: None }));
        self.view.actual_limit = wide == [640.0, 480.0] && !cx.app.shapes.on;
        self.view.edge = !cx.app.shapes.on && picture.is_some();
        let flat = Flat { id: "menus-large", picture, words: &why, size: wide, parts: &[], frames: &marked, ..Flat::default() };
        let mut act = None;
        for hit in flat.show(ui, area, &mut self.view) {
            match hit {
                Hit::Widen { to, .. } => {
                    let across = if cx.app.flat_mode(front) == hud_edit::Mode::Quarter { 2.0 } else { 1.0 };
                    act = Some(MenusAction::Own((to * across) as u32));
                }
                Hit::Menu(_) => menu::open_here(ui, "##menus-large-menu"),
                _ => {}
            }
        }
        if let Some(_menu) = menu::here(ui, "##menus-large-menu") {
            if MenuRow::new("menus-open", "Open").icon(Icon::Open).does("Shows its pieces, to move and change them").key(Bound::Own("Return")).show(ui) {
                act = Some(MenusAction::Design(front.clone()));
            }
            if MenuRow::new("menus-fit", "Fit the picture").icon(Icon::Fit).does("Shows the whole picture").key(Bound::Own("F")).show(ui) {
                self.view.fit();
            }
        }
        let on_it = ui.is_mouse_hovering_rect(corner, [corner[0] + area[0], corner[1] + area[1]]);
        if on_it && ui.is_window_hovered_with_flags(dear_imgui_rs::WindowHoveredFlags::CHILD_WINDOWS) && ui.is_mouse_double_clicked(MouseButton::Left) {
            act = Some(MenusAction::Design(front.clone()));
        }
        cx.actions.extend(act.map(Action::Menus));
        if walks {
            ui.set_cursor_screen_pos([corner[0], corner[1] + area[1]]);
            still(ui, "##menus-walking", [room[0], foot], || walk::foot(ui, cx, room[0]));
        }
        end_at(ui, [corner[0], corner[1] + room[1]]);
    }

    /// The step buttons stay visible as the group scrolls. A key and
    /// its button share the same destination, including at the ends.
    fn neighbours(&mut self, cx: &mut Cx<'_, '_>, pictures: &mut Pictures, front: &Front, others: &[Front], room: [f32; 2]) {
        let ui = cx.ui;
        let here = others.iter().position(|f| f == front);
        let free = cx.focused && model::free(ui) && !cx.app.menus.walk.on;
        let mut pick = None;
        let mut open = false;
        bar::pane_tools(ui, room[0], 2.0 * size::TOOL, |end| match end {
            bar::End::Left => {
                let title = here.map_or_else(|| format!("{} screens", others.len()), |at| format!("{} of {}", at + 1, others.len()));
                bar::said(ui, &title);
            }
            bar::End::Right => {
                let prev = here.and_then(|n| n.checked_sub(1)).and_then(|n| others.get(n));
                let next = here.and_then(|n| others.get(n + 1));
                let before = Tool::new("menus-previous", Icon::Back, "Previous", "Preview the previous screen in this group")
                    .key(Bound::Own("Page Up")).off(prev.is_none().then_some("There is no earlier screen in this group"));
                if before.show(ui) || free && ui.is_key_pressed(Key::PageUp) {
                    pick = prev;
                }
                bar::next(ui);
                let after = Tool::new("menus-next", Icon::Forward, "Next", "Preview the next screen in this group")
                    .key(Bound::Own("Page Down")).off(next.is_none().then_some("There is no later screen in this group"));
                if after.show(ui) || free && ui.is_key_pressed(Key::PageDown) {
                    pick = next;
                }
            }
        });
        let height = room[1] - size::PANE_TOOLS;
        if height > 0.0 {
            scroll(ui, "##menus-shelf", [room[0], height], || {
                let width = ui.content_region_avail()[0];
                let across = ((width / COLUMN) as usize).max(1);
                let width = (width / across as f32).floor().max(1.0);
                let [x, y] = ui.cursor_screen_pos();
                for (n, other) in others.iter().enumerate() {
                    let at = [x + (n % across) as f32 * width, y + (n / across) as f32 * size::row()];
                    ui.set_cursor_screen_pos(at);
                    let on = other == front;
                    let visible = ui.is_rect_visible([width, size::row()]);
                    let mut picture = None;
                    let mut does = "Click to preview. Double-click to open in Design.".to_owned();
                    let mut note = String::new();
                    if visible {
                        match pictures.get(cx, other) {
                            Small::Ready(texture, _) => picture = Some(texture),
                            Small::Coming => does.push_str(" Drawing the preview."),
                            Small::Failed(why) => {
                                note = "No preview".into();
                                does = why;
                            }
                        }
                        let found = pictures.found(cx, other);
                        if !found.is_empty() {
                            note = format!("! {}", found.len());
                            does = found.join("\n");
                        }
                    }
                    let (name, full) = (name_of(other), full_name(other));
                    let id = format!("menus-plate-{full}");
                    let hit = row::Row::new(&id, &name).list().picture(picture).icon(Icon::Picture)
                        .note(&note).selected(on, cx.focused).does(&does).show_width(ui, width);
                    if visible {
                        tips::last(ui, &Tip::new(&name, &does).note(&full).screen(picture).key(Bound::Focused("Return")));
                    }
                    if on && std::mem::take(&mut self.reveal) && !visible {
                        ui.set_scroll_here_y(0.5);
                    }
                    if context(cx, &id, &hit.at, &full) || hit.opened {
                        pick = Some(other);
                        open = true;
                    } else if hit.clicked && !on {
                        pick = Some(other);
                    }
                }
                end_at(ui, [x, y + others.len().div_ceil(across) as f32 * size::row()]);
            });
        }
        if open || (free && pick.is_none() && !cx.app.menus_needs_level(front) && ui.is_key_pressed_with_repeat(Key::Enter, false)) {
            cx.actions.push(Action::Menus(MenusAction::Design(pick.unwrap_or(front).clone())));
        } else if let Some(pick) = pick {
            cx.actions.push(Action::Menus(MenusAction::Pick(pick.clone())));
        }
    }

    /// The HUD gallery before a HUD has been selected.
    fn gallery(&mut self, cx: &mut Cx<'_, '_>, pictures: &mut Pictures, others: &[Front], room: [f32; 2], across: usize) {
        let ui = cx.ui;
        scroll(ui, "##menus-shelf", room, || {
            row::group(ui, "Every HUD, to open");
            let [x, y] = ui.cursor_screen_pos();
            let width = ((ui.content_region_avail()[0] - GAP) / across as f32 - GAP).max(1.0).floor();
            let step = Plate::height(width) + GAP;
            for (n, front) in others.iter().enumerate() {
                let cell = [(n % across) as f32, (n / across) as f32];
                ui.set_cursor_screen_pos([x + GAP + cell[0] * (width + GAP), y + cell[1] * step]);
                self.plate(cx, pictures, front, width);
            }
            end_at(ui, [x, y + others.len().div_ceil(across) as f32 * step]);
        });
    }

    fn plate(&mut self, cx: &mut Cx<'_, '_>, pictures: &mut Pictures, front: &Front, width: f32) {
        let ui = cx.ui;
        let in_view = ui.is_rect_visible([width, Plate::height(width)]);
        let (mut picture, mut nothing, mut does) = (None, String::new(), "Shows it large. A double press opens it".to_owned());
        if in_view {
            match pictures.get(cx, front) {
                Small::Ready(texture, _) => picture = Some(texture),
                Small::Coming => nothing = "Being drawn".to_owned(),
                Small::Failed(why) => (nothing, does) = ("Nothing to see".to_owned(), why),
            }
        }
        let found = pictures.found(cx, front);
        let count = found.len().to_string();
        if !found.is_empty() {
            does = found.join("\n");
        }
        let (name, full) = (name_of(front), full_name(front));
        let id = format!("menus-plate-{full}");
        let mark = (!found.is_empty()).then_some((Icon::Warning, count.as_str()));
        let hit = Plate { id: &id, tip: Tip::new(&name, &does).note(&full).key(Bound::Own("Return")), picture, nothing: &nothing, mark, selected: false }.show(ui, width);
        if context(cx, &id, &hit, &full) || (hit.hovered && ui.is_mouse_double_clicked(MouseButton::Left)) || hit.key(ui, Key::Enter) {
            cx.actions.push(Action::Menus(MenusAction::Design(front.clone())));
        } else if hit.clicked {
            cx.actions.push(Action::Menus(MenusAction::Pick(front.clone())));
        }
    }

    /// What a player meets in `place`. Of the HUDs those that draw something,
    /// then those of packages.
    fn fronts(&mut self, cx: &mut Cx<'_, '_>, rows: &Rows, place: Place) -> Vec<Front> {
        if place != Place::Hud {
            return rows.iter().find(|(at, _)| *at == place).map(|(_, rows)| rows.iter().map(|row| row.front.clone()).collect()).unwrap_or_default();
        }
        let (now, picks) = (cx.ui.time(), cx.app.menus.picks);
        if let Some((at, of, huds)) = &self.huds
            && *of == picks
            && now - at < if huds.is_empty() { SOON } else { AGAIN }
        {
            return huds.clone();
        }
        let mut all: Vec<Front> = cx.app.menus_huds().into_iter().filter(|hud| !hud.empty).map(|hud| Front::Hud(hud.name)).collect();
        all.extend(crate::app::hud_kit::names(cx.app).into_iter().map(|(_, name)| Front::Package(name.to_owned())));
        self.huds = Some((now, picks, all.clone()));
        all
    }
}

fn context(cx: &mut Cx<'_, '_>, id: &str, hit: &crate::ui::kit::touch::Touch, full: &str) -> bool {
    let ui = cx.ui;
    let Some(_menu) = menu::context(ui, id, hit) else { return false };
    let go = MenuRow::new("menus-plate-open", "Open").icon(Icon::Open).does("Open this screen in Design").key(Bound::Own("Return")).show(ui);
    if MenuRow::new("menus-plate-copy", "Copy its name").icon(Icon::Duplicate).does("Copy its full name to the clipboard").show(ui) {
        crate::ui::interact::set_system_text(ui, full);
    }
    go
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::tests::{frames, page, press};
    use crate::app::menus::View as PageView;
    use crate::script::{Button, Step};

    #[test]
    fn the_neighbour_buttons_and_keys_step_through_the_same_group() {
        page(|h, app| {
            let groups = app.menus_screens();
            let (_, rows) = groups.iter().find(|(place, _)| *place == Place::Lobby).unwrap();
            let (first, second) = (&rows[0].front, &rows[1].front);
            app.dispatch(Action::Menus(MenusAction::Pick(first.clone())));
            frames(h, app, 4);
            let name = format!("Lobby  /  {}###menus-current", name_of(first));
            assert!(h.scene.find(&name).is_ok());
            let picture = h.scene.find("win:##menus-large-room").unwrap().0;
            let row = format!("###menus-plate-{}", full_name(second));
            let bounds = h.scene.find(&row).unwrap().0;
            assert!(bounds[0] >= picture[2], "the names stand beside the preview");
            assert_eq!(bounds[3] - bounds[1], size::row());

            press(h, app, "screen-menus>##menus-next", Button::Left);
            assert_eq!(app.menus_picked().as_ref(), Some(second));
            press(h, app, "screen-menus>##menus-previous", Button::Left);
            assert_eq!(app.menus_picked().as_ref(), Some(first));
            for (key, want) in [(Key::PageUp, first), (Key::PageDown, second), (Key::PageUp, first)] {
                h.step(app, &Step::Key(key, 1)).unwrap();
                assert_eq!(app.menus_picked().as_ref(), Some(want));
            }
            h.resize([960.0, 900.0]);
            frames(h, app, 5);
            let picture = h.scene.find("win:##menus-large-room").unwrap().0;
            assert!(h.scene.find(&row).unwrap().0[1] >= picture[3], "the names move below it");
            press(h, app, &row, Button::Left);
            assert_eq!(app.menus_view(), PageView::Screens);
            assert_eq!(app.menus_picked().as_ref(), Some(second));
            h.step(app, &Step::Key(Key::Enter, 1)).unwrap();
            assert_eq!(app.menus_open().as_ref(), Some(second));
        });
    }
}
