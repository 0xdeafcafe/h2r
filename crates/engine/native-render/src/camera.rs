//! The render camera. The type and its view and projection are the
//! scene's ([`frame_scene::camera`]); the guest record and its read are
//! extraction's ([`scene_extract::layout::camera`]). [`GuestRead`] is
//! re-exported for the stages here that still read guest memory at their
//! hooks, until they move to `scene_extract` (slices 3 to 6).

pub use frame_scene::camera::*;
pub use scene_extract::layout::camera::{RENDER_CAMERA, read};
pub use scene_extract::{GuestRead, GuestWrite};

/// How far the drawn camera may turn from the sealed pose at a present:
/// the gather lens is widened by the same angle (`margin_camera`), so
/// nothing the drawn camera can show lies outside what the scene
/// gathered (docs/extensions/game/vr-head-look.md, the present-rate
/// refresh; `head_present` clamps its turn to this).
pub const HEAD_MARGIN: f32 = 10f32.to_radians();

/// The camera used for both host visibility and rasterization. A `factor`
/// below 1 scales the complete clip-space X row, including any off-centre
/// shift; one above 1 scales the complete Y row by its inverse
/// (`canvas_fit::Lens`). Keep the captured camera, depth, and guest logical
/// viewport intact.
pub fn display_camera(mut camera: RenderCamera, factor: f32) -> RenderCamera {
    if factor != 1.0 {
        let p = camera.projection();
        let (x, y) = (canvas_fit::horizontal_term(factor), canvas_fit::vertical_term(factor));
        camera.projection_xy = Some([p[0][0] * x, p[1][1] * y, p[2][0] * x, p[2][1] * y]);
    }
    camera
}

/// [`margin_camera`] with `margin` held short of the widest the lens can
/// take (each half-angle under 88 degrees), so a large margin widens the
/// lens as far as it goes where [`margin_camera`] would refuse and leave
/// it as it was.
pub fn margin_camera_clamped(camera: RenderCamera, margin: f32) -> RenderCamera {
    let p = camera.projection();
    let [xs, ys, ..] = camera.projection_xy.unwrap_or([p[0][0], p[1][1], 0.0, 0.0]);
    if !(xs.is_finite() && xs > 0.0 && ys.is_finite() && ys > 0.0) {
        return camera;
    }
    let half = (1.0 / xs).atan().max((1.0 / ys).atan());
    margin_camera(camera, margin.min(88f32.to_radians() - half))
}

/// The camera's lens widened to cover the camera turned on the spot by up
/// to `margin` radians either way (the head-look present-rate refresh,
/// `head_present`): each half-angle grows by `margin` — a point of the
/// turned frustum lies at most its own half-angle plus `margin` from the
/// axis — and the off-centre shifts scale with their axis. The camera,
/// its depth and its logical viewport are kept, as `display_camera`
/// keeps them. A margin that would push a half-angle past 90°, or a lens
/// whose terms do not read, is refused: the camera comes back unchanged.
pub fn margin_camera(camera: RenderCamera, margin: f32) -> RenderCamera {
    if !(margin.is_finite() && margin > 0.0) {
        return camera;
    }
    let p = camera.projection();
    let [xs, ys, dx, dy] = camera.projection_xy.unwrap_or([p[0][0], p[1][1], 0.0, 0.0]);
    if !(xs.is_finite() && xs > 0.0 && ys.is_finite() && ys > 0.0) {
        return camera;
    }
    let (hx, hy) = ((1.0 / xs).atan(), (1.0 / ys).atan());
    if hx + margin >= std::f32::consts::FRAC_PI_2 || hy + margin >= std::f32::consts::FRAC_PI_2 {
        return camera;
    }
    let (kx, ky) = (
        1.0 / (hx + margin).tan() / xs,
        1.0 / (hy + margin).tan() / ys,
    );
    RenderCamera {
        projection_xy: Some([xs * kx, ys * ky, dx * kx, dy * ky]),
        ..camera
    }
}

#[cfg(test)]
pub(crate) mod tests {
    pub use scene_extract::testing::Mem;

