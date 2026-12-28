//! One popup for the World bar. Its plan and its pictures share a cursor,
//! distinct from the part held in the World until a pick is made.

use std::cell::Cell;

use dear_imgui_rs::{Key, MouseButton, TextureId, Ui};
use level_view::atlas::SIDE;

use super::card::picture;
use super::menu::{self, MenuRow};
use super::tips::Tip;
use super::tokens as t;
use super::touch::{end_at, fill, label, mid, passed_by, scroll, still, text, tight, touch};
use crate::theme;

pub(crate) struct Region<'a> {
    pub index: u16,
    pub name: Option<&'a str>,
    pub file: &'a str,
    pub picture: Option<TextureId>,
    pub floor: &'a [u8],
}

pub(crate) struct Picker<'a> {
    pub regions: &'a [Region<'a>],
    pub plan: Option<TextureId>,
    pub current: Option<u16>,
    pub previous: Option<u16>,
    pub follow: bool,
}

#[derive(Default)]
pub(crate) struct Choice {
    pub hover: Option<u16>,
    pub pick: Option<u16>,
    pub toggle: bool,
}

thread_local! {
    // Row zero is Follow me. A stationary mouse mustn't pull the cursor
    // back to the row under it on the next frame.
    static CURSOR: Cell<Option<(usize, [f32; 2])>> = const { Cell::new(None) };
}

impl Picker<'_> {
    fn keyboard(&self, ui: &Ui) -> Option<usize> {
        super::keys::own(true, true);
        let mouse = ui.io().mouse_pos();
        let cursor = CURSOR.get().filter(|(row, pos)| {
            !ui.is_window_appearing() && *row <= self.regions.len() && *pos == mouse
                && !ui.is_mouse_clicked(MouseButton::Left)
        }).map(|(row, _)| row);
        let next = ui.is_key_pressed(Key::DownArrow) || ui.is_key_pressed(Key::RightArrow);
        let prev = ui.is_key_pressed(Key::UpArrow) || ui.is_key_pressed(Key::LeftArrow);
        let cursor = if !ui.is_window_appearing() && (next || prev) {
            let from = cursor.unwrap_or_else(|| {
                self.regions.iter().position(|r| Some(r.index) == self.previous.or(self.current)).map_or(0, |i| i + 1)
            });
            let count = self.regions.len() + 1;
            Some(if next { (from + 1) % count } else { (from + count - 1) % count })
        } else {
            cursor
        };
        CURSOR.set(cursor.map(|row| (row, mouse)));
        cursor
    }

    pub(crate) fn show(
        &self, ui: &Ui, hits: impl Fn([f32; 2]) -> Vec<u16>, cycle: impl Fn([f32; 2]) -> Option<u16>,
    ) -> Choice {
        // The anchored popup consumes Escape on drop. Clear the preview now.
        if ui.is_key_pressed_with_repeat(Key::Escape, false) { return Choice::default(); }
        let opening = ui.is_window_appearing();
        let cursor = self.keyboard(ui);
        let _own = passed_by(ui);
        let enter = !opening && [Key::Enter, Key::KeypadEnter].into_iter().any(|key| ui.is_key_pressed_with_repeat(key, false));
        let [x, y] = ui.cursor_screen_pos();
        let [w, h] = ui.io().display_size();
        let width = (w * 0.46).clamp(210., 348.).floor();
        let side = (SIDE as f32).min(w - width - 36.).min(h - 100.).max(96.).floor();
        let mut choice = Choice::default();
        let mut overlap = false;
        ui.set_cursor_screen_pos([x + 4., y + 2.]);
        let tip = Tip::new("Level from above", "Go here and hold this BSP").note("Click again where floors overlap to visit the next BSP").beside();
        let map = touch(ui, "Level from above###bsp-plan", [side; 2], &tip);
        if map.hovered && cursor.is_none() {
            let mouse = ui.io().mouse_pos();
            let at = std::array::from_fn(|i| (mouse[i] - map.min[i]) * SIDE as f32 / side);
            let under = hits(at);
            choice.hover = self.previous.filter(|i| under.contains(i))
                .or_else(|| self.current.filter(|i| under.contains(i))).or_else(|| under.first().copied());
            if map.clicked {
                overlap = under.len() > 1;
                choice.pick = cycle(at);
                choice.hover = choice.pick;
            }
        }
        if let Some(row) = cursor.and_then(|i| i.checked_sub(1)) {
            choice.hover = Some(self.regions[row].index);
        }
        let reveal = if opening { self.current } else { choice.hover.filter(|i| Some(*i) != self.previous) };
        let header = t::size::MENU_ROW + 7.;
        ui.set_cursor_screen_pos([x + side + 8., y + 2.]);
        still(ui, "##bsp-switch", [width, header], || {
            choice.toggle = MenuRow::new("bsp-follow", "Follow me").check(self.follow).radio(cursor == Some(0))
                .does("Follow the game, shot, selection or camera").show(ui) || (enter && cursor == Some(0));
            menu::rule(ui);
        });
        ui.set_cursor_screen_pos([x + side + 8., y + 2. + header]);
        scroll(ui, "##bsp-rows", [width, side - header], || {
            for row in self.regions {
                row.show(ui, self.current, cursor.is_none(), &mut choice);
                if reveal == Some(row.index) { ui.set_scroll_here_y(0.5); }
            }
        });
        self.draw_plan(ui, [map.min, map.max], choice.hover);
        end_at(ui, [x + side + width + 12., y + side + 4.]);
        if enter && !choice.toggle {
            choice.pick = choice.hover.or(self.current);
        }
        if choice.pick.is_some() && !overlap {
            ui.close_current_popup();
            choice.hover = None;
        }
        choice
    }

    fn draw_plan(&self, ui: &Ui, bounds: [[f32; 2]; 2], hover: Option<u16>) {
        if let Some(tex) = self.plan {
            picture::part(ui, tex, bounds, [[0.; 2], [1.; 2]], theme::ink(theme::IMAGE));
            return;
        }
        let [a, b] = bounds;
        fill(&theme::paint(), a, b, t::WELL);
        for row in self.regions {
            if Some(row.index) != hover && Some(row.index) != self.current {
                silhouette(row.floor, bounds, t::DISABLED);
            }
        }
        for (index, ink) in [(self.current, t::TEXT), (hover, t::LINK)] {
            if let Some(row) = self.regions.iter().find(|r| Some(r.index) == index) {
                silhouette(row.floor, bounds, ink);
            }
        }
    }
}

