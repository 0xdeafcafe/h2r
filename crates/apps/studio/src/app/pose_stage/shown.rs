//! What drew the picture of a posed character, and what stands behind him in
//! it: the part of the stage h2studio and the page in a browser share.

use scenario_edit::geometry::Camera;

use crate::app::anim::PoseModel;
use crate::app::picture_lacks::Lack;
use crate::app::pose_backdrop_gpu::{Scene, soles, stage_view};
use crate::app::stage_light::Rig;

/// Which renderer drew the stage's picture: what `pose.render` answers as
/// `quality`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    /// The game's own object draw.
    Game,
    /// The native preview: base maps and one key light.
    Preview,
}

impl Quality {
    pub fn name(self) -> &'static str {
        match self {
            Quality::Game => "game",
            Quality::Preview => "preview",
        }
    }
}

/// What drew the page's stage last: what its renderer's chip says, and
/// what the page's shots wait on.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Shown {
    /// Nothing drawn yet.
    #[default]
    None,
    /// The game's renderer, and the parts not as in the game, each named.
    Game(Vec<Lack>),
    /// The preview while the game's renderer loads the character or
    /// compiles its pipelines.
    Loading,
    /// The preview, and why the game's renderer cannot draw the character.
    Preview(String),
}

impl Shown {
    /// The quality the picture is in; `None` before the first.
    pub fn quality(&self) -> Option<Quality> {
        match self {
            Shown::None => None,
            Shown::Game(_) => Some(Quality::Game),
            Shown::Loading | Shown::Preview(_) => Some(Quality::Preview),
        }
    }
}

/// What the backdrop pass needs of a picture of `model` at `camera` lit by
/// `light`: the frame's view, the posed bounds and the key's way.
pub(crate) fn backdrop_scene(camera: &Camera, size: [u32; 2], model: &PoseModel, light: &Rig) -> Scene {
    let nodes: Vec<[f32; 3]> = model.nodes.iter().map(|n| n.position).collect();
    Scene { view: stage_view(camera, size), bounds: model.bounds, key: light.main_toward(camera), soles: soles(&nodes, model.bounds), floor: None }
}
