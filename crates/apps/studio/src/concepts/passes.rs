//! The local passes of one pinned view (docs/apps/studio/concepts.md,
//! "Flow 2"): the **clay** pass, the block-out's visible structure in
//! neutral role colours on a plain background, and the **ID** pass, the
//! `(brush, role)` of the frontmost face at each pixel with its legend.
//!
//! Both are drawn here, on the CPU, from the same triangles with the same
//! camera, coverage and depth test, so a pixel of one names the surface the
//! other shows. The faces are the block-out build's (`blockout_build::build`)
//! with the owner each keeps (`Built::owners`): a cut's cap is the cutter's.
//! No retail texture, sky, decal, UI or label is drawn.
//!
//! | Pass | Pixel |
//! |---|---|
//! | clay | RGB of the face's role grey, lit by one fixed light; background [`BACKGROUND_RGB`] |
//! | ID | `id = r + 256 g + 65536 b`, alpha 255; `0` the background. Nearest samples, no blending |
//!
//! A face's ID is [`id_of`]: its brush's index in the document times four,
//! plus its role's index, plus one. The legend names each ID drawn.
//!
//! A view is perspective (an eye: [`Eye::new`], [`Eye::overview`]) or
//! orthographic (the top view fitted to the block-out's bounds:
//! [`Eye::top`]). Both draw through the same rasteriser and depth test.

use blockout_build::{Built, Document};
use serde_json::{Value, json};

/// The recipe of these passes: part of every digest that pins them. Bump it
/// with any change to what they draw for a fixed camera and document.
pub const RECIPE: &str = "studio-concept-passes/1";

/// The ID of a pixel no face covers.
pub const BACKGROUND: u32 = 0;

/// The roles, in ID order.
pub const ROLES: [&str; 4] = ["floor", "wall", "ceiling", "trim"];

/// The clay pass's background.
pub const BACKGROUND_RGB: [u8; 3] = [214, 218, 224];

/// Each role's grey in the clay pass, before the light.
const ROLE_RGB: [[f32; 3]; 4] = [
    [168.0, 166.0, 160.0],
    [204.0, 202.0, 198.0],
    [140.0, 140.0, 146.0],
    [186.0, 184.0, 178.0],
];

/// The clay pass's one light, from above and to one side.
const LIGHT: [f32; 3] = [0.35, 0.25, 0.9];

/// A pinned view: where the camera is, where it looks, its vertical field
/// of view (or, orthographic, the world units its height spans), clip
/// planes and raster.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    pub eye: [f32; 3],
    /// Unit length.
    pub forward: [f32; 3],
    /// Perspective views; `0` for an orthographic one.
    pub fov_y_deg: f32,
    /// Orthographic: the world units the raster's height spans. `None` is
    /// a perspective view.
    pub ortho: Option<f32>,
    pub near: f32,
    pub far: f32,
    pub width: u32,
    pub height: u32,
}

/// The near and far planes when a view names none, world units.
pub const NEAR: f32 = 0.05;
pub const FAR: f32 = 4000.0;
/// The raster when a view names none: 3:2, the generator's landscape aspect.
pub const WIDTH: u32 = 768;
pub const HEIGHT: u32 = 512;

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn normalize(a: [f32; 3]) -> Option<[f32; 3]> {
    let l = dot(a, a).sqrt();
    (l.is_finite() && l > 1e-6).then(|| [a[0] / l, a[1] / l, a[2] / l])
}

impl Eye {
    /// A view, checked: finite numbers, a forward of some length, a field of
    /// view of 10 to 120 degrees, a raster of 16 to 2048 pixels a side.
    pub fn new(eye: [f32; 3], forward: [f32; 3], fov_y_deg: f32, width: u32, height: u32) -> Result<Eye, String> {
        if !eye.iter().all(|v| v.is_finite()) {
            return Err("view: eye is three finite numbers".into());
        }
        let forward = normalize(forward).ok_or("view: the look direction has no length")?;
        if !(10.0..=120.0).contains(&fov_y_deg) {
            return Err(format!("view: fov is 10 to 120 degrees, not {fov_y_deg}"));
        }
        raster(width, height)?;
        Ok(Eye { eye, forward, fov_y_deg, ortho: None, near: NEAR, far: FAR, width, height })
    }

