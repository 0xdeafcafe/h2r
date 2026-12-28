//! Browser bindings for the shared Geometry panes.

use super::{Studio, areas, shell::Cx};

impl Studio {
    pub(in crate::ui) fn geometry_structure(cx: &mut Cx<'_, '_>) {
        areas::picker(cx.ui, cx.app, "level-structure", cx.actions);
    }

    // Only the desktop can pair with a running game.
    pub(in crate::ui) fn geometry_receipt(_: &mut Cx<'_, '_>, _: Option<geometry_edit::Target>) {}
}
