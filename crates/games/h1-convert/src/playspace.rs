//! A Halo 1 level's structure collision as `pathfind::metrics` measures it:
//! each structure BSP's collision polygons in world space, the ground type
//! of each (its collision material's shader name, `metrics::ground_of`)
//! and whether a player stands on it. `h2 h1 playspace` measures these the
//! way `h2 playspace` measures Halo 2's
//! (docs/formats/pathfind/play-space-metrics.md).

use h1_map::H1Map;
use h1_map::bsp::CollisionBsp;
use pathfind::metrics;

use crate::Result;

/// Collision surface flags (`Surface::flags`): unseen, and breakable glass.
pub const INVISIBLE: u8 = 0x02;
pub const BREAKABLE: u8 = 0x08;
/// A single floor surface larger than this is a boundary plane under or
/// around the level, not ground anyone stands on (as `h2 playspace`).
pub const MAX_FLOOR_AREA: f32 = 4096.;

/// One structure BSP's collision, ready to measure.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BspSpace {
    /// The `sbsp` tag's name.
    pub name: String,
    /// Every collision surface's ring, world units, Z up.
    pub polys: Vec<Vec<[f32; 3]>>,
    /// Each polygon's ground type, an index into `metrics::GROUNDS`.
    pub grounds: Vec<u8>,
    /// Each polygon is ground a player stands on.
    pub stand: Vec<bool>,
    /// The BSP's pathfinding surfaces bounded `stand`.
    pub pathfinding: bool,
    /// Floors that would stand but whose pathfinding byte is zero, so a
    /// wrong reading of that block shows.
    pub off_pathfinding: usize,
}

/// Every structure BSP of a level. A BSP whose region or collision doesn't
/// read is an error, not skipped.
pub fn level(map: &H1Map) -> Result<Vec<BspSpace>> {
    let mut out = Vec::new();
    for r in map.structure_bsps()? {
        let sbsp = map.structure_bsp(&r)?;
        let materials: Vec<Option<String>> = sbsp
            .collision_materials()?
            .iter()
            .map(|m| if m.id.is_none() { None } else { map.tag(m.id).ok().map(|t| t.name.clone()) })
            .collect();
        let pathfinding = sbsp.pathfinding_surfaces()?;
        for c in sbsp.collision_bsps()? {
            let mut s = extract(&c, &materials, &pathfinding);
            s.name = r.name.clone();
            out.push(s);
        }
    }
    Ok(out)
}

/// One collision BSP's polygons, grounds and standing flags. `materials`
/// names each collision material's shader (`None`: no shader, an unseen
/// boundary); `pathfinding` is the BSP's pathfinding surfaces, one byte
/// per surface, used only when it covers every surface: a surface with a
/// non-zero byte is one the AI walks on. A surface stands when it has a
/// shader, isn't invisible or breakable, faces up (`metrics::FLOOR_COS`),
/// is no larger than [`MAX_FLOOR_AREA`] and, with pathfinding, is walked.
pub fn extract(bsp: &CollisionBsp, materials: &[Option<String>], pathfinding: &[u8]) -> BspSpace {
    let use_pf = !pathfinding.is_empty() && pathfinding.len() == bsp.surfaces.len();
    let mut s = BspSpace { pathfinding: use_pf, ..BspSpace::default() };
    for (i, surface) in bsp.surfaces.iter().enumerate() {
        let Some(ring) = bsp.surface_ring(i) else { continue };
        let poly: Vec<[f32; 3]> = ring.iter().filter_map(|&v| bsp.vertices.get(v).map(|v| v.point)).collect();
        if poly.len() < 3 {
            continue;
        }
        let shader = materials.get(usize::from(surface.material)).and_then(Option::as_ref);
        let normal_z = bsp.surface_plane(i).map_or(0., |p| p[2]);
        let floor = shader.is_some()
            && surface.flags & (INVISIBLE | BREAKABLE) == 0
            && normal_z >= metrics::FLOOR_COS
            && area(&poly) <= MAX_FLOOR_AREA;
        let walked = !use_pf || pathfinding[i] != 0;
        s.off_pathfinding += usize::from(floor && !walked);
        s.grounds.push(shader.map_or(0, |n| metrics::ground_of(n)));
        s.stand.push(floor && walked);
        s.polys.push(poly);
    }
    s
}

fn area(poly: &[[f32; 3]]) -> f32 {
    let mut n = [0f32; 3];
    for (i, a) in poly.iter().enumerate() {
        let b = poly[(i + 1) % poly.len()];
        n[0] += (a[1] - b[1]) * (a[2] + b[2]);
        n[1] += (a[2] - b[2]) * (a[0] + b[0]);
        n[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt() / 2.
}

#[cfg(test)]
#[path = "playspace_tests.rs"]
mod tests;
