//! The ocean's mirror (docs/rewrites/native-render/post/graphics-options.md, "Reflections";
//! `render_bridge::water_end::ocean::reflection`): with Reflections at
//! Planar the view's opaque world and objects are drawn again into target
//! `0x15` under the camera the reflection mirrored, before its sky.
//!
//! The view is the retail one with three changes ([`inputs`]):
//!
//! - `c[0..12]` are the words the reflection's `0x00012fa0` made.
//! - `c[2]`, the z row, is a clip-plane row: the world's side of the water
//!   plane at `height` is z in `[0, w]`. The programs are W-buffered, so
//!   their z only clips (`shaders::vsh`, `xvs_fixup`); this makes that clip
//!   the oblique near plane, and the depth stays w. The range's start is
//!   [`OBLIQUE_LO`], the flag the vertex stage reads.
//! - Winding is reversed (the camera's basis is mirrored), which
//!   [`flip_winding`] turns for the stage's cull.
//!
//! The clip row is `g / 4 * (0, 0, 1, -height)`: `g` is the w row's
//! length (depth units a world unit adds), so z is a quarter of the
//! distance above the plane in depth units. A point above the plane seen
//! by the mirrored camera (below the plane) is at least that far along
//! the view's depth w, so z stays under w for any field of view under
//! about 150 degrees and the far side of the clip is the range's own.

use crate::program::ViewInputs;

/// The W-buffer range start that marks an oblique clip: no real range
/// starts below 0. `xvs_fixup` takes z from the program's z row for it.
pub const OBLIQUE_LO: f32 = -1.0;

/// The reflection target's size in guest pixels (`0x15`, 512 by 256).
pub const GUEST: (u32, u32) = (512, 256);

/// The share of the distance above the plane z is (see the module).
const SHARE: f32 = 0.25;

/// `request` (the view's inputs on the mirror's target) as the mirrored
/// view gives them: `words` for `c[0..12]`, the clip row for `c[2]`, the
/// reflection target's guest size and the oblique range.
pub fn inputs(request: &ViewInputs, words: &[u32; 48], height: f32) -> ViewInputs {
    let mut view = *request;
    for (register, row) in view.constants.iter_mut().zip(words.chunks_exact(4)) {
        *register = std::array::from_fn(|i| f32::from_bits(row[i]));
    }
    view.constants[2] = clip_row(&view.constants[3], height);
    view.guest_size = GUEST;
    let hi = request.w_clip.map_or(request.z_scale, |(range, _)| range[1]);
    view.w_clip = Some(([OBLIQUE_LO, hi], false));
    view
}

/// The view volume of the mirrored view `words` (`c[0..12]`): the four
/// sides and the front of its x, y and w rows (`-w <= x, y <= w`, `w >=
/// 0`, as [`crate::cull::Frustum::sides`]; the programs' own depth range
/// is the clip), and the water's side of the plane at `height`. What
/// the world's and the objects' parts are chosen by for the mirror: the
/// view's own volume lacks what the mirrored camera sees (looking down
/// drops the walls above the screen).
pub fn frustum(words: &[u32; 48], height: f32) -> crate::cull::Frustum {
    let row = |r: usize| -> [f32; 4] { std::array::from_fn(|i| f32::from_bits(words[4 * r + i])) };
    let (x, y, w) = (row(0), row(1), row(3));
    let add = |a: [f32; 4], b: [f32; 4]| -> [f32; 4] { std::array::from_fn(|i| a[i] + b[i]) };
    let sub = |a: [f32; 4], b: [f32; 4]| -> [f32; 4] { std::array::from_fn(|i| a[i] - b[i]) };
    crate::cull::Frustum {
        planes: [add(w, x), sub(w, x), add(w, y), sub(w, y), w, [0.0, 0.0, 1.0, -height]],
    }
}

/// The z row for the plane at world height `height`, given the w row
/// `w`: z is [`SHARE`] of the height above the plane, in depth units.
pub fn clip_row(w: &[f32; 4], height: f32) -> [f32; 4] {
    let g = (w[0] * w[0] + w[1] * w[1] + w[2] * w[2]).sqrt();
    let k = g * SHARE;
    [0.0, 0.0, k, -k * height]
}

