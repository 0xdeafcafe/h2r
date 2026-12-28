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
    pub name: String,
    pub picture: Option<TextureId>,
    pub walls: &'a [u8],
    pub anchor: Option<[f32; 2]>,
}

pub(crate) struct Picker<'a> {
    pub regions: &'a [Region<'a>],
    pub plan: Option<TextureId>,
    pub marker: Option<[f32; 2]>,
    pub error: Option<&'a str>,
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
        let longest = self.regions.iter().map(|r| ui.calc_text_size(&r.name)[0]).fold(0., f32::max);
        let width = (longest + 106.).clamp(208., (w * 0.46).clamp(208., 348.)).ceil();
        let side = (SIDE as f32).min(w - width - 36.).min(h - 100.).max(96.).floor();
        let mut choice = Choice::default();
        let mut overlap = false;
        ui.set_cursor_screen_pos([x + 4., y + 2.]);
        let tip = Tip::new("Level from above", "Go here and hold this BSP").note("Click again where floors overlap to visit the next BSP").beside();
        let map = touch(ui, "Level from above###bsp-plan", [side; 2], &tip);
        let names = self.labels(ui, [map.min, map.max]);
        if map.hovered && cursor.is_none() {
            let mouse = ui.io().mouse_pos();
            let at = std::array::from_fn(|i| (mouse[i] - map.min[i]) * SIDE as f32 / side);
            let under = hits(at);
            let named = names.iter().find(|l| l.contains(mouse)).map(|l| l.index);
            choice.hover = named.or_else(|| self.previous.filter(|i| under.contains(i)))
                .or_else(|| self.current.filter(|i| under.contains(i))).or_else(|| under.first().copied());
            if map.clicked {
                overlap = named.is_none() && under.len() > 1;
                choice.pick = named.or_else(|| cycle(at));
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
        for label in &names {
            label.leader(choice.hover, self.current);
        }
        for label in &names {
            label.draw(ui, choice.hover, self.current);
        }
        end_at(ui, [x + side + width + 12., y + side + 4.]);
        if let Some(reason) = self.error {
            ui.set_cursor_screen_pos([x + 4., y + side + 8.]);
            super::words::paragraph(ui, reason, t::WARN, side + width);
        }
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
                walls(row.walls, bounds, t::DIM);
            }
        }
        for (index, ink) in [(self.current, t::TEXT), (hover, t::LINK)] {
            if let Some(row) = self.regions.iter().find(|r| Some(r.index) == index) {
                walls(row.walls, bounds, ink);
            }
        }
    }
}

impl Region<'_> {
    fn show(&self, ui: &Ui, current: Option<u16>, pointer: bool, choice: &mut Choice) {
        const HEIGHT: f32 = 22.;
        let tip = Tip::new(&self.name, "Go here and hold until Follow me is on again")
            .picture(self.picture).beside();
        let id = label(&self.name, &format!("menu-bsp-pick-{}", self.index));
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
        let top = mid(y, HEIGHT, 20.);
        let bounds = [[x + 32., top], [x + 68., top + 20.]];
        if let Some(tex) = self.picture {
            picture::part(ui, tex, bounds, [[0.; 2], [1.; 2]], theme::ink(theme::IMAGE));
        } else {
            fill(&dl, bounds[0], bounds[1], t::WELL);
            walls(self.walls, bounds, if lit || here { t::LINK } else { t::TEXT });
        }
        let left = x + 76.;
        let room = on.max[0] - left - 6.;
        let name = super::words::fit_key(ui, &self.name, room);
        text(ui, &dl, left, y, HEIGHT, room, if lit || here { t::TEXT } else { t::LABEL }, &name);
    }
}

/// The first frame can precede the texture upload. Draw only the wall
/// intersections at walking height, never the filled floor polygons.
fn walls(mask: &[u8], [a, b]: [[f32; 2]; 2], colour: [f32; 4]) {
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

type Point = [f32; 2];
type Rect = [Point; 2];

struct Label {
    index: u16,
    name: String,
    anchor: Point,
    rect: Rect,
}

impl Picker<'_> {
    fn labels(&self, ui: &Ui, bounds: Rect) -> Vec<Label> {
        let [[x, y], [right, _]] = bounds;
        let scale = (right - x) / SIDE as f32;
        let project = |[u, v]: Point| [x + u * scale, y + v * scale];
        let mut occupied = Vec::new();
        // Keep clear of the arrow even when it is clamped at the plan edge.
        if let Some(marker) = self.marker {
            let at = project(marker.map(|v| v.clamp(10., SIDE as f32 - 11.)));
            occupied.push([at.map(|v| v - 11.), at.map(|v| v + 11.)]);
        }
        let mut labels = Vec::new();
        for row in self.regions {
            let Some(anchor) = row.anchor.map(project) else { continue };
            let name = super::words::fit_key(ui, &row.name, (right - x - 14.).min(146.));
            let size = [(ui.calc_text_size(&name)[0] + 10.).ceil(), ui.text_line_height().ceil() + 4.];
            if let Some(rect) = label_rect(bounds, anchor, size, &occupied) {
                occupied.push(rect);
                labels.push(Label { index: row.index, anchor, rect, name });
            }
        }
        labels
    }
}

