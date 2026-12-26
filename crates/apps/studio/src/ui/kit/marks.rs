//! What is drawn over a picture that is looked round ([`super::stage`]): the
//! line round what is picked, bones, points, and how much of each part's
//! health is left (docs/apps/studio/component-kit.md, "Over a picture").
//! Places are 0 to 1 from the picture's top left.

use dear_imgui_rs::Ui;

use super::bar::{self, glass};
use super::tokens::{self as t, size, space};
use super::touch::{fill, mid, text};
use crate::theme;

const LINE: f32 = 2.0;
const BONE: f32 = 1.5;
const JOINT: f32 = 2.5;
const POINT: f32 = 3.5;
/// How near the pointer names a point.
const NEAR: f32 = 8.0;
/// A health tag, and the bar in it.
const TAG_H: f32 = 20.0;
const TAG_BAR: [f32; 2] = [40.0, 4.0];

/// How much is left of one part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Health<'a> {
    pub name: &'a str,
    /// Of its own, 0 to 1.
    pub left: f32,
    /// In words, at its right.
    pub points: &'a str,
    /// The middle of the part.
    pub at: [f32; 2],
    pub picked: bool,
}

/// The colour of a bar with `left` of it to go.
fn health_ink(left: f32) -> [f32; 4] {
    if left > 0.5 { t::OK } else { t::GOLD }
}

/// A picture on the screen.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Over {
    min: [f32; 2],
    max: [f32; 2],
}

impl Over {
    pub(crate) fn new(min: [f32; 2], size: [f32; 2]) -> Self {
        Self {
            min,
            max: [min[0] + size[0], min[1] + size[1]],
        }
    }

