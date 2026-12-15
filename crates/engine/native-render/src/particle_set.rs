//! The frame's GPU particle systems as the game publishes them
//! (docs/engine/native-render/objects/native-particles.md, "GPU particle systems", "The
//! frame graph's particle stage"). The births come from the game's model
//! of the guest walk (one [`Spawn`] a particle, `particle_mirror::spawn`);
//! each system names its `prt3` definition as the GPU holds it, its
//! sprite table and the bitmap tag's image it samples. The frame graph
//! draws the set in each game view's slot 9 (`frame_graph::particles`).
//!
//! A system is the frame's births alone (`GpuParticles::mirror`): the
//! game owns the particles, the GPU draws them as they are this frame.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use frame_scene::RenderCamera;

use crate::gpu::{DepthRule, Image};
use crate::particle_compute::Blend;
use crate::particle_system::{Definition, Spawn, Sprite, View, depth};

/// A bitmap tag's image, the texture its systems sample. Held by pointer
/// across frames: one upload per device while the game publishes it.
pub struct SpriteBitmap {
    /// The bitmap tag's datum.
    pub tag: u32,
    pub image: Image,
}

/// Where a system came from, for `render.particles`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Origin {
    /// The `prt3` tag's datum (0 when unknown).
    pub tag: u32,
    /// The `prt3` tag's path.
    pub path: Option<String>,
    /// The shader template's name.
    pub template: &'static str,
}

/// One system: a definition and bitmap, and its particles this frame.
#[derive(Clone)]
pub struct System {
    pub origin: Origin,
    pub bitmap: Arc<SpriteBitmap>,
    /// `particle_definition::definition`, then `particle_mirror::owned`.
    pub definition: Definition,
    /// The bitmap's sprite table (`Sheet::sprites`).
    pub sprites: Vec<Sprite>,
    pub blend: Blend,
    /// In the guest's order; past `MAX_CAPACITY` they are dropped.
    pub births: Vec<Spawn>,
    /// The game view whose first-person weapon owns the system (a muzzle
    /// flash and its particles); `None` for the world's. Its births are in
    /// the world of the camera that view was sealed with, so the stage draws
    /// it with [`first_person_camera`]: that pose under the lens drawn.
    pub first_person: Option<u8>,
    /// Where the system was born in the world: its effect location's
    /// emitter origin, the same for all its particles. The soft draw's
    /// side test reads the surfaces there for the whole system
    /// (`View::origin`, docs/engine/native-render/objects/native-particles.md,
    /// "Surfaces in front"); `None` where the walk gives none, and those
    /// systems test each particle's centre.
    pub born: Option<[f32; 3]>,
}

/// The camera a first-person system is drawn with: the pose it was sealed
/// with (`sealed`, the tick's render camera its births were placed from) and
/// the lens of the camera drawn (`drawn`: a made frame's blend, a head look).
///
/// The weapon is drawn relative to the drawn camera, so a point `p` that sat
/// at `Vs p = l` in the sealed view sits at `Vd p' = l` under the drawn one,
/// `p' = Vd⁻¹ Vs p`. Drawing `p` through `P Vd (Vd⁻¹ Vs) = P Vs` is this
/// camera, with the billboard axes and eye it implies: the system rides with
/// the gun exactly as the gun does.
///
/// With the gun at the hand (`gun_inverse`, [`crate::hand_pose`]) the
/// births ride with the gun's move too: the pose is seen through the
/// inverse of the transform that moved the gun, `p' = X p` drawn as
/// `Vs (X⁻¹ p')`.
pub fn first_person_camera(
    sealed: &RenderCamera,
    drawn: &RenderCamera,
    gun_inverse: Option<&frame_scene::NodeMatrix>,
) -> RenderCamera {
    let (position, forward, up) = match gun_inverse {
        Some(inv) => (inv.point(sealed.position), inv.vector(sealed.forward), inv.vector(sealed.up)),
        None => (sealed.position, sealed.forward, sealed.up),
    };
    RenderCamera { position, forward, up, ..*drawn }
}

/// What the game published for the frame, in draw order.
#[derive(Clone, Default)]
pub struct Set {
    pub systems: Vec<System>,
}

