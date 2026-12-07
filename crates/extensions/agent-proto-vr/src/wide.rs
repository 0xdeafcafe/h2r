//! The wide shot's maths: `vr.capture {view: "wide"}` draws a cube of six
//! faces from the head's centre eye and remaps it to one picture, a
//! fisheye by default, that is not a headset eye
//! (docs/extensions/agent/agent-api-input.md, "vr.capture").
//!
//! Everything here is pure: the projections' direction to pixel and back,
//! the cube's faces and the remap to a picture, the head's axes with the
//! roll kept or taken out. The game draws the faces (`game-vr`'s
//! `vr_wide`); Studio only names the settings.
//!
//! Directions are in the head's own frame: x right, y up, z forward. A
//! picture's plane has x right and y up with the horizontal edge at 1, so
//! a pixel `(i, j)` of a `w` by `h` picture is
//! `((i + 0.5 - w/2) / (w/2), (h/2 - j - 0.5) / (w/2))`; `fov_deg` is the
//! angle across the picture's width, whatever its height.

use serde::{Deserialize, Serialize};

/// The least and the greatest field of view across the picture, degrees.
pub const FOV_MIN_DEG: f32 = 90.0;
pub const FOV_MAX_DEG: f32 = 200.0;
/// The field of view when none is asked for.
pub const FOV_DEFAULT_DEG: f32 = 150.0;
/// The widest field the rectilinear and panini projections reach: both
/// stretch without bound toward 180 degrees.
pub const FOV_FLAT_MAX_DEG: f32 = 170.0;
/// The picture's size when none is asked for.
pub const SIZE_DEFAULT: [u32; 2] = [2560, 1440];
/// The least and the greatest side of the picture, and its most pixels.
pub const SIDE_MIN: u32 = 16;
pub const SIDE_MAX: u32 = 8192;
pub const PIXELS_MAX: u64 = 1 << 25;
/// The least and the greatest side of a cube face the game draws.
pub const FACE_MIN: u32 = 256;
pub const FACE_MAX: u32 = 4096;

/// How a direction becomes a place in the picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Projection {
    /// Equisolid: the radius is `sin(theta / 2)`, so equal solid angles
    /// take equal areas. The wide shot's default.
    #[default]
    Fisheye,
    /// The radius is `tan(theta / 2)`: shapes stay round, edges stretch.
    Stereographic,
    /// Panini (distance 1): verticals stay straight and the middle keeps
    /// its scale in a wide view.
    Panini,
    /// The ordinary lens: straight lines stay straight, the edges stretch.
    Rectilinear,
}

impl Projection {
    pub const ALL: [Projection; 4] = [Projection::Fisheye, Projection::Stereographic, Projection::Panini, Projection::Rectilinear];

    pub fn name(self) -> &'static str {
        match self {
            Projection::Fisheye => "fisheye",
            Projection::Stereographic => "stereographic",
            Projection::Panini => "panini",
            Projection::Rectilinear => "rectilinear",
        }
    }

    pub fn parse(name: &str) -> Option<Projection> {
        Projection::ALL.into_iter().find(|p| p.name() == name)
    }

    /// The widest field this projection reaches, degrees.
    pub fn max_fov_deg(self) -> f32 {
        match self {
            Projection::Fisheye | Projection::Stereographic => FOV_MAX_DEG,
            Projection::Panini | Projection::Rectilinear => FOV_FLAT_MAX_DEG,
        }
    }
}

/// A projection and the field it spans across the picture's width.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lens {
    pub projection: Projection,
    pub fov_deg: f32,
}

impl Default for Lens {
    fn default() -> Self {
        Self { projection: Projection::Fisheye, fov_deg: FOV_DEFAULT_DEG }
    }
}

impl Lens {
    pub fn new(projection: Projection, fov_deg: f32) -> Result<Lens, String> {
        let lens = Lens { projection, fov_deg };
        lens.check()?;
        Ok(lens)
    }

    /// Whether the field is in range for the projection.
    pub fn check(&self) -> Result<(), String> {
        let max = self.projection.max_fov_deg();
        if !self.fov_deg.is_finite() || self.fov_deg < FOV_MIN_DEG || self.fov_deg > max {
            return Err(format!("`fov_deg` for {} is {FOV_MIN_DEG} to {max}", self.projection.name()));
        }
        Ok(())
    }

    fn half(&self) -> f32 {
        self.fov_deg.to_radians() * 0.5
    }

    /// The radius a projection gives an angle `theta` off the axis, before
    /// the edge scales it to 1.
    fn radius(&self, theta: f32) -> f32 {
        match self.projection {
            Projection::Fisheye => (theta * 0.5).sin(),
            Projection::Stereographic => (theta * 0.5).tan(),
            Projection::Rectilinear => theta.tan(),
            // Panini is not radial; its own paths do not come here.
            Projection::Panini => theta,
        }
    }

    /// The angle off the axis a radius `r` stands for; `None` past what
    /// the projection can see.
    fn angle(&self, r: f32) -> Option<f32> {
        let theta = match self.projection {
            Projection::Fisheye => {
                if r > 1.0 {
                    return None;
                }
                2.0 * r.asin()
            }
            Projection::Stereographic => 2.0 * r.atan(),
            Projection::Rectilinear => r.atan(),
            Projection::Panini => r,
        };
        (theta <= std::f32::consts::PI).then_some(theta)
    }

    /// The panini picture's half width at the edge, in its own units.
    fn panini_edge(&self) -> f32 {
        2.0 * (self.half() * 0.5).tan()
    }

