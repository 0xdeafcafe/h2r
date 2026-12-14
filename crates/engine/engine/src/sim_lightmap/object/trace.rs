//! What an object's last lighting sample did, step by step: read by the
//! agent API (`render.object`, the lighting stage's `ray`;
//! docs/extensions/agent/agent-api-render-checks.md). Nothing here feeds
//! back into the sample: [`super::sample`] opens a trace, the steps under
//! it add to it, and the trace is kept per object when the sample ends.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Mutex;

/// One lighting sample of one object (`0x000d1850`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trace {
    /// Why the structure counts as unlit (`Run::lit`); `None` when lit.
    pub unlit: Option<&'static str>,
    /// Each direction's ray, in order.
    pub rays: Vec<Ray>,
    /// `0x000d1a30`'s result when the object's kind takes the sky.
    pub sky: Option<u32>,
    /// What the sample returned (AL).
    pub sampled: bool,
    /// Number of valid points blended for a sample with spatial offsets.
    pub footprint_hits: Option<u32>,
}

/// One direction's ray (`0x0014af40`) and its sample.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ray {
    /// Each collision query entry J answered, in order.
    pub queries: Vec<Query>,
    /// Whether the ray resolved to a triangle.
    pub resolved: bool,
    /// `0x000d1e10`'s EAX when it was called: 0 a texel by the image's
    /// own pixels, 3 by the store's, 1 no lightmap or page, 2 no section.
    pub sampler: Option<u32>,
    /// The sample's light colour and base colour (output `+0x10`, `+0xc`,
    /// packed `0x00RRGGBB`), read after the sampler.
    pub light: Option<u32>,
    pub albedo: Option<u32>,
    /// The structure sampler's lightmap read (`0x000d2f90`), when the hit
    /// was on the structure and lit by a page.
    pub page: Option<PageRead>,
}

/// The structure sampler's page read: which page, palette and lightmap
/// coordinates it read, the retail page's light there, and the bundle's
/// answer that replaced it under the Lightmaps row's Rebaked
/// ([`crate::sim_lightmap::bundle`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageRead {
    /// The page and palette from the cluster's or instance's render info.
    pub page: i32,
    pub palette: i32,
    /// The lightmap coordinates under the hit.
    pub uv: [f32; 2],
    /// `0x000d2f90`'s EDI: 0 or 3 a texel, 1 no lightmap or page.
    pub result: u32,
    /// The retail page's light colour (0 to 1 a channel) before the bundle.
    pub page_light: [f32; 3],
    /// The bundle's light where it answered; `None` where the retail
    /// page's light stands.
    pub bundle_light: Option<[f32; 3]>,
}

/// One collision query and, for a structure hit, `0x0014ac60`'s walk.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    /// Entry J hit something.
    pub hit: bool,
    /// The object it hit (record `+0x40`), or none for the structure.
    pub object: Option<u32>,
    /// The structure hit's walk, when one was made.
    pub structure: Option<StructureHit>,
}

/// `0x0014ac60` over one hit.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StructureHit {
    /// Record `+0`: 1 structure, 3 instance.
    pub kind: u32,
    /// Record `+0x4c`: the leaf (or the instance's run).
    pub leaf: u32,
    /// Record `+0x54` low 15 bits: the plane hit.
    pub plane: u32,
    /// The run's cluster and count (leaf `+0`, `+2`).
    pub cluster: i32,
    pub count: i32,
    /// Whether the cluster's section was resident.
    pub section: bool,
    /// Entries of the run whose node's plane is the hit's.
    pub plane_matches: u32,
    /// The entry's triangle that holds the hit.
    pub triangle: Option<u32>,
}

thread_local! {
    static CURRENT: RefCell<Option<Trace>> = const { RefCell::new(None) };
}

/// The last trace per object handle.
static LAST: Mutex<Option<HashMap<u32, Trace>>> = Mutex::new(None);
/// Objects kept before the table starts again.
const KEPT: usize = 4096;

