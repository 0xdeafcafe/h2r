//! The Clanker nav mesh of live ground (docs/live/bots/navigation/bots-navigation.md,
//! "Live ground"). Incursion publishes terrain patches and convex hulls at
//! run time (`world.region.set`); no structure BSP and so no cached
//! `.bots` file covers them. [`build`] makes the ordinary mesh from them:
//! each patch's terrain at [`step`] samples a cell and every hull face
//! become one surface table ([`pathfind::soup`]) beside the loaded map's own
//! floors and walls; the generator keeps the walkable surfaces, and
//! [`NavMesh::from_collision`] adds the same step, drop and jump links a
//! baked map gets. [`start`] runs it on a thread of its own whenever the
//! published ground changes and offers the result as the loaded map's data,
//! so every brain, `player.bot` and `player.goto` reads it from
//! [`cache::current`]. The game thread only publishes the collision.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sim_collision::hulls::{self, Hull};
use sim_collision::patches::{self, CELLS, Grid, Set};

use crate::cache::{self, MapData};
use crate::nav::V3;
use crate::vis::Threads;

/// The most terrain cells a build takes, before hull faces: the surface
/// table holds 32,767 surfaces and a cell can be two.
pub const TERRAIN_BUDGET: usize = 12_000;

/// Samples per nav cell along each axis for `patches` patches: 2 (1 wu),
/// coarser when the route holds many.
pub fn step(patches: usize) -> usize {
    [2, 4, 8, 16]
        .into_iter()
        .find(|s| patches * (CELLS / s) * (CELLS / s) <= TERRAIN_BUDGET)
        .unwrap_or(32)
}

/// One patch's surfaces at `step` samples a cell: a planar cell as one quad,
/// another as two triangles, counter-clockwise from above. A cell with any
/// hole in it has no ground.
pub fn terrain(grid: &Grid, step: usize) -> Vec<Vec<V3>> {
    let mut out = Vec::new();
    for r in (0..CELLS).step_by(step) {
        for c in (0..CELLS).step_by(step) {
            if (r..r + step).any(|rr| (c..c + step).any(|cc| grid.hole(cc, rr))) {
                continue;
            }
            let (p00, p10, p11, p01) = (
                grid.corner(c, r),
                grid.corner(c + step, r),
                grid.corner(c + step, r + step),
                grid.corner(c, r + step),
            );
            if (p00[2] + p11[2] - p10[2] - p01[2]).abs() < 1e-4 {
                out.push(vec![p00, p10, p11, p01]);
            } else {
                out.push(vec![p00, p10, p11]);
                out.push(vec![p00, p11, p01]);
            }
        }
    }
    out
}

/// A hull's faces, wound so their normals face out of it.
pub fn hull_faces(hull: &Hull) -> Vec<Vec<V3>> {
    hulls::faces(hull).into_iter().map(|f| f.ring).collect()
}

/// What a build is made from: the loaded map's data (its floors and walls
/// stay), each live patch's surfaces and each hull's.
pub struct Ground {
    pub base: Option<Arc<MapData>>,
    pub terrain: Vec<Arc<Vec<Vec<V3>>>>,
    pub hulls: Vec<Vec<Vec<V3>>>,
}

impl Ground {
    /// The ground published now, with `base` under it: `cached` keeps each
    /// patch's surfaces by its grid, so an unchanged patch is not cut again.
    pub fn of(
        base: Option<Arc<MapData>>,
        set: &Set,
        hulls: &[Hull],
        cached: &mut HashMap<usize, (Arc<Grid>, usize, Arc<Vec<Vec<V3>>>)>,
    ) -> Ground {
        let grids: Vec<&Arc<Grid>> = set.slots().filter_map(|s| set.grid(s)).collect();
        let step = step(grids.len());
        let mut kept = HashMap::new();
        let terrain = grids
            .into_iter()
            .map(|g| {
                let key = Arc::as_ptr(g) as usize;
                let polys = match cached.remove(&key) {
                    Some((grid, s, polys)) if s == step => (grid, s, polys),
                    _ => (Arc::clone(g), step, Arc::new(terrain(g, step))),
                };
                let out = Arc::clone(&polys.2);
                kept.insert(key, polys);
                out
            })
            .collect();
        *cached = kept;
        Ground { base, terrain, hulls: hulls.iter().map(hull_faces).collect() }
    }
}

