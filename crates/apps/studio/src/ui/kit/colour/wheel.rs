//! The wheel: hue round from red at the right, richness out from the
//! middle. The picker has one with its own colour on it, and `many` one
//! with every colour that changes.

use super::value::from_hsv;
use crate::theme::{self, Paint};
use crate::ui::kit::tokens as t;

/// The hue and saturation at `off` from the middle of a wheel `r` big. The
/// middle has no hue of its own: it keeps `was`.
pub(super) fn of([x, y]: [f32; 2], r: f32, was: f32) -> [f32; 2] {
    let out = x.hypot(y);
    if out < 0.5 {
        return [was, 0.0];
    }
    [((-y).atan2(x) / std::f32::consts::TAU).rem_euclid(1.0), (out / r).min(1.0)]
}

/// Where a hue and a saturation are on it.
pub(super) fn place(centre: [f32; 2], r: f32, [hue, out]: [f32; 2]) -> [f32; 2] {
    let (s, c) = (hue * std::f32::consts::TAU).sin_cos();
    [centre[0] + c * r * out, centre[1] - s * r * out]
}

/// A colour, greyed with the part it is on.
pub(super) fn whole([r, g, b]: [f32; 3]) -> [f32; 4] {
    theme::ink([r, g, b, 1.0])
}

/// The wheel itself, as bright as `v`.
pub(super) fn face(dl: &Paint, centre: [f32; 2], r: f32, v: f32) {
    const ROUND: usize = 72;
    let hues = (0..=ROUND).map(|n| n as f32 / ROUND as f32);
    let rim: Vec<_> = hues.map(|h| (place(centre, r, [h, 1.0]), whole(from_hsv([h, 1.0, v])))).collect();
    dl.add_fan(centre, whole([v; 3]), &rim);
    dl.add_arc(centre, r, 0.0, std::f32::consts::TAU, t::FIELD_LINE, 1.0);
}

/// The mark on a square or a wheel.
pub(super) fn spot(dl: &Paint, at: [f32; 2], c: [f32; 3]) {
    let [r, g, b] = c;
    dl.add_circle(at, 6.0, theme::HANDLE_SHADOW).build();
    dl.add_circle(at, 5.0, [1.0; 4]).build();
    dl.add_circle(at, 3.5, [r, g, b, 1.0]).build();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wheel_is_red_at_its_right_and_goes_round() {
        assert_eq!(of([80.0, 0.0], 80.0, 0.3), [0.0, 1.0]);
        assert_eq!(of([0.0, 0.0], 80.0, 0.3), [0.3, 0.0]);
        let [h, s] = of([0.0, -40.0], 80.0, 0.0);
        assert!((h - 0.25).abs() < 1e-6 && (s - 0.5).abs() < 1e-6);
        assert_eq!(of([500.0, 0.0], 80.0, 0.0)[1], 1.0, "past the rim is the rim");
    }

    #[test]
    fn a_place_on_the_wheel_is_the_colour_it_was_for() {
        for h in [0.1, 0.4, 0.9] {
            let [x, y] = place([100.0, 50.0], 60.0, [h, 0.7]);
            let [to, s] = of([x - 100.0, y - 50.0], 60.0, 0.0);
            assert!((to - h).abs() < 1e-4 && (s - 0.7).abs() < 1e-4);
        }
    }
}
