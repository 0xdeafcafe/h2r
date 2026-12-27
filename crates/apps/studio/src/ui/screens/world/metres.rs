//! Sizes of the World as a person reads them.

/// Metres to a world unit.
pub(super) const METRES: f32 = 3.048;

/// Its width, depth and height, in metres.
pub(super) fn size([x, y, z]: [f32; 3]) -> String {
    let [x, y, z] = [x, y, z].map(|v| (v * METRES).round());
    format!("{x} \u{d7} {y} \u{d7} {z} m")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_is_in_whole_metres() {
        assert_eq!(size([10.0, 5.0, 0.98]), "30 \u{d7} 15 \u{d7} 3 m");
    }
}
