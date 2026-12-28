//! A frame over the World in the shape of a level's picture, for as long
//! as one is being taken (docs/apps/studio/design/level-picture.md, "The
//! frame"): a drag of it moves it, a corner and the wheel size it, and
//! the camera flies as it does with a tool. Nothing else of the World's
//! is drawn or picked meanwhile, so what is in the frame is the level.

use content::map_list::{PREVIEW_H, PREVIEW_W};
use dear_imgui_rs::{Key, MouseButton, Ui};

use super::stage::Stage;
use super::{CameraPointer, ViewportView, World};
use crate::ui::kit::marks::{Edge, Over};
use crate::ui::kit::tokens::{self, MESH_EDGE};

/// A level's picture, wide over high.
pub(crate) const SHAPE: f32 = PREVIEW_W as f32 / PREVIEW_H as f32;
/// How small a part of the view's height it can be.
const LEAST: f32 = 0.1;
/// How much of its height a notch of the wheel takes or gives.
const NOTCH: f32 = 0.08;
/// How far an arrow key moves it, and with Shift, in parts of the view's
/// height.
const NUDGE: (f32, f32) = (0.004, 0.04);

/// Which part of the view a picture is taken of. The view's own fractions,
/// so it is the same part however large the view is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Crop {
    /// Its middle.
    pub at: [f32; 2],
    /// Its height, of the view's.
    pub tall: f32,
}

impl Default for Crop {
    fn default() -> Self {
        Self { at: [0.5; 2], tall: 0.9 }
    }
}

impl Crop {
    /// How wide it is of a view `aspect` wide over high.
    fn wide(self, aspect: f32) -> f32 {
        self.tall * SHAPE / aspect.max(0.01)
    }

    /// Its left, top, right and bottom.
    pub fn rect(self, aspect: f32) -> [f32; 4] {
        let half = [self.wide(aspect) * 0.5, self.tall * 0.5];
        [self.at[0] - half[0], self.at[1] - half[1], self.at[0] + half[0], self.at[1] + half[1]]
    }

    /// The saved crop in the source texture. Saving uses the same centred
    /// visible region of the source and constrains the crop to its aspect.
    pub(crate) fn texture_uv(self, frame: [u32; 2], shown: [u32; 2]) -> Option<[[f32; 2]; 2]> {
        if (0..2).any(|i| shown[i] == 0 || shown[i] > frame[i]) {
            return None;
        }
        let aspect = shown[0] as f32 / shown[1] as f32;
        let [left, top, right, bottom] = self.within(aspect).rect(aspect);
        let uv = |p: [f32; 2]| {
            std::array::from_fn(|i| 0.5 + (p[i] - 0.5) * shown[i] as f32 / frame[i] as f32)
        };
        Some([uv([left, top]), uv([right, bottom])])
    }

    /// Itself inside a view `aspect` wide over high, no smaller than the
    /// game's picture asks for.
    pub fn within(self, aspect: f32) -> Self {
        let most = (aspect.max(0.01) / SHAPE).min(1.0);
        let num = |v: f32, or: f32| if v.is_finite() { v } else { or };
        let tall = num(self.tall, most).clamp(LEAST.min(most), most);
        let half = [Self { tall, ..self }.wide(aspect) * 0.5, tall * 0.5];
        let at = std::array::from_fn(|i| num(self.at[i], 0.5).clamp(half[i].min(0.5), (1.0 - half[i]).max(0.5)));
        Self { at, tall }
    }

    fn moved(self, by: [f32; 2], aspect: f32) -> Self {
        Self { at: [self.at[0] + by[0], self.at[1] + by[1]], ..self }.within(aspect)
    }

    /// `by` times as large about `p`, which stays where it is in it.
    pub fn zoomed(self, by: f32, p: [f32; 2], aspect: f32) -> Self {
        let next = Self { tall: self.tall * by, ..self }.within(aspect);
        let by = next.tall / self.tall.max(f32::EPSILON);
        Self { at: std::array::from_fn(|i| p[i] + (self.at[i] - p[i]) * by), ..next }.within(aspect)
    }

