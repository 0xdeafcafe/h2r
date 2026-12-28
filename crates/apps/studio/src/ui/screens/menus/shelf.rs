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
use crate::app::menus::texts::say_name;
use crate::app::pieces::Front;
use crate::app::ui_screens::scene::Step;
use crate::ui::kit::flat::{Flat, Hit, View};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tile::Plate;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, scroll, still};
use crate::ui::kit::{feedback, flat, row};
use crate::ui::screens::parts::on_glass;
use crate::ui::screens::{hud, model};
use crate::ui::shell::Cx;

/// What the GPU has the large picture as.
const KEY: &str = "menus-shown";
/// The column beside the large picture, and the row under it.
const COLUMN: f32 = 176.0;
const UNDER: f32 = 156.0;
/// The HUDs there are to show are looked up again after this many seconds.
const AGAIN: f64 = 2.0;
/// And while there are none, as their map is read.
const SOON: f64 = 0.25;
/// How wide the pictures are at the least where they have the page.
const WIDE: f32 = 220.0;
const GAP: f32 = space::WORD;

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
            return self.plates(cx, pictures, None, &others, room, across, "Every HUD, to open");
        };
        let beside = room[0] > room[1] * 1.1 && room[0] > 3.0 * COLUMN;
        let large = if beside { [room[0] - COLUMN, room[1]] } else { [room[0], (room[1] - UNDER).max(UNDER)] };
        cx.room = large;
        self.hero(cx, &front, &others);
        cx.ui.set_cursor_screen_pos(if beside { [x + large[0], y] } else { [x, y + large[1]] });
        let rest = if beside { [COLUMN, room[1]] } else { [room[0], room[1] - large[1]] };
        let across = if beside { 1 } else { ((rest[0] / COLUMN) as usize).max(1) };
        self.plates(cx, pictures, Some(&front), &others, rest, across, place.words().0);
        cx.room = room;
        end_at(cx.ui, [x, y + room[1]]);
    }

    /// The one that is open, at the moment it is at: its pieces are taken
    /// hold of at rest.
    pub(super) fn moment(&mut self, cx: &mut Cx<'_, '_>, front: &Front) {
        self.hero(cx, front, &[]);
    }

    /// The one picked.
    fn hero(&mut self, cx: &mut Cx<'_, '_>, front: &Front, others: &[Front]) {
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
            .map(|((name, at), whole)| flat::Frame { name, at: if safe { *at } else { *whole }, below: Some(*whole) })
            .collect();
        marked.extend(lit.iter().map(|(name, at)| flat::Frame { name, at: *at, below: None }));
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
        if cx.focused && model::free(ui) && !walks {
            if ui.is_key_pressed_with_repeat(Key::Enter, false) {
                act = Some(MenusAction::Design(front.clone()));
            }
            let step = i32::from(ui.is_key_pressed(Key::PageDown)) - i32::from(ui.is_key_pressed(Key::PageUp));
            if let Some(next) = others.iter().position(|f| f == front).filter(|_| step != 0).and_then(|n| others.get(n.saturating_add_signed(step as isize))) {
                act = Some(MenusAction::Pick(next.clone()));
            }
        }
        cx.actions.extend(act.map(Action::Menus));
        let name = name_of(front);
        let window = cx.app.menus.window();
        let mut said = vec![(name.as_str(), t::TEXT)];
        let words = say_name(cx.app.menus.said());
        if cx.app.shapes.on {
            said.push(("All sizes", t::LABEL));
        } else {
            said.push((window.name, t::LABEL));
        }
        said.push((words, t::LABEL));
        let moment = cx.app.menus.play.moment(front).filter(|_| cx.app.menus.play.shows);
        if let Some(moment) = moment {
            said.push((moment.words().0, t::LABEL));
        }
        on_glass(ui, "menus-says", corner.map(|v| v + space::ICON), None, &said);
        if walks {
            ui.set_cursor_screen_pos([corner[0], corner[1] + area[1]]);
            still(ui, "##menus-walking", [room[0], foot], || walk::foot(ui, cx, room[0]));
        }
        end_at(ui, [corner[0], corner[1] + room[1]]);
    }

    /// Small pictures of `others`, `across` to a row, under what they are.
    #[allow(clippy::too_many_arguments)]
    fn plates(&mut self, cx: &mut Cx<'_, '_>, pictures: &mut Pictures, on: Option<&Front>, others: &[Front], room: [f32; 2], across: usize, title: &str) {
        let ui = cx.ui;
        scroll(ui, "##menus-shelf", room, || {
            row::group(ui, title);
            let [x, y] = ui.cursor_screen_pos();
            let width = ((ui.content_region_avail()[0] - GAP) / across as f32 - GAP).max(1.0).floor();
            let step = Plate::height(width) + GAP;
            for (n, front) in others.iter().enumerate() {
                let cell = [(n % across) as f32, (n / across) as f32];
                ui.set_cursor_screen_pos([x + GAP + cell[0] * (width + GAP), y + cell[1] * step]);
                self.plate(cx, pictures, front, on == Some(front), width);
            }
            end_at(ui, [x, y + others.len().div_ceil(across) as f32 * step]);
        });
    }

    fn plate(&mut self, cx: &mut Cx<'_, '_>, pictures: &mut Pictures, front: &Front, on: bool, width: f32) {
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
        let hit = Plate { id: &id, tip: Tip::new(&name, &does).note(&full).key(Bound::Own("Return")), picture, nothing: &nothing, mark, selected: on }.show(ui, width);
        if on && std::mem::take(&mut self.reveal) && !in_view {
            ui.set_scroll_here_y(0.5);
        }
        let mut go = (hit.hovered && ui.is_mouse_double_clicked(MouseButton::Left)) || hit.key(ui, Key::Enter);
        if let Some(_menu) = menu::context(ui, &id, &hit) {
            go |= MenuRow::new("menus-plate-open", "Open").icon(Icon::Open).does("Shows its pieces, to move and change them").show(ui);
            if MenuRow::new("menus-plate-copy", "Copy its name").icon(Icon::Duplicate).does("Puts it on the clipboard").show(ui) {
                crate::ui::interact::set_system_text(ui, &full);
            }
        }
        if go {
            cx.actions.push(Action::Menus(MenusAction::Design(front.clone())));
        } else if hit.clicked && !on {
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
