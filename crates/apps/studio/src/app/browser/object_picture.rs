//! An object as the game's renderer draws it, by the native build's names
//! (`app/object_picture.rs`). The page has neither the renderer's object
//! stage nor the models, so every object is refused.

use dear_imgui_rs::TextureId;
use map::TagId;
use scenario_edit::geometry::Camera;

use super::App;
use super::art::NO_MODELS;
use crate::viewport::Gpu;

/// Where the object asked for is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stands<'a> {
    Reading,
    /// It is drawn. `fresh` when that is with its newest edits.
    Ready { fresh: bool },
    /// Why it is not drawn.
    Refused(&'a str),
}

/// How the picture is taken.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shot {
    pub camera: Camera,
    pub size: [u32; 2],
    pub seconds: f64,
    pub flat: bool,
    pub background: [f64; 3],
}

#[derive(Default)]
pub(crate) struct ObjectPicture;

impl ObjectPicture {
    pub(crate) fn follow(&mut self, _app: &App, _object: TagId, _ctx: Option<&gfx::GfxContext>) -> Stands<'_> {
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

    pub(crate) fn draw(&mut self, _app: &App, _gpu: &mut Gpu<'_>, _shot: Shot) -> Option<TextureId> {
        None
    }
}
