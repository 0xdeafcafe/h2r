//! One popup for the World bar. Its plan and its pictures share a cursor,
//! distinct from the part held in the World until a pick is made.

use std::cell::Cell;

use dear_imgui_rs::{Key, MouseButton, TextureId, Ui, sys};
use level_view::atlas::{Frame, PIXELS, SIDE};
use crate::app::rendered_bsp::pictures::{DIM, Layer};

mod rows;

use super::card::picture;
use super::layout::{self, Area, Dock, Len, Pad};
use super::menu;
use super::tips::Tip;
use super::tokens as t;
use super::touch::{fill, passed_by, still, text, touch};
use crate::theme;

pub(crate) struct Region<'a> {
    pub index: u16,
    pub name: String,
    pub picture: Option<TextureId>,
    pub layer: Option<&'a Layer>,
}

pub(crate) struct Picker<'a> {
    pub regions: &'a [Region<'a>],
    pub view: Frame,
    pub marker: Option<(Point, [f32; 3])>,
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
    pub frame: Option<u16>,
    pub view: Option<Frame>,
}

thread_local! {
    static DRAGGED: Cell<bool> = const { Cell::new(false) };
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
        let [w, h] = ui.io().display_size();
        let longest = self.regions.iter().map(|r| ui.calc_text_size(&r.name)[0]).fold(0., f32::max);
        let width = (longest + rows::LEADING).clamp(208., (w * 0.46).clamp(208., 348.)).ceil();
        let side = (SIDE as f32).min(w - width - 36.).min(h - 100.).max(96.).floor();
        let gap = t::space::GROUP;
        layout::column_wide(ui, side + width + 3.0 * gap, |column| {
            column.inset(Pad::sides(gap, gap / 2.0), |body| {
                let choice = body.band(side, |area| self.panel(ui, area, hits, cycle)).unwrap_or_default();
                if let Some(reason) = self.error {
                    body.gap(gap);
                    body.put(|width| super::words::paragraph(ui, reason, t::WARN, width));
                }
                choice
            })
        })
    }

    fn panel(
        &self, ui: &Ui, area: Area, hits: impl Fn([f32; 2]) -> Vec<u16>, cycle: impl Fn([f32; 2]) -> Option<u16>,
    ) -> Choice {
        let opening = ui.is_window_appearing();
        let cursor = self.keyboard(ui);
        let _own = passed_by(ui);
        let enter = !opening && [Key::Enter, Key::KeypadEnter].into_iter().any(|key| ui.is_key_pressed_with_repeat(key, false));
        let side = area.height();
        let panes = area.columns(&[Len::Is(side), Len::REST], t::space::GROUP);
        let mut choice = Choice::default();
        let mut overlap = false;
        let tip = Tip::new("Level from above", "Scroll to zoom, drag to pan")
            .note("Double-click empty space to fit all. Click again to cycle overlapping floors.").beside();
        let Some(map) = panes[0].draw(ui, |plan| touch(ui, "Level from above###bsp-plan", plan.size(), &tip)) else {
            return choice;
        };
        let names = self.labels(ui, [map.min, map.max]);
        if map.pressed || opening { DRAGGED.set(false); }
        if map.held && ui.is_mouse_dragging(MouseButton::Left) {
            DRAGGED.set(true);
            let mut view = self.view;
            view.pan(ui.io().mouse_delta().map(|d| d/side));
            choice.view = Some(view);
        }
        if map.hovered && cursor.is_none() {
            let mouse = ui.io().mouse_pos();
            let at = std::array::from_fn(|i| (mouse[i] - map.min[i]) / side);
            // SAFETY: claim this kit item's wheel in the active UI context.
            unsafe { sys::igSetKeyOwner(sys::ImGuiKey_MouseWheelY as sys::ImGuiKey, map.id, 0) };
            let wheel = ui.io().mouse_wheel();
            if wheel != 0. {
                let mut view = self.view;
                view.zoom(at, wheel);
                choice.view = Some(view);
            }
            let under = hits(at);
            let named = names.iter().find(|l| l.contains(mouse)).map(|l| l.index);
            choice.hover = named.or_else(|| self.previous.filter(|i| under.contains(i)))
                .or_else(|| self.current.filter(|i| under.contains(i))).or_else(|| under.first().copied());
            if ui.is_mouse_double_clicked(MouseButton::Left) && named.is_none() && under.is_empty() {
                choice.view = Some(Frame::default());
                DRAGGED.set(true);
            }
            if map.clicked && !DRAGGED.get() {
                overlap = named.is_none() && under.len() > 1;
                choice.pick = named.or_else(|| cycle(at));
                choice.hover = choice.pick;
            }
        }
        if let Some(row) = cursor.and_then(|i| i.checked_sub(1)) {
            choice.hover = Some(self.regions[row].index);
            choice.frame = choice.hover;
        }
        let reveal = if opening { self.current } else { choice.hover.filter(|i| Some(*i) != self.previous) };
        let mut list = Dock::new(ui, panes[1]);
        list.top(t::size::LINK_ROW + menu::RULE_HEIGHT, |header| {
            still(ui, "##bsp-switch", header.size(), || {
                choice.toggle = rows::follow(ui, self.follow, cursor == Some(0)) || (enter && cursor == Some(0));
                menu::rule(ui);
            });
        });
        list.rest().scroll(ui, "##bsp-rows", |column| {
            for row in self.regions {
                column.put(|_| row.show(ui, self.current, cursor.is_none(), &mut choice));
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
        if enter && !choice.toggle {
            choice.pick = choice.hover.or(self.current);
        }
        if choice.pick.is_some() && !overlap {
            ui.close_current_popup();
            choice.hover = None;
        }
        choice
    }

    fn draw_plan(&self, ui: &Ui, bounds: Rect, hover: Option<u16>) {
        let [a,b] = bounds;
        let size = b[0]-a[0];
        let place = |uv: Point| [a[0]+uv[0]*size, a[1]+uv[1]*size];
        fill(&theme::paint(), a, b, t::WELL);
        let mut order: Vec<_> = self.regions.iter().collect();
        order.sort_by_key(|row| (Some(row.index) == hover, Some(row.index) == self.current));
        ui.with_clip_rect(a, b, true, || {
            for row in order {
                let Some(layer) = row.layer else { continue };
                let Some(tex) = layer.texture else { continue };
                let frame = layer.data.frame;
                let min = place(self.view.uv(frame.min));
                let span = size * frame.span / self.view.span;
                let max = min.map(|v| v + span);
                if (0..2).any(|k| max[k] <= a[k] || min[k] >= b[k]) { continue; }
                let here = Some(row.index) == self.current;
                let faded = !here && self.current.is_some() && Some(row.index) != hover;
                let tint = if faded { [DIM, DIM, DIM, 1.] } else { theme::IMAGE };
                picture::part(ui, tex, [min,max], [[0.;2],[1.;2]], tint);
                if here {
                    let dl = theme::paint();
                    let at = |p: [u16;2]| [0,1].map(|i| min[i] + f32::from(p[i]) * span / PIXELS as f32);
                    for &[from,to] in &layer.data.edges {
                        dl.add_line(at(from), at(to), theme::ink(t::STAGE_LINK)).thickness(0.8).build();
                    }
                }
            }
            if let Some((uv, [x,y,_])) = self.marker && visible(uv) {
                let [cx,cy] = place(uv);
                let (sin,cos) = (-y).atan2(x).sin_cos();
                let p = |u: f32, v: f32| [cx + u*cos - v*sin, cy + u*sin + v*cos];
                let dl = theme::paint();
                for (s,ink) in [(1.35,t::MARK_EDGE), (1.,t::MARK)] {
                    for side in [-1.,1.] {
                        dl.triangle(p(9.*s,0.), p(-6.*s,5.*side*s), p(-3.*s,0.), theme::ink(ink));
                    }
                }
            }
        });
    }
}

fn visible(uv: Point) -> bool { uv.iter().all(|v| (0.0..1.).contains(v)) }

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
        let [[x,y], [right,bottom]] = bounds;
        let size = right-x;
        let place = |uv: Point| [x+uv[0]*size, y+uv[1]*size];
        let mut occupied = Vec::new();
        if let Some((uv,_)) = self.marker && visible(uv) {
            let at = place(uv);
            occupied.push([at.map(|v| v-11.), at.map(|v| v+11.)]);
        }
        // Reserve every visible piece first, including neighbours. Derive
        // anchors from the picture, independently of selection or camera.
        let mut areas = Vec::new();
        for row in self.regions {
            let Some(layer) = row.layer else { continue };
            let frame = layer.data.frame;
            let pitch = size * frame.span / self.view.span / 32.;
            let mut cells = Vec::new();
            for tile in &layer.data.tiles {
                let origin = place(self.view.uv(frame.point(tile.map(|n| f32::from(n)/32.))));
                let a = [origin[0].max(x),origin[1].max(y)];
                let b = [(origin[0]+pitch).min(right),(origin[1]+pitch).min(bottom)];
                if a[0] >= b[0] || a[1] >= b[1] { continue; }
                occupied.push([a,b]);
                cells.push([(a[0]+b[0])*0.5,(a[1]+b[1])*0.5]);
            }
            if !cells.is_empty() { areas.push((row, cells)); }
        }
        let mut labels = Vec::new();
        for (row,cells) in areas {
            let centre = [0,1].map(|k| cells.iter().map(|p| p[k]).sum::<f32>() / cells.len() as f32);
            let name = super::words::fit_key(ui, &row.name, (size - 14.).min(146.));
            let extent = [(ui.calc_text_size(&name)[0]+10.).ceil(), ui.text_line_height().ceil()+4.];
            if let Some(rect) = label_rect(bounds, centre, extent, &occupied) {
                let distance = |p: &Point| {
                    let [u,v] = [0,1].map(|k| p[k] - p[k].clamp(rect[0][k], rect[1][k]));
                    u*u + v*v
                };
                let anchor = *cells.iter().min_by(|a,b| distance(a).total_cmp(&distance(b))).unwrap();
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
        // Stop at the near edge of the closest occupied tile.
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

/// Search outward from the visible centre. Coincident storeys keep
/// separate names and hit targets, in a stable order across hover changes.
fn label_rect(bounds: Rect, at: Point, size: Point, occupied: &[Rect]) -> Option<Rect> {
    let [[x, y], [right, bottom]] = bounds;
    let [w, h] = size;
    if w + 4. > right - x || h + 4. > bottom - y { return None; }
    let left = at[0] - w * 0.5;
    let top = at[1] - h * 0.5;
    let mut best = None;
    let mut distance = f32::INFINITY;
    // Search above and below, then along a free side of the footprint.
    // The test is against coverage, never the bounding box of an entire BSP.
    for step in 0..=((bottom-y)/8.).ceil() as usize {
        let delta = step as f32 * 8.;
        if delta > distance + 8. { break; }
        for v in [top - delta, top + delta] {
            let y0 = v.clamp(y + 2., bottom - h - 2.);
            let mut lo = left.clamp(x+2., right-w-2.);
            let mut hi = lo;
            // Each intersecting tile pushes one candidate to its left
            // and one to its right. Never hop back onto an earlier tile.
            loop {
                let before = (lo,hi);
                for &[a,b] in occupied {
                    if y0 >= b[1]+2. || y0+h <= a[1]-2. { continue; }
                    if lo < b[0]+2. && lo+w > a[0]-2. { lo = a[0]-2.-w; }
                    if hi < b[0]+2. && hi+w > a[0]-2. { hi = b[0]+2.; }
                }
                if before == (lo,hi) { break; }
            }
            for x0 in [lo,hi] {
                if x0 < x+2. || x0+w > right-2. { continue; }
                let d = (x0-left).hypot(y0-top);
                if d < distance {
                    distance = d;
                    best = Some([[x0,y0],[x0+w,y0+h]]);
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
    fn label_beside_a_wide_structure_does_not_cover_it() {
        let occupied = [[[70.,45.],[295.,315.]]];
        let [a,b] = label_rect([[0.;2],[360.;2]], [182.,180.], [89.,18.], &occupied).unwrap();
        assert!(b[1] <= 43. || a[1] >= 317.);
    }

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
