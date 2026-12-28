//! The block-out on the other half of a mirrored ground
//! (docs/apps/studio/ground.md, "Mirror").

use std::collections::BTreeSet;

use blockout_build::{Brush, Document};
use forge_shapes::Shape;
use ground_edit::cave::partner;
use scenario_edit::Across;
use scenario_edit::halves::Side;

use super::{Count, Went, fine, free_id, stood, turned};
use crate::app::App;

/// The longest name a brush has.
const NAME: usize = 31;

/// How long and wide it is, in world units.
fn plan_of(b: &Brush) -> [f32; 2] {
    [0, 1].map(|a| f32::from(b.size[a]) / 100.0)
}

/// The middle of its plan, which it is turned about.
fn middle(b: &Brush) -> [f32; 2] {
    let size = plan_of(b);
    [0, 1].map(|a| b.at[a] + size[a] / 2.0)
}

fn corners(b: &Brush) -> [[f32; 2]; 4] {
    let ([x, y], [i, j]) = (middle(b), plan_of(b).map(|v| v / 2.0));
    let (s, c) = b.yaw.to_radians().sin_cos();
    [[-i, -j], [i, -j], [i, j], [-i, j]].map(|[u, v]| [x + u * c - v * s, y + u * s + v * c])
}

/// `b` on the other half. Every shape that is built is the same on both sides
/// of its own length but the wedge, which in a mirror lies along its other
/// side. A rock is turned as it stands, for no shape is its mirror's.
fn copy(b: &Brush, id: String, across: &Across<'_>) -> Brush {
    let [x, y] = middle(b);
    let [x, y, z] = stood(across, [x, y, b.at[2]]);
    let (mut size, mut yaw) = (b.size, turned(across, b.yaw));
    if b.shape == Shape::Wedge && !across.plane.turned() {
        size.swap(0, 1);
        yaw = (yaw + 90.0).rem_euclid(360.0);
    }
    let at = [x - f32::from(size[0]) / 200.0, y - f32::from(size[1]) / 200.0].map(fine);
    Brush { id, size, yaw, at: [at[0], at[1], z], group: b.group.as_deref().map(partner), ..b.clone() }
}

/// `doc` with the brushes of one half in place of the other's. Each copy comes
/// right after its own brush: a cut takes from those before it.
fn mirrored(doc: &Document, across: &Across<'_>) -> (Document, Count) {
    let sides: Vec<Side> = doc.brushes.iter().map(|b| across.covers(&corners(b))).collect();
    let of = |side: Side| sides.iter().filter(|s| **s == side).count();
    let left = || doc.brushes.iter().zip(&sides).filter(|(_, side)| **side != Side::Gone);
    let mut taken: BTreeSet<String> = left().map(|(b, _)| b.id.clone()).collect();
    let mut brushes = Vec::new();
    for (b, side) in left() {
        brushes.push(b.clone());
        if *side == Side::Copied {
            let id = free_id(&b.id, NAME, |id| taken.contains(id));
            taken.insert(id.clone());
            brushes.push(copy(b, id, across));
        }
    }
    (Document { brushes, ..doc.clone() }, Count { copied: of(Side::Copied), taken: of(Side::Gone) })
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The open map's block-out. The document this left, when it is another
    /// one than there was.
    pub(super) fn brushes_over(&mut self, across: &Across<'_>, went: &mut Went) -> Option<Box<Document>> {
        // A level that is no map made here has none.
        let map = self.opened_package()?;
        let sources = content::store::maps_dir(&self.data_root()).join(map).join("sources").join(map);
        if !sources.join(starter_map::BLOCKOUT_FILE).is_file() {
            return None;
        }
        if let Err(why) = self.terrain_see_plates() {
            went.stays.push(format!("the block-out stays as it was: {why}"));
            return None;
        }
        let doc = self.blockout.doc()?;
        let (next, count) = mirrored(doc, across);
        let changes = next != *doc;
        if changes {
            let made = next.check().map_err(|e| e.to_string());
            let made = made.and_then(|()| self.blockout.commit(&self.tool_store(), next, "mirror".into()));
            if let Err(why) = made {
                went.stays.push(format!("the block-out stays as it was: {why}"));
                return None;
            }
        }
        went.brushes += count;
        self.blockout.doc().filter(|_| changes).cloned().map(Box::new)
    }
}

#[cfg(test)]
mod tests {
    use scenario_edit::halves::HalfPlane;

    use super::*;

    fn level(_: [f32; 2]) -> Option<f32> {
        Some(0.0)
    }

    /// Keeps what is east of x = 0.
    fn east(turned: bool) -> Across<'static> {
        Across { plane: HalfPlane::new([[0.0, 20.0], [0.0, -20.0]], turned).unwrap(), ground: &level }
    }

    fn brush(id: &str, shape: &str, size: [u16; 3], at: [f32; 3]) -> String {
        format!("  - {{ id: {id}, shape: {shape}, size: {size:?}, at: {at:?} }}\n")
    }

    fn doc(brushes: &[String]) -> Document {
        Document::parse(&format!("map: yard\nbrushes:\n{}", brushes.concat())).unwrap()
    }

    fn ids(doc: &Document) -> Vec<&str> {
        doc.brushes.iter().map(|b| b.id.as_str()).collect()
    }

    #[test]
    fn brushes_stand_on_both_halves_and_a_floor_over_the_line_stays() {
        let all = doc(&[
            brush("floor", "floor_plate", [2048, 2048, 16], [-10.24, -10.24, -0.16]),
            brush("old", "block", [100, 100, 100], [-9.0, 0.0, 0.0]),
            brush("house", "block", [400, 200, 300], [6.0, 3.0, 0.0]),
            brush("door", "block", [100, 200, 200], [6.0, 3.0, 0.0]),
        ]);
        let (once, count) = mirrored(&all, &east(false));
        assert_eq!((ids(&once), count), (vec!["floor", "house", "house-b", "door", "door-b"], Count { copied: 2, taken: 1 }));
        let house = once.brush("house-b").unwrap();
        assert_eq!((house.at, house.yaw, house.size), ([-10.0, 3.0, 0.0], 180.0, [400, 200, 300]));
        assert_eq!(mirrored(&once, &east(false)).0, once, "once more changes nothing");
    }

    #[test]
    fn a_wedge_is_the_other_way_round_in_a_mirror() {
        // Its right angle is at its low y, at the end of its length.
        let all = doc(&[brush("w", "wedge", [400, 200, 100], [6.0, 3.0, 0.0])]);
        let right = |b: &Brush| corners(b)[1].map(fine);
        assert_eq!(right(&all.brushes[0]), [10.0, 3.0]);
        let (there, _) = mirrored(&all, &east(false));
        let b = &there.brushes[1];
        assert_eq!((b.size, right(b)), ([200, 400, 100], [-10.0, 3.0]));
        let (there, _) = mirrored(&all, &east(true));
        assert_eq!((there.brushes[1].size, right(&there.brushes[1])), ([400, 200, 100], [-10.0, -3.0]));
    }
}
