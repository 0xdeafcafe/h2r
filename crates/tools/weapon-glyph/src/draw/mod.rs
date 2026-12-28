//! A mesh drawn into a weapon glyph: [`orient`] from its markers, [`scale`]
//! to retail's range, [`glyph`] through [`raster`]'s layers (the rules are
//! docs/platform/input/button-icons.md, "Drawing a weapon").
//!
//! 1. [`orient`]: the view comes from the model's own markers. The barrel
//!    runs from the hand markers (or `ground point`) to the muzzle marker
//!    (`primary trigger`, `fire`, `flare`), less its height, and turns to the
//!    right; up is the model's up (+z), or, for a barrel standing along z,
//!    the broader horizontal axis. A weapon without both markers (a
//!    melee weapon) is drawn along the longest axis of its bounding box, the
//!    sign from the marker it has (the muzzle's side of the centre, or away
//!    from the grip), else positive, the way Halo models point their barrels.
//!    Only a mesh with no extent is [`Error::NoBarrel`]. Marker names are matched with case and
//!    `_` against ` ` ignored, so `primary_trigger` is `primary trigger`.
//! 2. [`raster`]: the model is drawn side-on at eight times the size into
//!    depth, part and normal buffers; the layers become the fill, the outline
//!    and the creases and are averaged to the final size and snapped to the
//!    retail alpha levels.
//! 3. [`scale`]: every weapon is drawn at one world scale ([`PX_PER_UNIT`]),
//!    clamped into retail's height and width range, so a pistol is not as
//!    tall as the sniper rifle.
use crate::{Glyph, MAX_HEIGHT, MAX_WIDTH, MIN_HEIGHT};

mod raster;
#[cfg(test)]
mod tests;

pub use raster::{Icon, Shot};

/// Pixels per model unit, for every weapon: the assault rifle's 0.107 tall at
/// retail's 22 pixels. Halo 1 and Halo 3 models are both in world units.
pub const PX_PER_UNIT: f32 = 205.0;

/// Why a weapon has no glyph.
#[derive(Debug)]
pub enum Error {
    /// The mesh has no triangles, or no extent across the view.
    Empty(String),
    /// No marker says which way the barrel points.
    NoBarrel(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty(n) => write!(f, "{n}: the model has no triangles"),
            Self::NoBarrel(n) => write!(
                f,
                "{n}: no marker says which way the barrel points (wants primary trigger, fire or flare, and a hand or ground point)"
            ),
        }
    }
}

impl std::error::Error for Error {}

/// Result alias for this module.
pub type Result<T> = std::result::Result<T, Error>;

/// One triangle: positions, normals and the part it belongs to.
#[derive(Clone, Copy)]
pub struct Tri {
    /// Corner positions, model space.
    pub p: [[f32; 3]; 3],
    /// Corner normals.
    pub n: [[f32; 3]; 3],
    /// The part, for seams between parts.
    pub id: u32,
}

/// A weapon's drawable geometry and markers, in model space.
pub struct Weapon {
    /// A name to say in errors and logs.
    pub label: String,
    /// The triangles.
    pub tris: Vec<Tri>,
    /// Marker name, model-space position.
    pub markers: Vec<(String, [f32; 3])>,
}

/// A barrel whose markers' direction has less than this of its length
/// across the ground is standing on end.
const HORIZONTAL: f32 = 0.45;
/// An axis the barrel is within this cosine (32 degrees) of is the barrel.
const AXIS_COS: f32 = 0.85;

/// The names that mark the muzzle, best first.
pub const MUZZLE: [&str; 3] = ["primary trigger", "fire", "flare"];

/// Whether marker name `a` is `b`, ignoring case and `_` against ` `.
fn same_name(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.to_ascii_lowercase().replace('_', " ");
    norm(a) == norm(b)
}

