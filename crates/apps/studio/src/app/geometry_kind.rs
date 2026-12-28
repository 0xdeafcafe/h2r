//! Which geometry an edit target is (docs/apps/studio/design-standards.md,
//! "Geometry kinds"): the render mesh a player sees, the collision a
//! player touches, or both, when an edit to a BSP's render section also
//! rebuilds its level collision (Keep collision in step). One kind, one
//! look and one name wherever geometry is hovered, selected or edited:
//! the viewport's outline and hover label, the selection chip, the mode
//! toolbar's badge and the agent API's `geometry` field.
use geometry_edit::{Target, TargetKind};

use super::App;
use crate::theme;
use crate::theme::tool_glyph::ToolGlyph;
use crate::ui::kit::tools::Mark;
use crate::viewport::desk::Desk;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GeometryKind {
    /// Visual geometry only: a render model's section, or a BSP section
    /// edited with its collision left as it is.
    Render,
    /// Collision only: a `coll` tag's BSP.
    Collision,
    /// A BSP's render section whose edit also rebuilds its collision.
    Both,
}

impl GeometryKind {
    pub const ALL: [GeometryKind; 3] = [Self::Render, Self::Collision, Self::Both];

    /// The agent API's `geometry` value.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Render => "render",
            Self::Collision => "collision",
            Self::Both => "both",
        }
    }

    /// The badge's word.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Render => "Visual",
            Self::Collision => "Collision",
            Self::Both => "Visual + collision",
        }
    }

    /// The badge's tooltip: what an edit to this geometry changes.
    pub const fn about(self) -> &'static str {
        match self {
            Self::Render => "Visual geometry: what is drawn. Collision is not changed",
            Self::Collision => "Collision geometry: what is touched. Nothing drawn changes",
            Self::Both => "Visual geometry whose edits also rebuild the level's collision",
        }
    }

    /// What the last-operation card says when an edit touches the other
    /// kind too; `None` when it touches only its own.
    pub const fn also_touches(self) -> Option<&'static str> {
        match self {
            Self::Both => Some("Also rebuilds collision"),
            Self::Render | Self::Collision => None,
        }
    }

    /// The kind's glyph: the eye, the collision brackets, or the layers.
    pub const fn mark(self) -> Mark {
        match self {
            Self::Render => Mark::Font(theme::icon::EYE),
            Self::Collision => Mark::Font(theme::icon::FOCUS),
            Self::Both => Mark::Font(theme::icon::LAYERS),
        }
    }

    /// The selection's outline, vertices and edges.
    pub const fn outline(self) -> [f32; 4] {
        match self {
            Self::Render | Self::Both => theme::geo::VISUAL,
            Self::Collision => theme::geo::COLLISION,
        }
    }

    /// The selected faces' highlight.
    pub const fn face(self) -> [f32; 4] {
        match self {
            Self::Render | Self::Both => theme::geo::VISUAL_FACE,
            Self::Collision => theme::geo::COLLISION_FACE,
        }
    }

    /// A second outline round the first: collision's, on geometry whose
    /// edit touches both.
    pub const fn second_outline(self) -> Option<[f32; 4]> {
        match self {
            Self::Both => Some(theme::geo::COLLISION),
            Self::Render | Self::Collision => None,
        }
    }

    /// The badge's fill.
    pub const fn badge(self) -> [f32; 4] {
        match self {
            Self::Render | Self::Both => theme::geo::VISUAL,
            Self::Collision => theme::geo::COLLISION,
        }
    }

    /// The viewport's hover label for `what` (an area's chip, a target's
    /// name): `Visual · Cluster 12 · BSP foundation_a`.
    pub fn hover_label(self, what: &str) -> String {
        format!("{} \u{b7} {what}", self.label())
    }
}