    /// The top view: straight down, orthographic, centred on the bounds
    /// `lo..hi`, spanning them with a tenth to spare, from above them.
    pub fn top(lo: [f32; 3], hi: [f32; 3], width: u32, height: u32) -> Result<Eye, String> {
        raster(width, height)?;
        if !lo.iter().chain(&hi).all(|v| v.is_finite()) {
            return Err("top view: the block-out's bounds are not finite".into());
        }
        let (ex, ey) = (hi[0] - lo[0], hi[1] - lo[1]);
        let span = (ey.max(ex * height as f32 / width as f32) * 1.1).max(0.01);
        let eye = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, hi[2] + 1.0];
        let far = (hi[2] - lo[2] + 2.0).max(FAR);
        Ok(Eye { eye, forward: [0.0, 0.0, -1.0], fov_y_deg: 0.0, ortho: Some(span), near: NEAR, far, width, height })
    }

    /// A three-quarter view of the bounds `lo..hi`: from beyond their
    /// south-east corner and above, looking at their centre, 60 degrees.
    pub fn overview(lo: [f32; 3], hi: [f32; 3], width: u32, height: u32) -> Result<Eye, String> {
        let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0];
        let reach = (hi[0] - lo[0]).max(hi[1] - lo[1]).max(hi[2] - lo[2]).max(0.01);
        let eye = [c[0] + 0.6 * reach, c[1] - 0.6 * reach, hi[2] + 0.5 * reach];
        Eye::new(eye, sub(c, eye), 60.0, width, height)
    }

    pub fn json(&self) -> Value {
        if let Some(span) = self.ortho {
            return json!({
                "projection": "ortho",
                "eye": self.eye,
                "forward": self.forward,
                "span": span,
                "near": self.near,
                "far": self.far,
                "width": self.width,
                "height": self.height,
            });
        }
        json!({
            "projection": "perspective",
            "eye": self.eye,
            "forward": self.forward,
            "fov": self.fov_y_deg,
            "near": self.near,
            "far": self.far,
            "width": self.width,
            "height": self.height,
        })
    }

    /// Forward, right and up. Right is from forward and the world's up (z);
    /// looking straight up or down it is from the world's y.
    fn basis(&self) -> [[f32; 3]; 3] {
        let f = self.forward;
        let r = normalize(cross(f, [0.0, 0.0, 1.0]))
            .or_else(|| normalize(cross(f, [0.0, 1.0, 0.0])))
            .unwrap_or([1.0, 0.0, 0.0]);
        [f, r, cross(r, f)]
    }

    /// `p` in the camera's space: x right, y up, z the depth along forward.
    fn in_view(&self, basis: &[[f32; 3]; 3], p: [f32; 3]) -> [f32; 3] {
        let d = sub(p, self.eye);
        [dot(d, basis[1]), dot(d, basis[2]), dot(d, basis[0])]
    }

    /// Pixels per unit of x/z at the image plane (perspective), or per
    /// world unit (orthographic).
    fn focal(&self) -> f32 {
        match self.ortho {
            Some(span) => self.height as f32 / span,
            None => (self.height as f32 / 2.0) / (self.fov_y_deg.to_radians() / 2.0).tan(),
        }
    }

    /// Whether a face of `normal` through `point` faces the camera.
    fn sees(&self, normal: [f32; 3], point: [f32; 3]) -> bool {
        match self.ortho {
            Some(_) => dot(normal, self.forward) < 0.0,
            None => dot(normal, sub(self.eye, point)) > 0.0,
        }
    }

    /// A camera-space point on the screen: x, y and the depth key the
    /// rasteriser interpolates (1/depth for perspective, depth for ortho).
    fn project(&self, v: [f32; 3], focal: f32, cx: f32, cy: f32) -> [f32; 3] {
        match self.ortho {
            Some(_) => [cx + v[0] * focal, cy - v[1] * focal, v[2]],
            None => [cx + v[0] / v[2] * focal, cy - v[1] / v[2] * focal, 1.0 / v[2]],
        }
    }
}

/// A raster of 16 to 2048 pixels a side.
fn raster(width: u32, height: u32) -> Result<(), String> {
    for (k, v) in [("width", width), ("height", height)] {
        if !(16..=2048).contains(&v) {
            return Err(format!("view: {k} is 16 to 2048 pixels, not {v}"));
        }
    }
    Ok(())
}

/// The bounds of every face the build made, `None` for none.
pub fn bounds(built: &Built) -> Option<([f32; 3], [f32; 3])> {
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for p in built.brushed.mesh.faces.iter().flat_map(|f| f.points.iter()) {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    lo.iter().chain(&hi).all(|v| v.is_finite()).then_some((lo, hi))
}

/// The ID of a face of brush `brush` (its index in the document) taking its
/// material by `role`.
pub fn id_of(brush: usize, role: &str) -> u32 {
    let r = ROLES.iter().position(|x| *x == role).unwrap_or(3) as u32;
    brush as u32 * 4 + r + 1
}

/// One ID drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Legend {
    pub id: u32,
    pub brush: String,
    pub role: &'static str,
    pub pixels: u64,
}

