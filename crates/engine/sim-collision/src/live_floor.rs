//! Surface attribution for real live hits. Indexed rows never participate
//! in collision selection. A publication of either input retires all keys.
use crate::{
    hulls::{self, Hull, HullHit},
    patches,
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
        let [x, _, z] = point;
        let [[x0, _, z0], [x1, _, z1], _, _] = self.quad;
        if !self.contains_xy(point) || hit.plane[2] < 0.7 {
            return false;
        }
        let base = z0 + (z1 - z0) * ((x - x0) / (x1 - x0));
        (-0.002..0.12).contains(&(z - base)) && self.faces.contains(&(source, hit.plane))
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
}

#[cfg(test)]
mod tests {
    use super::*;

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
