//! Surface attribution for real live hits. Indexed rows never participate
//! in collision selection. A publication of either input retires all keys.
use crate::{
    hulls::{self, Hull, HullHit},
    live_faces, patches,
};
use std::sync::{
    Arc, RwLock,
    atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Patch([i32; 2]),
    Hull(usize),
}

pub type Hit = (Source, HullHit);

/// Hull wins ties, as in the original extra arm.
pub fn nearest(
    hulls: Option<&[Hull]>,
    patches: Option<&patches::Set>,
    start: [f32; 3],
    delta: [f32; 3],
    limit: f32,
) -> Option<Hit> {
    let hull = hulls.and_then(|h| hulls::segment_indexed(h, start, delta, limit));
    let bound = hull.map_or(limit, |(_, h)| h.fraction);
    if let Some((at, hit)) = patches.and_then(|p| patches::segment_indexed(p, start, delta, bound))
        && (hull.is_none() || hit.fraction < bound)
    {
        return Some((Source::Patch(at), hit));
    }
    hull.map(|(i, hit)| (Source::Hull(i), hit))
}

#[derive(Clone, Debug)]
pub struct Floor {
    pub surface: u16,
    /// Rectangular strip, increasing x uphill, constant y at each side.
    pub quad: [[f32; 3]; 4],
    /// Verified support and any inset tread faces, by exact winning plane.
    pub faces: Vec<(Source, [f32; 4])>,
}

impl Floor {
    pub fn contains_xy(&self, [x, y, _]: [f32; 3]) -> bool {
        let [[x0, y0, _], _, [x1, y1, _], _] = self.quad;
        (x0..=x1).contains(&x) && (y0..=y1).contains(&y)
    }

    pub fn matches(&self, (source, hit): Hit, point: [f32; 3]) -> bool {
        self.matches_face(source, hit.plane, point)
    }

    fn matches_face(&self, source: Source, plane: [f32; 4], point: [f32; 3]) -> bool {
        let [x, _, z] = point;
        let [[x0, _, z0], [x1, _, z1], _, _] = self.quad;
        if !self.contains_xy(point) || plane[2] < 0.7 {
            return false;
        }
        let base = z0 + (z1 - z0) * ((x - x0) / (x1 - x0));
        (-0.002..0.12).contains(&(z - base)) && self.faces.contains(&(source, plane))
    }
}

/// A snapshot is valid only on its own map and the exact collision inputs
/// used to index its hulls. Readers already in flight can finish safely.
pub struct Snapshot {
    pub epoch: u64,
    pub bsp_index: i16,
    pub structure: u32,
    pub bsp: u32,
    pub floors: Vec<Floor>,
    hulls: Option<Arc<Vec<Hull>>>,
    patches: Arc<patches::Set>,
}

static CURRENT: RwLock<Option<Arc<Snapshot>>> = RwLock::new(None);
static ANY: AtomicBool = AtomicBool::new(false);