impl Region<'_> {
    fn show(&self, ui: &Ui, current: Option<u16>, pointer: bool, choice: &mut Choice) {
        const HEIGHT: f32 = 62.;
        let tip = Tip::new(self.name.unwrap_or(self.file), "Go here and hold until Follow me is on again")
            .note(if self.name.is_some() { self.file } else { "" }).beside();
        let id = label(self.file, &format!("menu-bsp-pick-{}", self.index));
        let on = tight(ui, || touch(ui, &id, [ui.content_region_avail()[0].max(1.), HEIGHT], &tip));
        if on.hovered && pointer { choice.hover = Some(self.index); }
        if on.clicked { choice.pick = Some(self.index); }
        if !ui.is_item_visible() { return; }
        let dl = theme::paint();
        let [x, y] = on.min;
        let here = Some(self.index) == current;
        let lit = Some(self.index) == choice.hover;
        if lit { fill(&dl, on.min, on.max, t::SELECTED_CARD); }
        if here { fill(&dl, [x, y + 4.], [x + 3., y + HEIGHT - 4.], t::LINK); }
        text(ui, &dl, x + 8., y, HEIGHT, 24., if here { t::LINK } else { t::TEXT }, &format!("{:02}", self.index));
        let top = mid(y, HEIGHT, 54.);
        let bounds = [[x + 32., top], [x + 128., top + 54.]];
        if let Some(tex) = self.picture {
            picture::part(ui, tex, bounds, [[0.; 2], [1.; 2]], theme::ink(theme::IMAGE));
        } else {
            fill(&dl, bounds[0], bounds[1], t::WELL);
            if self.floor.contains(&255) {
                silhouette(self.floor, bounds, if lit || here { t::LINK } else { t::TEXT });
            } else {
                text(ui, &dl, x + 38., top, 54., 84., t::DIM, "No floor");
            }
        }
        let left = x + 136.;
        let room = on.max[0] - left - 6.;
        let mut file_y = y;
        if let Some(name) = self.name {
            text(ui, &dl, left, y - 9., HEIGHT, room, t::TEXT, name);
            file_y += 9.;
        }
        let file = super::words::fit_key(ui, self.file, room);
        text(ui, &dl, left, file_y, HEIGHT, room, if lit { t::ON_SELECTED_NOTE } else { t::DIM }, &file);
    }
}

/// Before the first texture upload the exact same floor mask can be
/// drawn directly, one run of covered pixels at a time.
fn silhouette(mask: &[u8], [a, b]: [[f32; 2]; 2], colour: [f32; 4]) {
    let dl = theme::paint();
    let side = (b[0] - a[0]).min(b[1] - a[1]);
    let scale = side / SIDE as f32;
    let left = mid(a[0], b[0] - a[0], side);
    for (y, line) in mask.chunks_exact(SIDE).enumerate() {
        let top = a[1] + y as f32 * scale;
        let mut x = 0;
        for run in line.chunk_by(|a, b| a == b) {
            if run[0] != 0 {
                let from = left + x as f32 * scale;
                fill(&dl, [from, top], [from + run.len() as f32 * scale, top + scale], colour);
            }
            x += run.len();
        }
    }
}
