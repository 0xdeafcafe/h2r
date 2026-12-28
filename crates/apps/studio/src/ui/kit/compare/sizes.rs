//! Three sizes of one picture. Draw only the tiles intersecting each
//! visible strip or loupe. Every view is registered to the same UV.
use super::{Compare, Lies, Over, Sight, end_at, fill, label, line, size, space, split, square, t, tips, touch};
use crate::theme;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::touch::{plate, text};
use dear_imgui_rs::{Key, TextureId, Ui};

const NAMES: [&str; 3] = ["Original", "2×", "4×"];
const TILE: u32 = 512;
const LOUPE_SIDE: f32 = 144.0;
const LOUPE_MIN: f32 = 40.0;
const LOUPE_GAP: f32 = space::ICON;
const LOUPE_PAD: f32 = space::EDGE;
type Box2 = [[f32; 2]; 2];

pub(crate) struct Sizes {
    pub sight: Sight,
    second: f32,
    point: [f32; 2],
    pub loupe: bool,
    pub single: Option<usize>,
    pub scale: f32,
    cover: bool,
}

impl Default for Sizes {
    fn default() -> Self {
        Self {
            sight: Sight { line: 1.0 / 3.0, cover: false, ..Sight::default() },
            second: 2.0 / 3.0,
            point: [0.5; 2],
            loupe: true,
            single: None,
            scale: 1.0,
            cover: true,
        }
    }
}

fn edges(a: f32, b: f32, lines: [f32; 2]) -> [f32; 4] {
    [a, (a + (b - a) * lines[0]).round(), (a + (b - a) * lines[1]).round(), b]
}

impl Sizes {
    pub(crate) fn reset(&mut self, zoom: f32) {
        *self = Self::default();
        self.cover = false;
        self.sight.zoom(zoom, self.point);
    }

    pub(crate) fn show(
        &mut self, ui: &Ui, id: &str, room: [f32; 2],
        sizes: [Option<[u32; 2]>; 3], pixels: bool,
        mut fetch: impl FnMut(usize, [u32; 4]) -> Option<TextureId>,
    ) {
        if room[0] < 1.0 || room[1] < 1.0 { return; }
        let tip = Tip::new("Compare sizes", "Drag either divider. Use the wheel to zoom and drag to pan")
            .key(Bound::Focused("Arrows sample · + − zoom · 0 fits"));
        let on = touch(ui, &label("", id), room, &tip);
        let base = sizes[0].unwrap_or([1; 2]);
        let own = sizes.iter().flatten().next_back().copied().unwrap_or(base);
        let mut before = Lies::new(own, pixels, on.min, room, &mut self.sight);
        if std::mem::take(&mut self.cover) && pixels {
            let fill = [0, 1].map(|i| room[i] / (before.b[i] - before.a[i]).max(1.0));
            self.sight.zoom(fill[0].max(fill[1]), self.point);
            before = Lies::new(own, pixels, on.min, room, &mut self.sight);
        }
        Compare::steer(ui, &on, &before, room, &mut self.sight, None);
        let lies = Lies::new(own, pixels, on.min, room, &mut self.sight);
        self.scale = (lies.b[0] - lies.a[0]) / base[0].max(1) as f32;
        let [a, b] = lies.seen(on.min, on.max);
        let dl = theme::paint();
        fill(&dl, on.min, on.max, theme::VIEWPORT_BG);
        let wide = b[0] - a[0];
        let tall = b[1] - a[1];
        // At least the two hit strips must remain distinct.
        let gap = (24.0 / wide.max(1.0)).clamp(0.02, 0.30);
        self.sight.line = self.sight.line.clamp(0.02, 0.98 - gap);
        self.second = self.second.clamp((self.sight.line + gap).min(0.98), 0.98);
        let x = edges(a[0], b[0], [self.sight.line, self.second]);
        for i in 0..3 {
            if self.single.is_some_and(|n| n != i) { continue; }
            let view = if self.single.is_some() { [a, b] } else { [[x[i], a[1]], [x[i + 1], b[1]]] };
            let [from, to] = view;
            let w = to[0] - from[0];
            if w < 1.0 { continue; }
            let _clip = dl.clip(from, to);
            let name = match sizes[i] {
                Some(own) => {
                    tiles(ui, view, [lies.a, lies.b], own, pixels, |r| fetch(i, r));
                    let full = format!("{}   {} × {}", NAMES[i], own[0], own[1]);
                    if pixels && ui.calc_text_size(&full)[0] + 4.0 * space::WORD <= w { full } else { NAMES[i].to_owned() }
                }
                None => {
                    fill(&dl, from, to, t::WELL);
                    let caption = "Waiting";
                    let at = from[0] + ((w - ui.calc_text_size(caption)[0]) * 0.5).max(0.0);
                    text(ui, &dl, at, from[1], tall, w, t::DIM, caption);
                    NAMES[i].to_owned()
                }
            };
            Over::new(from, [w, tall]).chip(ui, from.map(|p| p + space::WORD), &name, t::TEXT);
        }
        if self.single.is_none() {
            for i in 0..2 {
                let name = if i == 0 { "Original and 2×" } else { "2× and 4×" };
                let tip = Tip::new(name, "Drag to reveal more of either size").key(Bound::Focused("← →"));
                let at = if i == 0 { &mut self.sight.line } else { &mut self.second };
                split(ui, &format!("{id}-{i}"), &tip, a, [wide, tall], at);
            }
            self.sight.line = self.sight.line.min(self.second - gap).max(0.02);
            self.second = self.second.max(self.sight.line + gap).min(0.98);
        }
        if self.loupe {
            let at = ui.io().mouse_pos();
            if on.hovered && (ui.io().mouse_delta() != [0.0; 2] || on.pressed || on.held) {
                self.point = lies.part(at);
            }
            for (axis, low, high) in [(0, Key::LeftArrow, Key::RightArrow), (1, Key::UpArrow, Key::DownArrow)] {
                let step = (i32::from(on.key(ui, high)) - i32::from(on.key(ui, low))) as f32;
                self.point[axis] = (self.point[axis] + step / base[axis].max(1) as f32)
                    .clamp(lies.part(a)[axis], lies.part(b)[axis]);
            }
            if on.hovered { tips::withdraw(); }
            let centre = [0, 1].map(|i| lies.a[i] + self.point[i] * (lies.b[i] - lies.a[i]));
            cross(centre);
            if let Some((side, extent)) = loupe_size(room) {
                let corner = [0, 1].map(|i| {
                    let after = centre[i] + space::EDGE * 2.0;
                    let before = centre[i] - extent[i] - space::EDGE * 2.0;
                    let at = if after + extent[i] <= on.max[i] { after } else { before };
                    at.max(on.min[i]).min(on.max[i] - extent[i]).round()
                });
                fill(&dl, corner, [corner[0] + extent[0], corner[1] + extent[1]], t::PANE);
                plate(&dl, corner, [corner[0] + extent[0], corner[1] + extent[1]]);
                for i in 0..3 {
                    let left = corner[0] + LOUPE_PAD + i as f32 * (side + LOUPE_GAP);
                    let top = corner[1] + LOUPE_PAD;
                    let view = [[left, top], [left + side, top + side]];
                    let mid = [left + side * 0.5, top + side * 0.5];
                    text(ui, &dl, left, top + side, size::CHIP, side, t::TEXT, NAMES[i]);
                    if let Some(own) = sizes[i] {
                        let frame = [0.0, 1.0].map(|end| {
                            [0, 1].map(|axis| {
                                let span = lies.b[axis] - lies.a[axis];
                                mid[axis] + (end - self.point[axis]) * span * 4.0
                            })
                        });
                        tiles(ui, view, frame, own, pixels, |r| fetch(i, r));
                        cross(mid);
                    } else {
                        text(ui, &dl, left + LOUPE_GAP, top, side, side - 2.0 * LOUPE_GAP, t::DIM, "Waiting");
                    }
                    line(&dl, view[0], view[1], t::FIELD_LINE);
                }
            }
        }
        on.ring(ui, &dl, false);
        end_at(ui, [on.min[0], on.max[1]]);
    }
}

