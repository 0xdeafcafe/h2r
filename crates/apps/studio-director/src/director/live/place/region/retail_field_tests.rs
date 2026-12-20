use super::super::retail_disc::{decode, encode};
use super::*;

/// Rolling synthetic ground, varied by `k`, with a pond hole in some.
fn window(k: usize) -> Window {
    let mut heights = vec![0.; N * N];
    let (fx, fy, amp) = (7. + k as f32 * 1.7, 9. + k as f32 * 2.3, 2. + k as f32 * 0.6);
    for r in 0..N {
        for c in 0..N {
            let (x, y) = (c as f32 * STEP, r as f32 * STEP);
            heights[r * N + c] = if k % 3 == 0 && (x - 30.).hypot(y - 40.) < 5. { f32::NAN } else { amp * (x / fx).sin() * (y / fy).cos() + 0.05 * x };
        }
    }
    let fill = heights.iter().filter(|z| !z.is_nan()).count() as f32 / (N * N) as f32;
    let ground = heights.iter().map(|z| if z.is_nan() { 0 } else { 3 }).collect();
    Window { origin: [k as f32 * 64., 0.], tops: vec![f32::NAN; N * N], heights, ground, fill, inside: 0. }
}

/// A Delta library of synthetic windows from two levels.
pub fn library() -> Library {
    Library::new(Style::Delta, (0..8).map(|k| (if k % 2 == 0 { "a" } else { "b" }.to_owned(), window(k))).collect())
}

#[test]
fn retail_field_cache_round_trips() {
    let windows: Vec<(String, Window)> = (0..3).map(|k| (format!("map{k}"), window(k))).collect();
    let back = decode(&encode(&windows)).unwrap();
    assert_eq!(back.len(), 3);
    for ((na, a), (nb, b)) in windows.iter().zip(&back) {
        assert_eq!(na, nb);
        assert_eq!((a.origin, a.fill, &a.ground), (b.origin, b.fill, &b.ground));
        assert!(a.heights.iter().zip(&b.heights).all(|(x, y)| x.to_bits() == y.to_bits()));
    }
    assert!(decode(&encode(&windows)[..100]).is_none());
}

#[test]
fn retail_field_regions_overlap_by_sixteen() {
    let s = starts(160.);
    assert_eq!(s.len(), 3);
    for w in s.windows(2) {
        assert!(TILE - (w[1] - w[0]) >= OVERLAP - 1e-3);
    }
    assert!((s[2] + TILE - 160.).abs() < 1e-3);
    assert_eq!(starts(64.), vec![0.]);
}

#[test]
fn retail_field_chains_regions_with_no_seam() {
    let lib = library();
    let f = Field::lay(&lib, [24., -96., 184., 96.], 7);
    assert_eq!(f.regions.len(), 3 * 4, "three regions along, four across");
    assert!(f.values.iter().all(|z| z.is_finite()));
    let relief = f.values.iter().fold(0f32, |m, z| m.max(z.abs()));
    assert!(relief > 0.5, "the field carries relief: {relief}");
    // No step between neighbouring samples anywhere, the joins included:
    // the steepest grade stays that of the synthetic ground.
    let mut steepest = 0f32;
    for r in 0..f.rows {
        for c in 0..f.cols {
            let z = f.values[r * f.cols + c];
            if c + 1 < f.cols {
                steepest = steepest.max((f.values[r * f.cols + c + 1] - z).abs());
            }
            if r + 1 < f.rows {
                steepest = steepest.max((f.values[(r + 1) * f.cols + c] - z).abs());
            }
        }
    }
    assert!(steepest < 0.75, "steepest step {steepest} wu per 0.5 wu");
    assert_eq!(Field::lay(&lib, [24., -96., 184., 96.], 7), f, "the same seed lays the same field");
}
