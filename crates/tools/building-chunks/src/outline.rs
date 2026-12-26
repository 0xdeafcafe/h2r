//! A building as lines, for a picture where it does not stand yet: where its
//! faces fold or end.

use std::collections::BTreeMap;

use building_kit::geom::{Vec3, dot, length, sub};

use crate::mass::Mass;

/// Two corners nearer than this are one.
const SAME: f32 = 1.0 / 256.0;
/// Two faces that meet at less than about 25 degrees are one curve.
const FLAT: f32 = 0.9;

/// The longest `most` edges over the ground where two faces fold, or where
/// one ends.
pub fn outline(mass: &Mass, most: usize) -> Vec<[Vec3; 2]> {
    let key = |p: Vec3| p.map(|x| (x / SAME).round() as i64);
    // Each edge, the first face there and whether that is all there is.
    let mut edges: BTreeMap<[[i64; 3]; 2], ([Vec3; 2], Vec3, bool)> = BTreeMap::new();
    for s in &mass.skins {
        let corners = s.points();
        let n = s.normal();
        let long = length(n);
        if long <= f32::EPSILON {
            continue;
        }
        let n = n.map(|x| x / long);
        for i in 0..3 {
            let ends = [corners[i], corners[(i + 1) % 3]];
            if ends.iter().all(|p| p[2] <= 0.0) {
                continue;
            }
            let mut name = ends.map(key);
            name.sort_unstable();
            edges
                .entry(name)
                .and_modify(|(_, first, shows)| *shows = dot(*first, n) < FLAT)
                .or_insert((ends, n, true));
        }
    }
    let long = |[a, b]: &[Vec3; 2]| length(sub(*b, *a));
    let shown = edges.into_values().filter(|(_, _, shows)| *shows);
    let mut out: Vec<[Vec3; 2]> = shown.map(|(ends, ..)| ends).collect();
    out.sort_by(|a, b| long(b).total_cmp(&long(a)));
    out.truncate(most);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::hall;

    #[test]
    fn a_hall_is_drawn_by_its_folds_and_the_longest_come_first() {
        let hall = hall(3);
        let all = outline(&hall, usize::MAX);
        let [low, high] = hall.bounds();
        let long = |[a, b]: &[Vec3; 2]| length(sub(*b, *a));
        assert!(!all.is_empty() && all.len() < 3 * hall.skins.len());
        assert!(all.windows(2).all(|w| long(&w[0]) >= long(&w[1])));
        for p in all.iter().flatten() {
            assert!((0..3).all(|k| p[k] >= low[k] - 1e-3 && p[k] <= high[k] + 1e-3));
        }
        assert_eq!(outline(&hall, 4), all[..4]);
    }
}