    /// The direction a point `(x, y)` of the picture's plane looks along;
    /// `None` where the projection sees nothing (an equisolid fisheye's
    /// corners at 200 degrees).
    pub fn unproject(&self, x: f32, y: f32) -> Option<[f32; 3]> {
        if self.projection == Projection::Panini {
            let edge = self.panini_edge();
            let (xp, yp) = (x * edge, y * edge);
            let phi = 2.0 * (xp * 0.5).atan();
            let s = 2.0 / (1.0 + phi.cos());
            let lat = (yp / s).atan();
            return Some([lat.cos() * phi.sin(), lat.sin(), lat.cos() * phi.cos()]);
        }
        let rho = x.hypot(y);
        if rho == 0.0 {
            return Some([0.0, 0.0, 1.0]);
        }
        let theta = self.angle(rho * self.radius(self.half()))?;
        let s = theta.sin();
        Some([s * x / rho, s * y / rho, theta.cos()])
    }

    /// The point of the picture's plane a direction (any length) lands
    /// on; `None` for a direction the projection cannot place (behind a
    /// rectilinear or panini lens) or a zero one. A direction outside the
    /// picture's edges still lands on the plane beyond them.
    pub fn project(&self, d: [f32; 3]) -> Option<[f32; 2]> {
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        if len <= 0.0 || !len.is_finite() {
            return None;
        }
        let d = [d[0] / len, d[1] / len, d[2] / len];
        if self.projection == Projection::Panini {
            let across = d[0].hypot(d[2]);
            if across < 1e-6 {
                return None;
            }
            let phi = d[0].atan2(d[2]);
            let lat = d[1].atan2(across);
            if phi.abs() >= std::f32::consts::PI - 1e-3 {
                return None;
            }
            let s = 2.0 / (1.0 + phi.cos());
            let edge = self.panini_edge();
            return Some([s * phi.sin() / edge, s * lat.tan() / edge]);
        }
        let around = d[0].hypot(d[1]);
        let theta = around.atan2(d[2]);
        if self.projection == Projection::Rectilinear && theta >= std::f32::consts::FRAC_PI_2 - 1e-3 {
            return None;
        }
        if around == 0.0 {
            return Some([0.0, 0.0]);
        }
        let rho = self.radius(theta) / self.radius(self.half());
        Some([rho * d[0] / around, rho * d[1] / around])
    }

    /// Pixels the picture has across a radian at its middle for each pixel
    /// of its width: how fine the cube's faces must be to not blur it.
    fn centre_scale(&self) -> f32 {
        match self.projection {
            // d radius / d theta at the axis: 1/2, 1/2, 1; panini's x is
            // 2 tan(phi / 2) over its edge, 1 per radian over the edge.
            Projection::Fisheye | Projection::Stereographic => 0.5 / self.radius(self.half()),
            Projection::Rectilinear => 1.0 / self.radius(self.half()),
            Projection::Panini => 1.0 / self.panini_edge(),
        }
    }
}

/// The plane point of pixel centre `(px, py)` (continuous: the first pixel's
/// centre is `(0.5, 0.5)`) of a `w` by `h` picture.
pub fn pixel_to_plane((w, h): (u32, u32), px: f32, py: f32) -> [f32; 2] {
    let half = w as f32 * 0.5;
    [(px - half) / half, (h as f32 * 0.5 - py) / half]
}

/// The pixel (continuous) of a plane point in a `w` by `h` picture.
pub fn plane_to_pixel((w, h): (u32, u32), x: f32, y: f32) -> [f32; 2] {
    let half = w as f32 * 0.5;
    [x * half + half, h as f32 * 0.5 - y * half]
}

/// The direction pixel `(px, py)` looks along.
pub fn pixel_dir(lens: &Lens, size: (u32, u32), px: f32, py: f32) -> Option<[f32; 3]> {
    let [x, y] = pixel_to_plane(size, px, py);
    lens.unproject(x, y)
}

/// The pixel a direction lands on, `None` when it does not land in the
/// picture.
pub fn dir_pixel(lens: &Lens, size: (u32, u32), d: [f32; 3]) -> Option<[f32; 2]> {
    let [x, y] = lens.project(d)?;
    let [px, py] = plane_to_pixel(size, x, y);
    (px >= 0.0 && py >= 0.0 && px <= size.0 as f32 && py <= size.1 as f32).then_some([px, py])
}

/// One of the cube's six faces, named by the way it looks from the head.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Face {
    Front,
    Back,
    Right,
    Left,
    Up,
    Down,
}

impl Face {
    pub const ALL: [Face; 6] = [Face::Front, Face::Back, Face::Right, Face::Left, Face::Up, Face::Down];

    pub fn index(self) -> usize {
        self as usize
    }