    /// Its corner `n` dragged to `p`, the one across from it held. Corners
    /// go round from the top left.
    fn stretched(self, n: usize, p: [f32; 2], aspect: f32) -> Self {
        let [x0, y0, x1, y1] = self.rect(aspect);
        let held = [[x1, y1], [x0, y1], [x0, y0], [x1, y0]][n % 4];
        let out = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]][n % 4];
        let across = (p[0] - held[0]) * out[0] * aspect / SHAPE;
        let down = (p[1] - held[1]) * out[1];
        // No further than the view's own sides.
        let room = |i: usize| if out[i] > 0.0 { 1.0 - held[i] } else { held[i] };
        let most = room(1).min(room(0) * aspect / SHAPE).max(0.0);
        let tall = across.max(down).clamp(LEAST.min(most), most);
        let half = [Self { tall, ..self }.wide(aspect) * 0.5, tall * 0.5];
        Self { at: std::array::from_fn(|i| held[i] + out[i] * half[i]), tall }.within(aspect)
    }
}

fn thirds([left, top, right, bottom]: [f32; 4]) -> [Edge; 4] {
    let [x1, x2] = [1.0 / 3.0, 2.0 / 3.0].map(|t| left + (right - left) * t);
    let [y1, y2] = [1.0 / 3.0, 2.0 / 3.0].map(|t| top + (bottom - top) * t);
    [
        [[x1, top], [x1, bottom]],
        [[x2, top], [x2, bottom]],
        [[left, y1], [right, y1]],
        [[left, y2], [right, y2]],
    ]
}

/// What the pointer holds of it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Held {
    /// Where it was taken, from its middle.
    All([f32; 2]),
    Corner(usize, [f32; 2]),
}

/// The frame while one is up.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Framing {
    pub crop: Crop,
    pub keys: bool,
    pub hide_thirds: bool,
    held: Option<Held>,
}

impl Framing {
    pub fn new(crop: Crop) -> Self {
        Self { crop, ..Self::default() }
    }

    fn pointer(&mut self, ui: &Ui, uv: [f32; 2], aspect: f32, take: Option<Held>) {
        if ui.is_mouse_clicked(MouseButton::Left) {
            self.held = take;
        }
        if ui.is_mouse_down(MouseButton::Left) || ui.is_mouse_released(MouseButton::Left) {
            let from = |offset: [f32; 2]| [uv[0] - offset[0], uv[1] - offset[1]];
            match self.held {
                Some(Held::All(offset)) => self.crop = Crop { at: from(offset), ..self.crop }.within(aspect),
                Some(Held::Corner(n, offset)) => self.crop = self.crop.stretched(n, from(offset), aspect),
                None => {}
            }
        }
        if !ui.is_mouse_down(MouseButton::Left) {
            self.held = None;
        }
    }

    fn nudge(&mut self, ui: &Ui, aspect: f32) {
        let io = ui.io();
        if !self.keys || self.held.is_some() || io.key_alt() || io.key_ctrl() || io.key_super() {
            return;
        }
        let step = if io.key_shift() { NUDGE.1 } else { NUDGE.0 };
        let key = |k| if ui.is_key_pressed(k) { step } else { 0.0 };
        let by = [key(Key::RightArrow) - key(Key::LeftArrow), key(Key::DownArrow) - key(Key::UpArrow)];
        if by != [0.0; 2] {
            self.crop = self.crop.moved([by[0] / aspect, by[1]], aspect);
        }
    }
}

impl ViewportView {
    /// Whether there was a World surface for the framing overlay.
    pub(crate) fn picture_surface_drawn(&self) -> bool {
        self.shown.is_some()
    }

