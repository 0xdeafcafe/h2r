//! A live 640 × 480 menu, flat or on a stereoscopic panel. The mouse and
//! both projections use the same point in the menu's coordinate space.

use dear_imgui_rs::{Key, MouseButton, TextureId, Ui};

use super::tips::{Bound, Tip};
use super::touch::{self, Touch};
use super::{bar, focus, tokens as t};
use crate::theme::{self, Paint};

const MENU_SIZE: [f32; 2] = [640.0, 480.0];
const REFERENCE_STAGE_WIDTH: f32 = 880.0;
const REFERENCE_FOCAL: f32 = 960.0;
const REFERENCE_LIFT: f32 = 14.0;
const PANEL_EDGE: [f32; 4] = theme::rgb(60, 70, 82);
const SHADOW_OFFSET: f32 = 12.0;
const SHADOW_BLUR: f32 = 32.0;
const SHADOW_OPACITY: f32 = 0.6;
const GROUND_CENTRE: [f32; 4] = theme::rgb(40, 41, 45);
const GROUND_EDGE: [f32; 4] = theme::rgb(20, 20, 22);
const GROUND_SEGMENTS: usize = 32;

fn ground(dl: &Paint, on: Touch) {
    let _clip = dl.clip(on.min, on.max);
    let centre = [0, 1].map(|i| (on.min[i] + on.max[i]) * 0.5);
    let half = [0, 1].map(|i| (on.max[i] - on.min[i]) * 0.5);
    let middle = theme::value_ink(GROUND_CENTRE);
    let edge = theme::value_ink(GROUND_EDGE);
    // The ellipse reaches the far corners of the stage. Give the
    // rectangle's rim the colour of the ellipse where it crosses it.
    let rim: [_; GROUND_SEGMENTS + 1] = std::array::from_fn(|i| {
        let angle = std::f32::consts::TAU * (i % GROUND_SEGMENTS) as f32 / GROUND_SEGMENTS as f32;
        let (y, x) = angle.sin_cos();
        let reach = x.abs().max(y.abs()).recip();
        let at = [centre[0] + x * reach * half[0], centre[1] + y * reach * half[1]];
        let fade = reach * std::f32::consts::FRAC_1_SQRT_2;
        (at, [0, 1, 2, 3].map(|i| middle[i] + (edge[i] - middle[i]) * fade))
    });
    dl.add_fan(centre, middle, &rim);
}

#[derive(Clone, Copy)]
pub(crate) struct Panel {
    pub width_m: f32,
    pub distance_m: f32,
    pub ray_width_m: f32,
    pub left: bool,
    pub colour: [u8; 3],
    pub cursor_deg: f32,
    pub both: bool,
}

#[derive(Clone, Copy)]
struct Eye {
    min: [f32; 2],
    max: [f32; 2],
    origin: [f32; 2],
    scale: f32,
    focal: f32,
    offset: f32,
}

impl Eye {
    fn new(on: Touch, panel: Option<Panel>, index: usize) -> Self {
        let both = panel.is_some_and(|p| p.both);
        let width = (on.max[0] - on.min[0]) / if both { 2.0 } else { 1.0 };
        let height = on.max[1] - on.min[1];
        let min = [on.min[0] + index as f32 * width, on.min[1]];
        let max = [min[0] + width, on.max[1]];
        let fit = width.min(height * MENU_SIZE[0] / MENU_SIZE[1]);
        // A fixed field of view, framed for a 1.6 m panel at 2 m. Changing
        // distance alters panel size but keeps angular cursor size constant.
        let focal = fit * (REFERENCE_FOCAL / REFERENCE_STAGE_WIDTH);
        let offset = if !both { 0.0 } else if index == 0 { 0.032 } else { -0.032 };
        let (w, shift) = match panel {
            Some(p) => (focal * p.width_m / p.distance_m, focal * offset / p.distance_m),
            None => (fit, 0.0),
        };
        let scale = w / MENU_SIZE[0];
        let headroom = (height - MENU_SIZE[1] * scale) * 0.5;
        let lift = if panel.is_some() {
            (fit * (REFERENCE_LIFT / REFERENCE_STAGE_WIDTH)).min(headroom.max(0.0))
        } else {
            0.0
        };
        let origin = [min[0] + (width - w) * 0.5 + shift, min[1] + headroom - lift];
        Self { min, max, origin, scale, focal, offset }
    }

