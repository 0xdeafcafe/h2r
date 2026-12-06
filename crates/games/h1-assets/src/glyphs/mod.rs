//! Halo 2-style pickup glyphs for the Halo 1 weapons, drawn from the
//! weapons' own render models (docs/platform/input/button-icons.md, "Halo 1
//! weapon glyphs"). Retail's weapon glyphs (conduit fonts, U+E112..U+E12B)
//! are white bitmaps in eight alpha levels: a fill, a one-pixel outline and
//! interior line work, flush to their bounding box, 18 to 23 pixels tall
//! and at most 100 wide, barrel to the right. [`glyph`] builds the same from
//! a model:
//!
//! 1. [`orient`]: the view comes from the model's own markers. The barrel
//!    runs from the hand markers (or `ground point`) to the muzzle marker
//!    (`primary trigger`, `fire`, `flare`), less its height, and turns to the
//!    right; up is the model's up (+z), or, for a barrel standing along z,
//!    the broader horizontal axis. A weapon with no such markers is [`Error::NoBarrel`],
//!    not a guess.
//! 2. [`raster`]: the model is drawn side-on at eight times the size into
//!    depth, part and normal buffers; the layers become the fill, the outline
//!    and the creases and are averaged to the final size and snapped to the
//!    retail alpha levels.
//! 3. [`scale`]: every weapon is drawn at one world scale ([`PX_PER_UNIT`]),
//!    clamped into retail's height and width range, so a pistol is not as
//!    tall as the sniper rifle.
//!
//! The grenades are not drawn from a model: `font::h1_weapons::grenade`.
pub use font::h1_weapons::{Glyph, Set};
use font::h1_weapons;
use h1_map::{Group, H1Map, TagRef};

use crate::models::h1::Model;
use crate::models::mode::world_transforms;

mod raster;
#[cfg(test)]
mod tests;

pub use raster::Shot;

/// Pixels per model unit, for every weapon: the assault rifle's 0.107 tall at
/// retail's 22 pixels.
pub const PX_PER_UNIT: f32 = 205.0;