impl Set {
    /// Whether any system has a particle to draw.
    pub fn draws(&self) -> bool {
        self.systems.iter().any(|s| !s.births.is_empty())
    }
}

static PUBLISHED: Mutex<Option<Arc<Set>>> = Mutex::new(None);
static HAS_PUBLISHED: AtomicBool = AtomicBool::new(false);

/// Returns the seal's owned set and exposes the latest one to diagnostics.
/// A set with no birth is none.
pub fn publish(set: Option<Set>) -> Option<Arc<Set>> {
    let set = set.filter(Set::draws).map(Arc::new);
    if set.is_none() && !HAS_PUBLISHED.swap(false, Ordering::AcqRel) {
        return None;
    }
    HAS_PUBLISHED.store(set.is_some(), Ordering::Release);
    *PUBLISHED.lock().unwrap_or_else(|e| e.into_inner()) = set.clone();
    set
}

/// The most recent set for diagnostics. Drawing uses the frame's owned set.
pub fn published() -> Option<Arc<Set>> {
    if !HAS_PUBLISHED.load(Ordering::Acquire) {
        return None;
    }
    PUBLISHED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The draw's view uniform for a game view's camera over the guest's
/// D24 W-buffer: clip from the camera's view-projection, the billboard on
/// the camera's right and up, and the stored depth the world's fixed
/// stage writes (`cull_gpu::DepthModel::fixed`: the view depth times
/// `full_scale / far`, floored, culled behind the eye and past far), and
/// the eye the axis orientations face (`c[7]`).
pub fn view(camera: &RenderCamera) -> View {
    let clip = camera.view_projection();
    let v = camera.view();
    let rule = DepthRule::D24;
    let k = rule.full_scale / camera.far;
    View {
        clip_from_world: clip,
        right: [v[0][0], v[1][0], v[2][0], 0.0],
        up: [v[0][1], v[1][1], v[2][1], 0.0],
        w_row: [clip[0][3] * k, clip[1][3] * k, clip[2][3] * k, clip[3][3] * k],
        depth: [rule.full_scale, 0.0, rule.full_scale, depth::FLOOR as f32],
        eye: [camera.position[0], camera.position[1], camera.position[2], 1.0],
        viewport: [0.0; 4],
        origin: [0.0; 4],
    }
}

/// What a sprite's window holds at its edges, on level 0 of its sheet
/// (`render.particles` `sprites`; docs/extensions/agent/agent-api-render-checks.md,
/// "render.particles"). A sprite whose art does not fade out before its
/// window's edge draws its quad's boundary as a hard line.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpriteEdges {
    /// The window in texels, `(x0, x1, y0, y1)`, inclusive, rounded out
    /// and clamped to the sheet; the whole sheet for an empty window.
    pub texels: [u32; 4],
    /// The largest `max(r, g, b) * a` (0..1, what an additive blend adds)
    /// on each edge of the window: left column, right, top row, bottom.
    pub edge: [f32; 4],
    /// The largest alpha (0..1) on each edge, in the same order.
    pub edge_alpha: [f32; 4],
    /// The largest `max(r, g, b) * a` anywhere in the window.
    pub peak: f32,
}

