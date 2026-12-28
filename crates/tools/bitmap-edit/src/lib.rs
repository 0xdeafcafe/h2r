//! The picture document and the canvas of h2studio
//! (docs/tools/mesh-edit/modeling.md, "Texture editing").
//! It knows nothing of Halo formats: `studio` decodes a bitmap's images into
//! [`Canvas`]es, performs [`BitmapOp`]s on
//! a [`Bitmap`] and (a later slice) encodes the changed tiles back.
//!
//! # The model
//!
//! - A **canvas** is one RGBA8 image in tiles of 256 pixels, each an
//!   `Arc`. Cloning it clones the tile table, so an undo snapshot shares
//!   every tile an edit did not write; [`Canvas::changed_tiles`] is a
//!   pointer comparison.
//! - A **bitmap** holds a layer per image face or depth slice at mip 0
//!   ([`LayerId`]), each beside the canvas it was opened with, so what
//!   has been edited is the tiles that differ.
//! - **Edits** are [`BitmapOp`] values (paint, clone, fill, adjust,
//!   import, channel copy and the turns), one undo step each, all or
//!   nothing. A drag is [`Bitmap::begin_stroke`],
//!   [`Bitmap::stroke_to`] and [`Bitmap::end_stroke`] (or
//!   [`Bitmap::begin_clone`] for a clone stroke): many touched
//!   rectangles, one undo step.
//! - **Clone** reads the layer as it was when the stroke began, at the
//!   offset from the source point to the stroke's first stamp.
//! - **Turns** ([`Turn`]) move the pixels of a rectangle by a flip or a
//!   quarter turn without resampling; a quarter turn needs a square.
//! - **The selection** moves or copies its pixels within a layer
//!   ([`BitmapOp::Move`]); a copied block pastes as an
//!   [`BitmapOp::Import`] of the part that lands ([`paste`]).
//! - **Preview.** [`Bitmap::preview`] performs a one-shot op on a copy of
//!   its layer (sharing the untouched tiles), for the window's live
//!   preview of an adjustment; nothing is recorded.
//! - **View** ([`View`], [`mip`], [`seams`]): a channel, a mip of the
//!   chain and the tiled preview's wrap, for the canvas; nothing edits.
//! - **Dirty rectangles.** Every edit, undo and redo adds the pixels it
//!   touched to a per-layer log ([`Bitmap::take_dirty`]) and reports them
//!   as [`Applied`] with the tiles they overlap. The live preview uploads
//!   those rectangles, and the encoder (a later slice) re-encodes only
//!   those tiles' blocks and their mips.
//! - The **document** ([`Document`]) is a picture made of layers: pixels,
//!   groups and adjustments with an opacity and a [`BlendMode`], over the
//!   same shared tiles. A layer of it is a [`Node`], known by its
//!   [`NodeId`]; a [`Layer`] is an image of a bitmap tag.
//! - **Colour** is sRGB bytes with straight alpha; brush blends and
//!   resampling are done in linear light. A document blends its layers in
//!   the encoded values, as Photoshop CS4 does.
//!
//! No files, no threads, no clock and no native library: the crate builds
//! for `wasm32-unknown-unknown`, and the same edits make the same pixels in
//! every run.

mod adjust;
mod adjustment;
mod bitmap;
mod blend;
mod brush;
mod canvas;
pub mod carry;
mod color;
pub mod develop;
mod document;
mod engine;
mod error;
mod fill;
mod foreign;
mod gradient;
mod heal;
mod mask;
mod masking;
mod mesh;
mod pad;
mod painting;
mod png_io;
mod recolour;
mod rect;
mod relief;
mod resample;
mod select;
mod selection;
mod text;
mod tiles;
mod transform;
pub mod density;
pub mod unwrap;
mod view;
mod warp;

pub use adjust::{Adjust, MAX_RADIUS, apply as apply_adjust, box_blur};
pub use adjustment::{Adjustment, Curve, Level, MAX_CURVE_POINTS, Prepared, Spline};
pub use bitmap::{Applied, Bitmap, BitmapOp, Dirty, Layer, LayerId, UNDO_LIMIT, paint_canvas};
pub use blend::{BlendMode, composite as composite_pixel};
pub use brush::{Brush, Falloff, Stroke, paint, stamp, stamp_with};
pub use canvas::{Canvas, MAX_SIZE, TILE, check_size};
pub use color::{Channels, blend, replace, to_linear, to_srgb};
pub use document::{
    Change, Content, Document, Group, HISTORY_LIMIT, LayerMask, Node, NodeId, Place, StepKind,
};
pub use engine::{Across, BrushStroke, Build, PaintBrush, Pressure, Sample, Tip};
pub use error::Error;
pub use fill::{fill_rect, flood};
pub use foreign::decode_picture;
pub use gradient::{Gradient, GradientKind, Stop};
pub use mask::{Combine, MAX_FEATHER, MAX_GROW, Mask};
pub use masking::MaskStart;
pub use mesh::{Around, BandLine, Banded, MeshFace, MeshHit, MeshMap, Stripe, WRAP_DEGREES};
pub use pad::{MAX_PAD, spread_colour};
pub use painting::{Bucket, CopyFrom, Ink, Paint, Target};
pub use png_io::{decode_png, encode_png};
pub use recolour::{Known, MAX_STOPS, Ramp, Recolour, Tint, mean_colour};
pub use rect::Rect;
pub use relief::{bumps_of, is_grey};
pub use resample::{resample, resample_part};
pub use select::{crop, move_pixels, paste, place};
pub use selection::{Select, ellipse, lasso, rectangle, wand};
pub use text::{Align, Glyph, GlyphSource, Text};
pub use transform::{Channel, Turn, copy_channel, turn};
pub use view::{Seams, View, mip, mip_levels, seams, tiled_pixel, wrap};
pub use warp::Warp;