/// The camera: `u` is to the right, `v` up and `w` toward the viewer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    /// To the right.
    pub u: [f32; 3],
    /// Up.
    pub v: [f32; 3],
    /// Toward the viewer.
    pub w: [f32; 3],
}

/// The dot product.
pub fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// `a` less `b`.
pub fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// `a` as a unit vector, if it has length.
pub fn norm(a: [f32; 3]) -> Option<[f32; 3]> {
    let l = dot(a, a).sqrt();
    (l > 1e-6).then(|| [a[0] / l, a[1] / l, a[2] / l])
}

/// The cross product.
pub fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

impl Weapon {
    fn marker(&self, name: &str) -> Option<[f32; 3]> {
        self.markers.iter().find(|m| same_name(&m.0, name)).map(|m| m.1)
    }

    /// Where the barrel ends.
    pub fn muzzle(&self) -> Option<[f32; 3]> {
        MUZZLE.iter().find_map(|n| self.marker(n))
    }

    /// Where it is held: the mean of the hand markers, else `ground point`.
    pub fn grip(&self) -> Option<[f32; 3]> {
        let hands: Vec<_> = self.markers.iter().filter(|m| m.0.to_ascii_lowercase().contains("hand")).collect();
        if !hands.is_empty() {
            let n = hands.len() as f32;
            return Some(std::array::from_fn(|k| hands.iter().map(|m| m.1[k]).sum::<f32>() / n));
        }
        self.marker("ground point")
    }

    /// The unit axis (x, y or z) the model is longest along, and the centre
    /// of its bounding box; none for a mesh with no extent.
    fn longest_axis(&self) -> Option<([f32; 3], [f32; 3])> {
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for t in &self.tris {
            for p in &t.p {
                for k in 0..3 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
            }
        }
        let ext: [f32; 3] = std::array::from_fn(|k| hi[k] - lo[k]);
        let k = (0..3).max_by(|&a, &b| ext[a].total_cmp(&ext[b]))?;
        if !(ext[k] > 1e-6) {
            return None;
        }
        let mut a = [0.0; 3];
        a[k] = 1.0;
        Some((a, std::array::from_fn(|i| (lo[i] + hi[i]) * 0.5)))
    }

    fn centre(&self) -> [f32; 3] {
        let (mut sum, mut n) = ([0.0f32; 3], 0.0f32);
        for t in &self.tris {
            for p in &t.p {
                for k in 0..3 {
                    sum[k] += p[k];
                }
                n += 1.0;
            }
        }
        sum.map(|s| s / n.max(1.0))
    }
}

