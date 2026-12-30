//! The small picture of an option, and the two sides painted over the
//! picture of the view that goes with a question. Both are drawn here and
//! not by the graphics card: they are small, and the window waits for
//! neither.

use join_pieces::Made;
use scenario_edit::geometry::{Bounds, Camera, Vec3, add, cross, dot, normalize, sub};

use super::Looked;
use crate::app::map_pack::Picture;

/// The pixels of an option's picture.
pub(crate) const PIXELS: [u32; 2] = [280, 176];
const GROUND: [f32; 3] = [0.09, 0.1, 0.115];
const NEAR: [f32; 3] = [0.36, 0.38, 0.41];
const MADE: [f32; 3] = [0.62, 0.72, 0.84];
const LIGHT: Vec3 = [0.36, 0.48, 0.8];
/// What of the two sides is drawn with one, in world units round it.
const ROUND: f32 = 2.5;
/// The most of their faces that are.
const FACES: usize = 6000;

/// Pixels, and how near what is on each is.
struct Canvas {
    size: [usize; 2],
    ink: Vec<[f32; 3]>,
    /// One over how far it is: 0 for nothing.
    near: Vec<f32>,
    camera: Camera,
}

impl Canvas {
    fn new(camera: Camera, [wide, high]: [u32; 2], ink: Vec<[f32; 3]>) -> Self {
        let size = [wide as usize, high as usize];
        Self { size, near: vec![0.0; size[0] * size[1]], ink, camera }
    }

    /// Where `p` is in pixels, and one over how far it is.
    fn seen(&self, p: Vec3) -> Option<[f32; 3]> {
        let [wide, high] = self.size.map(|v| v as f32);
        let [u, v] = self.camera.project(p, wide / high)?;
        let [forward, ..] = self.camera.basis();
        let far = dot(sub(p, self.camera.eye()), forward);
        (far > 0.05).then(|| [u * wide, v * high, 1.0 / far])
    }

    /// Goes over the pixels `face` covers with how near it is at each.
    fn cover(&mut self, face: [Vec3; 3], mut lay: impl FnMut(&mut [f32; 3], &mut f32, f32)) {
        let [Some(a), Some(b), Some(c)] = face.map(|p| self.seen(p)) else { return };
        let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        if area.abs() < 1e-6 {
            return;
        }
        let span = |k: usize| {
            let least = a[k].min(b[k]).min(c[k]).floor().max(0.0) as usize;
            let most = a[k].max(b[k]).max(c[k]).ceil().clamp(0.0, self.size[k] as f32) as usize;
            least..most
        };
        for y in span(1) {
            for x in span(0) {
                let p = [x as f32 + 0.5, y as f32 + 0.5];
                let part = |a: [f32; 3], b: [f32; 3]| ((b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])) / area;
                let [of_c, of_a, of_b] = [part(a, b), part(b, c), part(c, a)];
                if of_a < 0.0 || of_b < 0.0 || of_c < 0.0 {
                    continue;
                }
                let at = y * self.size[0] + x;
                lay(&mut self.ink[at], &mut self.near[at], of_a * a[2] + of_b * b[2] + of_c * c[2]);
            }
        }
    }

    fn solid(&mut self, face: [Vec3; 3], ink: [f32; 3]) {
        let [a, b, c] = face;
        let lit = 0.45 + 0.55 * dot(normalize(cross(sub(b, a), sub(c, a))), LIGHT).abs();
        self.cover(face, |on, had, near| {
            if near > *had {
                (*on, *had) = (ink.map(|v| v * lit), near);
            }
        });
    }

    fn rgba(self) -> Vec<u8> {
        self.ink.iter().flat_map(|ink| [ink[0], ink[1], ink[2], 1.0].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)).collect()
    }
}

/// From beside what is between the two sides, a little over it.
fn beside(looked: &Looked, bounds: &Bounds, aspect: f32) -> Camera {
    let to_eye = looked.join.frame.vector([-0.5, -1.0, 0.0]);
    let mut camera = Camera::frame_fill(bounds, aspect, 0.92);
    (camera.yaw, camera.pitch) = (to_eye[1].atan2(to_eye[0]), 0.42);
    camera
}

