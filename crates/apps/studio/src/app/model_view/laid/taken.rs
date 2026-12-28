//! What else of a model lies on the pictures one of its materials wears: the
//! faces of its other materials, and those of versions that are not shown.
//! Their paint is never painted over (`wrap_paint.rs`), so no piece is laid
//! where they lie (docs/apps/studio/design/model.md, "Wrap").

use std::collections::{HashMap, HashSet};

use scenario_edit::native_view::preview::Piece;

use super::pieces::cells;
use super::{FAR, Made, Tile, triangles};

/// Where the triangles of `all` lie on the pictures `material` wears, by
/// the cells of [`cells`]. Each comes with its material, and its corners as
/// the mesh has them. A picture that repeats over `material` is not painted,
/// so nothing is in the way on it.
pub(in crate::app::model_view) fn lain_on(made: &[Made], material: u16, all: impl IntoIterator<Item = (u16, [[f32; 2]; 3])>) -> HashSet<u32> {
    let ours = made.iter().filter(|m| m.material == material).flat_map(|m| &m.sheets);
    let ours: HashSet<_> = ours.filter(|s| s.tile.unwrap_or_default().times == [1.0; 2]).map(|s| (s.bitmap, s.image)).collect();
    let mut ways: HashMap<u16, Vec<Tile>> = HashMap::new();
    for (m, sheet) in made.iter().flat_map(|m| m.sheets.iter().map(move |s| (m.material, s))) {
        let (tile, of) = (sheet.tile.unwrap_or_default(), ways.entry(m).or_default());
        if ours.contains(&(sheet.bitmap, sheet.image)) && !of.contains(&tile) {
            of.push(tile);
        }
    }
    let mut out = HashSet::new();
    for (m, corners) in all {
        for tile in ways.get(&m).into_iter().flatten() {
            let uv = corners.map(|p| tile.at(p));
            if uv != [uv[0]; 3] && uv.iter().flatten().all(|v| v.abs() <= FAR) {
                cells(&uv, &mut out);
            }
        }
    }
    out
}

/// The same of the other materials `piece` is drawn with, which `made` are.
pub fn others(piece: &Piece, made: &[Made], material: u16) -> HashSet<u32> {
    let vertices = &piece.model.model.vertices;
    let lies = |t: [u32; 3]| {
        let [a, b, c] = t.map(|i| vertices.get(i as usize).map(|v| v.uv));
        Some([a?, b?, c?])
    };
    let all = triangles(piece).into_iter().filter(|(.., m)| *m != material);
    lain_on(made, material, all.filter_map(|(_, t, m)| Some((m, lies(t)?))))
}
