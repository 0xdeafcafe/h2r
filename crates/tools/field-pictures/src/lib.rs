//! What a tag's numbers mean as a picture
//! (docs/apps/studio/field-pictures.md).
//!
//! [`meaning`] says which of the eight kinds a field is, by its type, its
//! unit and its name. The other modules are the maths of the pictures: what
//! a handle at a place stands for, and the words under it. Nothing here
//! draws, and a field whose name says nothing has no picture.

pub mod bars;
pub mod cone;
pub mod meaning;
pub mod shares;
pub mod solid;
pub mod times;

pub use meaning::{Kind, Number, Unit, centres, meaning, on_the_model, other_end};
