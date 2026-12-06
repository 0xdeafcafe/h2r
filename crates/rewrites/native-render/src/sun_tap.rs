//! What the object-shadow stage planned last, for `render.sun_tiles`
//! (docs/extensions/agent/agent-api-render-checks.md, "render.sun_tiles").
//!
//! The stage ([`crate::frame_graph`], `shadows`) [`publish`]es a
//! [`Snapshot`] each time it plans: per tile its atlas rectangle, caster,
//! sphere, light, strength, whether it was redrawn, and the shape of the
//! caster mesh drawn into it ([`mesh_facts`]). The agent reads it
//! ([`last`]) at any time. A PNG of each tile is a request the next walking
//! frame answers ([`arm_png`], [`answer_png`], [`take_png`]) by reading the
//! atlas back, and [`tile_pixels`] cuts each tile's region out of it.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use crate::sun_casters::{CasterMesh, FAR_RADII};

/// The shape of one tile's caster mesh.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeshFacts {
    pub triangles: u32,
    /// Min and max corners in tile space: x and y -1..1 and z 0..1 across
    /// the sphere ([`crate::sun_tiles::tile_rows`]).
    pub bounds: [[f32; 3]; 2],
    /// The longest triangle edge in world units.
    pub longest_edge: f32,
    /// Vertices farther than [`FAR_RADII`] radii from the sphere's centre.
    pub far_vertices: u32,
    /// Triangles [`crate::sun_casters::skin_within`] dropped for such a
    /// vertex.
    pub dropped_far_triangles: u32,
}

/// One tile of the last plan.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TileFacts {
    /// The planner's key: the scene view in the high 32 bits, the object
    /// handle in the low.
    pub id: u64,
    pub handle: u32,
    pub definition: u32,
    pub rect: [u32; 4],
    /// Centre, radius.
    pub sphere: [f32; 4],
    pub towards_light: [f32; 3],
    pub strength: f32,
    pub redrawn: bool,
    pub mesh: Option<MeshFacts>,
}

/// The last plan.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    /// The sealed frame it was planned for.
    pub frame: u64,
    pub atlas_edge: u32,
    pub tiles: Vec<TileFacts>,
}

static LAST: Mutex<Option<Snapshot>> = Mutex::new(None);

/// The plans a request keeps the meshes' measures coming for.
pub const ASK_PLANS: u32 = 240;

static ASKED: AtomicU32 = AtomicU32::new(0);

/// `render.sun_tiles` asked: the stage skins and measures every tile's
/// caster mesh ([`mesh_facts`]) for the next [`ASK_PLANS`] plans. Without
/// a recent request it skins only the tiles it draws again and measures
/// none, so a tile's [`TileFacts::mesh`] is `None` until the plan after
/// the first request.
pub fn ask() {
    ASKED.store(ASK_PLANS, Ordering::Relaxed);
}

/// Whether this plan measures the casters' meshes; counts one plan off a
/// request's [`ASK_PLANS`].
pub fn asked() -> bool {
    ASKED.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1)).is_ok()
}

/// The stage planned `snapshot`.
pub fn publish(snapshot: Snapshot) {
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(snapshot);
}

