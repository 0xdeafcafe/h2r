//! Water that is placed, as a body of water of the level's own document
//! (docs/apps/studio-web/viewport-desk.md, "The picture"): the page has one
//! way to draw it, `level_picture::dress`.

use level_packs::water_authored::Placed;
use level_picture::dress::{Pool, UNKNOWN};

/// A placed rectangle's colour, in linear light. Its look is a material of
/// the level, which the picture does not draw.
const COLOUR: [f32; 3] = [0.022, 0.107, 0.179];
/// How deep it is and how far down one sees: a third of its bed shows.
const DEPTH: f32 = 4.0;
const CLARITY: f32 = 11.0;

/// Every rectangle of `placed`, each a pool.
pub(crate) fn pools(placed: &[Placed]) -> Vec<Pool> {
    placed
        .iter()
        .map(|sheet| Pool {
            colour: COLOUR,
            light: Vec::new(),
            clarity: CLARITY,
            ripples: 0.5,
            shine: 0.1,
            waves: [0.0; 2],
            shore: [1.0, 0.25],
            corners: sheet.ring().map(|[x, y, z]| [x, y, z, DEPTH, UNKNOWN]).to_vec(),
            triangles: vec![[0, 1, 2], [0, 2, 3]],
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use level_picture::dress::Dressing;

    use super::*;

    #[test]
    fn a_placed_rectangle_is_a_flat_pool_the_picture_can_draw() {
        let sheet = Placed { id: "pond".into(), rect: [1.0, 2.0, 5.0, 8.0], height: 3.0, look: "plain".into() };
        let water = pools(&[sheet]);
        assert!(water[0].corners.iter().all(|c| c[2] == 3.0));
        assert_eq!(water[0].triangles.len(), 2);
        Dressing { water, ..Dressing::default() }.check().unwrap();
    }
}
