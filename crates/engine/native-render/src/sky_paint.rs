//! The 3D sky's bodies wear exactly what the retail sky draws
//! (docs/engine/native-render/notes/2026-12-07-3d-sky.md, "3b. The painted
//! art on the bodies"). Under the 3D sky the sky draw leaves the painted
//! ring, planet and moon parts out of the frame (`sky_bodies::hidden_parts`)
//! and keeps them for the capture: each body's own parts are drawn through
//! their retail shaders (the sky's objects stage, its stage-2 environment
//! term and all) from the eye into the body's paint ([`capture_scope`],
//! `frame_graph::Walk::body_paint`), and the traced body draws that paint
//! in their place, so at the authored hour it shows what the original sky
//! shows.
//!
//! | Body | Captured into | Read by the traced body at |
//! |---|---|---|
//! | Ring | a cube about the eye, [`RING_FACE`] texels a face (`frame_graph::probe::face_camera_of`) | the direction from the eye to the point of the painted ring the hit point stands for ([`ring_direction`]), z turned as the probe's cube |
//! | Planet, moon | a square [`SPHERE_EDGE`] view from the eye about the painted disc ([`sphere_camera`]), [`SPHERE_MARGIN`] angular radii either side | the gnomonic point of the authored view of the hit point's normal ([`sphere_uv`]) |
//!
//! Each capture is laid out in the frame of the painted part's own body
//! (`sky3d::part_body` of its triangles and picture, [`part_frame`],
//! offered by the sky's load), and read through the drawn body's, so a body
//! moved in Studio or turned by the moon's orbit carries its paint with it.
//! The capture measures what the parts add and how much of the sky behind
//! they leave, whatever their blend (over black and over grey,
//! `frame_graph::sky_capture`'s `Resolve`): the paint is premultiplied with
//! that cover in alpha, and the body draws it over the sky, so a see-through
//! face, a cut-out strip or a soft limb shows the sky as it did.

use std::cell::Cell;
use std::sync::Mutex;

use frame_scene::RenderCamera;
use sky_light::sky3d::{self, BodyKind, MAX_BODIES, SurveyPart};

use crate::sky_bodies::Placed;

/// A sphere's paint: square, texels.
pub const SPHERE_EDGE: u32 = 512;
/// A face of the ring's paint cube, texels (about 11 a degree at a face's
/// middle; the ring's base maps hold fewer than 3).
pub const RING_FACE: u32 = 1024;
/// A sphere's paint reaches this many angular radii from its centre, so a
/// traced limb a texel past the painted one still finds paint.
pub const SPHERE_MARGIN: f32 = 1.25;

/// A sky part's picture as the sky draws it: its triangles' corners, three
/// a triangle (unit direction from the eye, base map coordinate), and its
/// base map, RGBA8, rows down from `v = 0`, coordinates wrapping.
pub struct Picture<'a> {
    pub corners: &'a [([f32; 3], [f32; 2])],
    pub rgba: &'a [u8],
    pub width: u32,
    pub height: u32,
}

/// The body the sky part whose shader is `shader` paints, from its
/// `picture` (`sky3d::part_body`, as the survey reads it): the frame its
/// capture is laid out in. `Err` naming why when its name reads as no body
/// (`sky3d::part_kind`), its picture is empty or draws nothing.
pub fn part_frame(shader: &str, picture: &Picture<'_>) -> Result<Placed, String> {
    let kind = sky3d::part_kind(shader).ok_or_else(|| format!("{shader}: not named for a ring, planet or moon"))?;
    let (w, h) = (picture.width as usize, picture.height as usize);
    if w == 0 || h == 0 || picture.rgba.len() < w * h * 4 || picture.corners.len() < 3 {
        return Err(format!("{shader}: no picture or no triangles"));
    }
    let drawn = sky3d::drawn_directions(picture.corners, picture.rgba, picture.width, picture.height);
    if drawn.is_empty() {
        return Err(format!("{shader}: its picture draws nothing"));
    }
    let (colour, coverage) = sky3d::picture_stats(picture.rgba);
    let part = SurveyPart {
        shader: shader.to_owned(),
        directions: picture.corners.iter().map(|c| c.0).collect(),
        colour,
        coverage,
        drawn,
    };
    Ok(Placed::of(&sky3d::part_body(&part, kind)))
}

/// The parts' frames offered, by their shader's name (last path segment,
/// lower case), newest last; at most [`KEPT`].
static FRAMES: Mutex<Vec<(String, Placed)>> = Mutex::new(Vec::new());
/// The frames kept: a few maps' bodies.
const KEPT: usize = 9;

