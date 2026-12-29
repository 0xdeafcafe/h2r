//! The screens and the HUDs to look at: the one picked as large as there is
//! room for, as it moves, and the others a player meets in the same place in
//! a column beside it, or under it where the page is narrow. With no HUD to
//! begin with, every HUD there is stands as a picture to open.

use std::sync::Arc;

use dear_imgui_rs::{Key, MouseButton, TextureId, Ui};

use super::pictures::{Pictures, Small};
use super::{Rows, full_name, no_disc, walk};
use crate::app::Action;
use crate::app::map_pack::Picture;
use crate::app::menus::MenusAction;
use crate::app::menus::places::{Place, name_of};
use crate::app::pieces::{Front, SIZE};
use crate::app::ui_screens::scene::Step;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::flat::{Flat, Hit, View};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Edge, Len, Pad};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tile::Plate;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{Touch, still};
use crate::ui::kit::{bar, feedback, flat, row, words};
use crate::ui::screens::{hud, model};
use crate::ui::shell::Cx;

/// What the GPU has the large picture as.
const KEY: &str = "menus-shown";
/// The HUDs there are to show are looked up again after this many seconds.
const AGAIN: f64 = 2.0;
/// And while there are none, as their map is read.
const SOON: f64 = 0.25;
const GAP: f32 = space::WORD;
const NEARBY: usize = 4;
const SHELF_W: f32 = size::MENU_SHELF;
const SHELF_PICTURE: f32 = size::MENU_SHELF_PICTURE;