    /// The World with the frame up, in place of its marks and its tools.
    /// `false` with none, and the World is as ever.
    pub(super) fn frame_picture(&mut self, ui: &Ui, stage: &mut dyn Stage, world: &World) -> bool {
        let Some(mut frame) = self.framing else { return false };
        let World { origin, size, camera, steer, .. } = *world;
        let aspect = size[0] / size[1].max(1.0);
        let io = ui.io();
        let m = io.mouse_pos();
        let uv = [(m[0] - origin[0]) / size[0].max(1.0), (m[1] - origin[1]) / size[1].max(1.0)];
        frame.crop = frame.crop.within(aspect);
        let over = Over::new(origin, size);
        let [x0, y0, x1, y1] = frame.crop.rect(aspect);
        let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
        let alt = io.key_alt();
        let free = self.hovered && !alt && !self.flying && !self.orbiting && !self.panning;
        let corner = corners.iter().position(|c| over.on_handle(*c, m)).filter(|_| free);
        let inside = (x0..x1).contains(&uv[0]) && (y0..y1).contains(&uv[1]);

        let offset = |p: [f32; 2]| [uv[0] - p[0], uv[1] - p[1]];
        let take = if let Some(n) = corner {
            Some(Held::Corner(n, offset(corners[n])))
        } else {
            (free && inside).then(|| Held::All(offset(frame.crop.at)))
        };
        let using_frame = frame.held.is_some() || (ui.is_mouse_clicked(MouseButton::Left) && take.is_some());
        frame.pointer(ui, uv, aspect, take);
        let wheel = io.mouse_wheel();
        let sizes = wheel != 0.0 && free && inside && !using_frame;
        if sizes {
            frame.crop = frame.crop.zoomed((1.0 - NOTCH).powf(wheel), uv, aspect);
        }
        if !self.flying && !self.orbiting && !self.panning && !using_frame {
            frame.nudge(ui, aspect);
        }
        self.framing = Some(frame);

        if steer {
            let ray = camera.ray(uv[0], uv[1], aspect);
            let at = CameraPointer { hovered: self.hovered && !sizes && !using_frame, alt, using_gizmo: using_frame, mouse: m, ray, origin, size };
            self.camera_input(ui, stage, at);
        }
        let hot = match frame.held {
            Some(Held::Corner(n, _)) => Some(n),
            _ => corner,
        };
        // These marks are drawn in the editor pass, after the clean scene.
        let rect = frame.crop.rect(aspect);
        over.frame(rect, hot, (free && inside) || using_frame);
        if !frame.hide_thirds {
            over.lines(&thirds(rect), MESH_EDGE, false);
        }
        // Above its top corners, or in them when the view ends there: the
        // camera at the left, what the frame is at the right.
        let top = origin[1] + rect[1] * size[1] - tokens::size::TOOL - tokens::space::ICON;
        let [left, right] = [rect[0], rect[2]].map(|x| origin[0] + x * size[0]);
        let words = format!("Level picture  {PREVIEW_W} \u{d7} {PREVIEW_H}");
        let wide = ui.calc_text_size(&words)[0].ceil() + 2.0 * tokens::space::WORD;
        match &self.tools.camera.seen {
            // Side by side while both have room.
            Some(seen) if ui.calc_text_size(seen)[0] + wide + 4.0 * tokens::space::WORD < right - left => {
                over.chip(ui, [left, top], seen, tokens::LABEL);
                over.chip(ui, [right - wide, top], &words, tokens::LABEL);
            }
            _ => over.chip(ui, [left, top], &words, tokens::LABEL),
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: f32 = 16.0 / 9.0;

    fn shape(c: Crop, aspect: f32) -> f32 {
        let [x0, y0, x1, y1] = c.rect(aspect);
        (x1 - x0) * aspect / (y1 - y0)
    }

    fn inside(c: Crop, aspect: f32) -> bool {
        let [x0, y0, x1, y1] = c.rect(aspect);
        x0 > -1e-4 && y0 > -1e-4 && x1 < 1.0001 && y1 < 1.0001
    }

    #[test]
    fn it_keeps_the_pictures_shape_and_stays_in_the_view() {
        for aspect in [WIDE, 1.0, 0.6] {
            for crop in [
                Crop::default(),
                Crop { at: [-3.0, 9.0], tall: 4.0 },
                Crop { at: [1.0, 0.0], tall: 0.0 },
                Crop { at: [f32::NAN, 0.5], tall: f32::NAN },
            ] {
                let c = crop.within(aspect);
                assert!((shape(c, aspect) - SHAPE).abs() < 1e-3, "{c:?} at {aspect}");
                assert!(inside(c, aspect), "{c:?} at {aspect}");
            }
        }
    }

    #[test]
    fn the_wheel_keeps_what_is_under_the_pointer_there() {
        let c = Crop { at: [0.5, 0.5], tall: 0.6 };
        let p = [0.45, 0.6];
        let near = c.zoomed(0.5, p, WIDE);
        assert!((near.tall - 0.3).abs() < 1e-6);
        // `p` is as far across the small one as it was across the large.
        let across = |c: Crop| {
            let [x0, _, x1, _] = c.rect(WIDE);
            (p[0] - x0) / (x1 - x0)
        };
        assert!((across(c) - across(near)).abs() < 1e-4);
    }

    #[test]
    fn a_corner_moves_and_the_one_across_from_it_does_not() {
        let c = Crop { at: [0.5, 0.5], tall: 0.5 };
        for n in 0..4 {
            let r = c.rect(WIDE);
            let corners = |r: [f32; 4]| [[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]];
            let to = corners(r)[n].map(|v| 0.5 + (v - 0.5) * 1.2);
            let next = c.stretched(n, to, WIDE);
            let (was, now) = (corners(r)[(n + 2) % 4], corners(next.rect(WIDE))[(n + 2) % 4]);
            assert!((was[0] - now[0]).abs() < 1e-4 && (was[1] - now[1]).abs() < 1e-4, "{n}: {was:?} {now:?}");
            assert!(next.tall > c.tall, "{n}");
            // Dragged far past the view, it stops at its side.
            let far = c.stretched(n, to.map(|v| 0.5 + (v - 0.5) * 50.0), WIDE);
            assert!(inside(far, WIDE), "{n}: {far:?}");
        }
    }

    #[test]
    fn guides_divide_the_crop_into_nine_equal_parts() {
        let guides = thirds([0.125, 0.125, 0.875, 0.875]);
        assert_eq!(guides, [
            [[0.375, 0.125], [0.375, 0.875]],
            [[0.625, 0.125], [0.625, 0.875]],
            [[0.125, 0.375], [0.875, 0.375]],
            [[0.125, 0.625], [0.875, 0.625]],
        ]);
    }

    #[test]
    fn preview_samples_the_exact_frame_even_when_the_view_is_cropped() {
        // The 1200 by 900 part of a 1600 by 900 render is visible. This
        // off-centre crop is exactly 660 by 621, or 3 by 3 source pixels
        // per pixel of the game's 220 by 207 picture.
        let crop = Crop { at: [0.6, 0.5], tall: 621.0 / 900.0 };
        let [a, b] = crop.texture_uv([1600, 900], [1200, 900]).unwrap();
        let pixels = [a[0] * 1600.0, a[1] * 900.0, b[0] * 1600.0, b[1] * 900.0];
        for (got, want) in pixels.into_iter().zip([590.0, 139.5, 1250.0, 760.5]) {
            assert!((got - want).abs() < 1e-3, "{got} vs {want}");
        }
        assert!(crop.texture_uv([1600, 900], [0, 900]).is_none());
    }

    #[cfg(feature = "native")]
    #[test]
    fn mouse_and_arrow_events_move_the_crop() {
        let _one = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (mut ctx, _fonts) = crate::context(None);
        ctx.font_atlas().try_claim_legacy_renderer().unwrap().build();
        ctx.io_mut().set_display_size([640.0, 480.0]);
        ctx.io_mut().set_delta_time(1.0 / 60.0);
        let mut frame = Framing::new(Crop { at: [0.5; 2], tall: 0.5 });
        frame.keys = true;
        let mut input = |ctx: &mut dear_imgui_rs::Context, take| {
            let ui = ctx.frame();
            let pos = ui.io().mouse_pos();
            frame.pointer(ui, [pos[0] / 640.0, pos[1] / 480.0], WIDE, take);
            frame.nudge(ui, WIDE);
            let _ = ctx.render_legacy();
            frame.crop
        };
        ctx.io_mut().add_mouse_pos_event([320.0, 240.0]);
        ctx.io_mut().add_mouse_button_event(MouseButton::Left, true);
        input(&mut ctx, Some(Held::All([0.0; 2])));
        ctx.io_mut().add_mouse_pos_event([352.0, 264.0]);
        ctx.io_mut().add_mouse_button_event(MouseButton::Left, false);
        let moved = input(&mut ctx, None);
        assert!((moved.at[0] - 0.55).abs() < 1e-4);
        assert!((moved.at[1] - 0.55).abs() < 1e-4);

        ctx.io_mut().add_key_event(Key::RightArrow, true);
        let nudged = input(&mut ctx, None);
        assert!((nudged.at[0] - moved.at[0] - NUDGE.0 / WIDE).abs() < 1e-4);
        ctx.io_mut().add_key_event(Key::RightArrow, false);
        input(&mut ctx, None);
        ctx.io_mut().add_key_event(Key::ModShift, true);
        ctx.io_mut().add_key_event(Key::DownArrow, true);
        let faster = input(&mut ctx, None);
        assert!((faster.at[1] - nudged.at[1] - NUDGE.1).abs() < 1e-4);
    }
}