    fn at(&self, point: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|i| self.origin[i] + point[i] * self.scale)
    }

    fn aim(&self, point: [f32; 2]) -> Option<[f32; 2]> {
        let [x, y] = [0, 1].map(|i| (point[i] - self.origin[i]) / self.scale);
        ((self.min[0]..self.max[0]).contains(&point[0])
            && (self.min[1]..self.max[1]).contains(&point[1])
            && (0.0..MENU_SIZE[0]).contains(&x)
            && (0.0..MENU_SIZE[1]).contains(&y))
        .then_some([x, y])
    }

    fn beam(&self, ui: &Ui, p: Panel, hit: [f32; 2]) -> f32 {
        let [r, g, b] = p.colour.map(|v| v as f32 / 255.0);
        let hand = if p.left { -1.0 } else { 1.0 };
        // Aiming hand half a metre in front, with the two edges of
        // the beam projected separately at the hand and at the hit.
        let x = (self.min[0] + self.max[0]) * 0.5 + self.focal * (hand * 0.09 + self.offset) / 0.5;
        let radius = self.focal * p.ray_width_m * 0.5;
        let near = radius / 0.5;
        let far = radius / p.distance_m;
        ui.get_window_draw_list().add_quad_filled(
            [hit[0] - far, hit[1]], [hit[0] + far, hit[1]],
            [x + near, self.max[1]], [x - near, self.max[1]], theme::value_ink([r, g, b, 0.9]),
        );
        2.0 * self.focal * (p.cursor_deg.to_radians() * 0.5).tan()
    }
}

/// A PNG's side in menu pixels and hot spot in fractions of the picture.
/// A headset picture uses the angular size instead.
pub(crate) struct Sprite {
    pub texture: TextureId,
    pub side: f32,
    pub hot: [f32; 2],
}

pub(crate) struct Canvas {
    on: Touch,
    panel: Option<Panel>,
    pub aim: Option<[f32; 2]>,
    pub key: Option<Key>,
    pub held: bool,
}

impl Canvas {
    pub(crate) fn take(ui: &Ui, size: [f32; 2], panel: Option<Panel>) -> Self {
        let tip = Tip::new("Quick options", "Point or drag to aim, then click to try the selected cursor.")
            .note("Right-click or press Escape to cancel a choice.")
            .key(Bound::Focused("Arrows to move or adjust, Return or Space to press"))
            .beside();
        let on = touch::touch(ui, "##controls-quick-options", size, &tip);
        let mut keys = on;
        keys.focused |= focus::owns(ui, on.id);
        let arrows = [Key::UpArrow, Key::DownArrow, Key::LeftArrow, Key::RightArrow];
        let mut key = arrows.into_iter().find(|&k| keys.key(ui, k));
        let active = touch::posed().is_none();
        let space = active && (keys.focused || on.hovered && !ui.io().want_text_input());
        if (space && ui.is_key_pressed_with_repeat(Key::Space, false)) || (keys.focused && ui.is_key_pressed_with_repeat(Key::Enter, false)) {
            key = Some(Key::Space);
        }
        if on.right_click(ui) || keys.key(ui, Key::Escape) {
            key = Some(Key::Escape);
        }
        let held = on.held || (space && ui.is_key_down(Key::Space));
        let mut aim = None;
        if active && on.hovered {
            let at = ui.io().mouse_pos();
            let eyes = if panel.is_some_and(|p| p.both) { 2 } else { 1 };
            if let Some(point) = (0..eyes).find_map(|i| Eye::new(on, panel, i).aim(at)) {
                let click = on.clicked && ui.is_mouse_released(MouseButton::Left);
                if click || on.pressed || ui.io().mouse_delta() != [0.0; 2] || on.held && ui.is_mouse_down(MouseButton::Left) {
                    aim = Some(point);
                }
                if click {
                    key = Some(Key::Enter);
                }
            }
        }
        Self { on, panel, aim, key, held }
    }