/// `made` between the two sides, as an option's tile shows it.
pub(crate) fn picture(looked: &Looked, made: &Made) -> Picture {
    let [min, max] = made.bounds();
    let bounds = Bounds { min: add(min, [-0.6; 3]), max: add(max, [0.6; 3]) };
    let camera = beside(looked, &bounds, PIXELS[0] as f32 / PIXELS[1] as f32);
    let mut canvas = Canvas::new(camera, PIXELS, vec![GROUND; (PIXELS[0] * PIXELS[1]) as usize]);
    let is_near = |p: &Vec3| (0..3).all(|k| p[k] >= min[k] - ROUND && p[k] <= max[k] + ROUND);
    let sides = looked.things.iter().flat_map(|thing| &thing.skin.faces).map(|f| f.corners.map(|c| c.position));
    for face in sides.filter(|f| f.iter().any(is_near)).take(FACES) {
        canvas.solid(face, NEAR);
    }
    for face in &made.faces {
        canvas.solid(face.corners.map(|c| c.position), MADE);
    }
    Picture { width: PIXELS[0], height: PIXELS[1], rgba: canvas.rgba() }
}

/// Paints the two sides over a picture that `camera` took, each in its ink.
#[cfg(feature = "native")]
pub(crate) fn tint(rgba: &mut [u8], size: [u32; 2], camera: Camera, sides: [(&[[Vec3; 4]], [f32; 4]); 2]) {
    let count = (size[0] * size[1]) as usize;
    if rgba.len() < 4 * count {
        return;
    }
    for (cells, ink) in sides {
        let mut canvas = Canvas::new(camera, size, vec![[0.0; 3]; count]);
        for [a, b, c, d] in cells {
            for face in [[*a, *b, *c], [*a, *c, *d]] {
                canvas.cover(face, |_, had, near| *had = near);
            }
        }
        for (pixel, had) in rgba.chunks_exact_mut(4).zip(&canvas.near) {
            if *had <= 0.0 {
                continue;
            }
            for (v, ink) in pixel.iter_mut().zip(ink).take(3) {
                *v = (0.55 * f32::from(*v) + 0.45 * 255.0 * ink) as u8;
            }
        }
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;

    #[test]
    fn a_side_is_painted_where_it_is_seen_and_nowhere_else() {
        let bounds = Bounds { min: [-4.0, -4.0, 0.0], max: [4.0, 4.0, 0.0] };
        let camera = Camera::frame(&bounds);
        let mut rgba = vec![100u8; 4 * 64 * 48];
        let cell = [[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [1.0, 1.0, 0.0], [-1.0, 1.0, 0.0]];
        let none: &[[Vec3; 4]] = &[];
        tint(&mut rgba, [64, 48], camera, [(&[cell], [0.0, 0.0, 1.0, 1.0]), (none, [1.0; 4])]);
        let at = |x: usize, y: usize| &rgba[4 * (y * 64 + x)..][..4];
        assert!(at(32, 24)[2] > 150 && at(32, 24)[0] < 60, "{:?}", at(32, 24));
        assert_eq!(at(1, 1), [100; 4]);
    }

    #[test]
    fn what_is_nearer_is_in_front() {
        let bounds = Bounds { min: [-4.0, -4.0, 0.0], max: [4.0, 4.0, 0.0] };
        let camera = Camera::frame(&bounds);
        let flat = |z: f32| [[-3.0, -3.0, z], [3.0, -3.0, z], [0.0, 3.0, z]];
        let mut canvas = Canvas::new(camera, [40, 30], vec![[0.0; 3]; 1200]);
        canvas.solid(flat(1.0), [1.0, 0.0, 0.0]);
        canvas.solid(flat(0.0), [0.0, 1.0, 0.0]);
        let middle = canvas.ink[15 * 40 + 20];
        assert!(middle[0] > 0.3 && middle[1] == 0.0, "{middle:?}");
    }
}