    /// The face's `(right, up, forward)` in the head's frame: the
    /// orientation a camera drawing it has.
    pub fn axes(self) -> ([f32; 3], [f32; 3], [f32; 3]) {
        match self {
            Face::Front => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
            Face::Back => ([-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]),
            Face::Right => ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]),
            Face::Left => ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]),
            Face::Up => ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
            Face::Down => ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]),
        }
    }

    /// The face a direction falls on, and where on it: `(face, u, v)`, u
    /// to the face's right and v up, each in `[-1, 1]`. A tie goes to the
    /// front, then the sides, then up and down.
    pub fn of_dir(d: [f32; 3]) -> (Face, f32, f32) {
        let (ax, ay, az) = (d[0].abs(), d[1].abs(), d[2].abs());
        let face = if az >= ax && az >= ay {
            if d[2] >= 0.0 { Face::Front } else { Face::Back }
        } else if ax >= ay {
            if d[0] >= 0.0 { Face::Right } else { Face::Left }
        } else if d[1] >= 0.0 {
            Face::Up
        } else {
            Face::Down
        };
        let (r, u, f) = face.axes();
        let dot = |a: [f32; 3]| a[0] * d[0] + a[1] * d[1] + a[2] * d[2];
        let depth = dot(f);
        (face, dot(r) / depth, dot(u) / depth)
    }

    /// The unit direction of point `(u, v)` of the face.
    pub fn dir(self, u: f32, v: f32) -> [f32; 3] {
        let (r, up, f) = self.axes();
        let d = [0, 1, 2].map(|i| f[i] + u * r[i] + v * up[i]);
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        d.map(|c| c / len)
    }
}

/// The six faces as RGBA8 rows, each `size` by `size` and a 90 degree
/// square. A face the picture does not reach may be empty.
#[derive(Clone, Debug, Default)]
pub struct CubeFaces {
    pub size: u32,
    pub faces: [Vec<u8>; 6],
}

impl CubeFaces {
    /// Whether every face a picture reaches is there at the right size.
    pub fn check(&self, needed: [bool; 6]) -> Result<(), String> {
        let want = self.size as usize * self.size as usize * 4;
        if self.size == 0 {
            return Err("the cube's faces are empty".into());
        }
        for face in Face::ALL {
            if needed[face.index()] && self.faces[face.index()].len() != want {
                let (n, got) = (self.size, self.faces[face.index()].len());
                return Err(format!("the {face:?} face is {got} bytes, not {want} ({n}x{n} RGBA)"));
            }
        }
        Ok(())
    }

    /// The colour in direction `d` (any length), the four nearest texels of
    /// its face mixed. An absent face reads black.
    pub fn sample(&self, d: [f32; 3]) -> [u8; 4] {
        let (face, u, v) = Face::of_dir(d);
        let rows = &self.faces[face.index()];
        let n = self.size as usize;
        if n == 0 || rows.len() != n * n * 4 {
            return [0, 0, 0, 255];
        }
        let fx = ((u + 1.0) * 0.5 * n as f32 - 0.5).clamp(0.0, n as f32 - 1.0);
        let fy = ((1.0 - v) * 0.5 * n as f32 - 0.5).clamp(0.0, n as f32 - 1.0);
        let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(n - 1), (y0 + 1).min(n - 1));
        let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
        let at = |x: usize, y: usize, c: usize| f32::from(rows[(y * n + x) * 4 + c]);
        let mut out = [0u8; 4];
        for (c, o) in out.iter_mut().enumerate() {
            let top = at(x0, y0, c) * (1.0 - tx) + at(x1, y0, c) * tx;
            let bottom = at(x0, y1, c) * (1.0 - tx) + at(x1, y1, c) * tx;
            *o = (top * (1.0 - ty) + bottom * ty).round().clamp(0.0, 255.0) as u8;
        }
        out
    }
}

/// Which faces a picture of `size` through `lens` reaches (every second
/// pixel is looked at, so a sliver under two pixels wide can be missed).
pub fn faces_needed(lens: &Lens, size: (u32, u32)) -> [bool; 6] {
    let mut needed = [false; 6];
    let mut j = 0;
    while j < size.1 {
        let mut i = 0;
        while i < size.0 {
            if let Some(d) = pixel_dir(lens, size, i as f32 + 0.5, j as f32 + 0.5) {
                needed[Face::of_dir(d).0.index()] = true;
            }
            i += 2;
        }
        j += 2;
    }
    needed
}

/// The side of the cube's faces that keeps the picture's middle sharp: as
/// many texels across a radian there as the picture has pixels, rounded up
/// to a multiple of 8 within [`FACE_MIN`] and [`FACE_MAX`].
pub fn face_edge(lens: &Lens, size: (u32, u32)) -> u32 {
    let wanted = (size.0 as f32 * lens.centre_scale() - 0.01).ceil().max(1.0) as u32;
    (wanted.div_ceil(8) * 8).clamp(FACE_MIN, FACE_MAX)
}

/// The picture (RGBA8 rows, `size` wide and high): each pixel the colour
/// of its direction; a pixel the projection does not see is opaque black.
pub fn remap(cube: &CubeFaces, lens: &Lens, size: (u32, u32)) -> Vec<u8> {
    let mut out = Vec::with_capacity(size.0 as usize * size.1 as usize * 4);
    for j in 0..size.1 {
        for i in 0..size.0 {
            let px = pixel_dir(lens, size, i as f32 + 0.5, j as f32 + 0.5).map_or([0, 0, 0, 255], |d| cube.sample(d));
            out.extend_from_slice(&px);
        }
    }
    out
}

