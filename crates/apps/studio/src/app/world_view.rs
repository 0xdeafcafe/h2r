//! The World view's two views (docs/apps/studio/frame.md, "One World"):
//! **Render**, the game's renderer only, and **Edit**, where the editor's
//! debug looks (Flat, Lightmap only, Collision) may be chosen.
//!
//! | View   | Lighting looks          | A world the game cannot draw |
//! |--------|-------------------------|------------------------------|
//! | Render | Game only               | nothing drawn, the gap named |
//! | Edit   | Game and the debug ones | the base look stands in      |
//!
//! Neither view starts the simulation: Play does.

use scenario_edit::native_view::Lighting;

/// Which of the World's views draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WorldView {
    /// The game's own frame: its world programs, objects, sky, clouds,
    /// atmosphere, Dynamic lighting and post, and nothing of Studio's.
    #[default]
    Render,
    /// The editor's view: the debug looks may be chosen, and the base look
    /// stands in for a world the game cannot draw.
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

    /// Whether the view draws the game's renderer only.
    pub const fn game_only(self) -> bool {
        matches!(self, Self::Render)
    }

    /// Whether `lighting` may be shown in this view: `Err` says why not
    /// (a debug look in the render view).
    pub fn allows(self, lighting: Lighting) -> Result<(), String> {
        if self.game_only() && lighting.is_debug() {
            return Err(format!(
                "the render view draws the game's renderer only: `{}` is a debug view of the edit view (view.lighting {{\"view\": \"edit\"}})",
                lighting.id()
            ));
        }
        Ok(())
    }

    /// The Lighting look this view draws when `chosen` was last chosen:
    /// the render view always draws the game's.
    pub const fn shown(self, chosen: Lighting) -> Lighting {
        if self.game_only() { Lighting::Game } else { chosen }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The render view refuses the flat and lightmap looks (and every
    /// other debug look) and always shows the game's; the edit view allows
    /// and shows each.
    #[test]
    fn the_render_view_refuses_the_debug_looks() {
        assert_eq!(WorldView::default(), WorldView::Render);
        for look in [Lighting::Flat, Lighting::LightmapOnly, Lighting::Collision] {
            let why = WorldView::Render.allows(look).unwrap_err();
            assert!(why.contains(look.id()) && why.contains("edit"), "{why}");
            assert_eq!(WorldView::Render.shown(look), Lighting::Game);
            assert_eq!(WorldView::Edit.allows(look), Ok(()));
            assert_eq!(WorldView::Edit.shown(look), look);
        }
        assert_eq!(WorldView::Render.allows(Lighting::Game), Ok(()));
        for v in WorldView::ALL {
            assert_eq!(WorldView::from_id(v.id()), Some(v));
        }
        assert_eq!(WorldView::from_id("lit"), None);
    }
}