/// Protect a 4:3 picture at actual size when there is room. On a
/// portrait canvas keep the names below, leaving at least one visible.
fn neighbours_at([w, h]: [f32; 2]) -> (Edge, f32) {
    let [min, _] = size::SCREEN_STRIP;
    let beside = w >= SIZE[0] + min
        || (w >= 3.0 * min && w > h * 1.25 && h < SIZE[1] + size::PANE_TOOLS + size::row());
    if beside {
        let column = (w - SIZE[0]).clamp(min, SHELF_W).min(w - min).floor();
        (Edge::Right, column)
    } else {
        let cards = Plate::height(size::SCREEN_THUMB[0]) + 2.0 * GAP;
        let under = (2.0 * size::PANE_TOOLS + cards).min(h * 0.4).floor();
        (Edge::Bottom, under)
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

fn shelf_head<'a>(
    ui: &Ui,
    head: Area,
    place: &str,
    count: usize,
    [prev, next]: [Option<&'a Front>; 2],
    free: bool,
) -> Option<&'a Front> {
    let mut pick = None;
    head.paint(t::WINDOW).draw(ui, |bar| {
        bar::pane_tools(ui, bar.width(), 2.0 * size::TOOL + bar::NEXT, |end| match end {
            bar::End::Left => bar::said(ui, &format!("{place} {count}")),
            bar::End::Right => {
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
    });
    pick
}

enum PlateLayout {
    Beside(f32),
    Below,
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
    /// The group with its full gallery open in the strip.
    expanded: Option<Place>,
    /// Keep a visible card in place when it is picked, including between
    /// the two presses that open it.
    first: Option<(Place, usize)>,
    /// The large picture that is shown, by its number. It stays while the next
    /// one is on its way.
    shown: Option<(Front, u64, Arc<Picture>)>,
    /// How far the scene behind a menu of the game is.
    pub step: Option<Step>,
    /// The HUDs that draw something, and when they were looked up.
    huds: Option<(f64, u32, Vec<Front>)>,
}

impl Shelf {
    fn open_level(cx: &mut Cx<'_, '_>, room: [f32; 2]) {
        let act = ("Open a level", "Choose a level on Home to see and edit its HUD", Bound::Own("Return"));
        let pressed = feedback::empty_keyed(cx.ui, "menus-open-level", Icon::Level, "This HUD needs a level",
            "Open a campaign or multiplayer level that contains it.", Some(act), room);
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
        let (ui, room) = (cx.ui, cx.room);
        let Some(front) = front else {
            if others.is_empty() {
                if cx.app.menus_huds_reading() {
                    feedback::quiet(ui, "Reading the HUDs from the disc\u{2026}", room);
                    return;
                }
                if cx.app.loaded_map().is_none() {
                    return Self::open_level(cx, room);
                }
                let why = cx.app.menus_huds_why().map(str::to_owned);
                let hint = why.unwrap_or_else(|| if cfg!(feature = "native") { "Open a disc or a level to see its HUDs" } else { "Open a map on Home to see its HUDs" }.to_owned());
                feedback::empty(cx.ui, "menus-no-huds", Icon::Picture, "There is no HUD to show", &hint, None, room);
                return;
            }
            return self.gallery(cx, pictures, &others, Area::here(ui, room));
        };
        let mut page = Dock::new(ui, Area::here(ui, room));
        let (edge, span) = neighbours_at(room);
        let neighbours = page.cut(edge, Len::Is(span));
        page.fill(|picture| self.hero(cx, &front, picture));
        neighbours.draw(ui, |strip| self.neighbours(cx, pictures, &front, &others, strip, edge == Edge::Right));
    }

    /// The one that is open, at the moment it is at: its pieces are taken
    /// hold of at rest.
    pub(super) fn moment(&mut self, cx: &mut Cx<'_, '_>, front: &Front) {
        let area = Area::here(cx.ui, cx.room);
        self.hero(cx, front, area);
    }

    fn hero(&mut self, cx: &mut Cx<'_, '_>, front: &Front, area: Area) {
        if self.shown.as_ref().is_some_and(|(of, ..)| of != front) {
            self.shown = None;
        }
        if cx.app.menus_needs_level(front) {
            self.shown = None;
            self.step = None;
            return Self::open_level(cx, area.size());
        }
        let ui = cx.ui;
        self.step = front.is_menu().then(|| {
            cx.app.sync_ui_level();
            cx.app.menu_scene_step()
        });
        if self.step.is_some_and(|step| step != Step::Done) {
            crate::perf::keep_drawing("menu scene");
        }
        let mut desk = Dock::new(ui, area);
        let walk = cx.app.menus.walk.on.then(|| desk.cut(Edge::Bottom, Len::Is(size::PANE_TOOLS)));
        desk.fill(|picture| self.preview(cx, front, picture));
        if let Some(walk) = walk {
            walk.draw(ui, |bar| still(ui, "##menus-walking", bar.size(), || walk::foot(ui, cx, bar.width())));
        }
    }

    fn preview(&mut self, cx: &mut Cx<'_, '_>, front: &Front, picture: Area) {
        let ui = cx.ui;
        let area = picture.size();
        let (corner, edge) = picture.corners();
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
                if ui.is_mouse_hovering_rect(corner, edge) {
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
        let on_it = ui.is_mouse_hovering_rect(corner, edge);
        if on_it && ui.is_window_hovered_with_flags(dear_imgui_rs::WindowHoveredFlags::CHILD_WINDOWS) && ui.is_mouse_double_clicked(MouseButton::Left) {
            act = Some(MenusAction::Design(front.clone()));
        }
        cx.actions.extend(act.map(Action::Menus));
    }

    /// The header and footer stay in view while all screens are browsed.
    fn neighbours(&mut self, cx: &mut Cx<'_, '_>, pictures: &mut Pictures, front: &Front, others: &[Front], area: Area, beside: bool) {
        let ui = cx.ui;
        let place = Place::of(front);
        let here = others.iter().position(|f| f == front);
        let prev = here.and_then(|n| n.checked_sub(1)).and_then(|n| others.get(n));
        let next = here.and_then(|n| others.get(n + 1));
        let free = cx.focused && model::free(ui) && !cx.app.menus.walk.on;
        self.expanded = self.expanded.filter(|p| *p == place);
        let expanded = self.expanded.is_some();
        let mut pick = None;
        let mut open = false;
        still(ui, "##menus-strip", area.size(), || {
            let frame = Area::here(ui, area.size());
            let mut strip = Dock::new(ui, frame);
            let head = strip.cut(Edge::Top, Len::Is(size::PANE_TOOLS));
            pick = shelf_head(ui, head, place.words().0, others.len(), [prev, next], free);
            let [min, max] = size::SCREEN_THUMB;
            let room = strip.rest();
            let card_height = Plate::height(min) + 2.0 * GAP;
            let compact = !beside && room.height() < card_height;
            let gap = if beside || compact { 0.0 } else { GAP };
            let available_h = room.height() - size::PANE_TOOLS;
            let fit = if compact {
                1
            } else if beside {
                (available_h / Plate::beside_height(SHELF_PICTURE)).round() as usize
            } else {
                ((room.width() - GAP) / (max + GAP)) as usize
            };
            let nearby = fit.clamp(1, NEARBY);
            // After reserving Show all, leave room for the same kind of
            // entry. A footer cannot turn a thumbnail into a sliver.
            let entry_height = if beside || compact { size::row() } else { card_height };
            let foot = (others.len() > nearby && available_h >= entry_height)
                .then(|| strip.cut(Edge::Bottom, Len::Is(size::PANE_TOOLS)));
            let list = strip.rest();
            if !others.is_empty() {
                let child = if expanded { "##menus-shelf-all" } else { "##menus-shelf-nearby" };
                list.scroll(ui, child, |column| column.inset(Pad::all(gap), |column| column.put(|available| {
                    let image = if compact {
                        0.0
                    } else if beside {
                        let by_height = (list.height() / nearby as f32 - (size::MENU_SHELF_ROW - SHELF_PICTURE * 0.75)) / 0.75;
                        by_height.clamp(1.0, SHELF_PICTURE).min(available * 0.6).floor().max(1.0)
                    } else {
                        ((list.height() - 2.0 * gap - size::row()) / 0.75).floor().clamp(1.0, max).min(available)
                    };
                    let count = if beside || compact { nearby } else { (((available + gap) / (image + gap)) as usize).clamp(1, nearby) };
                    let on = here.unwrap_or(0);
                    let first = self.first.filter(|(was, _)| *was == place).map_or(on.saturating_sub(count / 2), |(_, first)| first);
                    let first = first.clamp(on.saturating_sub(count - 1), on).min(others.len().saturating_sub(count));
                    self.first = Some((place, first));
                    let shown = if expanded { others } else { &others[first..(first + count).min(others.len())] };
                    let width = if beside || compact { available } else { image };
                    let tall = if beside { Plate::beside_height(image) } else { Plate::height(image) };
                    let cells = vec![[width, tall]; shown.len()];
                    layout::flow(ui, available, [gap; 2], &cells, |n, cell| {
                        let other = &shown[n];
                        let selected = other == front;
                        let visible = ui.is_rect_visible(cell.size());
                        let look = (!compact).then_some(if beside { PlateLayout::Beside(image) } else { PlateLayout::Below });
                        let (hit, opened) = Self::plate(cx, pictures, other, cell.width(), visible, selected, look);
                        if selected && std::mem::take(&mut self.reveal) && !visible {
                            ui.set_scroll_here_y(0.5);
                        }
                        if opened || hit.clicked && !selected {
                            pick = Some(other);
                            open = opened;
                        }
                    });
                })));
            }
            if let Some(foot) = foot {
                foot.pad(Pad { left: GAP, right: GAP, ..Pad::default() }).draw(ui, |bar| {
                    let caption = if expanded { "Show fewer".to_owned() } else { format!("Show all {}", others.len()) };
                    let button = Button::new("menus-strip-all", &caption, "Expand or shorten this group's thumbnail strip").tone(Tone::Link);
                    if button.width(button.natural(ui).min(bar.width())).show(ui) {
                        self.expanded = (!expanded).then_some(place);
                        self.reveal = true;
                    }
                });
            }
        });
        if open || (free && pick.is_none() && !cx.app.menus_needs_level(front) && ui.is_key_pressed_with_repeat(Key::Enter, false)) {
            cx.actions.push(Action::Menus(MenusAction::Design(pick.unwrap_or(front).clone())));
        } else if let Some(pick) = pick {
            cx.actions.push(Action::Menus(MenusAction::Pick(pick.clone())));
        }
    }

    /// The HUD gallery before a HUD has been selected.
    fn gallery(&mut self, cx: &mut Cx<'_, '_>, pictures: &mut Pictures, others: &[Front], area: Area) {
        let ui = cx.ui;
        area.scroll(ui, "##menus-shelf", |column| {
            column.put(|_| row::group(ui, "Every HUD, to open"));
            column.inset(Pad::all(GAP), |cards| cards.put(|width| {
                let cols = ((width + GAP) / (size::SCREEN_STRIP[1] + GAP)) as usize;
                let cols = cols.clamp(1, others.len());
                let card = ((width + GAP) / cols as f32 - GAP).floor().max(1.0);
                layout::tiles(ui, width, [card, Plate::height(card)], GAP, others.len(), |n, cell| {
                    let front = &others[n];
                    let card_area = cell.stick(crate::ui::kit::layout::Stick::Top, [card, cell.height()]);
                    card_area.draw(ui, |card_area| {
                        let visible = ui.is_rect_visible(card_area.size());
                        let (hit, opened) = Self::plate(cx, pictures, front, card_area.width(), visible, false, Some(PlateLayout::Below));
                        if opened {
                            cx.actions.push(Action::Menus(MenusAction::Design(front.clone())));
                        } else if hit.clicked {
                            cx.actions.push(Action::Menus(MenusAction::Pick(front.clone())));
                        }
                    });
                });
            }));
        });
    }

    fn plate(cx: &mut Cx<'_, '_>, pictures: &mut Pictures, front: &Front, width: f32, visible: bool, selected: bool, layout: Option<PlateLayout>) -> (Touch, bool) {
        let ui = cx.ui;
        let (name, full) = (name_of(front), full_name(front));
        let id = format!("menus-plate-{full}");
        let does = "Press to preview. Double press to open in Design.";
        let Some(layout) = layout else {
            let row = row::Row::new(&id, &name).icon(Icon::Picture).list()
                .does(does).selected(selected, cx.focused).show_width(ui, width);
            let opened = context(cx, &id, &row.at, &full) || row.opened;
            return (row.at, opened);
        };
        let mut does = does.to_owned();
        let (picture, pixels, nothing) = if visible {
            match pictures.get(cx, front) {
                Small::Ready(texture, size) => (Some(texture), size, ""),
                Small::Coming => (None, [4, 3], "Drawing preview…"),
                Small::Failed(why) => {
                    does = why;
                    (None, [4, 3], "No preview")
                }
            }
        } else {
            (None, [4, 3], "")
        };
        let found = if visible { pictures.found(cx, front) } else { Vec::new() };
        let count = found.len().to_string();
        if !found.is_empty() {
            does = found.join("\n");
        }
        let mark = (!found.is_empty()).then_some((Icon::Warning, count.as_str()));
        let tip = Tip::new(&name, &does).note(&full).key(Bound::Focused("Return"));
        let plate = Plate { id: &id, tip, picture, nothing, mark, selected };
        let hit = match layout {
            PlateLayout::Beside(image) => plate.beside(ui, width, image, pixels),
            PlateLayout::Below => plate.show_as(ui, width, pixels),
        };
        let opened = context(cx, &id, &hit, &full) || (hit.hovered && ui.is_mouse_double_clicked(MouseButton::Left)) || hit.return_pressed(ui);
        (hit, opened)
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
            && now - at < if huds.is_empty() || cx.app.menus_huds_reading() { SOON } else { AGAIN }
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
    use crate::headless::Headless;

    fn bounds(h: &Headless, child: &str) -> [f32; 4] {
        h.scene.windows.iter().find(|win| win.name.rsplit('/').next().unwrap_or("").starts_with(child))
            .unwrap_or_else(|| panic!("missing {child}")).rect
    }

    fn audit(h: &Headless, child: &str, label: &str, scroll_axis: Option<usize>) -> [f32; 4] {
        let area = bounds(h, child);
        let rows: Vec<_> = h.scene.items.iter().filter(|item| item.label.contains(label)).collect();
        assert!(!rows.is_empty(), "missing {label}");
        let failures = crate::ui::kit::audit::check_contained(rows, area, scroll_axis);
        assert!(failures.is_empty(), "{failures:?}");
        area
    }

    #[test]
    fn the_neighbour_buttons_and_keys_step_through_the_same_group() {
        page(|h, app| {
            h.resize([1800.0, 900.0]);
            let groups = app.menus_screens();
            let (_, rows) = groups.iter().find(|(place, _)| *place == Place::Lobby).unwrap();
            let (first, second) = (&rows[0].front, &rows[1].front);
            app.dispatch(Action::Menus(MenusAction::Pick(first.clone())));
            frames(h, app, 4);
            let name = format!("Lobby  /  {}###menus-current", name_of(first));
            assert!(h.scene.find(&name).is_ok());
            let picture = h.scene.find("win:##menus-large-room").unwrap().0;
            let row = format!("###menus-plate-{}", full_name(second));
            let strip = audit(h, "##menus-shelf-nearby", "###menus-plate-", None);
            assert!(strip[0] >= picture[2] - 1.0, "the thumbnails stand beside the preview");
            let card = h.scene.find(&row).unwrap().0;
            assert!(card[3] - card[1] > 2.0 * size::row(), "the thumbnail is large");
            assert!(h.scene.find(&format!("Show all {}###menus-strip-all", rows.len())).is_ok());

            press(h, app, "screen-menus>##menus-next", Button::Left);
            assert_eq!(app.menus_picked().as_ref(), Some(second));
            press(h, app, "screen-menus>##menus-previous", Button::Left);
            assert_eq!(app.menus_picked().as_ref(), Some(first));
            for (key, want) in [(Key::PageUp, first), (Key::PageDown, second), (Key::PageUp, first)] {
                h.step(app, &Step::Key(key, 1)).unwrap();
                assert_eq!(app.menus_picked().as_ref(), Some(want));
            }
            // Guilty Spark's hint about this page comes by itself, in the corner
            // where the strip's button is. It comes once.
            app.spark.hush();
            frames(h, app, 2);
            let (_, [x, y]) = h.scene.find("###menus-strip-all").unwrap();
            press(h, app, "###menus-strip-all", Button::Left);
            let over = |w: &&crate::probe::Window| w.rect[0] <= x && x <= w.rect[2] && w.rect[1] <= y && y <= w.rect[3];
            let over: Vec<_> = h.scene.windows.iter().filter(over).map(|w| &w.name).collect();
            assert!(h.scene.find("Show fewer###menus-strip-all").is_ok(), "the press opens the strip: {over:?} at {x}, {y}");
            audit(h, "##menus-shelf-all", "###menus-plate-", Some(1));
            assert_eq!(app.menus_picked().as_ref(), Some(first));
            press(h, app, "###menus-strip-all", Button::Left);
            h.resize([960.0, 900.0]);
            frames(h, app, 5);
            let picture = h.scene.find("win:##menus-large-room").unwrap().0;
            let strip = audit(h, "##menus-shelf-nearby", "###menus-plate-", None);
            assert!(strip[1] >= picture[3] - 1.0, "the thumbnails move below it");
            press(h, app, &row, Button::Left);
            assert_eq!(app.menus_view(), PageView::Screens);
            assert_eq!(app.menus_picked().as_ref(), Some(second));
            h.step(app, &Step::Key(Key::Enter, 1)).unwrap();
            assert_eq!(app.menus_open().as_ref(), Some(second));
        });
    }

    #[test]
    fn the_design_kit_thumbnails_stay_in_their_strip() {
        page(|h, app| {
            app.dispatch(Action::Menus(MenusAction::Design(Front::Ours("layout.list".into()))));
            app.frame.panes.edit("menus-design").show("views", crate::ui::shell::Place::Foot);
            frames(h, app, 6);
            let strip = audit(h, "##menus-view-strip", "###menus-strip-", Some(0));
            let pane = h.scene.find("win:pane-menus-design-views").unwrap().0;
            assert!(strip[1] >= pane[1] && strip[3] <= pane[3] + 1.0);
            // All of them do not fit side by side, and what a card says under
            // it is over the bar.
            let card = h.scene.find("###menus-strip-list").unwrap().0;
            assert!(card[3] + size::CAPTION_LINE <= strip[3] - crate::theme::SCROLLBAR_W, "{card:?} in {strip:?}");
            assert!(h.scene.items.iter().all(|i| !i.label.contains("###menus-plate-")), "Design has its own strip");
        });
    }
}
