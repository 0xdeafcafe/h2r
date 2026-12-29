//! What a collision will hold, counted from its polygons before its trees
//! are built (docs/apps/studio/whole-levels.md, "What fits").
//!
//! The welding and the surfaces are the build's own ([`crate::prep`]), so
//! these are the numbers it would refuse. It goes on where the build has to
//! stop: past a limit it says by how much.

use std::collections::HashMap;

use crate::prep::{Prepared, prepare};
use crate::{Polygon, Result};

/// What the tag's packed fields have to number.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub surfaces: usize,
    pub vertices: usize,
    pub edges: usize,
    /// The planes of the surfaces. The trees may add some of their own.
    pub planes: usize,
}

/// Counts what `polygons` compile to, their corners welded within `weld`.
pub fn counts(polygons: &[Polygon], weld: f32) -> Result<Counts> {
    let p = prepare(polygons, &[], weld)?;
    Ok(Counts {
        surfaces: p.surfaces.len(),
        vertices: p.points.len(),
        edges: edges(&p),
        planes: p.planes.len(),
    })
}

/// How many edges `crate::edges` makes: one for each two surfaces that run
/// between the same two corners in opposite ways, and one for each that has
/// no such partner.
fn edges(p: &Prepared) -> usize {
    let mut ways: HashMap<(u32, u32), [usize; 2]> = HashMap::new();
    for surface in &p.surfaces {
        let ring = &surface.ring;
        for (i, &a) in ring.iter().enumerate() {
            let b = ring[(i + 1) % ring.len()];
            ways.entry((a.min(b), a.max(b))).or_default()[usize::from(a > b)] += 1;
        }
    }
    ways.values().map(|[to, fro]| to.max(fro)).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DEFAULT_WELD, build};

    /// `n` by `n` squares, each at its own height where `steps` says so.
    fn floor(n: usize, steps: bool) -> Vec<Polygon> {
        let square = |i: usize| {
            let [x, y] = [i % n, i / n].map(|v| v as f32);
            let z = if steps { (i % 7) as f32 * 0.25 } else { 0.0 };
            let ring = [[x, y, z], [x + 1.0, y, z], [x + 1.0, y + 1.0, z], [x, y + 1.0, z]];
            Polygon::new(ring.to_vec(), 0)
        };
        (0..n * n).map(square).collect()
    }

    #[test]
    fn the_numbers_are_those_of_the_build() {
        for steps in [false, true] {
            let polygons = floor(6, steps);
            let said = counts(&polygons, DEFAULT_WELD).unwrap();
            let bsp = build(&polygons).unwrap().bsp;
            assert_eq!(said.surfaces, bsp.surfaces.len());
            assert_eq!(said.vertices, bsp.vertices.len());
            assert_eq!(said.edges, bsp.edges.len());
            assert!(said.planes <= bsp.planes.len());
        }
    }

    #[test]
    fn it_counts_past_what_a_build_holds() {
        // 190 squares each way is 36,100 of them.
        let said = counts(&floor(190, false), DEFAULT_WELD).unwrap();
        assert_eq!(said.surfaces, 36_100);
        assert_eq!(said.vertices, 191 * 191);
        assert_eq!(said.edges, 2 * 190 * 191);
    }
}