impl Label {
    fn contains(&self, at: Point) -> bool {
        (0..2).all(|k| at[k] >= self.rect[0][k] && at[k] < self.rect[1][k])
    }

    fn colour(&self, hover: Option<u16>, current: Option<u16>) -> [f32; 4] {
        if Some(self.index) == hover || Some(self.index) == current { t::STAGE_LINK } else { t::MARK }
    }

    fn leader(&self, hover: Option<u16>, current: Option<u16>) {
        let dl = theme::paint();
        let [a, b] = self.rect;
        let end: Point = std::array::from_fn(|i| self.anchor[i].clamp(a[i], b[i]));
        // Stop short of the standing point, where a pick places the arrow.
        let dx = end[0] - self.anchor[0];
        let dy = end[1] - self.anchor[1];
        let d = dx.hypot(dy);
        if d > 12. {
            let from = [self.anchor[0] + 10. * dx / d, self.anchor[1] + 10. * dy / d];
            dl.add_line(from, end, theme::ink(t::MARK_EDGE)).thickness(3.).build();
            dl.add_line(from, end, theme::ink(self.colour(hover, current))).build();
        }
    }

    fn draw(&self, ui: &Ui, hover: Option<u16>, current: Option<u16>) {
        let dl = theme::paint();
        let [a, b] = self.rect;
        fill(&dl, a, b, t::MARK_EDGE);
        text(ui, &dl, a[0] + 5., a[1], b[1] - a[1], b[0] - a[0] - 9., self.colour(hover, current), &self.name);
    }
}

/// Search outward from the standing point. Coincident storeys keep
/// separate names and hit targets, in a stable order across hover changes.
fn label_rect(bounds: Rect, at: Point, size: Point, occupied: &[Rect]) -> Option<Rect> {
    let [[x, y], [right, bottom]] = bounds;
    let [w, h] = size;
    if w + 4. > right - x || h + 4. > bottom - y { return None; }
    let left = at[0] - w * 0.5;
    let top = at[1] - h * 0.5;
    let mut best = None;
    let mut distance = f32::INFINITY;
    for step in 0..=((bottom - y) / (h + 2.)).ceil() as usize {
        let delta = 16. + h * 0.5 + step as f32 * (h + 2.);
        if delta > distance + h { break; }
        for u in [left, at[0] - w - 14., at[0] + 14.] {
            for v in [top - delta, top + delta, top] {
                let a = [u.clamp(x + 2., right - w - 2.), v.clamp(y + 2., bottom - h - 2.)];
                let b = [a[0] + w, a[1] + h];
                let overlaps = |[lo, hi]: &Rect| (0..2).all(|i| a[i] < hi[i] + 2. && b[i] > lo[i] - 2.);
                if occupied.iter().any(overlaps) { continue; }
                let dx = at[0] - at[0].clamp(a[0], b[0]);
                let dy = at[1] - at[1].clamp(a[1], b[1]);
                if dx.hypot(dy) < 10. { continue; }
                let d = (a[0] - left).hypot(a[1] - top);
                if d < distance {
                    distance = d;
                    best = Some([a, b]);
                }
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bsp_labels_avoid_the_camera_and_each_other_at_a_shared_entrance() {
        let mut taken = vec![[[4., 4.], [26., 26.]]];
        for width in [86., 120., 68., 96.] {
            let rect = label_rect([[0.; 2], [360.; 2]], [15.; 2], [width, 18.], &taken).unwrap();
            assert!(rect[0].iter().all(|&v| v >= 0.));
            assert!(rect[1].iter().all(|&v| v <= 360.));
            for other in &taken {
                assert!((0..2).any(|i| rect[0][i] >= other[1][i] || rect[1][i] <= other[0][i]));
            }
            taken.push(rect);
        }
    }
}
