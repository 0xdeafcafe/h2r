//! An object as the game's renderer draws it, by the native build's names
//! (`app/object_picture.rs`). The page has neither the renderer's object
//! stage nor the models, so every object is refused.

use dear_imgui_rs::TextureId;
use map::TagId;
use scenario_edit::geometry::Camera;

use super::App;
use super::art::NO_MODELS;
use crate::viewport::Gpu;

/// Where the objects asked for are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stands<'a> {
    Reading,
    /// They are drawn. `fresh` when that is with their newest edits.
    Ready { fresh: bool },
    /// Why they are not drawn.
    Refused(&'a str),
}

/// One object of a picture.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Stood {
    pub object: TagId,
}

impl Stood {
    pub(crate) fn alone(object: TagId) -> Self {
        Self { object }
    }
}

/// The floor the objects of a picture stand on. A page asks for one alone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Floor {
    Under,
}


/// How the picture is taken.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shot {
    pub camera: Camera,
    pub size: [u32; 2],
    pub seconds: Option<f64>,
    pub flat: bool,
    pub background: [f64; 3],
    pub floor: Floor,
}

#[derive(Default)]
pub(crate) struct ObjectPicture;

impl ObjectPicture {
    pub(crate) fn follow(&mut self, _app: &mut App, _objects: &[TagId], _ctx: Option<&gfx::GfxContext>) -> Stands<'_> {
        Stands::Refused(NO_MODELS)
    }

    pub(crate) fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        None
    }

    pub(crate) fn left_out(&self) -> Vec<String> {
        Vec::new()
    }

    pub(crate) fn size(&self) -> Option<[u32; 2]> {
        None
    }

    pub(crate) fn draw(&mut self, _app: &mut App, _gpu: &mut Gpu<'_>, _shot: Shot, _stood: &[Stood]) -> Option<TextureId> {
        None
    }
}