/// `winding` with its turn: a mirrored view's front faces are the other
/// winding's.
pub fn flip_winding(winding: wgpu::FrontFace) -> wgpu::FrontFace {
    match winding {
        wgpu::FrontFace::Cw => wgpu::FrontFace::Ccw,
        wgpu::FrontFace::Ccw => wgpu::FrontFace::Cw,
    }
}

impl super::Walk<'_, '_> {
    /// Draws the stages of `ops` (the frame before the mirror) that
    /// [`Stage::mirrors`](crate::stage::Stage::mirrors) in game view
    /// `view`'s opaque slot, under the mirrored view, on the bound colour
    /// with a cleared depth of its size. The bound pair is the
    /// reflection's, a colour with no depth.
    pub(super) fn mirror(
        &mut self,
        ops: &mut [crate::stage::FrameOp],
        view: u8,
        words: &[u32; 48],
        height: f32,
        inputs: &dyn Fn(frame_types::SlotAt, (u32, u32)) -> ViewInputs,
    ) {
        let (colour, depth) = self.bound;
        if depth != frame_types::TargetRef::None {
            logging::error_once!(target: "native_render", "frame graph: the ocean's mirror on bound depth {depth:?}; it draws nothing");
            return;
        }
        let Some(c) = self.target(colour) else {
            logging::error_once!(target: "native_render", "frame graph: the ocean's mirror with no colour bound; it draws nothing");
            return;
        };
        let d = self.targets.unbound_depth(self.gpu.device, c.size);
        self.clear_depth(&d);
        for op in ops.iter_mut() {
            let crate::stage::FrameOp::Stage { slot, stage } = op else { continue };
            if slot.view != view || slot.slot != frame_types::Slot::Opaque || !stage.mirrors() {
                continue;
            }
            self.stage_with(*slot, &mut **stage, inputs, Some((words, height)));
        }
    }

    /// Clears `depth` to the far plane and the stencil to 0, leaving the
    /// colour.
    fn clear_depth(&mut self, depth: &super::Target) {
        let scope = self.open(gfx::timing::StageKey { mirrored: true, ..gfx::timing::StageKey::frame("clear") });
        let stencil = depth.format.has_stencil_aspect().then_some(wgpu::Operations {
            load: wgpu::LoadOp::Clear(0),
            store: wgpu::StoreOp::Store,
        });
        let _ = self.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("mirror depth clear"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth.view,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                stencil_ops: stencil,
            }),
            timestamp_writes: gfx::timing::pass_stamps("mirror depth clear").render(),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if let Some(scope) = scope {
            scope.close(None);
        }
        self.report.render_passes += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A camera at `eye` looking along +x, depth along it in units of
    /// `g`: the w row is `g * (1, 0, 0)` less the eye's part.
    fn request(g: f32) -> ViewInputs {
        let mut constants = [[0.0; 4]; crate::program::VIEW_CONSTANTS];
        constants[3] = [g, 0.0, 0.0, 0.0];
        constants[2] = constants[3];
        ViewInputs { constants, guest_size: (640, 480), size: (1280, 960), z_scale: 100.0, eye_view: false, w_clip: Some(([2.0, 90.0], false)) }
    }

    fn words(w_row: [f32; 4]) -> [u32; 48] {
        let mut words = [0u32; 48];
        for (i, v) in w_row.iter().enumerate() {
            words[12 + i] = v.to_bits();
        }
        words[0] = 1.0f32.to_bits();
        words
    }

    /// z at a world point for the clip row, as the vertex program makes it.
    fn z(row: [f32; 4], p: [f32; 3]) -> f32 {
        row[0] * p[0] + row[1] * p[1] + row[2] * p[2] + row[3]
    }

    #[test]
    fn the_mirror_takes_the_words_the_oblique_row_and_the_targets_size() {
        let v = inputs(&request(3.0), &words([3.0, 4.0, 0.0, 7.0]), 2.0);
        assert_eq!(v.constants[0][0], 1.0, "c[0] from the words");
        assert_eq!(v.constants[3], [3.0, 4.0, 0.0, 7.0]);
        assert_eq!(v.guest_size, GUEST);
        assert_eq!((v.size, v.z_scale), ((1280, 960), 100.0), "the target's own size and depth scale");
        assert_eq!(v.w_clip, Some(([OBLIQUE_LO, 90.0], false)), "the range's far end is the view's");
    }

