//! Glowing strips. A building shows them unlit, in the material they are
//! set in: light comes from openings and real fixtures.

use std::collections::BTreeMap;

use building_kit::geom::{length, sub};
use building_kit::{Material, MaterialKind};

use crate::mass::Mass;

/// A strip is no wider than this, at least this long, and this drawn out:
/// its rim squared over four times its area, 4 for a square.
const WIDE: f32 = 0.45;
const LONG: f32 = 1.0;
const DRAWN: f32 = 6.0;

/// The two ends of an edge, whichever face it is of.
type Edge = [[i32; 3]; 2];

/// Builds the glowing strips of a building in the unlit material each
/// touches most. Gives back how many it did. A lamp and a lit panel stay.
pub fn unlit(mass: &mut Mass, materials: &[Material]) -> usize {
    let glows = |m: u16| {
        let kind = materials.get(usize::from(m)).map(|m| m.kind);
        kind == Some(MaterialKind::Light)
    };
    if !mass.skins.iter().any(|s| glows(s.material)) {
        return 0;
    }
    // What a strip may be made of, and the widest of it.
    let made = |m: u16| {
        let kind = materials.get(usize::from(m)).map(|m| m.kind);
        kind.is_some_and(MaterialKind::is_made)
    };
    let edges = |p: [[f32; 3]; 3]| -> [(Edge, f32); 3] {
        let key = p.map(|p| p.map(|x| (x * 64.0).round() as i32));
        std::array::from_fn(|i| {
            let j = (i + 1) % 3;
            let ends = [key[i].min(key[j]), key[i].max(key[j])];
            (ends, length(sub(p[j], p[i])))
        })
    };
    let mut on: BTreeMap<Edge, Vec<u32>> = BTreeMap::new();
    let mut areas: BTreeMap<u16, f32> = BTreeMap::new();
    for (i, s) in mass.skins.iter().enumerate() {
        for (edge, _) in edges(s.points()) {
            on.entry(edge).or_default().push(i as u32);
        }
        if made(s.material) {
            *areas.entry(s.material).or_default() += 0.5 * length(s.normal());
        }
    }
    let most = |all: &BTreeMap<u16, f32>| {
        let best = all
            .iter()
            .max_by(|a, b| a.1.total_cmp(b.1).then(b.0.cmp(a.0)));
        best.map(|(material, _)| *material)
    };
    let widest = most(&areas);

    let mut done = vec![false; mass.skins.len()];
    let mut found = 0;
    for first in 0..mass.skins.len() {
        if done[first] || !glows(mass.skins[first].material) {
            continue;
        }
        done[first] = true;
        let mut patch = vec![first];
        let (mut area, mut rim) = (0.0, 0.0);
        let mut touches: BTreeMap<u16, f32> = BTreeMap::new();
        let mut next = 0;
        while next < patch.len() {
            let own = patch[next];
            next += 1;
            area += 0.5 * length(mass.skins[own].normal());
            for (edge, long) in edges(mass.skins[own].points()) {
                let beside = on[&edge].iter().map(|i| *i as usize).filter(|i| *i != own);
                let mut goes_on = false;
                for other in beside {
                    let material = mass.skins[other].material;
                    if glows(material) {
                        goes_on = true;
                        if !done[other] {
                            done[other] = true;
                            patch.push(other);
                        }
                    } else if made(material) {
                        *touches.entry(material).or_default() += long;
                    }
                }
                if !goes_on {
                    rim += long;
                }
            }
        }
        let is_strip =
            2.0 * area <= WIDE * rim && 0.5 * rim >= LONG && rim * rim >= 4.0 * DRAWN * area;
        if let (true, Some(material)) = (is_strip, most(&touches).or(widest)) {
            for i in patch {
                mass.skins[i].material = material;
            }
            found += 1;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{hall, quad};

    fn materials() -> Vec<Material> {
        ["stone_wall", "strip_light", "metal_trim"]
            .map(|n| Material::new(n, false))
            .to_vec()
    }

    /// A panel on the wall at y 0, `size` across and up.
    fn panel(mass: &mut Mass, x: f32, size: [f32; 2], material: u16) {
        let ([a, b], [c, d]) = ([x, x + size[0]], [1.0, 1.0 + size[1]]);
        quad(mass, [[a, 0.0, c], [b, 0.0, c], [b, 0.0, d], [a, 0.0, d]]);
        for s in mass.skins.iter_mut().rev().take(2) {
            s.material = material;
        }
    }

    #[test]
    fn a_strip_is_built_in_what_it_touches_most() {
        let mut m = hall(2);
        panel(&mut m, 0.0, [4.0, 0.2], 1);
        // Trim that shares its whole side.
        quad(
            &mut m,
            [
                [0.0, 0.0, 1.2],
                [4.0, 0.0, 1.2],
                [4.0, 0.0, 1.5],
                [0.0, 0.0, 1.5],
            ],
        );
        for s in m.skins.iter_mut().rev().take(2) {
            s.material = 2;
        }
        assert_eq!(unlit(&mut m, &materials()), 1);
        assert!(m.skins.iter().all(|s| s.material != 1));
        assert_eq!(m.skins.iter().filter(|s| s.material == 2).count(), 4);
    }

    #[test]
    fn a_strip_that_shares_no_edge_is_built_in_the_widest_material() {
        let mut m = hall(2);
        panel(&mut m, 0.0, [4.0, 0.2], 1);
        assert_eq!(unlit(&mut m, &materials()), 1);
        assert!(m.skins.iter().all(|s| s.material == 0));
    }

    #[test]
    fn a_lamp_and_a_window_keep_their_light() {
        for size in [[0.3, 0.3], [2.0, 1.5]] {
            let mut m = hall(2);
            panel(&mut m, 0.0, size, 1);
            assert_eq!(unlit(&mut m, &materials()), 0, "{size:?}");
            assert_eq!(m.skins.iter().filter(|s| s.material == 1).count(), 2);
        }
    }
}
