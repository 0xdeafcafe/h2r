//! What the Library's list of pieces keeps in the browser. The pieces off the
//! disc and their pictures are the native build's (`pieces.rs`); the page has
//! the new entries (`ui/screens/library.rs`) and the ready-made structures
//! ([`super::structures`]).

use crate::ui::shell::Cx;

#[derive(Default)]
pub(in crate::ui) struct Pieces {
    pub(super) structures: super::structures::Shelf,
}

/// Whether the Library shows nothing but the structures.
pub(in crate::ui) fn structures_alone(cx: &Cx<'_, '_>) -> bool {
    cx.app.world.browse_structures || super::structures::inspecting(cx)
}

/// The ready-made structures, and the levels they are cut from.
pub(in crate::ui) fn structures(cx: &mut Cx<'_, '_>, find: &str) {
    let alone = structures_alone(cx);
    let mut shelf = std::mem::take(&mut cx.studio.pieces.structures);
    super::structures::draw(cx, &mut shelf, find.trim(), alone);
    cx.studio.pieces.structures = shelf;
}