    pub(crate) fn show(&self, ui: &Ui, menu: TextureId, aim: [f32; 2], cursor: Option<Sprite>) {
        let dl = theme::paint();
        let on = self.on;
        if self.panel.is_some() {
            ground(&dl, on);
        } else {
            touch::fill(&dl, on.min, on.max, theme::STAGE);
        }
        let eyes = if self.panel.is_some_and(|p| p.both) { 2 } else { 1 };
        for index in 0..eyes {
            let eye = Eye::new(on, self.panel, index);
            let _clip = dl.clip(eye.min, eye.max);
            let end = eye.at(MENU_SIZE);
            if self.panel.is_some() {
                let frame_min = eye.origin.map(|p| p - 1.0);
                let frame_max = end.map(|p| p + 1.0);
                bar::drop_shadow(frame_min, frame_max, SHADOW_OFFSET, SHADOW_BLUR, SHADOW_OPACITY, |a, b, ink| {
                    touch::fill_value(&dl, a, b, ink);
                });
                touch::line(&dl, frame_min, frame_max, PANEL_EDGE);
            }
            dl.image(menu, eye.origin, end, [0.0; 2], [1.0; 2], theme::value_ink(theme::IMAGE));
            let hit = eye.at(aim);
            let angular = self.panel.map(|p| eye.beam(ui, p, hit));
            let _menu = dl.clip(eye.origin, end);
            if let Some(sprite) = &cursor {
                let side = angular.map_or(sprite.side * eye.scale, |d| d * 2.0);
                let a = [0, 1].map(|i| hit[i] - side * sprite.hot[i]);
                dl.image(sprite.texture, a, a.map(|v| v + side), [0.0; 2], [1.0; 2], theme::value_ink(theme::IMAGE));
            } else if let Some(d) = angular {
                dl.add_circle(hit, d * 0.5, theme::ink(t::MARK)).build();
            }
            if on.hovered && eye.aim(ui.io().mouse_pos()).is_some() && self.key.is_none() {
                ui.set_mouse_cursor(None);
            }
        }
        on.ring(ui, &dl, false);
    }

    pub(crate) fn unavailable(&self, ui: &Ui, why: &str) {
        let dl = theme::paint();
        let on = self.on;
        if self.panel.is_some() {
            ground(&dl, on);
        } else {
            touch::fill(&dl, on.min, on.max, t::WELL);
        }
        let room = on.max[0] - on.min[0];
        let x = touch::mid(on.min[0], room, ui.calc_text_size(why)[0].min(room));
        touch::text(ui, &dl, x, on.min[1], on.max[1] - on.min[1], room, t::DIM, why);
        on.ring(ui, &dl, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel() -> Panel {
        Panel { width_m: 1.6, distance_m: 2.0, left: false, colour: [115, 217, 255], ray_width_m: 0.004, cursor_deg: 1.6, both: true }
    }

    #[test]
    fn headset_panel_uses_the_drawn_bounds_and_aim_origin() {
        let on = Touch { min: [40.0, 60.0], max: [920.0, 776.0], ..Touch::default() };
        let eye = Eye::new(on, Some(Panel { both: false, ..panel() }), 0);
        for (projected, expected) in [(eye.origin, [96.0, 116.0]), (eye.at(MENU_SIZE), [864.0, 692.0])] {
            for i in 0..2 {
                assert!((projected[i] - expected[i]).abs() < 0.001);
            }
        }
        assert_eq!(eye.aim(eye.origin), Some([0.0; 2]));
        assert_eq!(eye.aim([eye.origin[0], eye.origin[1] - 1.0]), None);
        assert_eq!(Eye::new(on, None, 0).origin, [40.0, 88.0]);
    }

    #[test]
    fn both_eyes_aim_at_the_same_hot_spot() {
        let on = Touch { min: [40.0, 60.0], max: [920.0, 776.0], ..Touch::default() };
        let left = Eye::new(on, Some(panel()), 0);
        let right = Eye::new(on, Some(panel()), 1);
        let target = [240.0, 141.0];
        let l = left.at(target);
        let r = right.at(target);
        assert!(l[0] > r[0] - 440.0);
        for at in [left.aim(l).unwrap(), right.aim(r).unwrap()] {
            assert!((at[0] - target[0]).abs() < 0.001 && (at[1] - target[1]).abs() < 0.001);
        }
        assert_eq!(left.aim(r), None);
        let far = Eye::new(on, Some(Panel { distance_m: 4.0, ..panel() }), 0);
        assert_eq!(far.focal, left.focal);
        assert_eq!(far.scale * 2.0, left.scale);
    }
}