/// The last plan, if any frame has made one.
pub fn last() -> Option<Snapshot> {
    LAST.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The shape of `mesh` under the tile `rows` of a caster with `sphere`
/// (centre, radius); `dropped` is what the skin's guard left out.
pub fn mesh_facts(mesh: &CasterMesh, rows: &[[f32; 4]; 4], sphere: ([f32; 3], f32), dropped: u32) -> MeshFacts {
    let at = |p: &[f32; 3], row: usize| {
        let r = rows[row];
        r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3]
    };
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for p in &mesh.positions {
        for k in 0..3 {
            let v = at(p, k);
            lo[k] = lo[k].min(v);
            hi[k] = hi[k].max(v);
        }
    }
    if mesh.positions.is_empty() {
        lo = [0.0; 3];
        hi = [0.0; 3];
    }
    let (centre, radius) = sphere;
    let limit = (FAR_RADII * radius).powi(2);
    let far_vertices = mesh
        .positions
        .iter()
        .filter(|p| !((0..3).map(|k| (p[k] - centre[k]).powi(2)).sum::<f32>() <= limit))
        .count() as u32;
    let mut longest = 0.0f32;
    for tri in mesh.indices.chunks_exact(3) {
        for (a, b) in [(0, 1), (1, 2), (2, 0)] {
            let (p, q) = (mesh.positions.get(tri[a] as usize), mesh.positions.get(tri[b] as usize));
            if let (Some(p), Some(q)) = (p, q) {
                longest = longest.max((0..3).map(|k| (p[k] - q[k]).powi(2)).sum::<f32>().sqrt());
            }
        }
    }
    MeshFacts {
        triangles: (mesh.indices.len() / 3) as u32,
        bounds: [lo, hi],
        longest_edge: longest,
        far_vertices,
        dropped_far_triangles: dropped,
    }
}

/// One tile's atlas region as grey pixels: depth 1 (the cleared far plane)
/// is 255.
#[derive(Clone, Debug, PartialEq)]
pub struct TilePixels {
    pub id: u64,
    pub size: (u32, u32),
    pub gray: Vec<u8>,
}

/// The tiles' regions of an atlas of `edge` texels square, whose f32 depths
/// are `depth` as little-endian bytes (tightly packed rows). A tile outside
/// the bytes is left out.
pub fn tile_pixels(depth: &[u8], edge: u32, tiles: &[TileFacts]) -> Vec<TilePixels> {
    let texel = |x: u32, y: u32| -> Option<f32> {
        let at = 4 * (y as usize * edge as usize + x as usize);
        depth.get(at..at + 4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let mut out = Vec::new();
    for t in tiles {
        let [x0, y0, w, h] = t.rect;
        if w == 0 || h == 0 || x0 + w > edge || y0 + h > edge {
            continue;
        }
        let mut gray = Vec::with_capacity((w * h) as usize);
        let mut whole = true;
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                match texel(x, y) {
                    Some(d) => gray.push((d.clamp(0.0, 1.0) * 255.0).round() as u8),
                    None => whole = false,
                }
            }
        }
        if whole {
            out.push(TilePixels { id: t.id, size: (w, h), gray });
        }
    }
    out
}

struct Png {
    next: u64,
    armed: Option<u64>,
    done: Option<(u64, Result<Vec<TilePixels>, String>)>,
}

static PNG: Mutex<Png> = Mutex::new(Png { next: 1, armed: None, done: None });
static WAITING: AtomicBool = AtomicBool::new(false);

fn png() -> std::sync::MutexGuard<'static, Png> {
    PNG.lock().unwrap_or_else(|e| e.into_inner())
}

/// Asks the next walking frame to read the atlas; the request's number is
/// [`take_png`]'s. A request still waiting is replaced.
pub fn arm_png() -> u64 {
    let mut s = png();
    let seq = s.next;
    s.next += 1;
    s.armed = Some(seq);
    s.done = None;
    WAITING.store(true, Ordering::Release);
    seq
}

/// The request the frame has to answer (one relaxed load when none).
pub fn armed_png() -> Option<u64> {
    if !WAITING.load(Ordering::Acquire) {
        return None;
    }
    png().armed
}

/// The frame's answer to request `seq`.
pub fn answer_png(seq: u64, result: Result<Vec<TilePixels>, String>) {
    let mut s = png();
    if s.armed != Some(seq) {
        return;
    }
    s.armed = None;
    s.done = Some((seq, result));
    WAITING.store(false, Ordering::Release);
}