/// The kind of a target of `kind` whose structure keeps its collision in
/// step with render edits or not. Only a cluster's edit rebuilds the
/// level's collision (`GeometrySession::follows`): instanced geometry's
/// collision is its own, so its render section is visual alone.
pub const fn kind_of(kind: TargetKind, keeps_collision: bool) -> GeometryKind {
    match kind {
        TargetKind::Coll => GeometryKind::Collision,
        TargetKind::Cluster if keeps_collision => GeometryKind::Both,
        TargetKind::Cluster | TargetKind::InstanceDef | TargetKind::ModeSection => GeometryKind::Render,
    }
}

/// A sculpt stroke's kind: it moves a cluster's surface and always
/// rebuilds the level's collision under it, in step or not.
pub const SCULPT: GeometryKind = GeometryKind::Both;

/// The collision view the layer switches show: the structure drawn or
/// not, and the level's and the instances' collision drawn or not.
pub const fn collision_view_of(structure: bool, collision: bool) -> CollisionView {
    match (structure, collision) {
        (_, false) => CollisionView::Off,
        (true, true) => CollisionView::Over,
        (false, true) => CollisionView::Alone,
    }
}

/// What the viewport draws of a level's collision beside its render mesh.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CollisionView {
    /// The render mesh alone.
    #[default]
    Off,
    /// Collision drawn over the render mesh.
    Over,
    /// Collision alone.
    Alone,
}

impl CollisionView {
    pub const ALL: [CollisionView; 3] = [Self::Off, Self::Over, Self::Alone];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Over => "over",
            Self::Alone => "alone",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.name() == name)
    }

    /// The toggle's tooltip.
    pub const fn tip(self) -> &'static str {
        match self {
            Self::Off => "Visual geometry alone",
            Self::Over => "Collision drawn over the visual geometry",
            Self::Alone => "Collision alone",
        }
    }

    pub const fn mark(self) -> Mark {
        match self {
            Self::Off => Mark::Font(theme::icon::EYE),
            Self::Over => Mark::Drawn(ToolGlyph::Overlay),
            Self::Alone => Mark::Font(theme::icon::FOCUS),
        }
    }

    /// Whether the render mesh draws.
    pub const fn shows_render(self) -> bool {
        !matches!(self, Self::Alone)
    }

    /// Whether collision draws.
    pub const fn shows_collision(self) -> bool {
        !matches!(self, Self::Off)
    }
}