    #[test]
    fn an_off_centre_lens_scales_the_complete_horizontal_row_once() {
        let camera = super::RenderCamera {
            position: [2., 4., 3.],
            forward: [1., 0., 0.],
            up: [0., 0., 1.],
            fov: 1.,
            viewport: [0, 0, 480, 640],
            near: 0.1,
            far: 100.,
            projection_xy: Some([0.8, 1.2, -0.12, 0.25]),
        };
        assert_eq!(super::display_camera(camera, 1.), camera);
        let wide = super::display_camera(camera, 0.5);
        let p = [10., 3., 5., 1.];
        let retail_clip = super::transform(&camera.view_projection(), p);
        let wide_clip = super::transform(&wide.view_projection(), p);
        assert_eq!(
            wide_clip,
            [
                retail_clip[0] * 0.5,
                retail_clip[1],
                retail_clip[2],
                retail_clip[3]
            ]
        );
    }

    #[test]
    fn the_margin_lens_holds_the_turned_frustums_edges() {
        let camera = super::RenderCamera {
            position: [2., 4., 3.],
            forward: [1., 0., 0.],
            up: [0., 0., 1.],
            fov: 70f32.to_radians(),
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.1,
            far: 100.,
        };
        let margin = 10f32.to_radians();
        let wide = super::margin_camera(camera, margin);
        // A left turn carries the camera's left frustum edge past the
        // retail one; the widened lens's own edge holds it.
        let turned = camera.turned(margin, 0.0);
        let at = |c: &super::RenderCamera| {
            // A point far along the turned camera's left frustum edge.
            let (o, d) = c.ray([-1.0, 0.0]);
            [
                o[0] + d[0] * 50.0,
                o[1] + d[1] * 50.0,
                o[2] + d[2] * 50.0,
                1.0,
            ]
        };
        let retail = super::transform(&camera.view_projection(), at(&turned));
        let widened = super::transform(&wide.view_projection(), at(&turned));
        assert!(
            retail[0] / retail[3] < -1.0,
            "past the retail edge: {retail:?}"
        );
        assert!(
            (widened[0] / widened[3] + 1.0).abs() < 2e-2,
            "the widened edge holds it: {widened:?}"
        );
        // A nonsense margin or lens keeps the camera.
        assert_eq!(super::margin_camera(camera, 0.0), camera);
        assert_eq!(super::margin_camera(camera, -1.0), camera);
        let huge = super::margin_camera(camera, 2.0);
        assert_eq!(huge, camera, "past 90 degrees is refused");
    }

    #[test]
    fn a_portrait_window_grows_the_vertical_lens_and_keeps_the_horizontal_one() {
        let camera = super::RenderCamera {
            position: [2., 4., 3.],
            forward: [1., 0., 0.],
            up: [0., 0., 1.],
            fov: 1.,
            viewport: [0, 0, 480, 640],
            near: 0.1,
            far: 100.,
            projection_xy: Some([0.8, 1.2, -0.12, 0.25]),
        };
        for output in [(960u32, 1280u32), (720, 1280)] {
            let lens = canvas_fit::Lens::for_window(output);
            assert_eq!(lens.x, 1.0);
            let wide = super::display_camera(camera, lens.factor());
            let retail_clip = super::transform(&camera.view_projection(), [10., 3., 5., 1.]);
            let clip = super::transform(&wide.view_projection(), [10., 3., 5., 1.]);
            assert!((clip[0] - retail_clip[0]).abs() < 1e-5);
            assert!((clip[1] - retail_clip[1] * lens.y).abs() < 1e-5, "{output:?}");
            assert_eq!(clip[3], retail_clip[3]);
            // The frustum: a point whose retail clip y is 1.5 w lies above
            // the retail top edge and inside the grown lens (1.5 * y < 1).
            let at = |dz: f32| [10., 4., 3. + dz, 1.];
            let c0 = super::transform(&camera.view_projection(), at(0.));
            let c1 = super::transform(&camera.view_projection(), at(1.));
            let dz = (1.5 * c0[3] - c0[1]) / (c1[1] - c0[1]);
            let retail = super::transform(&camera.view_projection(), at(dz));
            let grown = super::transform(&wide.view_projection(), at(dz));
            assert!((retail[1] / retail[3] - 1.5).abs() < 1e-4, "{retail:?}");
            assert!(grown[1].abs() < grown[3], "the grown lens holds it at {output:?}: {grown:?}");
            assert!((grown[0] - retail[0]).abs() < 1e-5);
        }
    }
}