/// [`SpriteEdges`] of `window` (`(u0, u1, v0, v1)`, a [`Sprite`]'s) on
/// `image`'s level 0.
pub fn sprite_edges(image: &Image, window: [f32; 4]) -> SpriteEdges {
    let (w, h) = (image.width.max(1), image.height.max(1));
    let span = |lo: f32, hi: f32, n: u32| -> (u32, u32) {
        if !lo.is_finite() || !hi.is_finite() || hi <= lo {
            return (0, n - 1);
        }
        let a = (lo * n as f32).floor().clamp(0.0, (n - 1) as f32) as u32;
        let b = ((hi * n as f32).ceil() - 1.0).clamp(a as f32, (n - 1) as f32) as u32;
        (a, b)
    };
    let (x0, x1) = span(window[0], window[1], w);
    let (y0, y1) = span(window[2], window[3], h);
    let texel = |x: u32, y: u32| -> (f32, f32) {
        let i = ((y * w + x) * 4) as usize;
        match image.rgba.get(i..i + 4) {
            Some(p) => {
                let a = f32::from(p[3]) / 255.0;
                (f32::from(p[0].max(p[1]).max(p[2])) / 255.0 * a, a)
            }
            None => (0.0, 0.0),
        }
    };
    let most = |points: &mut dyn Iterator<Item = (u32, u32)>| {
        points.fold((0.0f32, 0.0f32), |(l, a), (x, y)| {
            let (tl, ta) = texel(x, y);
            (l.max(tl), a.max(ta))
        })
    };
    let left = most(&mut (y0..=y1).map(|y| (x0, y)));
    let right = most(&mut (y0..=y1).map(|y| (x1, y)));
    let top = most(&mut (x0..=x1).map(|x| (x, y0)));
    let bottom = most(&mut (x0..=x1).map(|x| (x, y1)));
    let peak = most(&mut (y0..=y1).flat_map(|y| (x0..=x1).map(move |x| (x, y)))).0;
    SpriteEdges {
        texels: [x0, x1, y0, y1],
        edge: [left.0, right.0, top.0, bottom.0],
        edge_alpha: [left.1, right.1, top.1, bottom.1],
        peak,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sheet of two 4x4 sprites side by side: the left one a soft blob
    /// (dark at its border), the right one bright to its edges. The edge
    /// read tells them apart, rounds the window out to whole texels and
    /// reads the whole sheet for an empty window.
    #[test]
    fn a_sprite_bright_to_its_edge_reads_as_such() {
        let (w, h) = (8u32, 4u32);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                let lit = if x < 4 { (1..3).contains(&x) && (1..3).contains(&y) } else { true };
                if lit {
                    rgba[i..i + 4].copy_from_slice(&[255, 128, 0, 255]);
                }
            }
        }
        let image = Image::from_rgba(w, h, rgba, Vec::new());
        let blob = sprite_edges(&image, [0.0, 0.5, 0.0, 1.0]);
        assert_eq!(blob.texels, [0, 3, 0, 3]);
        assert_eq!(blob.edge, [0.0; 4], "the blob fades before its edge");
        assert_eq!(blob.peak, 1.0);
        let block = sprite_edges(&image, [0.5, 1.0, 0.0, 1.0]);
        assert_eq!(block.texels, [4, 7, 0, 3]);
        assert_eq!(block.edge, [1.0; 4]);
        assert_eq!(block.edge_alpha, [1.0; 4]);
        // A window that ends inside a texel takes that texel.
        assert_eq!(sprite_edges(&image, [0.1, 0.45, 0.3, 0.6]).texels, [0, 3, 1, 2]);
        assert_eq!(sprite_edges(&image, [0.0; 4]).texels, [0, 7, 0, 3], "no window: the sheet");
    }

    fn camera() -> RenderCamera {
        RenderCamera {
            position: [1.0, 2.0, 3.0],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 70f32.to_radians(),
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.0625,
            far: 1024.0,
        }
    }

    #[test]
    fn the_view_faces_the_camera_and_stores_the_w_buffers_depth() {
        let c = camera();
        let v = view(&c);
        // Looking down +x with z up: right is -y, up is +z.
        assert_eq!(v.right, [0.0, -1.0, 0.0, 0.0]);
        assert_eq!(v.up, [0.0, 0.0, 1.0, 0.0]);
        // A point 512 ahead stores half the full scale.
        let p = [513.0, 2.0, 3.0, 1.0];
        let w: f32 = v.w_row.iter().zip(p).map(|(a, b)| a * b).sum();
        let want = 512.0 * DepthRule::D24.full_scale / c.far;
        assert!((w - want).abs() <= want * 1e-5, "{w} {want}");
        assert_eq!(v.depth, [DepthRule::D24.full_scale, 0.0, DepthRule::D24.full_scale, 1.0]);
        assert_eq!(v.eye, [1.0, 2.0, 3.0, 1.0], "the camera's position, c[7], and render scale 1");
    }
    /// The gun's marker, a point fixed in the camera's own space.
    fn marker(c: &RenderCamera) -> [f32; 3] {
        let v = c.view();
        let (right, up) = ([v[0][0], v[1][0], v[2][0]], [v[0][1], v[1][1], v[2][1]]);
        std::array::from_fn(|i| c.position[i] + 5.0 * c.forward[i] + 0.75 * right[i] - 0.5 * up[i])
    }

    /// Where `camera` puts the world point `p`, in clip space over w.
    fn ndc(camera: &RenderCamera, p: [f32; 3]) -> [f32; 3] {
        let m = camera.view_projection();
        let at = |r: usize| m[0][r] * p[0] + m[1][r] * p[1] + m[2][r] * p[2] + m[3][r];
        [at(0) / at(3), at(1) / at(3), at(3)]
    }

    #[test]
    fn a_first_person_system_sealed_under_one_camera_lands_where_the_guns_marker_does_under_another() {
        let sealed = camera();
        // Turned and shifted, as a made frame or a head look draws it, with
        // another lens (an eye's off-centre projection).
        let drawn = RenderCamera {
            position: [1.4, 1.7, 3.2],
            forward: [0.9, 0.436, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 80f32.to_radians(),
            ..camera()
        };
        // A muzzle flash placed once per tick, at the gun's marker under the
        // sealed camera.
        let flash = marker(&sealed);
        let placed = first_person_camera(&sealed, &drawn, None);
        let (got, gun) = (ndc(&placed, flash), ndc(&drawn, marker(&drawn)));
        for i in 0..3 {
            assert!((got[i] - gun[i]).abs() <= 1e-4 * gun[i].abs().max(1.0), "{i}: {got:?} {gun:?}");
        }
        // Drawn with the drawn camera as it was, the flash is off the gun.
        let off = ndc(&drawn, flash);
        assert!((off[0] - gun[0]).abs() > 0.1, "the flash detaches without it: {off:?} {gun:?}");
        // The uniform's billboard axes and eye are the placed camera's.
        let v = view(&placed);
        assert_eq!(v.eye[..3], placed.position);
        // The lens is the drawn one: the same camera gives itself.
        assert_eq!(first_person_camera(&drawn, &drawn, None), drawn);
    }

    #[test]
    fn an_eyes_first_person_birth_lands_where_the_view_models_marker_does_in_each_eye() {
        use crate::immersive::{ImmersivePose, eyes};
        // The tick sealed one camera; a made frame blended the drawn base
        // away from it, so the gun's rows sit in the base's frame.
        let sealed = camera();
        let base = RenderCamera { position: [1.1, 2.3, 3.1], forward: [0.96, 0.28, 0.0], ..camera() };
        // Asymmetric fields, a head turned and tilted, an IPD.
        let fov = [-40f32, 50.0, 45.0, -35.0].map(f32::to_radians);
        let (yaw, pitch) = (20f32.to_radians(), -8f32.to_radians());
        let (sy, cy, sp, cp) = ((yaw / 2.0).sin(), (yaw / 2.0).cos(), (pitch / 2.0).sin(), (pitch / 2.0).cos());
        // Yaw about +y (XR up), then pitch about +x.
        let q = [cy * sp, sy * cp, -sy * sp, cy * cp];
        let pose = ImmersivePose {
            epoch: 0,
            id: 1,
            time: 0,
            head: (q, [0.0, 0.05, 0.0]),
            eyes: [(q, [-0.032, 0.05, 0.0], fov), (q, [0.032, 0.05, 0.0], fov)],
        };
        let (drawn, placed) = (eyes(&base, &pose), eyes(&sealed, &pose));
        let (flash, gun) = (marker(&sealed), marker(&base));
        for n in 0..2 {
            let got = ndc(&first_person_camera(&placed[n], &drawn[n], None), flash);
            let want = ndc(&drawn[n], gun);
            for i in 0..3 {
                assert!((got[i] - want[i]).abs() <= 1e-4 * want[i].abs().max(1.0), "eye {n} {i}: {got:?} {want:?}");
            }
            // The sealed pose with no eye offset under the eye's lens misses.
            let off = ndc(&first_person_camera(&sealed, &drawn[n], None), flash);
            assert!((off[0] - want[0]).abs() > 1e-3 || (off[1] - want[1]).abs() > 1e-3, "eye {n}: {off:?} {want:?}");
        }
    }
}
