//! What a picture of objects is of and how it is taken, for the native build
//! and the browser's (`app::object_picture`).

use map::TagId;
use crate::app::pose_background::{Backdrop, Background};
use scenario_edit::geometry::Camera;
use scenario_edit::native_view::preview::{Matrix, Piece};

/// What a region of a model draws, by its name: a permutation, or nothing.
pub(crate) type Picks = Vec<(String, Option<String>)>;

/// A look an object is in, in place of its own.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Worn {
    pub picks: Picks,
    /// A section drawn where another is: the near one, and the copy of it
    /// that is seen from further away.
    pub far: Option<(usize, usize)>,
}

/// One object of a picture, in the space of the picture.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Stood {
    /// An object, or the model or the render model of one, which stands for
    /// the first object that has it, or for itself when none has.
    pub object: TagId,
    /// Its look; none is its own.
    pub wears: Option<Worn>,
    pub place: Matrix,
    /// Its pose, a matrix a node in its own space; none is at rest.
    pub nodes: Option<Vec<Matrix>>,
}

impl Stood {
    pub(crate) fn alone(object: TagId) -> Self {
        Self { object, wears: None, place: Matrix::IDENTITY, nodes: None }
    }

    /// The object of `piece`, in the look that was read of it.
    pub(crate) fn of(piece: &Piece) -> Self {
        let picks = picks_of(&piece.picked, &piece.left_off);
        let wears = (!picks.is_empty()).then_some(Worn { picks, far: None });
        Self { wears, ..Self::alone(piece.model.object) }
    }
}

/// The picks of a look that draws `picked` and hides `left_off`. A region
/// or a permutation with no name draws as it does by itself.
pub(super) fn picks_of(picked: &[(String, String)], left_off: &[String]) -> Picks {
    let named = picked.iter().filter(|(region, name)| !region.is_empty() && !name.is_empty());
    let drawn = named.map(|(region, name)| (region.clone(), Some(name.clone())));
    drawn.chain(left_off.iter().map(|region| (region.clone(), None))).collect()
}

/// The floor the objects of a picture stand on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Floor {
    /// Under the first of them.
    Under,
    /// A floor at the foot of the visible posed mesh.
    Fitted(([f32; 3], [f32; 3])),
    /// None: they are in a hand, or one part of many.
    None,
}

/// How the picture is taken.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shot {
    pub camera: Camera,
    pub size: [u32; 2],
    /// Where the clock of what moves in their materials stands; none is the
    /// one the pictures share (`app::object_clock`).
    pub seconds: Option<f64>,
    /// By their colours alone, with what shines by itself.
    pub flat: bool,
    /// Behind them, as the screen shows it.
    pub background: [f64; 3],
    pub floor: Floor,
    /// The common asset backdrop, or the calling tool's own scene.
    pub backdrop: Option<Backdrop>,
}

impl Shot {
    pub(crate) fn behind(self) -> Background {
        match self.backdrop {
            Some(Backdrop::Grid) => Background::grid(),
            Some(Backdrop::Level) => Background { kind: crate::app::pose_background::Kind::Level, ..Background::default() },
            _ => Background::colour(self.background.map(|v| v as f32)),
        }
    }

    pub(crate) fn bounds(self, rest: Option<([f32; 3], [f32; 3])>) -> Option<([f32; 3], [f32; 3])> {
        match self.floor {
            Floor::Fitted(bounds) => Some(bounds),
            Floor::Under => rest,
            Floor::None => None,
        }
    }
}

/// The model of `geometry` in `wears`. The copy that is seen from further
/// away is laid where the near one is.
pub(super) fn dressed(geometry: &mut tags::model::RenderModelGeometry, wears: &Worn) -> Result<native_render::model_load::DefaultModel, String> {
    let sections = geometry.sections.len();
    let Some((near, far)) = wears.far.filter(|&(near, far)| near < sections && far < sections) else {
        return scenario_edit::native_view::preview::picked_model(geometry, &wears.picks);
    };
    geometry.sections.swap(near, far);
    let built = scenario_edit::native_view::preview::picked_model(geometry, &wears.picks);
    geometry.sections.swap(near, far);
    let mut built = built?;
    built.sections.iter_mut().filter(|section| **section == near).for_each(|section| *section = far);
    Ok(built)
}
