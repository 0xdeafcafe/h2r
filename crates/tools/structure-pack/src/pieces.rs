//! A structure split into the pieces the building tool builds with: its
//! walls, floors, roofs and the rest, each with its role
//! (docs/tools/building-kit/building-pieces.md, "Pieces").

use building_kit::{Library, Opening, Settings, Structure, Style};

use crate::level::Level;
use crate::take::Taken;

/// A doorway this far outside is still the structure's.
const PAST: f32 = 0.1;

/// The pieces of a structure. A piece's `source` is a face of `taken`.
pub fn pieces(level: &Level, taken: &Taken) -> building_kit::Result<Library> {
    let within = |o: &&Opening| {
        o.points.iter().all(|p| {
            (0..3).all(|k| p[k] >= taken.bounds[0][k] - PAST && p[k] <= taken.bounds[1][k] + PAST)
        })
    };
    let structure = Structure {
        level: level.structure.level.clone(),
        bsp: level.structure.bsp,
        materials: level.structure.materials.clone(),
        faces: taken.faces.iter().map(|f| f.face).collect(),
        openings: level
            .structure
            .openings
            .iter()
            .filter(within)
            .cloned()
            .collect(),
        times: Default::default(),
    };
    // All of the structure, whoever made it: a level can be of a style that
    // leaves some of its materials to another.
    let name = level.structure.level.as_str();
    let style = Style::new(name, name, &[name], &[]);
    Library::read(&style, &[structure], &Settings::default())
}

/// How many faces of `taken` are in no piece: plants, cracks and patches too
/// small to use.
pub fn loose(library: &Library, taken: &Taken) -> usize {
    let mut used = vec![false; taken.faces.len()];
    for f in library.pieces.iter().flat_map(|p| &p.faces) {
        if let Some(used) = used.get_mut(f.source as usize) {
            *used = true;
        }
    }
    used.iter().filter(|used| !**used).count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{GROUND, STONE, Sketch, recipe};
    use crate::matter::Words;
    use crate::recipe::Volume;
    use crate::take::take;

    #[test]
    fn a_structure_splits_into_pieces_of_its_own_faces() {
        let mut s = Sketch::new();
        s.cuboid([0.0; 3], [8.0, 6.0, 4.0], STONE);
        s.ground([-20.0, -20.0], [20.0, 20.0], 0.0);
        s.cuboid([30.0, 0.0, 0.0], [38.0, 6.0, 4.0], STONE);
        let level = s.level();
        let recipe = recipe(vec![Volume::Prism {
            prism: vec![[-1.0, -1.0], [9.0, -1.0], [9.0, 7.0], [-1.0, 7.0]],
            from: -1.0,
            to: 9.0,
        }]);
        let taken = take(&level, &recipe, &Words::default());
        assert!(taken.faces.iter().all(|f| f.face.material != GROUND));
        let library = pieces(&level, &taken).unwrap();
        assert!(!library.pieces.is_empty());
        let mut faces = library.pieces.iter().flat_map(|p| &p.faces);
        assert!(faces.all(|f| (f.source as usize) < taken.faces.len()));
        assert_eq!(loose(&library, &taken), 0);
    }
}
