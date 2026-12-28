//! A level seen from one camera, with places pinned where that camera sees
//! them. A menu photograph has no camera and therefore takes no pins.

use dear_imgui_rs::{Key, TextureId, Ui};

use super::card::{self, Shown};
use super::icon::Icon;
use super::stage::Stage;
use super::tips::{self, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{end_at, fill, glass, text};
use crate::theme;

/// The camera's projection from the top left, in fractions of the frame.
pub(crate) struct Pin<'a> {
    pub at: [f32; 2],
    pub name: &'a str,
    pub team: Option<i64>,
    pub selected: bool,
    pub index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Frame {
    All,
    Next,
    One(usize),
    Move { turn: [f32; 2], nearer: f32 },
}

pub(crate) struct Arena<'a> {
    pub picture: TextureId,
    pub caption: &'a str,
    pub pins: &'a [Pin<'a>],
    /// Count including those out of sight. Return can still find them.
    pub objectives: usize,
}

const STEM: f32 = 30.0;
const EDGE: f32 = 6.0;

#[derive(Clone, Copy)]
struct Tag {
    min: [f32; 2],
    max: [f32; 2],
}

impl Tag {
    fn contains(self, [x, y]: [f32; 2]) -> bool {
        (self.min[0]..=self.max[0]).contains(&x) && (self.min[1]..=self.max[1]).contains(&y)
    }

    fn overlaps(self, other: Self) -> bool {
        (0..2).all(|i| self.min[i] < other.max[i] + EDGE && other.min[i] < self.max[i] + EDGE)
    }
}

/// Keep each label in the picture. At coincident points the selected
/// label wins. A point always stays on its actual projection.
fn place([x, y]: [f32; 2], bounds: Tag, width: f32, placed: &[Tag]) -> Option<Tag> {
    let high = size::CHIP;
    let left = bounds.min[0] + EDGE;
    let right = bounds.max[0] - EDGE - width;
    if right < left {
        return None;
    }
    let x = (x - width * 0.5).clamp(left, right);
    [y - high - STEM, y + STEM, y - 2.0 * high - STEM - EDGE, y + STEM + high + EDGE]
        .into_iter()
        .map(|top| Tag { min: [x, top], max: [x + width, top + high] })
        .find(|tag| {
            tag.min[1] >= bounds.min[1] + EDGE && tag.max[1] <= bounds.max[1] - EDGE && !placed.iter().any(|other| other.overlaps(*tag))
        })
}

impl Arena<'_> {
    pub(crate) fn show(&self, ui: &Ui, room: [f32; 2]) -> Option<Frame> {
        let hint = if self.objectives == 0 {
            "Drag or use the arrows to turn. Scroll or press + or - to zoom. Click or press F to fit the level."
        } else {
            "Click a marker to frame it, or press Return for the next one. Click the background or press F to fit all. Drag or use arrows to turn. Scroll or press + or - to zoom."
        };
        let stage = Stage {
            id: "match-arena",
            tip: Tip::new("Level preview", hint),
            picture: Some(self.picture),
            icon: Icon::Level,
            words: self.caption,
            busy: false,
        };
        let hit = stage.show(ui, room);
        let [a, b] = [hit.touch.min, hit.touch.max];
        let bounds = Tag { min: a, max: [b[0], b[1] - size::CHIP] };
        let screen = |[u, v]: [f32; 2]| [a[0] + u * room[0], a[1] + v * room[1]];
        let dl = theme::paint();
        let mut target = None;
        if bounds.max[1] > a[1] {
            let _clip = dl.clip(a, bounds.max);
            let mut placed = Vec::new();
            for pin in self.pins.iter().filter(|p| p.selected).chain(self.pins.iter().filter(|p| !p.selected)) {
                let p = screen(pin.at);
                if !bounds.contains(p) {
                    continue;
                }
                let ink = pin.team.map_or_else(|| theme::look_colour(t::STAGE_GOLD), |team| {
                    let [r, g, b] = theme::team_color(team).map(|c| f32::from(c) / 255.0);
                    [r, g, b, 1.0]
                });
                let width = ui.calc_text_size(pin.name)[0].ceil() + 2.0 * space::EDGE;
                let tag = place(p, bounds, width, &placed);
                let near = |at: [f32; 2]| tag.is_some_and(|t| t.contains(at)) || (p[0] - at[0]).hypot(p[1] - at[1]) < 10.0;
                let hover = hit.touch.hovered && near(ui.io().mouse_pos());
                if target.is_none() && hit.at.is_some_and(|at| near(screen(at))) {
                    target = Some(pin.index);
                }
                if let Some(tag) = tag {
                    placed.push(tag);
                    let tip = [p[0].clamp(tag.min[0], tag.max[0]), p[1].clamp(tag.min[1], tag.max[1])];
                    dl.add_line(p, tip, theme::ink(t::MARK_EDGE)).thickness(3.0).build();
                    dl.add_line(p, tip, theme::value_ink(ink)).thickness(1.5).build();
                    fill(&dl, tag.min, tag.max, t::MARK_EDGE);
                    let on = hover || pin.selected;
                    dl.outline(tag.min, tag.max, if on { theme::ink(t::MARK) } else { theme::value_ink(ink) });
                    super::touch::fill_value(&dl, tag.min, [tag.min[0] + 3.0, tag.max[1]], ink);
                    text(ui, &dl, tag.min[0] + space::EDGE, tag.min[1], size::CHIP, width - space::EDGE, t::MARK, pin.name);
                }
                dl.add_circle(p, 6.0, theme::ink(t::MARK_EDGE)).filled(true).build();
                dl.add_circle(p, 4.0, theme::value_ink(ink)).filled(true).build();
                if pin.selected || hover {
                    dl.add_circle(p, 8.0, theme::ink(t::MARK)).thickness(1.5).build();
                }
            }
        }
        end_at(ui, [a[0], b[1]]);
        if hit.picked || hit.touch.key(ui, Key::F) {
            Some(Frame::All)
        } else if self.objectives > 0 && hit.touch.key(ui, Key::Enter) {
            Some(Frame::Next)
        } else if hit.moved() {
            Some(Frame::Move { turn: hit.turn, nearer: hit.nearer })
        } else {
            hit.at.map(|_| target.map_or(Frame::All, Frame::One))
        }
    }
}

/// The level list's photograph. Its source and its limits stay visible.
pub(crate) fn photograph(ui: &Ui, room: [f32; 2], picture: Shown, caption: &str) {
    let a = ui.cursor_screen_pos();
    let b = [a[0] + room[0], a[1] + room[1]];
    ui.dummy(room);
    card::cover(ui, picture, a, b, [0.5; 2]);
    let dl = theme::paint();
    if room[1] >= size::CHIP {
        let y = b[1] - size::CHIP;
        glass(&dl, [a[0], y], b);
        text(ui, &dl, a[0] + space::EDGE, y, size::CHIP, room[0] - 2.0 * space::EDGE, t::TEXT, caption);
    }
    tips::last(ui, &Tip::new("Level picture", "The menu picture has no camera. It cannot show objectives or change with the starting hour."));
    end_at(ui, [a[0], b[1]]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_markers_get_separate_labels_without_moving_the_points() {
        let area = Tag { min: [0.0; 2], max: [400.0, 250.0] };
        let first = place([4.0, 110.0], area, 100.0, &[]).unwrap();
        let next = place([4.0, 110.0], area, 100.0, &[first]).unwrap();
        assert!(!first.overlaps(next));
        assert!(area.contains(first.min) && area.contains(next.max));
        assert!(place([1.0; 2], area, 420.0, &[]).is_none());
    }
}