/// Request `seq`'s answer: `None` until a frame has walked, then once.
pub fn take_png(seq: u64) -> Option<Result<Vec<TilePixels>, String>> {
    let mut s = png();
    if s.armed == Some(seq) {
        return None;
    }
    match s.done.take() {
        Some((n, result)) if n == seq => Some(result),
        other => {
            s.done = other;
            Some(Err("another render.sun_tiles request replaced this one".into()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> [[f32; 4]; 4] {
        // The identity on x, y, z shifted: tile space is world space - 1 in z.
        [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, -1.0],
            [0.0, 0.0, 0.0, 1.0],
        ]
    }

    #[test]
    fn a_mesh_is_measured_in_tile_space_and_world_edges() {
        let mesh = CasterMesh {
            positions: vec![[0.0, 0.0, 1.0], [3.0, 0.0, 1.0], [0.0, 4.0, 2.0], [100.0, 0.0, 1.0]],
            normals: vec![[0.0, 0.0, 1.0]; 4],
            indices: vec![0, 1, 2],
            ..Default::default()
        };
        let f = mesh_facts(&mesh, &rows(), ([0.0, 0.0, 1.0], 2.0), 5);
        assert_eq!(f.triangles, 1);
        assert_eq!(f.bounds, [[0.0, 0.0, 0.0], [100.0, 4.0, 1.0]], "the unused far vertex counts in the box");
        assert!((f.longest_edge - 26f32.sqrt()).abs() < 1e-5, "{}", f.longest_edge);
        assert_eq!(f.far_vertices, 2, "(0, 4, 2) and 100 are past three units; (3, 0, 1) is at them");
        assert_eq!(f.dropped_far_triangles, 5);
        let empty = mesh_facts(&CasterMesh::default(), &rows(), ([0.0; 3], 1.0), 0);
        assert_eq!((empty.triangles, empty.bounds, empty.longest_edge), (0, [[0.0; 3]; 2], 0.0));
    }

    fn depth_bytes(edge: u32, f: impl Fn(u32, u32) -> f32) -> Vec<u8> {
        (0..edge * edge).flat_map(|i| f(i % edge, i / edge).to_le_bytes()).collect()
    }

    #[test]
    fn a_tiles_region_is_cut_out_of_the_atlas_as_grey() {
        let atlas = depth_bytes(8, |x, y| if x >= 4 && y < 2 { 0.5 } else { 1.0 });
        let tile = |id, rect| TileFacts { id, rect, ..Default::default() };
        let got = tile_pixels(&atlas, 8, &[tile(1, [4, 0, 4, 2]), tile(2, [0, 0, 2, 2]), tile(3, [6, 6, 4, 4])]);
        assert_eq!(got.len(), 2, "the tile past the atlas is left out");
        assert_eq!((got[0].id, got[0].size), (1, (4, 2)));
        assert_eq!(got[0].gray, vec![128; 8], "depth 0.5");
        assert_eq!(got[1].gray, vec![255; 4], "the cleared far plane");
        assert!(tile_pixels(&atlas[..16], 8, &[tile(4, [0, 0, 4, 4])]).is_empty(), "a short read is not a picture");
    }

    #[test]
    fn a_request_keeps_the_meshes_measured_for_a_while_then_stops() {
        ask();
        for _ in 0..ASK_PLANS {
            assert!(asked());
        }
        assert!(!asked(), "the request has run out");
    }

    #[test]
    fn a_png_request_is_answered_once_and_a_newer_one_replaces_it() {
        let first = arm_png();
        assert_eq!(armed_png(), Some(first));
        assert!(take_png(first).is_none(), "not until a frame has walked");
        answer_png(first, Ok(vec![TilePixels { id: 9, size: (1, 1), gray: vec![7] }]));
        assert_eq!(armed_png(), None);
        let got = take_png(first).expect("answered").expect("pixels");
        assert_eq!(got[0].id, 9);

        let second = arm_png();
        let third = arm_png();
        assert!(second < third);
        assert!(take_png(second).is_some_and(|r| r.is_err()), "replaced");
        answer_png(second, Ok(Vec::new()));
        assert_eq!(armed_png(), Some(third), "a stale answer does not close the live request");
        answer_png(third, Err("no atlas".into()));
        assert_eq!(take_png(third), Some(Err("no atlas".into())));
    }
}