/// The mesh of `ground`: the map's floors and the live surfaces in one
/// table, linked as a baked map is. Its tactical places are rebuilt from the
/// map's starts.
pub fn build(ground: &Ground, threads: Threads) -> Result<MapData, String> {
    let mut polys: Vec<Vec<V3>> = Vec::new();
    let mut obstacles: Vec<Vec<V3>> = Vec::new();
    if let Some(base) = &ground.base {
        polys.extend(base.nav.polys.iter().map(|p| p.verts.clone()));
        obstacles.extend(base.walls.tris.iter().map(|t| t.to_vec()));
    }
    for patch in &ground.terrain {
        polys.extend(patch.iter().cloned());
    }
    for hull in &ground.hulls {
        polys.extend(hull.iter().cloned());
    }
    let soup = pathfind::soup::surfaces(&polys)?;
    let (_, mut data) = cache::build_geometry(&soup.bsp, &obstacles, 0, 0, threads)?;
    // A hull floor standing on terrain probes out over its own edge and
    // steps down onto the ground, but the ground's cells meet only each
    // other, so nothing steps back up (forge-nav meets the same on merged
    // solids). A walk is the same crossing both ways: give each a way back.
    let walked: std::collections::HashSet<(u32, u32)> = data
        .nav
        .edges
        .iter()
        .filter(|e| e.kind == crate::nav::Kind::Walk)
        .map(|e| (e.from, e.to))
        .collect();
    let back: Vec<crate::nav::Edge> = data
        .nav
        .edges
        .iter()
        .filter(|e| e.kind == crate::nav::Kind::Walk && !walked.contains(&(e.to, e.from)))
        .map(|e| crate::nav::Edge { from: e.to, to: e.from, ..*e })
        .collect();
    if !back.is_empty() {
        let mut edges = std::mem::take(&mut data.nav.edges);
        edges.extend(back);
        data.nav = crate::nav::NavMesh::new(std::mem::take(&mut data.nav.polys), edges);
    }
    if let Some(base) = &ground.base {
        data.places = crate::places::Places::build_with(&data.nav, &data.walls, &base.places.starts, threads);
        data.places.pads = base.places.pads.clone();
    }
    Ok(data)
}

/// The builds published so far, for status and tests.
#[derive(Clone, Debug, Default)]
pub struct Status {
    pub builds: u64,
    pub polys: usize,
    pub patches: usize,
    pub hulls: usize,
    pub step: usize,
    pub millis: u128,
    pub error: Option<String>,
}

static STATUS: Mutex<Status> = Mutex::new(Status {
    builds: 0,
    polys: 0,
    patches: 0,
    hulls: 0,
    step: 0,
    millis: 0,
    error: None,
});