/// Why a weapon has no glyph.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}: no such tag in the map")]
    NoTag(String),
    #[error("{0}: no render model")]
    NoModel(String),
    #[error("{name}: {why}")]
    Model { name: String, why: String },
    #[error("{0}: the model has no triangles")]
    Empty(String),
    #[error("{0}: no marker says which way the barrel points (wants primary trigger, fire or flare, and a hand or ground point)")]
    NoBarrel(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// One triangle: positions, normals and the part it belongs to.
#[derive(Clone, Copy)]
pub struct Tri {
    pub p: [[f32; 3]; 3],
    pub n: [[f32; 3]; 3],
    pub id: u32,
}

/// A weapon's drawable geometry and markers, in model space.
pub struct Weapon {
    pub label: String,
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

/// The camera: `u` is to the right, `v` up and `w` toward the viewer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub u: [f32; 3],
    pub v: [f32; 3],
    pub w: [f32; 3],
}

pub(crate) fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn norm(a: [f32; 3]) -> Option<[f32; 3]> {
    let l = dot(a, a).sqrt();
    (l > 1e-6).then(|| [a[0] / l, a[1] / l, a[2] / l])
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

impl Weapon {
    fn marker(&self, name: &str) -> Option<[f32; 3]> {
        self.markers.iter().find(|m| m.0 == name).map(|m| m.1)
    }

    /// Where the barrel ends.
    pub fn muzzle(&self) -> Option<[f32; 3]> {
        MUZZLE.iter().find_map(|n| self.marker(n))
    }

    /// Where it is held: the mean of the hand markers, else `ground point`.
    pub fn grip(&self) -> Option<[f32; 3]> {
        let hands: Vec<_> = self.markers.iter().filter(|m| m.0.contains("hand")).collect();
        if !hands.is_empty() {
            let n = hands.len() as f32;
            return Some(std::array::from_fn(|k| hands.iter().map(|m| m.1[k]).sum::<f32>() / n));
        }
        self.marker("ground point")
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
    let (Some(muzzle), Some(grip)) = (wp.muzzle(), wp.grip()) else {
        return Err(Error::NoBarrel(wp.label.clone()));
    };
    let barrel = norm(sub(muzzle, grip)).ok_or_else(|| Error::NoBarrel(wp.label.clone()))?;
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
    let mut ppu = PX_PER_UNIT.min(h1_weapons::MAX_HEIGHT as f32 / ev);
    ppu = ppu.min(h1_weapons::MAX_WIDTH as f32 / eu);
    let w = (eu * ppu).round().clamp(2.0, h1_weapons::MAX_WIDTH as f32) as usize;
    // A long, low weapon is held to retail's lowest height by drawing it
    // a little squeezed, not wider than retail's widest.
    let h = (ev * ppu.max(h1_weapons::MIN_HEIGHT as f32 / ev)).round() as usize;
    (w, h.clamp(h1_weapons::MIN_HEIGHT, h1_weapons::MAX_HEIGHT))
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

/// The weapon `name` (a tag of group `group`) of `map`: its model's
/// triangles of the first visible permutation of each region, and its
/// markers.
pub fn load(map: &H1Map, group: &[u8; 4], name: &str) -> Result<Weapon> {
    let tag = map
        .find(Group::new(group), name)
        .ok_or_else(|| Error::NoTag(name.into()))?;
    let fail = |why: String| Error::Model { name: name.into(), why };
    let bytes = map.tag_data(tag).map_err(|e| fail(e.to_string()))?;
    let model = TagRef::read(bytes, 0x28)
        .filter(|r| !r.id.is_none())
        .ok_or_else(|| Error::NoModel(name.into()))?;
    let model = map.tag(model.id).map_err(|e| fail(e.to_string()))?;
    let m = Model::read(map, model.data_address).map_err(|e| fail(format!("{}: {e}", model.name)))?;
    let world = world_transforms(
        &m.nodes
            .iter()
            .map(|n| (n.parent, n.rotation, n.translation))
            .collect::<Vec<_>>(),
    );
    let mut markers = vec![];
    for mk in &m.markers {
        let Some(i) = mk.instances.first() else { continue };
        let (rot, pos) = world
            .get(i.node.max(0) as usize)
            .copied()
            .unwrap_or(([[0.0; 3]; 3], [0.0; 3]));
        let t = i.translation;
        markers.push((
            mk.name.clone(),
            std::array::from_fn(|r| pos[r] + (0..3).map(|k| rot[r][k] * t[k]).sum::<f32>()),
        ));
    }
    let tris = triangles(&m);
    if tris.is_empty() {
        return Err(Error::Empty(name.into()));
    }
    Ok(Weapon {
        label: h1_weapons::slot_of_tag(group, name)
            .map_or(name, |s| h1_weapons::SLOTS[s].label)
            .into(),
        tris,
        markers,
    })
}

fn triangles(m: &Model) -> Vec<Tri> {
    let mut geos = vec![];
    for r in &m.regions {
        let Some(p) = r
            .permutations
            .iter()
            .find(|p| !p.name.contains("hidden"))
            .or(r.permutations.first())
        else {
            continue;
        };
        if let Some(&g) = p.lods.iter().rev().find(|&&g| g >= 0)
            && !geos.contains(&g)
        {
            geos.push(g);
        }
    }
    let mut tris = vec![];
    let mut id = 0;
    for g in geos {
        let Some(geometry) = m.geometries.get(g as usize) else { continue };
        for part in &geometry.parts {
            id += 1;
            let s = &part.strip;
            for i in 0..s.len().saturating_sub(2) {
                let t = if i % 2 == 0 { [s[i], s[i + 1], s[i + 2]] } else { [s[i + 1], s[i], s[i + 2]] };
                if t[0] == t[1] || t[1] == t[2] || t[0] == t[2] || t.iter().any(|&k| k as usize >= part.vertices.len()) {
                    continue;
                }
                let v = |k: u16| &part.vertices[k as usize];
                tris.push(Tri {
                    p: [v(t[0]).position, v(t[1]).position, v(t[2]).position],
                    n: [v(t[0]).normal, v(t[1]).normal, v(t[2]).normal],
                    id,
                });
            }
        }
    }
    tris
}

/// The slot of the weapon `name` of `map` when it has a glyph to draw: its
/// model reads and says which way its barrel points. Cheap: nothing is drawn.
pub fn drawable(map: &H1Map, group: &[u8; 4], name: &str) -> Option<usize> {
    let slot = h1_weapons::slot_of_tag(group, name)?;
    if h1_weapons::SLOTS[slot].grenade {
        return Some(slot);
    }
    let wp = load(map, group, name).ok()?;
    orient(&wp).ok().map(|_| slot)
}

/// What [`add_to`] did for each of a map's weapons that has a slot.
pub struct Drawn {
    pub slot: usize,
    pub result: Result<String>,
}

/// Draw each weapon of `map` that has a slot and is not in `set` yet into it.
/// A weapon that cannot be drawn is named in the result, not skipped.
pub fn add_to(set: &mut Set, map: &H1Map) -> Vec<Drawn> {
    let mut out = vec![];
    for (slot, s) in h1_weapons::SLOTS.iter().enumerate() {
        if s.grenade || set.get(slot).is_some() || map.find(Group::new(&s.group), s.tag).is_none() {
            continue;
        }
        let result = load(map, &s.group, s.tag).and_then(|wp| glyph(&wp)).map(|(g, log)| {
            set.put(slot, g);
            log
        });
        out.push(Drawn { slot, result });
    }
    out
}

/// The set with the two grenades in it.
pub fn with_grenades(mut set: Set) -> Set {
    for (slot, s) in h1_weapons::SLOTS.iter().enumerate() {
        if s.grenade {
            set.put(slot, h1_weapons::grenade(s.tag.contains("plasma")));
        }
    }
    set
}