    /// A box above the plane clips in, a box below it clips out, and a
    /// point on the plane is the edge: z is 0 there, whatever the camera.
    #[test]
    fn nothing_below_the_plane_is_in_and_the_world_above_it_is() {
        let height = 2.0;
        let row = clip_row(&[3.0, 4.0, 0.0, 7.0], height);
        for x in [-5.0, 0.0, 9.0] {
            for y in [-4.0, 1.0, 6.0] {
                assert_eq!(z(row, [x, y, height]), 0.0, "on the plane");
                for dz in [0.01, 1.0, 40.0] {
                    assert!(z(row, [x, y, height + dz]) > 0.0, "above by {dz}");
                    assert!(z(row, [x, y, height - dz]) < 0.0, "below by {dz}");
                }
            }
        }
    }

    /// The row's scale is the w row's length: z grows with the height as
    /// fast as a quarter of the depth units a world unit adds.
    #[test]
    fn z_is_a_quarter_of_the_height_in_depth_units() {
        let row = clip_row(&[3.0, 4.0, 0.0, 0.0], 0.0);
        assert_eq!(row, [0.0, 0.0, 5.0 * SHARE, 0.0]);
        // Depth w of a point d ahead of a camera on the plane's far side
        // is at least z for any plane-side point within a 150 degree view.
        let (g, d) = (5.0, 10.0);
        let above = 4.0 * d;
        assert!(z(clip_row(&[g, 0.0, 0.0, 0.0], 0.0), [0.0, 0.0, above]) <= g * d);
    }

    /// The mirror's volume is the mirrored view's own: rows `x`, `y` and
    /// `w` of the words, whatever the view's selection saw, and only the
    /// water's side of the plane.
    #[test]
    fn the_mirrors_volume_is_the_mirrored_views_and_the_waters_side() {
        use crate::world::Aabb;
        // A view looking along +x: depth w = x, clip x = -y, clip y = z.
        let mut words = [0u32; 48];
        let rows: [[f32; 4]; 4] = [[0.0, -1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0; 4], [1.0, 0.0, 0.0, 0.0]];
        for (r, row) in rows.iter().enumerate() {
            for (i, v) in row.iter().enumerate() {
                words[4 * r + i] = v.to_bits();
            }
        }
        let f = frustum(&words, 2.0);
        let bx = |min: [f32; 3], max: [f32; 3]| Aabb { min, max };
        assert!(f.may_see(&bx([4.0, -1.0, 3.0], [5.0, 1.0, 4.0])), "ahead, above the plane");
        assert!(!f.may_see(&bx([-5.0, -1.0, 3.0], [-4.0, 1.0, 4.0])), "behind the mirrored camera");
        assert!(!f.may_see(&bx([4.0, 30.0, 3.0], [5.0, 31.0, 4.0])), "off to the side");
        assert!(!f.may_see(&bx([4.0, -1.0, -9.0], [5.0, 1.0, 1.9])), "wholly below the plane");
        assert!(f.may_see(&bx([4.0, -1.0, 1.0], [5.0, 1.0, 3.0])), "across the plane");
        // Above the view's own top edge (clip y beyond w): the mirrored
        // view sees it only when its own rows say so; the volume has no
        // other source.
        assert!(!f.may_see(&bx([4.0, -1.0, 40.0], [5.0, 1.0, 41.0])), "above the screen");
        assert!(f.may_see(&bx([100.0, -1.0, 40.0], [101.0, 1.0, 41.0])), "far enough ahead it is on the screen");
    }

    #[test]
    fn winding_turns_both_ways() {
        assert_eq!(flip_winding(wgpu::FrontFace::Cw), wgpu::FrontFace::Ccw);
        assert_eq!(flip_winding(flip_winding(wgpu::FrontFace::Ccw)), wgpu::FrontFace::Ccw);
    }
}
