//! A first-person object part and what the first-person light draw takes
//! (docs/graphics/e3-lighting.md, "The flashlight and the first-person
//! pass"): each light's layers 12 and 13 over the first-person view's
//! object parts, posed by their node rows.

use frame_scene::Row;

use super::ChosenLight;

/// One object part of the first-person view: the model (the
/// first-person mode datum), its section and part, the shader its item
/// binds, and the node rows that pose it.
#[derive(Clone, Debug, PartialEq)]
pub struct FirstPersonPart {
    pub model: u32,
    pub section: u16,
    pub part: u8,
    pub shader: u32,
    pub rows: Vec<Row>,
}

/// Each light's layers 12 and 13 over `parts`, in the order given, at the
/// view whose target is `view_target`.
pub struct FirstPersonDraw<'a> {
    pub lights: &'a [ChosenLight],
    pub parts: &'a [FirstPersonPart],
    pub view_target: [u32; 8],
}
