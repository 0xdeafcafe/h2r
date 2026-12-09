//! The surfaces of a Halo 2 BSP's water as `water_pack::Surface` rows.
//!
//! The ocean is a grid the water end builds per frame from the camera; as a
//! surface it is a flat plane at its definition's height, wide enough to
//! reach the horizon, drawn depth tested as the grid is. A pool is the
//! structure's own part: its triangles, with their uv and tangent frame.
//! Halo 2 parts carry no per-vertex depth below the surface, so a vertex's
//! depth is [`DEPTH`] (far) and the bank comes from the scene's depth, which
//! the water shader reads itself.

use level_packs::water_pack::{Surface, Vertex};

use super::Gap;
use super::look::OCEAN_REPEAT;

/// The depth below the surface every vertex claims: past any bank fade.
pub const DEPTH: f32 = 1000.0;

/// How far past the BSP's bounds the ocean plane reaches, per side.
pub const OCEAN_MARGIN: f32 = 2500.0;

/// The ocean plane's cells along a side.
pub const OCEAN_CELLS: usize = 4;

/// One vertex of a pool part, in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PartVertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    pub normal: [f32; 3],
    pub tangent: [f32; 3],
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(v: [f32; 3]) -> Option<[f32; 3]> {
    let l = dot(v, v).sqrt();
    (l.is_finite() && l > 1e-6).then(|| [v[0] / l, v[1] / l, v[2] / l])
}

/// The frame the water shader wants for `normal` and `tangent`: the unit
/// normal, the unit tangent square to it and the binormal `cross(t, n)`,
/// so that the shader's `cross(t, -binormal)` is the normal again. A
/// degenerate normal is up; a tangent along it or missing is any square
/// to it.
pub fn frame(normal: [f32; 3], tangent: [f32; 3]) -> ([f32; 3], [f32; 3], [f32; 3]) {
    let n = unit(normal).unwrap_or([0.0, 0.0, 1.0]);
    let d = dot(tangent, n);
    let t = unit([tangent[0] - n[0] * d, tangent[1] - n[1] * d, tangent[2] - n[2] * d]).unwrap_or_else(|| {
        let axis = if n[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
        let d = dot(axis, n);
        unit([axis[0] - n[0] * d, axis[1] - n[1] * d, axis[2] - n[2] * d]).unwrap_or([1.0, 0.0, 0.0])
    });
    (n, t, cross(t, n))
}

fn vertex(position: [f32; 3], uv: [f32; 2], normal: [f32; 3], tangent: [f32; 3]) -> Vertex {
    let (n, t, b) = frame(normal, tangent);
    Vertex {
        position,
        uv,
        normal: n,
        tangent: t,
        binormal: b,
        lightmap: [0.0, 0.0],
        // Amplitude 1, the far depth, the shape's coordinates (unused).
        water: [1.0, DEPTH, 0.0, 0.0, 0.0, 0.0, uv[0], uv[1], 0.0],
    }
}

/// The ocean as a plane at `height` over `bounds` (the BSP's lowest and
/// highest corner) and [`OCEAN_MARGIN`] past it, its ripple repeating every
/// [`OCEAN_REPEAT`] world units (the look's transforms hold the tile). A
/// gap for a height that is not finite or bounds that are not.
pub fn ocean_surface(look: u16, height: f32, bounds: ([f32; 3], [f32; 3])) -> Result<Surface, Gap> {
    let (lo, hi) = bounds;
    if !height.is_finite() || lo.iter().chain(hi.iter()).any(|v| !v.is_finite()) {
        return Err(format!("ocean water: height {height} over bounds {lo:?} {hi:?} does not read"));
    }
    let centre = [0.5 * (lo[0] + hi[0]), 0.5 * (lo[1] + hi[1])];
    let half = 0.5 * (hi[0] - lo[0]).max(hi[1] - lo[1]).max(0.0) + OCEAN_MARGIN;
    let n = OCEAN_CELLS;
    let mut vertices = Vec::with_capacity((n + 1) * (n + 1));
    for j in 0..=n {
        for i in 0..=n {
            let x = centre[0] - half + 2.0 * half * i as f32 / n as f32;
            let y = centre[1] - half + 2.0 * half * j as f32 / n as f32;
            let uv = [x / OCEAN_REPEAT, y / OCEAN_REPEAT];
            vertices.push(vertex([x, y, height], uv, [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]));
        }
    }
    let at = |i: usize, j: usize| (j * (n + 1) + i) as u32;
    let mut triangles = Vec::with_capacity(2 * n * n);
    for j in 0..n {
        for i in 0..n {
            triangles.push([at(i, j), at(i + 1, j), at(i + 1, j + 1)]);
            triangles.push([at(i, j), at(i + 1, j + 1), at(i, j + 1)]);
        }
    }
    Ok(Surface { look, page: -1, cluster: 0, vertices, triangles })
}

/// A pool's surface from its parts' triangles: `indices` (a triangle list)
/// over `vertices`, the vertices they name copied once, the uv as
/// they are (the look's transforms hold the tile). A gap for an index list
/// that is not whole triangles, names a vertex past `vertices`, or is empty.
pub fn pool_surface(look: u16, cluster: u32, vertices: &[PartVertex], indices: &[u32]) -> Result<Surface, Gap> {
    if indices.is_empty() || indices.len() % 3 != 0 {
        return Err(format!("pool water: {} indices are not whole triangles", indices.len()));
    }
    if let Some(bad) = indices.iter().find(|&&k| k as usize >= vertices.len()) {
        return Err(format!("pool water: index {bad} past {} vertices", vertices.len()));
    }
    let mut remap = std::collections::HashMap::<u32, u32>::new();
    let mut out = Vec::new();
    let mut triangles = Vec::with_capacity(indices.len() / 3);
    for tri in indices.chunks_exact(3) {
        let mut t = [0u32; 3];
        for (slot, &k) in tri.iter().enumerate() {
            t[slot] = *remap.entry(k).or_insert_with(|| {
                let v = &vertices[k as usize];
                out.push(vertex(v.position, v.uv, v.normal, v.tangent));
                (out.len() - 1) as u32
            });
        }
        triangles.push(t);
    }
    Ok(Surface { look, page: -1, cluster, vertices: out, triangles })
}