/// The view that puts `wp`'s barrel to the right.
///
/// The barrel's direction is the muzzle marker less the grip, in the ground
/// plane. A weapon modelled along an axis (all but one) is looked at along
/// that axis, the markers deciding its sign; one off every axis by more than
/// 32 degrees is looked at along that direction itself.
pub fn orient(wp: &Weapon) -> Result<View> {
    let (barrel, muzzle) = match (wp.muzzle(), wp.grip()) {
        (Some(muzzle), Some(grip)) => (
            norm(sub(muzzle, grip)).ok_or_else(|| Error::NoBarrel(wp.label.clone()))?,
            muzzle,
        ),
        // A weapon without both markers (a sword, a hammer) is drawn along
        // its longest axis, the markers it has deciding the sign.
        (m, g) => {
            let (axis, mid) = wp.longest_axis().ok_or_else(|| Error::NoBarrel(wp.label.clone()))?;
            let c = wp.centre();
            let toward = match (m, g) {
                (Some(m), _) => sub(m, c),
                (None, Some(g)) => sub(c, g),
                (None, None) => [0.0; 3],
            };
            let sign = if dot(toward, axis) < 0.0 { -1.0 } else { 1.0 };
            let barrel = axis.map(|a| a * sign);
            (barrel, m.unwrap_or(mid))
        }
    };
    // Held weapons stand on model z, so the barrel lies in the plane of x
    // and y, and a hand marker sits below the barrel, not on its line: the
    // barrel is the markers' direction less its z. A barrel mostly along z
    // (the flamethrower's) is the markers' own direction.
    let flat = [barrel[0], barrel[1], 0.0];
    let (u, standing) = match norm(flat).filter(|_| dot(flat, flat) >= HORIZONTAL * HORIZONTAL) {
        Some(h) => {
            // A model modelled along an axis is looked at along that axis,
            // the markers deciding its sign.
            let k = if h[0].abs() >= h[1].abs() { 0 } else { 1 };
            let u = if h[k].abs() >= AXIS_COS {
                let mut a = [0.0; 3];
                a[k] = h[k].signum();
                a
            } else {
                h
            };
            (u, false)
        }
        None => (barrel, true),
    };
    // Up: model z; for a barrel standing along z, the horizontal axis with
    // the more room, on the side the geometry hangs from the muzzle's.
    let v = if !standing {
        [0.0, 0.0, 1.0]
    } else {
        let spread = |k: usize| {
            let (mut lo, mut hi) = (f32::MAX, f32::MIN);
            for t in &wp.tris {
                for p in &t.p {
                    lo = lo.min(p[k]);
                    hi = hi.max(p[k]);
                }
            }
            hi - lo
        };
        let k = if spread(0) >= spread(1) { 0 } else { 1 };
        let mut a = [0.0; 3];
        a[k] = 1.0;
        let a = norm(sub(a, u.map(|c| c * u[k]))).unwrap_or(a);
        if dot(sub(wp.centre(), muzzle), a) <= 0.0 { a } else { a.map(|c| -c) }
    };
    Ok(View { u, v, w: cross(u, v) })
}

/// The glyph's size in pixels for a model `eu` wide and `ev` tall (model
/// units): [`PX_PER_UNIT`], held to retail's ranges.
pub fn scale(eu: f32, ev: f32) -> (usize, usize) {
    let mut ppu = PX_PER_UNIT.min(MAX_HEIGHT as f32 / ev);
    ppu = ppu.min(MAX_WIDTH as f32 / eu);
    let w = (eu * ppu).round().clamp(2.0, MAX_WIDTH as f32) as usize;
    // A long, low weapon is held to retail's lowest height by drawing it
    // a little squeezed, not wider than retail's widest.
    let h = (ev * ppu.max(MIN_HEIGHT as f32 / ev)).round() as usize;
    (w, h.clamp(MIN_HEIGHT, MAX_HEIGHT))
}

/// The glyph of `wp`, and a line that says how it was drawn.
pub fn glyph(wp: &Weapon) -> Result<(Glyph, String)> {
    let view = orient(wp)?;
    let shot = raster::shoot(wp, &view)?;
    let log = format!(
        "{}: muzzle {:?} grip {:?}; barrel {:?}, up {:?}; model {:.3} x {:.3}; glyph {}x{}",
        wp.label,
        wp.muzzle(),
        wp.grip(),
        view.u,
        view.v,
        shot.eu,
        shot.ev,
        shot.w,
        shot.h
    );
    Ok((raster::glyph_of(&shot), log))
}

/// The size in pixels of a model `eu` wide and `ev` tall (model units) drawn
/// as large as fits a `box_w` x `box_h` box, keeping its proportions.
pub fn fit(eu: f32, ev: f32, box_w: usize, box_h: usize) -> (usize, usize) {
    fit_scaled(eu, ev, box_w, box_h, 1.0)
}

fn fit_scaled(eu: f32, ev: f32, box_w: usize, box_h: usize, size: f32) -> (usize, usize) {
    let k = (box_w as f32 / eu).min(box_h as f32 / ev) * size;
    let w = ((eu * k).round() as usize).clamp(1, box_w.max(1));
    let h = ((ev * k).round() as usize).clamp(1, box_h.max(1));
    (w, h)
}