fn leaf(shader: &str) -> String {
    shader.rsplit(['\\', '/']).next().unwrap_or(shader).to_ascii_lowercase()
}

/// Offers the frame of the sky part whose shader is `shader` (the sky's
/// load reads it, [`part_frame`]); a body whose `source` names it is
/// captured in it.
pub fn offer(shader: &str, part: Placed) {
    let key = leaf(shader);
    let mut all = FRAMES.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(k, _)| *k != key);
    all.push((key, part));
    let over = all.len().saturating_sub(KEPT);
    all.drain(..over);
}

/// The frame offered for `shader`, by its last path segment.
pub fn frame_of(shader: &str) -> Option<Placed> {
    let key = leaf(shader);
    FRAMES.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(k, _)| *k == key).map(|(_, p)| *p)
}

/// One body's capture: its parts' frame and where its paint goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shot {
    /// The ring's cube.
    Ring { part: Placed },
    /// A sphere's view, into `layer` of the spheres' paint.
    Sphere { part: Placed, layer: u32 },
}

impl Shot {
    pub fn part(&self) -> &Placed {
        match self {
            Shot::Ring { part } | Shot::Sphere { part, .. } => part,
        }
    }
}

/// What the bodies in force are captured as ([`plan`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// Changes whenever the bodies' sources or their parts' frames do; 0
    /// with nothing to capture.
    pub key: u64,
    /// By body (`sky_bodies::sources` order): `None` drawn plain.
    pub shots: [Option<Shot>; MAX_BODIES],
    /// The bodies whose source part has no frame, by source: the part's
    /// picture did not load or read as its body. Each is a named gap,
    /// drawn as a plain lit body.
    pub missing: Vec<String>,
}

/// What the bodies in force are captured as ([`plan_of`] of
/// `sky_bodies::sources`).
pub fn plan() -> Plan {
    plan_of(&crate::sky_bodies::sources())
}

/// The captures of bodies of `sources` (kind and source part, body order):
/// the ring's cube, each sphere's view in a layer of its own, in order.
pub fn plan_of(sources: &[(BodyKind, Option<String>)]) -> Plan {
    let mut out = Plan::default();
    let mut key = 0xcbf2_9ce4_8422_2325u64;
    let mix = |k: &mut u64, w: u64| *k = (*k ^ w).wrapping_mul(0x100_0000_01b3);
    let mut layer = 0;
    for (i, (kind, source)) in sources.iter().enumerate().take(MAX_BODIES) {
        let Some(source) = source else { continue };
        let Some(part) = frame_of(source).filter(|p| p.ring == (*kind == BodyKind::Ring)) else {
            out.missing.push(source.clone());
            continue;
        };
        mix(&mut key, i as u64 + 1);
        for b in source.bytes() {
            mix(&mut key, u64::from(b));
        }
        for f in part.centre.iter().chain(&part.axis).chain([&part.radius, &part.half_width]) {
            mix(&mut key, u64::from(f.to_bits()));
        }
        out.shots[i] = Some(if part.ring {
            Shot::Ring { part }
        } else {
            layer += 1;
            Shot::Sphere { part, layer: layer - 1 }
        });
    }
    if out.shots.iter().any(Option::is_some) {
        out.key = key.max(1);
    }
    out
}

thread_local! {
    static CAPTURING: Cell<Option<u8>> = const { Cell::new(None) };
}

/// The body whose paint the sky stages are being drawn into
/// ([`capture_scope`]): the sky's objects stage then draws only that
/// body's hidden parts, through their own shaders, and nothing else.
pub fn capturing() -> Option<u8> {
    CAPTURING.with(Cell::get)
}

/// Holds [`capturing`] on until dropped.
pub struct CaptureScope(Option<u8>);

impl Drop for CaptureScope {
    fn drop(&mut self) {
        let was = self.0;
        CAPTURING.with(|c| c.set(was));
    }
}

/// [`capturing`] body `body` for the scope's life.
pub fn capture_scope(body: u8) -> CaptureScope {
    CaptureScope(CAPTURING.with(|c| c.replace(Some(body))))
}

/// A sphere's gnomonic half-extent: `tan` of its angular radius at the
/// authored hour, times [`SPHERE_MARGIN`].
pub fn sphere_extent(b: &Placed) -> f32 {
    b.radius / (b.reach * b.reach - b.radius * b.radius).max(1e-12).sqrt() * SPHERE_MARGIN
}

