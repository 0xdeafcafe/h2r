//! Where the top of a mist meets the level, for the line the Fog tool draws
//! there (docs/apps/studio/design/fog.md, "Handles in the picture"): the
//! ground and the walls go through its height in it. What is behind something
//! is left out.

use std::sync::Arc;

use ::content::fog_doc::{Floors, Shape};
use scenario_edit::geometry::Vec3;

use super::App;

/// The nearest of the line's pieces are drawn, so many of them.
const PIECES: usize = 1200;
/// What a piece lies on does not hide it, this near to it.
const ON: f32 = 0.15;

pub(crate) type Piece = [Vec3; 2];

/// The height a mist goes up to, and the sides it has.
#[derive(Clone, Debug, PartialEq)]
struct Top {
    z: f32,
    within: Option<Shape>,
}

/// The line, kept while the mist, the level and the eye are where they were.
#[derive(Debug, Default)]
pub(super) struct Shore {
    /// Which triangles `floors` is of: where they are kept and how many.
    of: Option<(usize, usize)>,
    floors: Floors,
    top: Option<Top>,
    all: Vec<Piece>,
    eye: Option<Vec3>,
    seen: Arc<Vec<Piece>>,
}

fn middle([a, b]: &Piece) -> Vec3 {
    std::array::from_fn(|k| (a[k] + b[k]) * 0.5)
}

fn far(a: Vec3, b: Vec3) -> f32 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt()
}

/// The nearest of `all` that nothing hides from `eye`.
fn seen(floors: &Floors, all: &[Piece], eye: Vec3) -> Vec<Piece> {
    let mut near: Vec<(f32, Piece)> = all.iter().map(|piece| (far(middle(piece), eye), *piece)).collect();
    if near.len() > PIECES {
        near.select_nth_unstable_by(PIECES, |a, b| a.0.total_cmp(&b.0));
        near.truncate(PIECES);
    }
    let shows = |(off, piece): &(f32, Piece)| {
        let at = middle(piece);
        let short = 1.0 - ON / off.max(ON);
        !floors.between(eye, std::array::from_fn(|k| eye[k] + (at[k] - eye[k]) * short))
    };
    near.into_iter().filter(shows).map(|(_, piece)| piece).collect()
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The top the line is of: the picked mist's, or the whole level's. One
    /// that goes up and down with the ground meets it nowhere.
    fn mist_top(&self) -> Option<Top> {
        if let Some(place) = self.placed_mist() {
            let level = !place.hidden && place.ground.is_none() && self.mist_off().is_none();
            return level.then(|| Top { z: place.heights(self.mist_hour())[1], within: Some(place.shape.clone()) });
        }
        self.mist_now().map(|mist| Top { z: mist.height, within: None })
    }

    /// The ground's triangles by where they are, of the level that is open.
    fn shore_floors(&mut self) -> &Floors {
        let world = self.session.world().0;
        let of = Some((world.as_ptr() as usize, world.len()));
        if self.fog.shore.of != of {
            let floors = Floors::of(world.iter().map(|t| t.p));
            self.fog.shore = Shore { of, floors, ..Shore::default() };
        }
        &self.fog.shore.floors
    }

    /// The line in which the mist's top meets the level, as far as `eye` sees
    /// it.
    pub(super) fn mist_shore(&mut self, eye: Vec3) -> Arc<Vec<Piece>> {
        let Some(top) = self.mist_top() else { return Arc::default() };
        self.shore_floors();
        let shore = &mut self.fog.shore;
        if shore.top.as_ref() != Some(&top) {
            shore.all = shore.floors.crossings(top.z);
            if let Some(shape) = &top.within {
                shore.all.retain(|piece| {
                    let [x, y, _] = middle(piece);
                    shape.depth([x, y]) >= 0.0
                });
            }
            (shore.top, shore.eye) = (Some(top), None);
        }
        if shore.eye != Some(eye) {
            (shore.eye, shore.seen) = (Some(eye), Arc::new(seen(&shore.floors, &shore.all, eye)));
        }
        shore.seen.clone()
    }

    /// The ground under a place of the map, nearest to a height.
    pub(super) fn mist_ground(&mut self, at: [f32; 2], near: f32) -> Option<f32> {
        let terrain = self.terrain.on_ground(at).map(|g| g[2]);
        terrain.or_else(|| self.shore_floors().at(at, near))
    }
}

#[cfg(test)]
mod tests {
    use ::content::fog_doc::Place;

    use super::super::level_file::tests::Temp;
    use super::super::mist_places::tests::pit;
    use super::super::world_tool::WorldTool;
    use super::*;

    fn long(line: &[Piece]) -> f32 {
        line.iter().map(|[a, b]| far(*a, *b)).sum()
    }

    #[test]
    fn a_pits_mist_ends_in_a_ring_and_only_what_is_seen_of_it_is_drawn() {
        let t = Temp::with("fog-shore", &scenario_edit::fixture::fixture_with_spare(*b"DECR"));
        let mut app = t.open();
        pit(&mut app);
        app.take_world_tool(WorldTool::Fog).unwrap();
        let shape = Shape::Rectangle { at: [0.0; 2], size: [16.0; 2], turn: 0.0 };
        app.mist_put(Place::new("mist-1", shape, -2.0, -1.0)).unwrap();
        app.fog.placing.pick(Some("mist-1".into()));
        // Where the pit is one up from its floor: 8 / sqrt(3) from its middle.
        let ring = std::f32::consts::TAU * 8.0 / 3.0_f32.sqrt();
        let above = app.mist_shore([0.0, 0.0, 40.0]);
        assert!((long(&above) - ring).abs() < ring * 0.1, "{} of {ring}", long(&above));
        assert!(above.iter().flatten().all(|p| p[2] == -1.0));
        // From outside the rim hides the near side.
        let part = long(&app.mist_shore([-20.0, 0.0, 6.0])) / long(&above);
        assert!((0.2..0.9).contains(&part), "{part}");
        assert!((app.mist_ground([0.0; 2], 0.0).unwrap() + 2.0).abs() < 0.05);
        app.fog.placing.pick(None);
        assert!(app.mist_shore([0.0, 0.0, 40.0]).is_empty(), "there is no mist over the level");
    }
}