fn loupe_size([width, height]: [f32; 2]) -> Option<(f32, [f32; 2])> {
    let horizontal = 2.0 * (LOUPE_PAD + LOUPE_GAP);
    let vertical = 2.0 * LOUPE_PAD + size::CHIP;
    let side = ((width - horizontal) / 3.0)
        .min(height - vertical)
        .min(height * 0.32)
        .min(LOUPE_SIDE)
        .floor();
    (side >= LOUPE_MIN).then_some((side, [3.0 * side + horizontal, side + vertical]))
}

fn cross([x, y]: [f32; 2]) {
    let dl = theme::paint();
    let [x, y] = [x, y].map(f32::round);
    for (r, ink) in [(1.0, t::MARK_EDGE), (0.0, t::MARK)] {
        fill(&dl, [x - 7.0 - r, y - r], [x + 8.0 + r, y + 1.0 + r], ink);
        fill(&dl, [x - r, y - 7.0 - r], [x + 1.0 + r, y + 8.0 + r], ink);
    }
}

fn tiles(
    ui: &Ui, [from, to]: Box2, [a, b]: Box2, own: [u32; 2], pixels: bool,
    mut fetch: impl FnMut([u32; 4]) -> Option<TextureId>,
) {
    let dl = theme::paint();
    let _clip = dl.clip(from, to);
    let scale = [0, 1].map(|i| (b[i] - a[i]) / own[i].max(1) as f32);
    if scale.iter().any(|v| *v <= 0.0) { return; }
    square(ui, pixels && scale[0] >= super::PIXELS_FROM, || {
        for y in (0..own[1]).step_by(TILE as usize) {
            let h = TILE.min(own[1] - y);
            let top = a[1] + y as f32 * scale[1];
            let bottom = a[1] + (y + h) as f32 * scale[1];
            if top >= to[1] || bottom <= from[1] { continue; }
            for x in (0..own[0]).step_by(TILE as usize) {
                let w = TILE.min(own[0] - x);
                let left = a[0] + x as f32 * scale[0];
                let right = a[0] + (x + w) as f32 * scale[0];
                if left >= to[0] || right <= from[0] { continue; }
                if let Some(id) = fetch([x, y, w, h]) {
                    ui.get_window_draw_list().add_image(
                        id, [left, top], [right, bottom], [0.0; 2], [1.0; 2], theme::value_ink(theme::IMAGE),
                    );
                } else {
                    fill(&dl, [left, top], [right, bottom], t::WELL);
                    text(ui, &dl, left, top, bottom - top, right - left, t::WARN, "Could not show this part");
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn splits_use_one_visible_rectangle_after_zooming() {
        assert_eq!(super::edges(80.0, 680.0, [0.25, 0.75]), [80.0, 230.0, 530.0, 680.0]);
    }

    #[test]
    fn loupe_padding_and_captions_fit_the_well() {
        assert_eq!(super::loupe_size([800.0, 600.0]), Some((144.0, [456.0, 184.0])));
        assert_eq!(super::loupe_size([250.0, 600.0]), Some((75.0, [249.0, 115.0])));
        assert_eq!(super::loupe_size([140.0, 600.0]), None);
        assert_eq!(super::loupe_size([800.0, 100.0]), None);
    }
}