/// The silhouette of `wp`, barrel to the right, as large as fits a
/// `box_w` x `box_h` box, and a line that says how it was drawn. The
/// orientation is [`orient`]'s, so it is the one a pickup glyph has.
pub fn icon(wp: &Weapon, box_w: usize, box_h: usize) -> Result<(Icon, String)> {
    if box_w == 0 || box_h == 0 {
        return Err(Error::Empty(wp.label.clone()));
    }
    let view = orient(wp)?;
    let shot = raster::shoot_sized(wp, &view, |eu, ev| fit(eu, ev, box_w, box_h))?;
    let log = format!(
        "{}: barrel {:?}, up {:?}; model {:.3} x {:.3}; icon {}x{} in {}x{}",
        wp.label, view.u, view.v, shot.eu, shot.ev, shot.w, shot.h, box_w, box_h
    );
    Ok((raster::icon_of(&shot), log))
}

/// Draw the model into a `width` × `height` box, with zero coverage and cut
/// outside the fitted picture.
///
/// Turn is yaw about the icon's up axis, in degrees. Positive turns bring
/// the muzzle towards the viewer. Size scales the largest fit, up to 100%
/// and down to one pixel on each axis. Place offsets the centred picture in
/// pixels (right and down), stopping at the box edges.
///
/// Lines control the depth of the existing cut mask from 0% to 100%.
/// For this output, use `cover * (1.0 - 0.5 * cut)` for the shaded picture.
/// Cut can reach 2.0 at 100%, giving a fully dark line at full cut coverage.
/// Reset (0°, 100%, [0, 0], 50%) gives the exact pixels from [`icon`],
/// centred in the box.
pub fn adjusted_icon(
    weapon: &Weapon,
    width: usize,
    height: usize,
    turn_degrees: f32,
    size_percent: f32,
    place: [i32; 2],
    lines_percent: f32,
) -> std::result::Result<Icon, String> {
    let len = raster::checked_icon_area(width, height)
        .ok_or_else(|| format!("{}: invalid icon box {width}x{height}", weapon.label))?;
    if ![turn_degrees, size_percent, lines_percent].into_iter().all(f32::is_finite) {
        return Err(format!("{}: turn, size and lines must be finite", weapon.label));
    }

    let mut view = orient(weapon).map_err(|e| e.to_string())?;
    let turn = turn_degrees % 360.0;
    if turn != 0.0 {
        let (sin, cos) = turn.to_radians().sin_cos();
        view.u = std::array::from_fn(|i| view.u[i] * cos - view.w[i] * sin);
        view.w = cross(view.u, view.v);
    }
    let size = size_percent.clamp(0.0, 100.0) / 100.0;
    let shot = raster::shoot_sized(weapon, &view, |eu, ev| fit_scaled(eu, ev, width, height, size))
        .map_err(|e| e.to_string())?;
    let mut fitted = raster::icon_of(&shot);
    let line_depth = lines_percent.clamp(0.0, 100.0) / 50.0;
    for cut in &mut fitted.cut {
        *cut *= line_depth;
    }
    if fitted.width == width && fitted.height == height {
        return Ok(fitted);
    }

    let offset = |room: usize, pixels: i32| (room / 2).saturating_add_signed(pixels as isize).min(room);
    let x = offset(width - fitted.width, place[0]);
    let y = offset(height - fitted.height, place[1]);
    let mut icon = Icon { width, height, cover: vec![0.0; len], cut: vec![0.0; len] };
    for row in 0..fitted.height {
        let src = row * fitted.width;
        let dst = (y + row) * width + x;
        let dst = dst..dst + fitted.width;
        let src = src..src + fitted.width;
        icon.cover[dst.clone()].copy_from_slice(&fitted.cover[src.clone()]);
        icon.cut[dst].copy_from_slice(&fitted.cut[src]);
    }
    Ok(icon)
}