/// The two passes of one view.
#[derive(Clone, Debug, PartialEq)]
pub struct Passes {
    pub width: u32,
    pub height: u32,
    /// RGBA8, opaque.
    pub clay: Vec<u8>,
    /// One ID a pixel, rows top first.
    pub ids: Vec<u32>,
    /// The face drawn at each pixel: its index in the build's faces plus
    /// one, `0` the background. The look flow's face ordinals
    /// (docs/apps/studio/concepts.md, "Flow 3", "Scope a change").
    pub faces: Vec<u32>,
    /// Each ID drawn, by ID.
    pub legend: Vec<Legend>,
}

impl Passes {
    /// The ID pass as RGBA8: `id = r + 256 g + 65536 b`, alpha 255.
    pub fn id_rgba(&self) -> Vec<u8> {
        self.ids
            .iter()
            .flat_map(|&id| [(id & 0xff) as u8, ((id >> 8) & 0xff) as u8, ((id >> 16) & 0xff) as u8, 255])
            .collect()
    }

    /// The legend file: how to read the ID pass and what each ID is.
    pub fn legend_json(&self) -> Value {
        json!({
            "recipe": RECIPE,
            "width": self.width,
            "height": self.height,
            "encoding": "id = r + 256 g + 65536 b of id.png",
            "background": BACKGROUND,
            "ids": self.legend.iter().map(|l| json!({
                "id": l.id,
                "brush": l.brush,
                "role": l.role,
                "pixels": l.pixels,
            })).collect::<Vec<_>>(),
        })
    }
}

/// IDs from an ID pass's RGBA8.
pub fn ids_of_rgba(rgba: &[u8]) -> Vec<u32> {
    rgba.chunks_exact(4)
        .map(|p| u32::from(p[0]) | (u32::from(p[1]) << 8) | (u32::from(p[2]) << 16))
        .collect()
}

/// The part of a polygon in front of the near plane (camera space).
fn clip_near(poly: &[[f32; 3]], near: f32) -> Vec<[f32; 3]> {
    let mut out = Vec::with_capacity(poly.len() + 2);
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        let (ia, ib) = (a[2] >= near, b[2] >= near);
        if ia {
            out.push(a);
        }
        if ia != ib {
            let t = (near - a[2]) / (b[2] - a[2]);
            out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, near]);
        }
    }
    out
}

fn edge(a: [f32; 3], b: [f32; 3], p: [f32; 2]) -> f32 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

struct Target<'a> {
    w: usize,
    h: usize,
    far: f32,
    /// The depth key is 1/depth (perspective) or the depth (ortho).
    perspective: bool,
    depth: &'a mut [f32],
    ids: &'a mut [u32],
    faces: &'a mut [u32],
    clay: &'a mut [u8],
}

/// One screen triangle (x, y, depth key), its pixels' centres covered.
fn triangle(t: &mut Target<'_>, v: [[f32; 3]; 3], id: u32, face: u32, rgb: [u8; 3]) {
    let area = edge(v[0], v[1], [v[2][0], v[2][1]]);
    if !area.is_finite() || area.abs() < 1e-9 {
        return;
    }
    let lo = |k: usize| v.iter().map(|p| p[k]).fold(f32::INFINITY, f32::min);
    let hi = |k: usize| v.iter().map(|p| p[k]).fold(f32::NEG_INFINITY, f32::max);
    let x0 = (lo(0).floor().max(0.0)) as usize;
    let y0 = (lo(1).floor().max(0.0)) as usize;
    let x1 = (hi(0).ceil().min(t.w as f32)) as usize;
    let y1 = (hi(1).ceil().min(t.h as f32)) as usize;
    for y in y0..y1 {
        for x in x0..x1 {
            let p = [x as f32 + 0.5, y as f32 + 0.5];
            let w0 = edge(v[1], v[2], p) / area;
            let w1 = edge(v[2], v[0], p) / area;
            let w2 = edge(v[0], v[1], p) / area;
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                continue;
            }
            let inv = w0 * v[0][2] + w1 * v[1][2] + w2 * v[2][2];
            if inv <= 0.0 {
                continue;
            }
            let depth = if t.perspective { 1.0 / inv } else { inv };
            let i = y * t.w + x;
            if depth > t.far || depth >= t.depth[i] {
                continue;
            }
            t.depth[i] = depth;
            t.ids[i] = id;
            t.faces[i] = face;
            t.clay[i * 4..i * 4 + 3].copy_from_slice(&rgb);
        }
    }
}