/// Opens a trace for the sample this thread is starting.
pub(crate) fn begin() {
    CURRENT.with(|c| *c.borrow_mut() = Some(Trace::default()));
}

/// Changes the open trace, if any.
pub(crate) fn with(f: impl FnOnce(&mut Trace)) {
    CURRENT.with(|c| {
        if let Some(t) = c.borrow_mut().as_mut() {
            f(t);
        }
    });
}

/// The open trace's current ray.
pub(crate) fn ray(f: impl FnOnce(&mut Ray)) {
    with(|t| {
        if let Some(r) = t.rays.last_mut() {
            f(r);
        }
    });
}

/// The current ray's current query.
pub(crate) fn query(f: impl FnOnce(&mut Query)) {
    ray(|r| {
        if let Some(q) = r.queries.last_mut() {
            f(q);
        }
    });
}

/// Closes the open trace and keeps it for `object`.
pub(crate) fn end(object: u32, sampled: bool) {
    let Some(mut t) = CURRENT.with(|c| c.borrow_mut().take()) else { return };
    t.sampled = sampled;
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let map = last.get_or_insert_with(HashMap::new);
    if map.len() >= KEPT && !map.contains_key(&object) {
        map.clear();
    }
    map.insert(object, t);
}

/// The last lighting sample traced for `object` (its handle).
pub fn last(object: u32) -> Option<Trace> {
    LAST.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(&object).cloned()
}

impl Trace {
    /// Where the sample stopped, in a few words.
    pub fn reason(&self) -> String {
        if let Some(why) = self.unlit {
            return format!("unlit structure: {why}");
        }
        if self.rays.is_empty() {
            return "no ray cast".into();
        }
        if let Some(n) = self.footprint_hits {
            return format!("lightmap footprint used {n} of {} rays", self.rays.len());
        }
        let r = self.rays.last().expect("a ray");
        if let Some(s) = r.sampler {
            return match s {
                0 | 3 => "sampled the lightmap texel under the hit".into(),
                1 => "hit resolved, but the lightmap page did not read (no lightmap, page or pixels)".into(),
                _ => format!("hit resolved, sampler returned {s}"),
            };
        }
        let Some(q) = r.queries.last() else { return "no collision query made".into() };
        if !q.hit {
            return "the ray hit nothing".into();
        }
        match &q.structure {
            None => format!("the ray hit object {:#010x} and no structure behind it", q.object.unwrap_or(u32::MAX)),
            Some(s) if !s.section => format!("leaf {}: cluster {}'s section is not resident", s.leaf, s.cluster),
            Some(s) if s.count <= 0 => format!("leaf {} has an empty run", s.leaf),
            Some(s) if s.plane_matches == 0 => {
                format!("leaf {}: none of its {} triangles is on plane {}", s.leaf, s.count, s.plane)
            }
            Some(s) => format!(
                "leaf {}: {} triangle(s) on plane {}, none holds the hit",
                s.leaf, s.plane_matches, s.plane
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn footprint_reason_reports_the_combined_result_after_a_miss() {
        let t = Trace { footprint_hits: Some(1), sampled: true, rays: vec![Ray::default(); 3], ..Trace::default() };
        assert_eq!(t.reason(), "lightmap footprint used 1 of 3 rays");
    }

    #[test]
    fn a_trace_is_kept_per_object_and_names_where_it_stopped() {
        begin();
        with(|t| t.rays.push(Ray::default()));
        ray(|r| r.queries.push(Query { hit: true, ..Query::default() }));
        query(|q| {
            q.structure = Some(StructureHit { leaf: 7, count: 3, section: true, plane: 12, ..StructureHit::default() })
        });
        end(0xe2b6_0045, false);
        let t = last(0xe2b6_0045).unwrap();
        assert!(!t.sampled);
        assert_eq!(t.reason(), "leaf 7: none of its 3 triangles is on plane 12");
        assert_eq!(last(0x1234), None);
        // With no trace open, steps change nothing.
        with(|t| t.sampled = true);
        end(0x1234, true);
        assert_eq!(last(0x1234), None);
    }
}
