//! Flat-screen arms and held model. The source builds the pose against
//! the observer, then gives it a separate lens (docs/games/h3/materials.md).
use frame_scene::Row;
use gfx::guest_projection::camera::Persp;
use native_render::program::ViewInputs;

// 0x82170730, ordinary view, 0x8273a1a8. Applied to the full vertical
// angle, before the half-angle tangent in 0x82149134..0x8214918c.
const FOV_SCALE: f64 = 0.88;

/// The same aim point as the HUD, in guest pixels. Keeping the window
/// with it lets the draw exclude split views and stale window sizes.
#[derive(Clone, Copy)]
pub(super) struct Aim {
    pub(super) y: f32,
    pub(super) window: [i16; 4],
}

impl Aim {
    pub(super) fn project(self, view: &ViewInputs, rows: &mut [Row; 4]) {
        let [top, left, bottom, right] = self.window;
        let (width, height) = view.size;
        // 0x821707c4 has separate factors for wide split layouts.
        if view.eye_view
            || top != 0
            || left != 0
            || bottom <= 0
            || right <= 0
            || view.guest_size != (right as u32, bottom as u32)
            || width == 0
            || height == 0
            || width as f32 / height as f32 > 1.8
            || !(0.0..=f32::from(bottom)).contains(&self.y)
        {
            return;
        }

        // Use the actual displayed projection, including interpolation
        // and widescreen fit. Camera.fov alone omits that fit.
        let m = rows.map(|row| row.map(f64::from));
        let Some(camera) = Persp::split(&m).filter(Persp::centred) else {
            return;
        };
        let [[_, shear, cx, _], [_, sy, cy, _], [_, _, z, _], [_, _, w, _]] = camera.projection;
        let tan_world = w / sy;
        let tan_fp = (FOV_SCALE * tan_world.atan()).tan();
        let zoom = tan_world / tan_fp;

        // 0x82476890..0x8247696c rotates the non-camera nodes down by
        // atan(drop * tan(half_fov)). In this host the actual projected
        // reticle supplies the drop. Solve for it in the held model's
        // lens once, without adding a second pitch to the world camera.
        let drop = 2.0 * f64::from(self.y) / f64::from(bottom) - 1.0;
        let (sin, cos) = ((drop + cy / w) * tan_fp).atan().sin_cos();
        for (i, depth) in m[3].iter().enumerate() {
            // Rotate about the eye, including the translation column.
            // Preserve projection centre, shear and homogeneous depth.
            let forward = depth / w;
            let up = (m[1][i] - cy * forward) / sy;
            let across = m[0][i] - cx * forward - shear * up;
            let distance = cos * forward + sin * up;
            let vertical = cos * up - sin * forward;
            rows[0][i] = (zoom * (across + shear * vertical) + cx * distance) as f32;
            rows[1][i] = (zoom * sy * vertical + cy * distance) as f32;
            rows[2][i] = (m[2][i] + z * (distance - forward)) as f32;
            rows[3][i] = (w * distance) as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{ObjectStage, Shared};
    use super::*;
    use frame_scene::AuxDepth;
    use native_render::passes::Pass;

    fn view_and_aux(tan: f32) -> (ViewInputs, AuxDepth) {
        // Forward is +x, up is +z, eye at (13, −5, 2). Exercise the
        // translation column as well as the rotational part.
        let mut view = ViewInputs {
            constants: [[0.; 4]; native_render::program::VIEW_CONSTANTS],
            guest_size: (640, 480),
            size: (640, 480),
            z_scale: 1024.,
            eye_view: false,
            w_clip: Some(([2., 900.], true)),
        };
        let sy = tan.recip();
        let sx = 0.75 * sy;
        let forward = [1., 0., 0., -13.];
        let rows = [[0., -sx, 0., -5. * sx], [0., 0., sy, -2. * sy], forward, forward];
        view.constants[..4].copy_from_slice(&rows);
        let aux = AuxDepth {
            at_hand: false,
            scale: 0.15,
            rows: rows.map(|r| r.map(|v| v * 0.15)),
            clip: [0.3, 900.],
            rest_rows: rows,
            rest_clip: [2.0, 900.],
        };
        (view, aux)
    }

    fn ndc(view: &ViewInputs, point: [f32; 3]) -> [f32; 2] {
        let dot = |i: usize| {
            let [x, y, z, w] = view.constants[i];
            x * point[0] + y * point[1] + z * point[2] + w
        };
        [dot(0) / dot(3), dot(1) / dot(3)]
    }

    #[test]
    fn a_fifty_degree_view_gives_a_forty_four_degree_held_lens() {
        let (view, aux) = view_and_aux(25_f32.to_radians().tan());
        let stage = ObjectStage::new(Shared::default(), vec![], Pass::FirstPerson, Some(aux)).with_aim(240., [0, 0, 480, 640]);
        let draw = stage.draw_view(&view, 1.);
        let edge = 22_f32.to_radians().tan();
        let [x, y] = ndc(&draw, [14., -5. - 4. / 3. * edge, 2. + edge]);
        assert!((x - 1.).abs() < 1e-5 && (y - 1.).abs() < 1e-5);
        assert_eq!(draw.w_clip, Some((aux.clip, true)));
        assert_eq!(draw.constants[2], draw.constants[3]);
    }

    #[test]
    fn the_held_axis_meets_the_active_anchor_once_at_both_aspects() {
        let (view, aux) = view_and_aux(0.4693541);
        for (size, factor) in [((640, 480), 1.), ((1920, 1080), 0.75)] {
            let view = ViewInputs { size, ..view };
            for drop in [0.17, 0.1846169] {
                let stage = ObjectStage::new(Shared::default(), vec![], Pass::FirstPerson, Some(aux))
                    .with_aim((1. + drop) * 240., [0, 0, 480, 640]);
                let draw = stage.draw_view(&view, factor);
                let [x, y] = ndc(&draw, [14., -5., 2.]);
                assert!(x.abs() < 1e-5 && (y + drop).abs() < 1e-5);
                let [side, _] = ndc(&draw, [14., -6., 2.]);
                let pitch = (0.40658702 * drop).atan();
                assert!((side - 0.75 * factor / (0.40658702 * pitch.cos())).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn eyes_placed_hands_world_body_and_unproven_layouts_keep_their_view() {
        let (view, aux) = view_and_aux(0.4693541);
        let full = [0, 0, 480, 640];
        let check = |v: ViewInputs, pass, depth, window| {
            let stage = ObjectStage::new(Shared::default(), vec![], pass, depth);
            let before = stage.draw_view(&v, 1.);
            assert_eq!(stage.with_aim(260., window).draw_view(&v, 1.), before);
        };
        check(view, Pass::Objects, Some(aux), full);
        check(view, Pass::FirstPerson, None, full);
        check(view, Pass::FirstPerson, Some(AuxDepth { at_hand: true, ..aux }), full);
        check(ViewInputs { eye_view: true, ..view }, Pass::FirstPerson, Some(aux), full);
        check(
            ViewInputs {
                size: (2560, 1080),
                ..view
            },
            Pass::FirstPerson,
            Some(aux),
            full,
        );
        check(view, Pass::FirstPerson, Some(aux), [0, 0, 240, 640]);
        check(view, Pass::FirstPerson, Some(aux), [0, 320, 240, 640]);
    }
}
