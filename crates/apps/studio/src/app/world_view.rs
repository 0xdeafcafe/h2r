//! The World view's two views (docs/apps/studio/frame.md, "One World").
//! Both draw the level through the game's renderer, in any Lighting look
//! (Game, or the renderer's own Flat, Lightmap only and Collision views),
//! and both draw the editor's overlays over it: Render over the running
//! game's picture (`viewport::picture_marks`, with the camera the game
//! drew it from), Edit over Studio's own frame.
//!
//! | View   | The level                  | Over it                                      |
//! |--------|----------------------------|----------------------------------------------|
//! | Render | the running game's picture | gizmos, selection, markers, volumes, labels  |
//! | Edit   | the game's renderer        | gizmos, selection, markers, labels, overlays |
//!
//! Neither view starts the simulation: Play does.

/// Which of the World's views draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WorldView {
    /// The running game's own frame: its world, objects, sky, clouds,
    /// atmosphere, lighting and post, with the editor's overlays over it.
    #[default]
    Render,
    /// The game's renderer on Studio's device with the editor's overlays
    /// over it: gizmos, the selection, markers, labels and the layer
    /// overlays.
    Edit,
}

impl WorldView {
    pub const ALL: [Self; 2] = [Self::Render, Self::Edit];

    /// The menu's name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Render => "Render",
            Self::Edit => "Edit",
        }
    }

    /// The id the socket API uses (`view.lighting`'s `view`).
    pub const fn id(self) -> &'static str {
        match self {
            Self::Render => "render",
            Self::Edit => "edit",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.id() == id)
    }

    /// Whether the editor draws its overlays (gizmos, selection, markers,
    /// labels, layer overlays) over the game's frame.
    pub const fn overlays(self) -> bool {
        matches!(self, Self::Render | Self::Edit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Render is the default; both views draw the editor's overlays over
    /// their frame. Both ids round-trip.
    #[test]
    fn both_views_draw_the_overlays_over_their_frame() {
        assert_eq!(WorldView::default(), WorldView::Render);
        assert!(WorldView::Render.overlays());
        assert!(WorldView::Edit.overlays());
        for v in WorldView::ALL {
            assert_eq!(WorldView::from_id(v.id()), Some(v));
        }
        assert_eq!(WorldView::from_id("lit"), None);
    }
}