    fn at(&self, p: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|i| self.min[i] + p[i] * (self.max[i] - self.min[i]))
    }

    /// Closed lines round what is picked, or `faint` round what the pointer
    /// is over.
    pub(crate) fn outline(&self, lines: &[Vec<[f32; 2]>], faint: bool) {
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        for line in lines.iter().filter(|l| l.len() > 2) {
            let mut points: Vec<_> = line.iter().map(|p| self.at(*p)).collect();
            points.push(points[0]);
            points.push(points[1]);
            let (ink, wide) = if faint {
                (t::LABEL, 1.0)
            } else {
                (t::ACCENT, LINE)
            };
            dl.add_polyline(points, theme::ink(ink))
                .thickness(wide)
                .build();
        }
    }

    pub(crate) fn bones(&self, bones: &[([f32; 2], [f32; 2])], joints: &[[f32; 2]]) {
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        for (a, b) in bones {
            dl.add_line(self.at(*a), self.at(*b), theme::ink(t::BONE))
                .thickness(BONE)
                .build();
        }
        for j in joints {
            dl.add_circle(self.at(*j), JOINT, theme::ink(t::BONE))
                .filled(true)
                .build();
        }
    }

    /// Named points. The one by the pointer says its name, and so does the
    /// one `picked`.
    pub(crate) fn points(&self, ui: &Ui, points: &[(String, [f32; 2])], picked: Option<&str>) {
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        let mouse = ui.io().mouse_pos();
        let mut near: Option<(usize, f32)> = None;
        for (n, (name, p)) in points.iter().enumerate() {
            let p = self.at(*p);
            let on = picked == Some(name.as_str());
            dl.add_circle(
                p,
                if on { POINT + 1.0 } else { POINT },
                theme::ink(if on { t::ACCENT } else { t::POINT }),
            )
            .filled(true)
            .build();
            let far = (p[0] - mouse[0]).hypot(p[1] - mouse[1]);
            if far < NEAR && near.is_none_or(|(_, best)| far < best) {
                near = Some((n, far));
            }
        }
        let said = near.map(|(n, _)| n).or_else(|| {
            points
                .iter()
                .position(|(name, _)| picked == Some(name.as_str()))
        });
        if let Some((name, p)) = said.and_then(|n| points.get(n)) {
            let p = self.at(*p);
            self.chip(
                ui,
                [p[0] + space::WORD, p[1] - size::ROW - space::ICON],
                name,
                t::TEXT,
            );
        }
    }

    /// `words` in a glass chip whose top left is at `at`, kept in the picture.
    fn chip(&self, ui: &Ui, at: [f32; 2], words: &str, ink: [f32; 4]) {
        let w = ui.calc_text_size(words)[0].ceil() + 2.0 * space::WORD;
        let x = at[0]
            .min(self.max[0] - w - space::ICON)
            .max(self.min[0] + space::ICON)
            .round();
        let y = at[1]
            .min(self.max[1] - size::TOOL - space::ICON)
            .max(self.min[1] + space::ICON)
            .round();
        ui.set_cursor_screen_pos([x, y]);
        glass(ui, [w, size::TOOL]);
        text(
            ui,
            &theme::paint(),
            x + space::WORD,
            y,
            size::TOOL,
            w - 2.0 * space::WORD + 1.0,
            ink,
            words,
        );
    }

    /// What a press on the picture does, at its top left.
    pub(crate) fn hint(&self, ui: &Ui, words: &str) {
        self.chip(
            ui,
            [self.min[0] + space::WORD, self.min[1] + space::WORD],
            words,
            t::LABEL,
        );
    }

    /// The chip at its foot on the left: what is picked, and what is said
    /// of it.
    pub(crate) fn facts(&self, ui: &Ui, name: &str, facts: &str) {
        let room = self.max[0] - self.min[0] - 2.0 * space::WORD;
        bar::facts(
            ui,
            [self.min[0] + space::WORD, self.max[1] - space::WORD],
            room,
            name,
            facts,
        );
    }

    /// The chip at its foot on the right: how big it all is.
    pub(crate) fn count(&self, ui: &Ui, words: &str) {
        self.chip(
            ui,
            [self.max[0], self.max[1] - space::WORD - size::TOOL],
            words,
            t::DIM,
        );
    }

    /// How much is left of each part, over the part. Two that would lie on
    /// each other stand one under the other, the picked one where it is.
    pub(crate) fn health(&self, ui: &Ui, tags: &[Health<'_>]) {
        let mut order: Vec<&Health<'_>> = tags.iter().collect();
        order.sort_by_key(|t| !t.picked);
        let mut placed: Vec<([f32; 2], f32)> = Vec::new();
        for tag in order {
            let name_w = ui.calc_text_size(tag.name)[0].ceil();
            let points_w = ui.calc_text_size(tag.points)[0].ceil();
            let w = name_w + points_w + TAG_BAR[0] + 6.0 * space::ICON;
            let p = self.at(tag.at);
            let x = (p[0] - w * 0.5)
                .clamp(
                    self.min[0] + space::ICON,
                    (self.max[0] - w - space::ICON).max(self.min[0] + space::ICON),
                )
                .round();
            let y = (p[1] - TAG_H * 0.5)
                .clamp(
                    self.min[1] + space::ICON,
                    (self.max[1] - TAG_H - space::ICON).max(self.min[1] + space::ICON),
                )
                .round();
            let y = clear(&placed, x, w, y);
            if y + TAG_H > self.max[1] {
                continue;
            }
            placed.push(([x, y], w));
            ui.set_cursor_screen_pos([x, y]);
            glass(ui, [w, TAG_H]);
            let dl = theme::paint();
            let mut at = x + space::ICON + 2.0;
            text(
                ui,
                &dl,
                at,
                y,
                TAG_H,
                name_w + 1.0,
                if tag.picked { t::LINK } else { t::TEXT },
                tag.name,
            );
            at += name_w + space::ICON;
            let top = mid(y, TAG_H, TAG_BAR[1]);
            fill(&dl, [at, top], [at + TAG_BAR[0], top + TAG_BAR[1]], t::WELL);
            fill(
                &dl,
                [at, top],
                [at + TAG_BAR[0] * tag.left.clamp(0.0, 1.0), top + TAG_BAR[1]],
                health_ink(tag.left),
            );
            at += TAG_BAR[0] + space::ICON;
            text(ui, &dl, at, y, TAG_H, points_w + 1.0, t::DIM, tag.points);
        }
    }
}

/// The first height from `y` down where a tag `w` wide at `x` lies on none
/// of `placed`.
fn clear(placed: &[([f32; 2], f32)], x: f32, w: f32, mut y: f32) -> f32 {
    for _ in 0..=placed.len() {
        let hit = placed.iter().find(|(at, wide)| {
            x < at[0] + wide && at[0] < x + w && y < at[1] + TAG_H && at[1] < y + TAG_H
        });
        match hit {
            Some((at, _)) => y = at[1] + TAG_H + 2.0,
            None => break,
        }
    }
    y
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_tags_on_one_place_stand_one_under_the_other() {
        let placed = [([100.0, 50.0], 80.0), ([100.0, 72.0], 80.0)];
        assert_eq!(clear(&placed, 120.0, 60.0, 45.0), 94.0, "under both");
        assert_eq!(clear(&placed, 190.0, 60.0, 45.0), 45.0, "beside them");
        assert_eq!(clear(&placed, 120.0, 60.0, 20.0), 20.0);
    }

    #[test]
    fn a_place_is_from_the_pictures_own_corner() {
        let over = Over::new([10.0, 20.0], [200.0, 100.0]);
        assert_eq!(over.at([0.5, 1.0]), [110.0, 120.0]);
    }

    #[test]
    fn half_gone_is_gold() {
        assert_eq!(health_ink(1.0), t::OK);
        assert_eq!(health_ink(0.5), t::GOLD);
    }
}