impl Desk<'_> {
    /// The kind of `t` as the session stands: a BSP section is both while
    /// its structure keeps collision in step (as the BSP tab's switch
    /// would set it for a target not open yet).
    pub(crate) fn geometry_kind(&self, t: Target) -> GeometryKind {
        let session = &self.modeling.session;
        let keeps = if session.is_open(t) { session.keeps_collision(t.tag) } else { self.bsp.keep_collision };
        kind_of(t.kind, keeps)
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// What the World draws of the level's collision: read from the
    /// layer switches, so the Layers list and this toggle never disagree.
    pub fn collision_view(&self) -> CollisionView {
        use scenario_edit::layers::LayerId;
        collision_view_of(
            self.layers.visible(LayerId::Structure),
            self.layers.visible(LayerId::LevelCollision) || self.layers.visible(LayerId::InstanceCollision),
        )
    }

    /// Show the level's collision over the render mesh, alone, or not at
    /// all: the Structure, Level collision and Instance collision layers
    /// switched to match.
    pub fn set_collision_view(&mut self, view: CollisionView) {
        use scenario_edit::layers::LayerId;
        self.layers.set(LayerId::Structure, view.shows_render());
        self.layers.set(LayerId::LevelCollision, view.shows_collision());
        self.layers.set(LayerId::InstanceCollision, view.shows_collision());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_targets_kind_follows_what_an_edit_to_it_changes() {
        assert_eq!(kind_of(TargetKind::ModeSection, false), GeometryKind::Render);
        // A model's section has no level collision to keep in step.
        assert_eq!(kind_of(TargetKind::ModeSection, true), GeometryKind::Render);
        assert_eq!(kind_of(TargetKind::Coll, false), GeometryKind::Collision);
        assert_eq!(kind_of(TargetKind::Coll, true), GeometryKind::Collision);
        assert_eq!(kind_of(TargetKind::Cluster, true), GeometryKind::Both);
        assert_eq!(kind_of(TargetKind::Cluster, false), GeometryKind::Render);
        // Instanced geometry's collision is its own: no edit of its
        // render section rebuilds the level's.
        assert_eq!(kind_of(TargetKind::InstanceDef, true), GeometryKind::Render);
        assert_eq!(SCULPT, GeometryKind::Both);
    }

    #[test]
    fn the_layer_switches_read_as_a_collision_view() {
        assert_eq!(collision_view_of(true, false), CollisionView::Off);
        assert_eq!(collision_view_of(false, false), CollisionView::Off);
        assert_eq!(collision_view_of(true, true), CollisionView::Over);
        assert_eq!(collision_view_of(false, true), CollisionView::Alone);
    }

    #[test]
    fn setting_a_collision_view_switches_the_layers_and_reads_back() {
        use scenario_edit::layers::LayerId;
        let mut app = App::new();
        for view in [CollisionView::Over, CollisionView::Alone, CollisionView::Off] {
            app.set_collision_view(view);
            assert_eq!(app.layers.visible(LayerId::Structure), view.shows_render(), "{view:?}");
            assert_eq!(app.layers.visible(LayerId::LevelCollision), view.shows_collision(), "{view:?}");
            assert_eq!(app.layers.visible(LayerId::InstanceCollision), view.shows_collision(), "{view:?}");
        }
        // Off leaves the structure drawn, so it reads back as Off; so do the others.
        for view in CollisionView::ALL {
            app.set_collision_view(view);
            assert_eq!(app.collision_view(), view);
        }
    }

    #[test]
    fn each_kind_has_its_own_name_label_and_glyph() {
        for (i, a) in GeometryKind::ALL.iter().enumerate() {
            for b in &GeometryKind::ALL[i + 1..] {
                assert_ne!(a.name(), b.name());
                assert_ne!(a.label(), b.label());
                assert_ne!(a.mark(), b.mark());
            }
        }
        assert_eq!(GeometryKind::Render.name(), "render");
        assert_eq!(GeometryKind::Collision.name(), "collision");
        assert_eq!(GeometryKind::Both.name(), "both");
    }

    #[test]
    fn collision_reads_apart_from_visual_and_both_wears_both() {
        assert_ne!(GeometryKind::Render.outline(), GeometryKind::Collision.outline());
        assert_ne!(GeometryKind::Render.face(), GeometryKind::Collision.face());
        assert_eq!(GeometryKind::Both.outline(), GeometryKind::Render.outline());
        assert_eq!(GeometryKind::Both.second_outline(), Some(GeometryKind::Collision.outline()));
        assert_eq!(GeometryKind::Render.second_outline(), None);
    }

    #[test]
    fn only_an_edit_that_touches_both_says_so() {
        assert_eq!(GeometryKind::Render.also_touches(), None);
        assert_eq!(GeometryKind::Collision.also_touches(), None);
        assert!(GeometryKind::Both.also_touches().is_some_and(|s| s.contains("collision")));
        assert_eq!(GeometryKind::Both.hover_label("Cluster 12"), "Visual + collision \u{b7} Cluster 12");
    }

    #[test]
    fn the_collision_view_names_round_trip() {
        for v in CollisionView::ALL {
            assert_eq!(CollisionView::from_name(v.name()), Some(v));
        }
        assert!(CollisionView::Off.shows_render() && !CollisionView::Off.shows_collision());
        assert!(CollisionView::Over.shows_render() && CollisionView::Over.shows_collision());
        assert!(!CollisionView::Alone.shows_render() && CollisionView::Alone.shows_collision());
    }
}