/// The camera a sphere's paint is captured by: at `at`'s eye, looking at
/// the painted part's centre (`part`'s frame, `Placed::frame`) with its
/// paint's up the image's down, square, [`sphere_extent`] either side.
/// Texel `(s, t)` of the capture is then [`sphere_uv`]'s coordinate: right
/// along the frame's right, down along its up.
pub fn sphere_camera(part: &Placed, at: &RenderCamera) -> RenderCamera {
    let [u, v] = part.frame;
    RenderCamera {
        position: at.position,
        forward: cross(u, v),
        up: scale(v, -1.0),
        fov: 2.0 * sphere_extent(part).atan(),
        projection_xy: None,
        viewport: [0, 0, SPHERE_EDGE as i16, SPHERE_EDGE as i16],
        near: at.near,
        far: at.far,
    }
}

/// The paint coordinate of the point on sphere `b` with unit normal `n` (as
/// the body stands now): the normal taken back to the authored hour
/// (`Placed::frame`, turned with the body), then the gnomonic point of the
/// authored view of it. The shader's `body_paint`.
pub fn sphere_uv(b: &Placed, n: [f32; 3]) -> [f32; 2] {
    let [u, v] = b.frame_now();
    let c = cross(u, v);
    let (r, dist) = (b.radius, b.reach);
    let z = dist + r * dot(n, c);
    let (x, y) = (r * dot(n, u) / z, r * dot(n, v) / z);
    let extent = sphere_extent(b);
    [0.5 + 0.5 * x / extent, 0.5 + 0.5 * y / extent]
}

/// The ring's in-plane axes: towards its centre from the eye, and round.
fn ring_axes(b: &Placed) -> ([f32; 3], [f32; 3]) {
    let e1 = unit(b.centre);
    (e1, cross(b.axis, e1))
}

