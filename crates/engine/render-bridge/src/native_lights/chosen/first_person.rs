//! A first-person object part, which a light's layers 12 and 13 draw over,
//! posed by its node rows.

/// One object part of the first-person view: the model (the
/// first-person mode datum), its section and part, the shader its item
/// binds, and the node rows that pose it.
#[derive(Clone, Debug, PartialEq)]
pub struct FirstPersonPart {
    pub model: u32,
    pub section: u16,
    pub part: u8,
    pub shader: u32,
    /// The part's world-space palette in the sealed frame.
    pub rows: std::ops::Range<u32>,
    /// With visible subparts, the spans of source indices the emitter
    /// submits for them (`frame_scene::PartDraw::emissions`); `None` draws
    /// the whole part.
    pub emissions: Option<Vec<std::ops::Range<u32>>>,
    /// For a part toggling the auxiliary state (record bit 11), what the
    /// toggle sets: its view's (`frame_scene::View::aux_depth`).
    pub aux_depth: Option<frame_scene::AuxDepth>,
}