/// An RGBA8 picture `(w, h)` as the `n` by `n` face of a cube: a face's
/// lens is 90 degrees across both axes whatever the target's shape, so the
/// picture is stretched to a square, each texel the bilinear read of the
/// picture at its centre. `None` when the rows are not `w * h` pixels.
pub fn resample_square((w, h): (u32, u32), rgba: &[u8], n: u32) -> Option<Vec<u8>> {
    if w == 0 || h == 0 || n == 0 || rgba.len() != w as usize * h as usize * 4 {
        return None;
    }
    if w == n && h == n {
        return Some(rgba.to_vec());
    }
    let at = |x: u32, y: u32, c: usize| f32::from(rgba[(y as usize * w as usize + x as usize) * 4 + c]);
    let mut out = Vec::with_capacity(n as usize * n as usize * 4);
    for j in 0..n {
        let fy = ((j as f32 + 0.5) * h as f32 / n as f32 - 0.5).clamp(0.0, h as f32 - 1.0);
        let (y0, ty) = (fy.floor() as u32, fy.fract());
        let y1 = (y0 + 1).min(h - 1);
        for i in 0..n {
            let fx = ((i as f32 + 0.5) * w as f32 / n as f32 - 0.5).clamp(0.0, w as f32 - 1.0);
            let (x0, tx) = (fx.floor() as u32, fx.fract());
            let x1 = (x0 + 1).min(w - 1);
            for c in 0..4 {
                let top = at(x0, y0, c) * (1.0 - tx) + at(x1, y0, c) * tx;
                let bottom = at(x0, y1, c) * (1.0 - tx) + at(x1, y1, c) * tx;
                out.push((top * (1.0 - ty) + bottom * ty).round().clamp(0.0, 255.0) as u8);
            }
        }
    }
    Some(out)
}

/// A head's axes in the headset's tracked space (x right, y up, the head
/// looks along -z at rest).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeadAxes {
    pub right: [f32; 3],
    pub up: [f32; 3],
    pub forward: [f32; 3],
}