/// The clay colour of a face of `role` facing `normal`.
fn clay_rgb(role: &str, normal: [f32; 3]) -> [u8; 3] {
    let r = ROLES.iter().position(|x| *x == role).unwrap_or(3);
    let light = normalize(LIGHT).unwrap_or([0.0, 0.0, 1.0]);
    let shade = 0.45 + 0.55 * dot(normal, light).max(0.0);
    ROLE_RGB[r].map(|c| (c * shade).round().clamp(0.0, 255.0) as u8)
}

/// What one raster of the faces came to.
struct Drawn {
    ids: Vec<u32>,
    faces: Vec<u32>,
    clay: Vec<u8>,
}

/// Rasterises the faces of `built` that `keep` picks (by index) from `eye`.
fn draw(built: &Built, eye: &Eye, keep: &dyn Fn(usize) -> bool) -> Drawn {
    let (w, h) = (eye.width as usize, eye.height as usize);
    let mut depth = vec![f32::INFINITY; w * h];
    let mut ids = vec![BACKGROUND; w * h];
    let mut faces = vec![0u32; w * h];
    let mut clay: Vec<u8> = (0..w * h)
        .flat_map(|_| [BACKGROUND_RGB[0], BACKGROUND_RGB[1], BACKGROUND_RGB[2], 255])
        .collect();
    let basis = eye.basis();
    let focal = eye.focal();
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    let mut target = Target { w, h, far: eye.far, perspective: eye.ortho.is_none(), depth: &mut depth, ids: &mut ids, faces: &mut faces, clay: &mut clay };
    for (index, (face, owner)) in built.brushed.mesh.faces.iter().zip(&built.owners).enumerate() {
        if !keep(index) {
            continue;
        }
        let Some(&first) = face.points.first() else { continue };
        if !eye.sees(face.normal, first) {
            continue;
        }
        let view: Vec<[f32; 3]> = face.points.iter().map(|p| eye.in_view(&basis, *p)).collect();
        let poly = clip_near(&view, eye.near);
        if poly.len() < 3 {
            continue;
        }
        let screen: Vec<[f32; 3]> = poly.iter().map(|v| eye.project(*v, focal, cx, cy)).collect();
        let id = id_of(owner.brush, owner.role);
        let rgb = clay_rgb(owner.role, face.normal);
        for i in 1..screen.len() - 1 {
            // Counter-clockwise seen from outside is clockwise on a y-down
            // screen: order each triangle so its area is positive.
            let (a, b, c) = (screen[0], screen[i], screen[i + 1]);
            let tri = if edge(a, b, [c[0], c[1]]) >= 0.0 { [a, b, c] } else { [a, c, b] };
            triangle(&mut target, tri, id, index as u32 + 1, rgb);
        }
    }
    Drawn { ids, faces, clay }
}

/// Draws both passes of `built` (the build of `doc`) from `eye`. Faces
/// looking away from the eye are not drawn; the nearer face wins a pixel,
/// the first drawn a tie.
pub fn render(doc: &Document, built: &Built, eye: &Eye) -> Passes {
    let Drawn { ids, faces, clay } = draw(built, eye, &|_| true);
    let mut counts: std::collections::BTreeMap<u32, u64> = std::collections::BTreeMap::new();
    for &id in &ids {
        if id != BACKGROUND {
            *counts.entry(id).or_default() += 1;
        }
    }
    let legend = counts
        .into_iter()
        .map(|(id, pixels)| {
            let brush = ((id - 1) / 4) as usize;
            Legend {
                id,
                brush: doc.brushes.get(brush).map_or_else(|| "?".to_owned(), |b| b.id.clone()),
                role: ROLES[((id - 1) % 4) as usize],
                pixels,
            }
        })
        .collect();
    Passes { width: eye.width, height: eye.height, clay, ids, faces, legend }
}

/// The pixels the faces `keep` picks would cover from `eye` with no other
/// face drawn: what a region would show unoccluded (the look flow's
/// occlusion check, docs/apps/studio/concepts.md, "Flow 3", "Qualify each
/// region").
pub fn unoccluded(built: &Built, eye: &Eye, keep: &dyn Fn(usize) -> bool) -> u64 {
    draw(built, eye, keep).ids.iter().filter(|&&i| i != BACKGROUND).count() as u64
}

/// The edit mask sent with the clay pass: the whole picture editable
/// (transparent), the clay's size.
pub fn open_mask(width: u32, height: u32) -> Vec<u8> {
    vec![0; (width * height * 4) as usize]
}