pub(crate) fn clear() {
    if ANY.swap(false, Ordering::AcqRel) {
        *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// Called by the sole tick-boundary publisher after swapping both sets.
pub fn publish(
    epoch: u64,
    bsp_index: i16,
    structure: u32,
    bsp: u32,
    floors: Vec<Floor>,
) -> Option<Arc<Snapshot>> {
    clear();
    if floors.is_empty() || bsp_index < 0 {
        return None;
    }
    let snapshot = Arc::new(Snapshot {
        epoch,
        bsp_index,
        structure,
        bsp,
        floors,
        hulls: hulls::current(),
        patches: patches::current()?,
    });
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = Some(snapshot.clone());
    ANY.store(true, Ordering::Release);
    Some(snapshot)
}

pub fn current() -> Option<Arc<Snapshot>> {
    if !ANY.load(Ordering::Acquire) {
        return None;
    }
    CURRENT.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// A component contact already names its supporting face. Resolve that
/// key only against the active collision publication, never a nearby cast.
pub fn terrain_contact(
    index: i16,
    structure: u32,
    bsp: u32,
    key: u32,
    point: [f32; 3],
    normal: [f32; 3],
) -> Option<u16> {
    let snapshot = current()?;
    if !snapshot.active(index, structure, bsp)
        || !snapshot.owns(hulls::current().as_ref(), &patches::current()?)
    {
        return None;
    }
    snapshot.patch_surface(key, point, normal)
}

impl Snapshot {
    pub fn owns(&self, hulls: Option<&Arc<Vec<Hull>>>, patches: &Arc<patches::Set>) -> bool {
        Arc::ptr_eq(patches, &self.patches)
            && match (hulls, &self.hulls) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }

    pub fn active(&self, index: i16, structure: u32, bsp: u32) -> bool {
        index == self.bsp_index && structure == self.structure && bsp == self.bsp
    }

    pub fn surface(&self, hit: Hit, point: [f32; 3]) -> Option<u16> {
        self.floors
            .iter()
            .find(|f| f.matches(hit, point))
            .map(|f| f.surface)
    }

    fn patch_surface(&self, key: u32, point: [f32; 3], normal: [f32; 3]) -> Option<u16> {
        let (slot, generation, cell, triangle) = live_faces::decode_patch(key)?;
        let face = patches::face(&self.patches, slot, generation, cell, triangle)?;
        let [a, b, c, d] = face.plane;
        let [x, y, z] = point;
        // The component rests about 0.01 above the actual terrain. Allow
        // that separation, but reject a side contact or a different storey.
        let separation = a * x + b * y + c * z - d;
        let error = (normal[0] - a).powi(2) + (normal[1] - b).powi(2) + (normal[2] - c).powi(2);
        if !(separation.abs() <= 0.02 && error <= 0.02) {
            return None;
        }
        // The CCW face may be only half a cell. In particular a retained
        // contact elsewhere on the same flat patch is not evidence here.
        let mut prev = *face.ring.last()?;
        for &p in &face.ring {
            if (p[0] - prev[0]) * (y - prev[1]) < (p[1] - prev[1]) * (x - prev[0]) {
                return None;
            }
            prev = p;
        }
        let source = Source::Patch(self.patches.grid(slot)?.at);
        self.floors
            .iter()
            .find(|f| f.matches_face(source, face.plane, point))
            .map(|f| f.surface)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terrain_contact_requires_the_named_live_face_on_the_bound_patch() {
        // West half of the southern saddle. Reproduce the observed contact
        // in cell (55, 3) with the key for this fixture's slot.
        let at = [18, -12];
        let make = || Arc::new(patches::Grid::new(at, 1280, vec![0; 65 * 65], [0; 64]).unwrap());
        let set = patches::Set::new().with(&[make()]);
        let key = live_faces::patch_key(0, set.generation(0), 3 * 64 + 55, 0);
        let mut s = Snapshot {
            epoch: 5,
            bsp_index: 2,
            structure: 0x3000,
            bsp: 0x4000,
            floors: vec![Floor {
                surface: 219,
                quad: [
                    [602.5, -383., 2.5],
                    [608., -383., 2.5],
                    [608., -378.5, 2.5],
                    [602.5, -378.5, 2.5],
                ],
                faces: vec![(Source::Patch(at), [0., 0., 1., 2.5])],
            }],
            hulls: None,
            patches: Arc::new(set),
        };
        let p = [603.96967, -382.08493, 2.51];
        let up = [0., 0., 0.99999994];
        assert_eq!(s.patch_surface(key, p, up), Some(219));
        assert_eq!(s.patch_surface(key | 1, p, up), None);
        assert_eq!(s.patch_surface(key + 2, p, up), None);
        assert_eq!(s.patch_surface(live_faces::key(0, 0), p, up), None);
        assert_eq!(s.patch_surface(key, [p[0], p[1], 2.6], up), None);
        assert_eq!(s.patch_surface(key, p, [1., 0., 0.]), None);
        assert_eq!(s.patch_surface(key, p, [0., 0., f32::NAN]), None);
        // Same plane and patch, beyond the managed rectangle.
        let off = live_faces::patch_key(0, s.patches.generation(0), 3 * 64 + 49, 0);
        assert_eq!(s.patch_surface(off, [600.8, p[1], p[2]], up), None);
        s.floors[0].faces[0].0 = Source::Hull(0);
        assert_eq!(s.patch_surface(key, p, up), None);
        s.floors[0].faces[0].0 = Source::Patch(at);
        s.patches = Arc::new(s.patches.with(&[make()]));
        assert_eq!(s.patch_surface(key, p, up), None);
        let fresh = live_faces::patch_key(0, s.patches.generation(0), 3 * 64 + 55, 0);
        assert_eq!(s.patch_surface(fresh, p, up), Some(219));

        // Raise just the NW corner. The SE triangle keeps its exact
        // plane but must not claim the other half of the same cell.
        let mut heights = vec![0; 65 * 65];
        heights[4 * 65 + 55] = 1;
        let split = Arc::new(patches::Grid::new(at, 1280, heights, [0; 64]).unwrap());
        s.patches = Arc::new(s.patches.with(&[split]));
        let key = live_faces::patch_key(0, s.patches.generation(0), 3 * 64 + 55, 0);
        assert_eq!(s.patch_surface(key, p, up), Some(219));
        assert_eq!(s.patch_surface(key, [603.6, p[1], p[2]], up), None);
    }

    #[test]
    fn terrain_only_bindings_match_the_exact_structure_and_collision_snapshot() {
        let patches = Arc::new(patches::Set::new());
        let mut s = Snapshot {
            epoch: 5,
            bsp_index: 2,
            structure: 0x3000,
            bsp: 0x4000,
            floors: Vec::new(),
            hulls: None,
            patches: patches.clone(),
        };
        assert!(s.active(2, 0x3000, 0x4000));
        assert!(!s.active(0, 0x3000, 0x4000));
        assert!(!s.active(2, 0x3000, 0x5000));
        assert!(!s.active(2, 0x5000, 0x4000));
        assert!(s.owns(None, &patches));
        let other = Arc::new((*patches).clone());
        assert!(!s.owns(None, &other));
        let hulls = Arc::new(Vec::new());
        assert!(!s.owns(Some(&hulls), &patches));
        s.hulls = Some(hulls.clone());
        assert!(s.owns(Some(&hulls), &patches));
        assert!(!s.owns(None, &patches));
        assert!(!s.owns(Some(&Arc::new(Vec::new())), &patches));
    }
}
