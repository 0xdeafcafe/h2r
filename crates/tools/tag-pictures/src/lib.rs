//! Small pictures of a map's own things, drawn on the CPU: a bitmap's image,
//! a model at rest in Studio light, and the game's own picture for each kind
//! of thing somebody makes. Studio's workers draw them from the person's disc
//! and keep them, and so does the page's (docs/apps/studio-web/web-editor.md,
//! "The game's pictures"). Nothing here has a renderer or a window.

pub mod art;
pub mod ask;
mod bitmap;
pub mod draw;
pub mod framing;
pub mod light;
mod model;
pub mod raster;

pub use bitmap::{bitmap_picture, bitmap_picture_in};
pub use model::scene_model;

/// Goes up when a picture of the same thing comes out another way.
pub const RULES: u32 = 1;

/// A picture as RGBA, top row first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The kinds of tag that are drawn as a model: a model, and an object.
pub const MODELS: [&[u8; 4]; 14] =
    [b"mode", b"hlmt", b"weap", b"vehi", b"bipd", b"scen", b"eqip", b"proj", b"bloc", b"mach", b"ctrl", b"crea", b"lifi", b"ssce"];
