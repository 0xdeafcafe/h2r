//! Where the sky is looked at from (docs/apps/studio/sky-weather.md, "The bar
//! over the picture"): from the level, as a player has it over them, or from
//! outside, with the level small under it. Going out keeps where the picture
//! was, and coming back puts it there again.

use scenario_edit::BlockKind;
use scenario_edit::geometry::{Bounds, Camera, Vec3};

use super::App;

/// How high over a player start a look from the level is, in world units.
const EYES: f32 = 0.6;
/// How far up it looks, in radians.
const UP: f32 = 0.45;
/// How far down the look from outside is, in radians: low, for the sky over
/// the level to be in it.
const DOWN: f32 = 0.17;
/// How much of the picture the level takes from outside, across and up.
const FILL: [f32; 2] = [0.9, 0.5];

pub(crate) const NO_LEVEL: &str = "Open a level first";
pub(crate) const NO_START: &str = "The level has no player start to look up from";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    Level,
    Outside,
}

impl From {
    pub const ALL: [From; 2] = [From::Level, From::Outside];

    pub fn name(self) -> &'static str {
        match self {
            From::Level => "From the level",
            From::Outside => "From outside",
        }
    }

    /// The agent API's name of it.
    pub fn id(self) -> &'static str {
        match self {
            From::Level => "level",
            From::Outside => "outside",
        }
    }
}

/// What is kept of the open level for it.
#[derive(Debug, Default)]
pub struct Kept {
    /// The level and the revision of its ground the box is of.
    of: Option<(Option<String>, u64)>,
    bounds: Option<Bounds>,
    /// Where the picture was before it went out.
    inside: Option<Camera>,
}

fn holds(bounds: &Bounds, p: Vec3) -> bool {
    (0..3).all(|i| (bounds.min[i]..=bounds.max[i]).contains(&p[i]))
}

/// Up into the sky from a player who stands at `at` and faces `forward`.
fn from_start(at: Vec3, forward: Vec3, was: Camera) -> Camera {
    let yaw = (-forward[1]).atan2(-forward[0]);
    let to = Camera { yaw, pitch: -UP, distance: 10.0, exact: None, ortho: None, ..was };
    let (eye, way) = ([at[0], at[1], at[2] + EYES], to.forward());
    Camera { target: std::array::from_fn(|i| eye[i] + way[i] * to.distance), ..to }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The box the level is in, found again when its ground is another.
    fn sky_level_box(&mut self) -> Option<Bounds> {
        if !self.session.is_open() {
            return None;
        }
        let now = (self.loaded_map().map(str::to_owned), self.session.world_rev());
        if self.sky_list.from.of.as_ref() != Some(&now) {
            let same = self.sky_list.from.of.as_ref().is_some_and(|had| had.0 == now.0);
            let bounds = self.session.play_bounds();
            let inside = self.sky_list.from.inside.filter(|_| same);
            self.sky_list.from = Kept { of: Some(now), bounds: (!bounds.is_empty()).then_some(bounds), inside };
        }
        self.sky_list.from.bounds
    }

    /// Where the picture is looked at from now. None with no level.
    pub fn sky_from(&mut self) -> Option<From> {
        let bounds = self.sky_level_box()?;
        Some(if holds(&bounds, self.session.camera().eye()) { From::Level } else { From::Outside })
    }

    /// Why the sky cannot be looked at from there.
    pub fn sky_from_off(&mut self, from: From) -> Option<&'static str> {
        if self.sky_level_box().is_none() {
            return Some(NO_LEVEL);
        }
        let nowhere = from == From::Level && self.sky_list.from.inside.is_none() && self.sky_start().is_none();
        (nowhere && self.sky_from() != Some(from)).then_some(NO_START)
    }

    fn sky_start(&self) -> Option<(Vec3, Vec3)> {
        self.session.markers().iter().find(|m| m.block == BlockKind::StartingLocations).map(|m| (m.position, m.axes[0]))
    }

    /// Looks at the sky from there. Where the picture is already so, it stays.
    pub fn sky_look_from(&mut self, from: From) -> Result<(), &'static str> {
        if let Some(why) = self.sky_from_off(from) {
            return Err(why);
        }
        if self.sky_from() == Some(from) {
            return Ok(());
        }
        let was = *self.session.camera();
        let bounds = self.sky_level_box().ok_or(NO_LEVEL)?;
        let to = match from {
            From::Outside => {
                self.sky_list.from.inside = Some(was);
                let aspect = self.frame.picture_aspect.unwrap_or(1.4).clamp(0.4, 4.0);
                Camera::fit_view(&bounds, aspect, was.yaw, DOWN, FILL)
            }
            From::Level => match (self.sky_list.from.inside.take(), self.sky_start()) {
                (Some(inside), _) => inside,
                (None, Some((at, forward))) => from_start(at, forward, was),
                (None, None) => return Err(NO_START),
            },
        };
        *self.session.camera_mut() = to;
        // The level's opening camera does not take it back.
        (self.frame.level_framed, self.frame.level_fit) = (true, None);
        #[cfg(feature = "native")]
        {
            self.pairing.flight = None;
        }
        self.apply_camera_lens();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use scenario_edit::fixture;
    use scenario_edit::geometry::Tri;

    use super::super::level_file::tests::Temp;
    use super::*;

    fn near(a: Vec3, b: Vec3) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < 1e-3)
    }

    #[test]
    fn a_player_looks_up_the_way_they_face() {
        let cam = from_start([10.0, 20.0, 3.0], [0.0, 1.0, 0.0], Camera::default());
        assert!(near(cam.eye(), [10.0, 20.0, 3.0 + EYES]), "{:?}", cam.eye());
        let way = cam.forward();
        assert!(way[0].abs() < 1e-3 && way[1] > 0.8 && way[2] > 0.3, "{way:?}");
    }

    #[test]
    fn going_out_and_back_is_where_it_was() {
        let t = Temp::with("sky-from", &fixture::fixture_with_spare(*b"DECR"));
        let mut app = t.open();
        let corners = [[-20.0, -20.0, 0.0], [20.0, -20.0, 0.0], [20.0, 20.0, 10.0]];
        app.session.set_world_for_tests(vec![Tri { p: corners, n: [0.0, 0.0, 1.0] }]);
        app.sky_list.from = Kept::default();
        let bounds = app.sky_level_box().expect("a level");
        let eye: Vec3 = std::array::from_fn(|i| (bounds.min[i] + bounds.max[i]) * 0.5);
        let inside = Camera { distance: 0.01, target: eye, exact: None, ortho: None, ..Camera::default() };
        *app.session.camera_mut() = inside;
        assert_eq!(app.sky_from(), Some(From::Level));
        app.sky_look_from(From::Outside).unwrap();
        assert_eq!(app.sky_from(), Some(From::Outside));
        app.sky_look_from(From::Level).unwrap();
        assert!(near(app.session.camera().eye(), inside.eye()));
        assert_eq!(app.sky_from(), Some(From::Level));
    }
}
