//! How far a bar over a value with no ends of its own runs.

/// The half width of the span a bar over an unbounded value runs (so
/// the bar reads -half to +half): `base`, widened fourfold until it holds
/// `v` with room to spare. A typed value past the span is held to it.
pub(super) fn window(v: f32, base: f32) -> f32 {
    let mut half = if base.is_finite() { base.max(1e-3) } else { 1.0 };
    let need = if v.is_finite() { v.abs() * 1.25 } else { 0.0 };
    while half < need && half < 1e9 {
        half *= 4.0;
    }
    half
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bar_over_a_free_value_widens_until_it_holds_it() {
        assert_eq!(window(0.0, 15.0), 15.0);
        assert_eq!(window(10.0, 15.0), 15.0);
        assert_eq!(window(14.0, 15.0), 60.0);
        assert_eq!(window(-100.0, 15.0), 240.0);
        assert_eq!(window(f32::NAN, 15.0), 15.0);
        assert!(window(1e30, 15.0) >= 1e9);
    }
}
