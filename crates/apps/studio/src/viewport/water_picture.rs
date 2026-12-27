//! The level's water as the page draws it over its grey picture
//! (docs/apps/studio-web/viewport-desk.md, "The picture"): each sheet in its
//! look's colour, thicker where it is deeper. Its waves, its ripples and what
//! it mirrors are the level renderer's.

use level_packs::water_authored::Placed;
use level_picture::dress::Pool;
use scenario_edit::geometry::Vec3;
use scenario_edit::render::{Vertex, encode_srgb};

/// A placed rectangle's colour as a display shows it. Its look is a material
/// of the level, which the picture does not draw.
const PLACED: [f32; 3] = [0.16, 0.36, 0.46];
const PLACED_HIDES: f32 = 0.7;
/// Foam, in linear light.
const FOAM: f32 = 0.6;

fn vertex(position: Vec3, color: [f32; 3], alpha: f32) -> Vertex {
    Vertex { position, normal: [0.0, 0.0, 1.0], color, alpha, center: position }
}

/// Every sheet of `pools` and every rectangle of `placed`, as triangles.
pub(super) fn vertices(pools: &[Pool], placed: &[Placed]) -> Vec<Vertex> {
    let mut out = Vec::new();
    for pool in pools {
        let corners: Vec<Vertex> = pool.corners.iter().map(|corner| wet(pool, *corner)).collect();
        out.extend(pool.triangles.iter().flatten().filter_map(|&n| corners.get(n as usize).copied()));
    }
    for sheet in placed {
        let [a, b, c, d] = sheet.ring().map(|at| vertex(at, PLACED, PLACED_HIDES));
        out.extend([a, b, c, a, c, d]);
    }
    out
}

/// The water at one corner looked straight down on, by the sum of
/// `level-picture`'s `dress.wgsl`.
fn wet(pool: &Pool, [x, y, z, depth, foam]: [f32; 5]) -> Vertex {
    let foam = foam.clamp(0.0, 1.0);
    let seen = (-3.0 * depth.max(0.0) / pool.clarity.max(1e-3)).exp();
    let hides = 1.0 - (1.0 - pool.shine) * seen;
    let colour = pool.colour.map(|c| {
        // With no sky to mirror it gives its own colour back, twice as bright.
        let lit = (c * (1.0 - pool.shine) * (1.0 - seen) + 2.0 * c * pool.shine) / hides.max(1e-3);
        encode_srgb(f64::from(lit + (FOAM - lit) * foam)) as f32
    });
    vertex([x, y, z], colour, hides + (1.0 - hides) * foam)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deeper_water_hides_more_of_its_bed() {
        let pool = Pool {
            colour: [0.02, 0.1, 0.2],
            clarity: 4.0,
            ripples: 0.0,
            shine: 0.1,
            corners: vec![[0.0, 0.0, 1.0, 0.0, 0.0], [1.0, 0.0, 1.0, 8.0, 0.0], [0.0, 1.0, 1.0, 0.0, 1.0]],
            triangles: vec![[0, 1, 2]],
        };
        let drawn = vertices(&[pool], &[]);
        assert_eq!(drawn.len(), 3);
        assert!(drawn[0].alpha < 0.2 && drawn[1].alpha > 0.9, "{} {}", drawn[0].alpha, drawn[1].alpha);
        assert_eq!(drawn[2].alpha, 1.0, "foam hides it all");
        assert!(drawn[1].color[2] > drawn[1].color[0]);
    }
}