/// The direction from the eye the paint of `q` (a point on ring `b` less
/// its centre) is captured along: the point at the same place round and
/// across the painted ring `part`. The shader's `body_paint`.
pub fn ring_direction(b: &Placed, part: &Placed, q: [f32; 3]) -> [f32; 3] {
    let (e1, e2) = ring_axes(b);
    let theta = dot(q, e2).atan2(dot(q, e1));
    let across = dot(q, b.axis) / b.half_width.max(1e-9);
    let (p1, p2) = ring_axes(part);
    let round = add(scale(p1, theta.cos()), scale(p2, theta.sin()));
    unit(add(add(part.centre, scale(round, part.radius)), scale(part.axis, across * part.half_width)))
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: [f32; 3], k: f32) -> [f32; 3] {
    a.map(|c| c * k)
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = dot(v, v).sqrt();
    if l > 1e-9 { scale(v, 1.0 / l) } else { [0.0, 0.0, 1.0] }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sky_light::sky3d::Body;

    fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
        [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
    }

    /// Where world point `p` lands in `camera`'s picture, as texel
    /// coordinates (0..1, x right, y down).
    fn texel_of(camera: &RenderCamera, p: [f32; 3]) -> Option<[f32; 2]> {
        let m = camera.view_projection();
        let clip: [f32; 4] = std::array::from_fn(|r| (0..3).map(|c| m[c][r] * p[c]).sum::<f32>() + m[3][r]);
        (clip[3] > 0.0).then(|| [0.5 + 0.5 * clip[0] / clip[3], 0.5 - 0.5 * clip[1] / clip[3]])
    }

    /// The capture camera of a sphere sees each point of the painted body
    /// at the texel the traced body reads for it: the paint lies where the
    /// sky drew it.
    #[test]
    fn a_spheres_capture_is_read_where_each_point_was_drawn() {
        for body in [Body { yaw: 200.0, ..Body::of(BodyKind::Planet) }, Body { yaw: 35.0, pitch: 40.0, ..Body::of(BodyKind::Moon) }] {
            let b = Placed::of(&body);
            let at = RenderCamera { position: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], fov: 1.0, projection_xy: None, viewport: [0, 0, 480, 640], near: 0.01, far: 1e9 };
            let camera = sphere_camera(&b, &at);
            let mut seen = 0;
            for i in 0..40 {
                for j in 0..40 {
                    let (yaw, pitch) = (i as f32 / 40.0 * std::f32::consts::TAU, (j as f32 / 40.0 - 0.5) * std::f32::consts::PI);
                    let n = [pitch.cos() * yaw.cos(), pitch.cos() * yaw.sin(), pitch.sin()];
                    let p = add(b.centre, scale(n, b.radius));
                    // The near side only: the eye sees no other.
                    if dot(n, sub([0.0; 3], p)) <= 0.0 {
                        continue;
                    }
                    let got = texel_of(&camera, p).expect("in front of the eye");
                    let want = sphere_uv(&b, n);
                    assert!((got[0] - want[0]).abs() < 1e-3 && (got[1] - want[1]).abs() < 1e-3, "{got:?} vs {want:?}");
                    seen += 1;
                }
            }
            assert!(seen > 300, "{seen}");
        }
    }

    /// An unmoved ring reads its paint along the ray it is seen by; a ring
    /// moved in Studio reads the painted ring at the same place round and
    /// across it.
    #[test]
    fn a_ring_reads_the_painted_ring_at_the_same_place_round_and_across() {
        let b = Placed::of(&Body { yaw: 30.0, tilt: 5.0, ..Body::of(BodyKind::Ring) });
        let (e1, e2) = ring_axes(&b);
        for k in -10..=10 {
            for across in [-0.9f32, 0.0, 0.6] {
                let theta = (k as f32 * 12.0).to_radians();
                let q = add(scale(add(scale(e1, theta.cos()), scale(e2, theta.sin())), b.radius), scale(b.axis, across * b.half_width));
                let d = ring_direction(&b, &b, q);
                let want = unit(add(b.centre, q));
                assert!((0..3).all(|i| (d[i] - want[i]).abs() < 1e-4), "{d:?} vs {want:?}");
            }
        }
        let moved = Placed::of(&Body { yaw: 70.0, tilt: 5.0, ..Body::of(BodyKind::Ring) });
        let q = scale(e1, -b.radius);
        let (p1, _) = ring_axes(&moved);
        let want = unit(add(moved.centre, scale(p1, -moved.radius)));
        let d = ring_direction(&b, &moved, q);
        assert!((0..3).all(|i| (d[i] - want[i]).abs() < 1e-4), "the moved ring's near arch: {d:?} vs {want:?}");
    }

    /// A part named for no body has no frame; a body is captured in its
    /// own part's frame, of its own kind, the spheres a layer each.
    #[test]
    fn each_body_is_captured_in_its_own_parts_frame() {
        let corners = [([1.0, 0.0, 0.0], [0.0, 0.0]), ([1.0, 0.1, 0.0], [1.0, 0.0]), ([1.0, 0.0, 0.1], [0.0, 1.0])];
        let rgba = [255u8; 16];
        let picture = Picture { corners: &corners, rgba: &rgba, width: 2, height: 2 };
        assert!(part_frame(r"skies\shaders\fog_band", &picture).is_err(), "not a body's part");
        let planet = Placed::of(&Body::of(BodyKind::Planet));
        let moon = Placed::of(&Body::of(BodyKind::Moon));
        let ring = Placed::of(&Body::of(BodyKind::Ring));
        offer(r"skies\x\shaders\Capture_Test_Planet", planet);
        offer(r"skies\x\shaders\capture_test_moon", moon);
        offer(r"skies\x\shaders\capture_test_ring", ring);
        assert_eq!(frame_of("skies/other/capture_test_planet"), Some(planet), "by the name's last segment, case aside");
        let sources = [
            (BodyKind::Ring, Some("capture_test_ring".to_owned())),
            (BodyKind::Planet, Some("capture_test_planet".to_owned())),
            (BodyKind::Moon, Some("capture_test_nothing".to_owned())),
        ];
        let plan = plan_of(&sources);
        assert_ne!(plan.key, 0);
        assert_eq!(plan.shots[0], Some(Shot::Ring { part: ring }));
        assert_eq!(plan.shots[1], Some(Shot::Sphere { part: planet, layer: 0 }));
        assert_eq!(plan.shots[2], None);
        assert_eq!(plan.missing, ["capture_test_nothing"]);
        let moons = plan_of(&[(BodyKind::Planet, Some("capture_test_planet".into())), (BodyKind::Moon, Some("capture_test_moon".into()))]);
        assert_eq!(moons.shots[1], Some(Shot::Sphere { part: moon, layer: 1 }), "each sphere its own layer");
        assert_ne!(moons.key, plan.key);
        assert_eq!(plan_of(&[(BodyKind::Planet, Some("capture_test_ring".into()))]).key, 0, "a ring's frame is no planet's");
    }
}
