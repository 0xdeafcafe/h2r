//! A box and a circle in the picture of a model.

type V3 = [f32; 3];

/// The eight corners of a box; bit `i` of a corner's number is whether it
/// is at the most of axis `i`.
pub fn corners(lo: V3, hi: V3) -> [V3; 8] {
    std::array::from_fn(|n| std::array::from_fn(|i| if n >> i & 1 == 1 { hi[i] } else { lo[i] }))
}

/// The twelve edges, as pairs of corners.
pub fn edges() -> impl Iterator<Item = (usize, usize)> {
    (0..8).flat_map(|n| (0..3).filter(move |i| n >> i & 1 == 0).map(move |i| (n, n | 1 << i)))
}

/// The middle of the side at the most (`upper`) or the least of `axis`.
pub fn side(lo: V3, hi: V3, axis: usize, upper: bool) -> V3 {
    std::array::from_fn(|i| if i != axis { (lo[i] + hi[i]) * 0.5 } else if upper { hi[i] } else { lo[i] })
}

/// How far along an axis a pointer moved by `by` points on the screen has
/// gone, for an axis whose unit is `unit` points there; nought for an axis
/// that points at the eye.
pub fn along(unit: [f32; 2], by: [f32; 2]) -> f32 {
    let long = unit[0] * unit[0] + unit[1] * unit[1];
    if long < 1.0 { 0.0 } else { (unit[0] * by[0] + unit[1] * by[1]) / long }
}

/// Points round a level circle.
pub fn ring(centre: V3, radius: f32, parts: usize) -> Vec<V3> {
    (0..=parts.max(3))
        .map(|i| {
            let (sin, cos) = (i as f32 / parts.max(3) as f32 * std::f32::consts::TAU).sin_cos();
            [centre[0] + radius * cos, centre[1] + radius * sin, centre[2]]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_has_eight_corners_and_twelve_edges() {
        let c = corners([0.0; 3], [1.0, 2.0, 3.0]);
        assert_eq!((c[0], c[7], c[1]), ([0.0; 3], [1.0, 2.0, 3.0], [1.0, 0.0, 0.0]));
        assert_eq!(edges().count(), 12);
        assert!(edges().all(|(a, b)| (0..3).filter(|i| c[a][*i] != c[b][*i]).count() == 1));
        assert_eq!(side([0.0; 3], [2.0, 2.0, 4.0], 2, true), [1.0, 1.0, 4.0]);
    }

    #[test]
    fn a_drag_counts_only_along_its_axis() {
        assert_eq!(along([50.0, 0.0], [25.0, 90.0]), 0.5);
        assert_eq!(along([0.0, -40.0], [10.0, -80.0]), 2.0);
        assert_eq!(along([0.2, 0.1], [100.0, 100.0]), 0.0);
    }

    #[test]
    fn a_ring_closes() {
        let r = ring([1.0, 0.0, 2.0], 3.0, 24);
        assert!(r.first().unwrap().iter().zip(r.last().unwrap()).all(|(a, b)| (a - b).abs() < 1e-4));
        assert!(r.iter().all(|p| p[2] == 2.0));
    }
}