/// The last build's numbers.
pub fn status() -> Status {
    STATUS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The last mesh [`start`] published.
static PUBLISHED: Mutex<Option<Arc<MapData>>> = Mutex::new(None);

/// The live mesh, while it is still the loaded map's data: for a caller
/// that otherwise reads the cached file (`input.route`).
pub fn published() -> Option<Arc<MapData>> {
    let current = cache::current()?;
    let last = PUBLISHED.lock().unwrap_or_else(|e| e.into_inner());
    last.as_ref().filter(|p| Arc::ptr_eq(p, &current)).map(Arc::clone)
}

static STARTED: AtomicBool = AtomicBool::new(false);

/// Watches the published ground from a thread of its own (once per
/// process): when the patches or hulls change on the loaded map, it builds
/// the mesh again and offers it ([`crate::autonav::offer_loaded`]). A build
/// that finishes after the ground moved on is thrown away and redone.
pub fn start() {
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let spawned = std::thread::Builder::new().name("bots-live-nav".into()).spawn(|| {
        background::lower_current();
        let mut seen: Option<(usize, usize, String)> = None;
        let mut base: Option<(String, Arc<MapData>)> = None;
        let mut ours: Option<Arc<MapData>> = None;
        let mut cached = HashMap::new();
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let map = crate::autonav::loaded();
            let Some(set) = patches::current().filter(|s| !s.is_empty()) else {
                seen = None;
                continue;
            };
            let solids = hulls::current();
            let key = (
                Arc::as_ptr(&set) as usize,
                solids.as_ref().map_or(0, |h| Arc::as_ptr(h) as usize),
                map.clone(),
            );
            // A fresh map load, or anyone else's offer, is the new base.
            let current = cache::current();
            let fresh = match (&current, &ours) {
                (Some(c), Some(o)) => !Arc::ptr_eq(c, o),
                (Some(_), None) => true,
                (None, _) => false,
            };
            if fresh || base.as_ref().is_some_and(|(m, _)| *m != map) {
                base = current.filter(|_| fresh).map(|c| (map.clone(), c));
                seen = None;
            }
            if seen.as_ref() == Some(&key) || map.is_empty() {
                continue;
            }
            let ground = Ground::of(
                base.as_ref().map(|(_, b)| Arc::clone(b)),
                &set,
                solids.as_deref().map_or(&[][..], Vec::as_slice),
                &mut cached,
            );
            let t = std::time::Instant::now();
            let built = build(&ground, Threads::background());
            let still = patches::current().is_some_and(|s| Arc::ptr_eq(&s, &set))
                && hulls::current().as_ref().map(|h| Arc::as_ptr(h) as usize) == solids.as_ref().map(|h| Arc::as_ptr(h) as usize);
            let mut status = STATUS.lock().unwrap_or_else(|e| e.into_inner());
            if still {
                seen = Some(key.clone());
            }
            match built {
                Ok(data) if still => {
                    let data = Arc::new(data);
                    status.polys = data.nav.polys.len();
                    if crate::autonav::offer_loaded(&map, Arc::clone(&data)) {
                        *PUBLISHED.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&data));
                        ours = Some(data);
                        status.builds += 1;
                        status.patches = set.len();
                        status.hulls = ground.hulls.len();
                        status.step = step(set.len());
                        status.millis = t.elapsed().as_millis();
                        status.error = None;
                        eprintln!("bots: live nav: {} polygons over {} patches and {} hulls in {} ms",
                            status.polys, status.patches, status.hulls, status.millis);
                    }
                }
                Ok(_) => {}
                Err(error) => {
                    eprintln!("bots: live nav: {error}");
                    status.error = Some(error);
                }
            }
        }
    });
    if let Err(error) = spawned {
        STARTED.store(false, Ordering::SeqCst);
        eprintln!("bots: live nav: no thread: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cell_coarsens_to_keep_the_table_in_budget() {
        assert_eq!(step(1), 2);
        assert!(step(256) > 2);
        for n in [1, 12, 47, 100, 256] {
            assert!(n * (CELLS / step(n)).pow(2) <= TERRAIN_BUDGET, "{n}");
        }
    }

    #[test]
    fn a_flat_patch_is_quads_and_a_hole_drops_its_whole_cell() {
        let mut holes = [0u64; 64];
        holes[0] = 1;
        let grid = Grid::new([0, 0], 0, vec![0; 65 * 65], holes).unwrap();
        let polys = terrain(&grid, 4);
        assert_eq!(polys.len(), 16 * 16 - 1);
        assert!(polys.iter().all(|p| p.len() == 4 && p.iter().all(|v| v[2] == 0.)));
        assert!(!polys.iter().any(|p| p[0] == [0., 0., 0.]));
    }
}