fn rotate(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    // v + 2w(q x v) + 2 q x (q x v), q = (x, y, z, w).
    let u = [q[0], q[1], q[2]];
    let t = cross(u, v).map(|c| 2.0 * c);
    let r = cross(u, t);
    [0, 1, 2].map(|i| v[i] + q[3] * t[i] + r[i])
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(v: [f32; 3]) -> Option<[f32; 3]> {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (len > 1e-6 && len.is_finite()).then(|| v.map(|c| c / len))
}

impl HeadAxes {
    /// The axes of the head turned by quaternion `q` (x, y, z, w). With
    /// `level` the roll is taken out: right stays horizontal and up is
    /// the one that leaves forward as it is; a head looking straight up
    /// or down keeps its own roll, which then has no horizon to follow.
    pub fn of(q: [f32; 4], level: bool) -> HeadAxes {
        let forward = rotate(q, [0.0, 0.0, -1.0]);
        let up = rotate(q, [0.0, 1.0, 0.0]);
        let right = rotate(q, [1.0, 0.0, 0.0]);
        if level && let Some(flat) = unit(cross(forward, [0.0, 1.0, 0.0])) {
            return HeadAxes { right: flat, up: cross(flat, forward), forward };
        }
        HeadAxes { right, up, forward }
    }

    /// A direction in the head's frame (x right, y up, z forward) in the
    /// tracked space.
    pub fn world(&self, d: [f32; 3]) -> [f32; 3] {
        [0, 1, 2].map(|i| self.right[i] * d[0] + self.up[i] * d[1] + self.forward[i] * d[2])
    }

    /// The axes a camera drawing `face` has in the tracked space: its
    /// `(right, up, forward)`.
    pub fn face(&self, face: Face) -> ([f32; 3], [f32; 3], [f32; 3]) {
        let (r, u, f) = face.axes();
        (self.world(r), self.world(u), self.world(f))
    }
}

/// The quaternion `[x, y, z, w]` of the camera whose right and up are
/// `right` and `up` and that looks along `forward` (the headset's camera
/// looks along -z, so its columns are right, up and -forward). The inverse
/// of reading a head's axes ([`HeadAxes::of`]); `None` when the three do
/// not stand square to each other.
pub fn quat_of_axes(right: [f32; 3], up: [f32; 3], forward: [f32; 3]) -> Option<[f32; 4]> {
    let back = forward.map(|c| -c);
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let square = [(right, up), (up, back), (right, back)].iter().all(|(a, b)| dot(*a, *b).abs() < 1e-3)
        && [right, up, back].iter().all(|a| (dot(*a, *a) - 1.0).abs() < 1e-3);
    if !square {
        return None;
    }
    // m[i][j]: row i of column j.
    let m = |i: usize, j: usize| [right, up, back][j][i];
    let trace = m(0, 0) + m(1, 1) + m(2, 2);
    let q = if trace > 0.0 {
        let s = 0.5 / (trace + 1.0).sqrt();
        [(m(2, 1) - m(1, 2)) * s, (m(0, 2) - m(2, 0)) * s, (m(1, 0) - m(0, 1)) * s, 0.25 / s]
    } else if m(0, 0) > m(1, 1) && m(0, 0) > m(2, 2) {
        let s = 2.0 * (1.0 + m(0, 0) - m(1, 1) - m(2, 2)).sqrt();
        [0.25 * s, (m(0, 1) + m(1, 0)) / s, (m(0, 2) + m(2, 0)) / s, (m(2, 1) - m(1, 2)) / s]
    } else if m(1, 1) > m(2, 2) {
        let s = 2.0 * (1.0 + m(1, 1) - m(0, 0) - m(2, 2)).sqrt();
        [(m(0, 1) + m(1, 0)) / s, 0.25 * s, (m(1, 2) + m(2, 1)) / s, (m(0, 2) - m(2, 0)) / s]
    } else {
        let s = 2.0 * (1.0 + m(2, 2) - m(0, 0) - m(1, 1)).sqrt();
        [(m(0, 2) + m(2, 0)) / s, (m(1, 2) + m(2, 1)) / s, 0.25 * s, (m(1, 0) - m(0, 1)) / s]
    };
    Some(q)
}

/// The middle of the two eyes: the centre eye the wide shot draws from.
pub fn centre_eye(eyes: [[f32; 3]; 2]) -> [f32; 3] {
    [0, 1, 2].map(|i| (eyes[0][i] + eyes[1][i]) * 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32, tol: f32) -> bool {
        (a - b).abs() <= tol
    }

    fn dir_near(a: [f32; 3], b: [f32; 3], tol: f32) -> bool {
        (0..3).all(|i| near(a[i], b[i], tol))
    }

    #[test]
    fn the_middle_looks_straight_ahead_in_every_projection() {
        for p in Projection::ALL {
            let lens = Lens::new(p, 120.0).unwrap();
            assert!(dir_near(lens.unproject(0.0, 0.0).unwrap(), [0.0, 0.0, 1.0], 1e-6), "{p:?}");
            assert_eq!(lens.project([0.0, 0.0, 1.0]), Some([0.0, 0.0]), "{p:?}");
        }
    }

    #[test]
    fn the_horizontal_edge_is_half_the_field_off_the_axis() {
        for p in Projection::ALL {
            for fov in [90.0f32, 120.0, 150.0, 170.0] {
                let lens = Lens::new(p, fov).unwrap();
                let d = lens.unproject(1.0, 0.0).unwrap();
                let off = d[2].clamp(-1.0, 1.0).acos().to_degrees();
                assert!(near(off, fov * 0.5, 0.05), "{p:?} {fov}: {off}");
                assert!(d[0] > 0.0 && near(d[1], 0.0, 1e-5), "{p:?} {fov}: the right edge looks right");
                let left = lens.unproject(-1.0, 0.0).unwrap();
                assert!(near(left[0], -d[0], 1e-5), "{p:?} {fov}: mirrored");
            }
        }
        // The two that reach past 170: the edge at 200 degrees is 100 off the axis.
        for p in [Projection::Fisheye, Projection::Stereographic] {
            let d = Lens::new(p, 200.0).unwrap().unproject(1.0, 0.0).unwrap();
            assert!(near(d[2].acos().to_degrees(), 100.0, 0.05), "{p:?}");
            assert!(d[2] < 0.0, "{p:?}: the edge looks a little behind");
        }
    }

    #[test]
    fn a_direction_and_its_pixel_round_trip() {
        let size = (640, 360);
        for p in Projection::ALL {
            for fov in [90.0f32, 150.0, 170.0] {
                let lens = Lens::new(p, fov).unwrap();
                for (px, py) in [(0.5, 0.5), (320.0, 180.0), (639.5, 359.5), (100.25, 300.75), (500.0, 20.0)] {
                    let Some(d) = pixel_dir(&lens, size, px, py) else { continue };
                    let [rx, ry] = dir_pixel(&lens, size, d).unwrap_or_else(|| panic!("{p:?} {fov} ({px}, {py}) came back outside"));
                    assert!(near(rx, px, 0.02) && near(ry, py, 0.02), "{p:?} {fov} ({px}, {py}) -> ({rx}, {ry})");
                }
            }
        }
    }

    #[test]
    fn a_pixel_and_its_plane_point_round_trip() {
        let size = (2560, 1440);
        let [x, y] = pixel_to_plane(size, 0.5, 0.5);
        assert!(near(x, -1.0 + 0.5 / 1280.0, 1e-6) && near(y, 720.0 / 1280.0 - 0.5 / 1280.0, 1e-6));
        let [px, py] = plane_to_pixel(size, x, y);
        assert!(near(px, 0.5, 1e-3) && near(py, 0.5, 1e-3));
        assert_eq!(pixel_to_plane(size, 1280.0, 720.0), [0.0, 0.0]);
    }

    #[test]
    fn the_radii_follow_each_projections_law() {
        // Fisheye: radius sin(theta / 2); a point 60 degrees off an axis
        // of a 120 degree picture is at sin(30) / sin(60) of the edge.
        let l = Lens::new(Projection::Fisheye, 120.0).unwrap();
        let d = [60f32.to_radians().sin(), 0.0, 60f32.to_radians().cos()];
        assert!(near(l.project(d).unwrap()[0], 1.0, 1e-5));
        let d = [30f32.to_radians().sin(), 0.0, 30f32.to_radians().cos()];
        assert!(near(l.project(d).unwrap()[0], 15f32.to_radians().sin() / 30f32.to_radians().sin(), 1e-5));
        // Stereographic: tan(theta / 2).
        let l = Lens::new(Projection::Stereographic, 120.0).unwrap();
        assert!(near(l.project(d).unwrap()[0], 15f32.to_radians().tan() / 30f32.to_radians().tan(), 1e-5));
        // Rectilinear: tan(theta); straight lines stay straight, so a point
        // on the plane z = 1 at x = tan(30 degrees) is at x / tan(60).
        let l = Lens::new(Projection::Rectilinear, 120.0).unwrap();
        assert!(near(l.project([0.5, 0.0, 1.0]).unwrap()[0], 0.5 / 60f32.to_radians().tan(), 1e-5));
        // Panini keeps a vertical line vertical: along a longitude only the
        // picture's y moves.
        let l = Lens::new(Projection::Panini, 120.0).unwrap();
        let (phi, a, b) = (40f32.to_radians(), 10f32.to_radians(), 30f32.to_radians());
        let dir = |lat: f32| [lat.cos() * phi.sin(), lat.sin(), lat.cos() * phi.cos()];
        let (pa, pb) = (l.project(dir(a)).unwrap(), l.project(dir(b)).unwrap());
        assert!(near(pa[0], pb[0], 1e-5), "the column of a longitude is vertical");
        assert!(pb[1] > pa[1]);
    }

    #[test]
    fn directions_the_lens_cannot_place_are_none() {
        let rect = Lens::new(Projection::Rectilinear, 150.0).unwrap();
        assert_eq!(rect.project([0.0, 0.0, -1.0]), None);
        assert_eq!(rect.project([1.0, 0.0, 0.0]), None);
        let panini = Lens::new(Projection::Panini, 150.0).unwrap();
        assert_eq!(panini.project([0.0, 0.0, -1.0]), None);
        assert_eq!(panini.project([0.0, 1.0, 0.0]), None);
        assert_eq!(rect.project([0.0, 0.0, 0.0]), None);
        // An equisolid fisheye at 200 degrees sees nothing in a square
        // picture's corners (radius 1.414 past the edge's 1.305).
        let fish = Lens::new(Projection::Fisheye, 200.0).unwrap();
        assert!(fish.unproject(1.0, 1.0).is_none());
        assert!(fish.unproject(1.0, 0.5625).is_some(), "a 16 by 9 picture's corner is inside");
        // A direction past the picture's edge has a plane point but no pixel.
        let edge = Lens::new(Projection::Rectilinear, 90.0).unwrap();
        assert!(edge.project([2.0, 0.0, 1.0]).is_some());
        assert_eq!(dir_pixel(&edge, (100, 100), [2.0, 0.0, 1.0]), None);
    }

    #[test]
    fn the_field_is_checked_against_the_projection() {
        assert!(Lens::new(Projection::Fisheye, 200.0).is_ok());
        assert!(Lens::new(Projection::Fisheye, 89.9).is_err());
        assert!(Lens::new(Projection::Fisheye, 200.1).is_err());
        assert!(Lens::new(Projection::Rectilinear, 171.0).is_err());
        assert!(Lens::new(Projection::Panini, 170.0).is_ok());
        assert!(Lens::new(Projection::Stereographic, f32::NAN).is_err());
        let why = Lens::new(Projection::Panini, 180.0).unwrap_err();
        assert!(why.contains("panini") && why.contains("170"), "{why}");
    }

    #[test]
    fn a_face_and_its_directions_round_trip() {
        for face in Face::ALL {
            for (u, v) in [(0.0, 0.0), (0.9, -0.9), (-1.0, 1.0), (0.3, 0.7)] {
                let d = face.dir(u, v);
                let (back, bu, bv) = Face::of_dir(d);
                // A point on the border may be named by its neighbour; what
                // must hold is that it lands where the direction is.
                let again = back.dir(bu, bv);
                assert!(dir_near(again, d, 1e-5), "{face:?} ({u}, {v})");
                if u.abs() < 1.0 && v.abs() < 1.0 {
                    assert_eq!(back, face);
                    assert!(near(bu, u, 1e-5) && near(bv, v, 1e-5));
                }
            }
        }
    }

    #[test]
    fn each_face_looks_where_its_name_says() {
        let looks = [
            (Face::Front, [0.0, 0.0, 1.0]),
            (Face::Back, [0.0, 0.0, -1.0]),
            (Face::Right, [1.0, 0.0, 0.0]),
            (Face::Left, [-1.0, 0.0, 0.0]),
            (Face::Up, [0.0, 1.0, 0.0]),
            (Face::Down, [0.0, -1.0, 0.0]),
        ];
        for (face, want) in looks {
            assert_eq!(Face::of_dir(want).0, face);
            assert_eq!(face.axes().2, want);
        }
        // A face's up edge is the next face's down edge: the cube closes.
        let top_of_front = Face::Front.dir(0.0, 1.0);
        let (face, _, v) = Face::of_dir([top_of_front[0], top_of_front[1] + 1e-3, top_of_front[2]]);
        assert_eq!(face, Face::Up);
        assert!(v.abs() <= 1.0 + 1e-5);
    }

    fn solid(size: u32, rgba: [u8; 4]) -> Vec<u8> {
        rgba.repeat((size * size) as usize)
    }

    #[test]
    fn a_cube_of_flat_faces_remaps_to_each_face_in_its_direction() {
        let colours = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255], [255, 255, 0, 255], [0, 255, 255, 255], [255, 0, 255, 255]];
        let cube = CubeFaces { size: 8, faces: colours.map(|c| solid(8, c)) };
        assert!(cube.check([true; 6]).is_ok());
        for (face, colour) in Face::ALL.into_iter().zip(colours) {
            assert_eq!(cube.sample(face.dir(0.1, -0.2)), colour, "{face:?}");
        }
        // The picture's middle is the front; a 200 degree fisheye's right
        // edge looks 100 degrees off the axis, which is the right face.
        let lens = Lens::new(Projection::Fisheye, 200.0).unwrap();
        let size = (64, 36);
        let rgba = remap(&cube, &lens, size);
        assert_eq!(rgba.len(), 64 * 36 * 4);
        let at = |x: usize, y: usize| [rgba[(y * 64 + x) * 4], rgba[(y * 64 + x) * 4 + 1], rgba[(y * 64 + x) * 4 + 2], rgba[(y * 64 + x) * 4 + 3]];
        assert_eq!(at(32, 18), colours[0], "the middle is the front");
        assert_eq!(at(63, 18), colours[2], "100 degrees right of the front is the right face");
        assert_eq!(at(0, 18), colours[3], "and the left edge the left face");
    }

    #[test]
    fn a_remap_keeps_a_smooth_scene_smooth_across_a_seam() {
        // A cube whose colour is the direction's x: faces agree along their
        // borders, so the remap has no step at one.
        let n = 32u32;
        let mut cube = CubeFaces { size: n, faces: Default::default() };
        for face in Face::ALL {
            let mut rows = Vec::new();
            for j in 0..n {
                for i in 0..n {
                    let u = (i as f32 + 0.5) / n as f32 * 2.0 - 1.0;
                    let v = 1.0 - (j as f32 + 0.5) / n as f32 * 2.0;
                    let d = face.dir(u, v);
                    let c = ((d[0] * 0.5 + 0.5) * 255.0) as u8;
                    rows.extend_from_slice(&[c, c, c, 255]);
                }
            }
            cube.faces[face.index()] = rows;
        }
        let lens = Lens::new(Projection::Rectilinear, 170.0).unwrap();
        let size = (256, 64);
        let rgba = remap(&cube, &lens, size);
        let row = 32usize;
        let steps: Vec<i32> = (1..256).map(|x| i32::from(rgba[(row * 256 + x) * 4]) - i32::from(rgba[(row * 256 + x - 1) * 4])).collect();
        assert!(steps.iter().all(|s| *s >= -1), "the x ramp never steps back: {steps:?}");
        assert!(steps.iter().all(|s| *s <= 20), "and has no jump at a face border: {steps:?}");
    }

    #[test]
    fn the_faces_a_picture_reaches_follow_its_field() {
        // 90 degrees rectilinear: the front alone.
        let lens = Lens::new(Projection::Rectilinear, 90.0).unwrap();
        let mut only = [false; 6];
        only[Face::Front.index()] = true;
        assert_eq!(faces_needed(&lens, (160, 90)), only);
        // 150 degrees fisheye reaches the sides, up and down, but not the back.
        let lens = Lens::new(Projection::Fisheye, 150.0).unwrap();
        let n = faces_needed(&lens, (160, 90));
        assert!(n[Face::Front.index()] && n[Face::Right.index()] && n[Face::Left.index()]);
        assert!(!n[Face::Back.index()]);
        // 200 degrees looks 100 off the axis at its edge: past the sides,
        // never as far as the back (which is past 135).
        let lens = Lens::new(Projection::Fisheye, 200.0).unwrap();
        let n = faces_needed(&lens, (160, 90));
        assert!(n[Face::Right.index()] && n[Face::Left.index()] && !n[Face::Back.index()]);
    }

    #[test]
    fn the_cube_check_names_a_missing_or_short_face() {
        let mut cube = CubeFaces { size: 4, faces: Default::default() };
        assert!(cube.check([false; 6]).is_ok(), "no face needed, none checked");
        let mut needed = [false; 6];
        needed[Face::Front.index()] = true;
        assert!(cube.check(needed).unwrap_err().contains("Front"));
        cube.faces[0] = solid(4, [1, 2, 3, 4]);
        assert!(cube.check(needed).is_ok());
        assert!(CubeFaces::default().check([false; 6]).is_err());
    }

    #[test]
    fn the_face_edge_follows_the_picture_and_stays_in_bounds() {
        let lens = Lens::default();
        let edge = face_edge(&lens, (2560, 1440));
        assert!((FACE_MIN..=FACE_MAX).contains(&edge) && edge % 8 == 0, "{edge}");
        // A rectilinear 90 degrees picture 1024 wide needs a face about as wide.
        let rect = Lens::new(Projection::Rectilinear, 90.0).unwrap();
        assert_eq!(face_edge(&rect, (1024, 576)), 1024);
        assert_eq!(face_edge(&rect, (16, 9)), FACE_MIN);
        assert_eq!(face_edge(&rect, (8192, 4608)), FACE_MAX);
        // The wider the lens spreads the middle, the more a face needs.
        let wide = face_edge(&Lens::new(Projection::Fisheye, 90.0).unwrap(), (2560, 1440));
        let narrow = face_edge(&Lens::new(Projection::Fisheye, 200.0).unwrap(), (2560, 1440));
        assert!(wide >= narrow);
    }

    #[test]
    fn a_level_head_has_no_roll_and_a_rolled_one_keeps_it() {
        // Identity: looks along -z, up +y, right +x.
        let id = HeadAxes::of([0.0, 0.0, 0.0, 1.0], true);
        assert!(dir_near(id.forward, [0.0, 0.0, -1.0], 1e-6) && dir_near(id.up, [0.0, 1.0, 0.0], 1e-6) && dir_near(id.right, [1.0, 0.0, 0.0], 1e-6));
        // 30 degrees of roll about the view axis (z).
        let half = 15f32.to_radians();
        let rolled = [0.0, 0.0, half.sin(), half.cos()];
        let kept = HeadAxes::of(rolled, false);
        assert!(!dir_near(kept.up, [0.0, 1.0, 0.0], 1e-3), "the roll is kept");
        let level = HeadAxes::of(rolled, true);
        assert!(dir_near(level.up, [0.0, 1.0, 0.0], 1e-5), "{:?}", level.up);
        assert!(dir_near(level.right, [1.0, 0.0, 0.0], 1e-5));
        assert!(dir_near(level.forward, kept.forward, 1e-6), "the way it looks does not change");
        // Turned 90 degrees left (about +y), pitched up 30: still level.
        let yaw = 45f32.to_radians();
        let pitch = 15f32.to_radians();
        let qy = [0.0, yaw.sin(), 0.0, yaw.cos()];
        let qx = [pitch.sin(), 0.0, 0.0, pitch.cos()];
        let mul = |a: [f32; 4], b: [f32; 4]| {
            [
                a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
                a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
                a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
                a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
            ]
        };
        let axes = HeadAxes::of(mul(qy, qx), true);
        assert!(near(axes.right[1], 0.0, 1e-5), "right stays on the horizon");
        assert!(near(axes.forward[1], 30f32.to_radians().sin(), 1e-4), "{:?}", axes.forward);
        assert!(axes.up[1] > 0.8);
        // Straight up: no horizon, so the head's own roll stays and nothing is NaN.
        let up = HeadAxes::of([(-45f32).to_radians().sin(), 0.0, 0.0, (-45f32).to_radians().cos()], true);
        assert!(up.forward.iter().chain(&up.up).chain(&up.right).all(|c| c.is_finite()));
    }

    #[test]
    fn the_head_frame_maps_to_the_tracked_space() {
        let axes = HeadAxes::of([0.0, 0.0, 0.0, 1.0], true);
        // The picture's forward (z) is the tracked -z.
        assert!(dir_near(axes.world([0.0, 0.0, 1.0]), [0.0, 0.0, -1.0], 1e-6));
        assert!(dir_near(axes.world([1.0, 0.0, 0.0]), [1.0, 0.0, 0.0], 1e-6));
        let (r, u, f) = axes.face(Face::Right);
        assert!(dir_near(f, [1.0, 0.0, 0.0], 1e-6) && dir_near(u, [0.0, 1.0, 0.0], 1e-6) && dir_near(r, [0.0, 0.0, 1.0], 1e-6), "{r:?} {u:?} {f:?}");
    }

    #[test]
    fn a_quaternion_of_axes_turns_the_cameras_axes_onto_them() {
        // A head turned and pitched, level and rolled, then each cube face of it.
        let (yaw, pitch, roll) = (130f32.to_radians() * 0.5, (-35f32).to_radians() * 0.5, 20f32.to_radians() * 0.5);
        let mul = |a: [f32; 4], b: [f32; 4]| {
            [
                a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
                a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
                a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
                a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
            ]
        };
        let head = mul(mul([0.0, yaw.sin(), 0.0, yaw.cos()], [pitch.sin(), 0.0, 0.0, pitch.cos()]), [0.0, 0.0, roll.sin(), roll.cos()]);
        for level in [true, false] {
            let axes = HeadAxes::of(head, level);
            for face in Face::ALL {
                let (r, u, f) = axes.face(face);
                let q = quat_of_axes(r, u, f).unwrap_or_else(|| panic!("{face:?} level {level} is not square"));
                assert!(near(q.iter().map(|c| c * c).sum::<f32>(), 1.0, 1e-4), "{q:?}");
                assert!(dir_near(rotate(q, [0.0, 0.0, -1.0]), f, 1e-4), "{face:?} level {level}: forward");
                assert!(dir_near(rotate(q, [0.0, 1.0, 0.0]), u, 1e-4), "{face:?} level {level}: up");
                assert!(dir_near(rotate(q, [1.0, 0.0, 0.0]), r, 1e-4), "{face:?} level {level}: right");
            }
        }
        // The identity camera, and axes that do not stand square.
        let q = quat_of_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]).unwrap();
        assert!(dir_near([q[0], q[1], q[2]], [0.0; 3], 1e-6) && near(q[3].abs(), 1.0, 1e-6));
        assert_eq!(quat_of_axes([1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]), None);
    }

    #[test]
    fn a_rectangular_face_is_stretched_to_the_square_the_cube_holds() {
        // 4 by 2, left half red, right half blue, to 4 by 4: the columns keep their colour.
        let mut rgba = Vec::new();
        for _ in 0..2 {
            for x in 0..4 {
                rgba.extend_from_slice(if x < 2 { &[255, 0, 0, 255] } else { &[0, 0, 255, 255] });
            }
        }
        let sq = resample_square((4, 2), &rgba, 4).unwrap();
        assert_eq!(sq.len(), 4 * 4 * 4);
        for j in 0..4usize {
            assert_eq!(&sq[(j * 4) * 4..(j * 4) * 4 + 4], [255, 0, 0, 255], "row {j} starts red");
            assert_eq!(&sq[(j * 4 + 3) * 4..(j * 4 + 3) * 4 + 4], [0, 0, 255, 255], "row {j} ends blue");
        }
        // A square of the right size is untouched; a wrong length or size is refused.
        assert_eq!(resample_square((2, 2), &[7; 16], 2).unwrap(), vec![7; 16]);
        assert_eq!(resample_square((2, 2), &[7; 15], 2), None);
        assert_eq!(resample_square((0, 2), &[], 2), None);
        // A flat picture stays flat at any size.
        assert!(resample_square((3, 5), &[9; 60], 8).unwrap().iter().all(|c| *c == 9));
    }

    #[test]
    fn the_centre_eye_is_the_middle_of_the_eyes() {
        assert_eq!(centre_eye([[-0.032, 1.6, 0.0], [0.032, 1.6, 0.0]]), [0.0, 1.6, 0.0]);
    }

    #[test]
    fn projections_name_and_parse() {
        for p in Projection::ALL {
            assert_eq!(Projection::parse(p.name()), Some(p));
            assert_eq!(serde_json::to_value(p).unwrap(), serde_json::json!(p.name()));
        }
        assert_eq!(Projection::parse("equirect"), None);
        assert_eq!(Projection::default(), Projection::Fisheye);
    }
}
