//! The held stick has an empty weapon definition. Draw its panel once
//! per local HUD, even when the stowed weapon has no icon of its own.

use crate::hud_overlay;
use frame_scene::{
    ClipRect, Overlay, OverlayBlend, OverlayGlyph, OverlayMaterial, OverlayVertex, ViewSlot,
};
use game_core::hud;
use guest_layout::memory::GuestMemory;
use hud_kit_core::{Mode, model::Font, walk};
use render_bridge::native_hud::sensor::{HUD_COLOUR, hud_alpha};

const FRAME: [u32; 2] = [640, 480];
type Colour = [f32; 4];

struct Panel {
    origin: [f32; 2],
    scale: f32,
    ink: Colour,
}

impl Panel {
    fn point(&self, x: f32, y: f32) -> [f32; 2] {
        [
            self.origin[0] + x * self.scale,
            self.origin[1] + y * self.scale,
        ]
    }

    fn shapes(&self, charge: u8) -> Overlay {
        let mut out = Overlay::new(FRAME);
        let mut quad = |corners: [[f32; 2]; 4], color| {
            let vertices = corners.map(|[x, y]| OverlayVertex {
                position: self.point(x, y),
                uv: [0.; 2],
                color,
            });
            out.push_quad(
                OverlayMaterial::fill(OverlayBlend::ALPHA),
                ClipRect::full(FRAME),
                vertices,
            )
            .expect("finite panel on the HUD frame");
        };
        let [r, g, b, alpha] = self.ink;
        let shade = [0.01, 0.04, 0.10, 0.75 * alpha];

        // The field spring's front profile, tipped towards the right grip.
        // Local y runs down the shaft. The pegs sit 77% of the way to the foot.
        for (offset, colour) in [(1., shade), (0., self.ink)] {
            let mut part = |x: f32, y: f32, w: f32, h: f32, slope: f32| {
                let rotate = |u: f32, v: f32| {
                    [
                        -11. + 0.96 * u - 0.28 * v,
                        5. + 0.28 * u + 0.96 * v + offset,
                    ]
                };
                quad(
                    [
                        rotate(x, y),
                        rotate(x + w, y + slope),
                        rotate(x + w, y + slope + h),
                        rotate(x, y + h),
                    ],
                    colour,
                );
            };
            part(-7., -0.8, 14., 1.6, 0.);
            for x in [-9., 4.] {
                part(x, -1.6, 5., 3.2, 0.);
            }
            part(-2., -1.5, 4., 5., 0.);
            part(-1.3, 3., 2.6, 24., 0.);
            for y in [13., 16., 19., 22.] {
                part(-3.5, y, 7., 1.5, -1.7);
            }
            part(-6.5, 25., 13., 2.5, 0.);
            part(-1., 27., 2., 7., 0.);
            part(-2.5, 33., 5., 2.5, 0.);
        }

        // Slanted battery jacket, positive terminal and nine isolated cells.
        let mut strip = |x: f32, y: f32, w: f32, h: f32, colour| {
            let slant = h * 0.25;
            quad(
                [
                    [x + slant, y],
                    [x + w + slant, y],
                    [x + w, y + h],
                    [x, y + h],
                ],
                colour,
            );
        };
        strip(-124., 7., 86., 16., [r, g, b, 0.78 * alpha]);
        strip(-37., 11., 4., 8., self.ink);
        strip(-122.5, 8., 83.5, 14., shade);
        for i in 0..9 {
            let colour = if i < charge {
                self.ink
            } else {
                [r, g, b, 0.19 * alpha]
            };
            strip(-120. + 9. * f32::from(i), 10., 7., 10., colour);
        }
        out
    }

    fn label(&self, name: &str) -> Option<Overlay> {
        let font = Font::Hud.engine();
        let (layout, line) = hud_overlay::fonts()?.layout(font, name)?;
        let scale = self.scale * (18. / line.max(1) as f32).min(100. / layout.width.max(1) as f32);
        let [right, top] = self.point(-37., 24.);
        let left = right - layout.width as f32 * scale;
        let glyphs: Vec<_> = layout
            .glyphs
            .iter()
            .filter(|g| g.width != 0 && g.height != 0)
            .map(|g| {
                let x = left + g.x as f32 * scale;
                let y = top + g.y as f32 * scale;
                OverlayGlyph {
                    index: g.index,
                    rect: [
                        x,
                        y,
                        x + g.width as f32 * scale,
                        y + g.height as f32 * scale,
                    ],
                }
            })
            .collect();
        let mut out = Overlay::new(FRAME);
        out.push_text_run(
            OverlayMaterial::text(font as u16),
            ClipRect::full(FRAME),
            self.ink,
            &glyphs,
        )
        .ok()?;
        Some(out)
    }
}

pub(super) fn draw(mem: &mut dyn GuestMemory, user: u32) -> bool {
    let Some(state) = hud::pogo_panel(user) else {
        return false;
    };
    if !game_core::hud_kit::retail_shown(user) {
        return false;
    }
    let Some(screen) = scene_extract::hud::screen(mem) else {
        return false;
    };
    let Ok(point) = walk::anchor_point(0, &screen, None) else {
        return false;
    };
    let scale = match walk::mode(0, &screen) {
        Mode::Full => 1.,
        Mode::Half => 0.85,
        Mode::Quarter => 0.75,
    };
    let elite =
        render_bridge::sim_view::with_sim_owned(mem, |m| scene_extract::hud::user_state(m, user))
            .unwrap_or(false);
    let alpha = f32::from(hud_alpha(mem, user).unwrap_or(255)) / 255.;
    let [r, g, b] = mem
        .vec3(HUD_COLOUR[usize::from(elite)])
        .ok()
        .filter(|rgb| rgb.iter().all(|v| (0.0..=1.0).contains(v)))
        .unwrap_or(game_core::superbounce_font::UNREAD_COLOUR);
    let [x, y] = hud::style().layout().pogo_offset;
    let panel = Panel {
        origin: [point[0] + f32::from(x), point[1] + f32::from(y)],
        scale,
        ink: [r, g, b, alpha],
    };
    let enclosing = hud_overlay::ui_fit();
    let fit = crate::render_aspect::hud_group_fit(0, point, None);
    if let Some(group) = fit {
        hud_overlay::set_ui_fit(group);
    }
    let placed = hud_overlay::place_hud(mem, panel.shapes(state.charge));
    if placed && let Some(label) = state.trick.as_deref().and_then(|s| panel.label(s)) {
        hud_overlay::place_text(mem, label, ViewSlot::Hud);
    }
    if fit.is_some() {
        hud_overlay::set_ui_fit(enclosing);
    }
    placed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_ten_states_keep_the_silhouette_and_light_exactly_the_charge() {
        let panel = Panel {
            origin: [592., 36.],
            scale: 1.,
            ink: [0.5, 0.8, 1., 0.97],
        };
        let empty = panel.shapes(0);
        for charge in 0..=9 {
            let out = panel.shapes(charge);
            out.check().unwrap();
            let (body, cells) = out.vertices.split_at(out.vertices.len() - 9 * 4);
            assert_eq!(body, &empty.vertices[..body.len()]);
            for (i, cell) in cells.chunks_exact(4).enumerate() {
                assert!(
                    cell.iter()
                        .all(|v| (v.color == panel.ink) == (i < usize::from(charge)))
                );
            }
            assert!(
                out.vertices
                    .iter()
                    .all(|v| (452.0..=592.0).contains(&v.position[0])
                        && (36.0..=80.0).contains(&v.position[1]))
            );
        }
    }
}
