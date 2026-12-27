//! What the viewport asks for: the commands its tools, picks and gizmos
//! make, apart from [`Action`], which names every document Studio has.
//! Each is an [`Action`] and runs through the one dispatcher
//! (docs/apps/studio-web/viewport-desk.md, "`StageAction`"). The commands
//! of the tools a build leaves out are left out with them.

use scenario_edit::marker_view::game_markers::Area;
use scenario_edit::nav_view::NavPick;
use scenario_edit::session::{SlideOffsets, SlideOpts};
use scenario_edit::{BlockKind, LabelKind, geometry, volumes};

use crate::app::{Action, App, Refused};
#[cfg(feature = "native")]
use crate::app::{
    CinematicAction, CreatureAction, EncounterAction, EventAction,
    bsp_areas::AreaAction,
    bsp_edit::BspAction,
    interact::{Payload, Target},
    modeling::ModelAction,
};

/// One command the viewport makes. Each does what the [`Action`] of its
/// name does.
#[derive(Clone, Debug, PartialEq)]
pub enum StageAction {
    // Picking.
    Select(Option<(BlockKind, usize)>),
    ToggleSelect((BlockKind, usize)),
    SelectVolume(Option<usize>),
    SelectSurface(Option<usize>),
    SelectNav(Option<NavPick>),
    /// A ready-made structure that stands in the map, by its number.
    SelectStructure(Option<u32>),
    #[cfg(feature = "native")]
    SelectLive { object: u32, tag: Option<map::TagId> },
    FocusSelected,

    // Moving.
    GestureSet { position: [f32; 3], ypr: [f32; 3] },
    GestureSlide { ray: geometry::Ray, grab: [f32; 2], offsets: SlideOffsets, opts: SlideOpts },
    GestureScale(f32),
    VolumeGesture(volumes::Frame),
    EndGesture,
    SetArea { index: usize, area: Option<Area>, merge: Option<u64> },
    SealEdit,
    Undo,

    // Adding.
    AddVolume { frame: Option<volumes::Frame>, kill: bool },
    PlaceAt(BlockKind, Option<usize>, [f32; 3]),
    PlaceLabelAt { kind: LabelKind, at: [f32; 3], facing: f32, team: u8, phase: u16 },
    #[cfg(feature = "native")]
    PlaceMapTextAt([f32; 3]),
    #[cfg(feature = "native")]
    Drop { payload: Payload, target: Target },

    // The level's geometry.
    #[cfg(feature = "native")]
    Model(ModelAction),
    #[cfg(feature = "native")]
    Bsp(BspAction),
    #[cfg(feature = "native")]
    Area(AreaAction),
    #[cfg(feature = "native")]
    LeaveGeometry,

    // The tools with documents of their own.
    #[cfg(feature = "native")]
    Encounter(EncounterAction),
    #[cfg(feature = "native")]
    Creature(CreatureAction),
    #[cfg(feature = "native")]
    Event(EventAction),
    #[cfg(feature = "native")]
    Cinematic(CinematicAction),
}

impl From<StageAction> for Action {
    fn from(action: StageAction) -> Self {
        use StageAction as S;
        match action {
            S::Select(entry) => Self::Select(entry),
            S::ToggleSelect(entry) => Self::ToggleSelect(entry),
            S::SelectVolume(index) => Self::SelectVolume(index),
            S::SelectSurface(index) => Self::SelectSurface(index),
            S::SelectNav(pick) => Self::SelectNav(pick),
            S::SelectStructure(id) => Self::SelectStructure(id),
            #[cfg(feature = "native")]
            S::SelectLive { object, tag } => Self::SelectLive { object, tag },
            S::FocusSelected => Self::FocusSelected,
            S::GestureSet { position, ypr } => Self::GestureSet { position, ypr },
            S::GestureSlide { ray, grab, offsets, opts } => Self::GestureSlide { ray, grab, offsets, opts },
            S::GestureScale(scale) => Self::GestureScale(scale),
            S::VolumeGesture(frame) => Self::VolumeGesture(frame),
            S::EndGesture => Self::EndGesture,
            S::SetArea { index, area, merge } => Self::SetArea { index, area, merge },
            S::SealEdit => Self::SealEdit,
            S::Undo => Self::Undo,
            S::AddVolume { frame, kill } => Self::AddVolume { frame, kill },
            S::PlaceAt(block, like, at) => Self::PlaceAt(block, like, at),
            S::PlaceLabelAt { kind, at, facing, team, phase } => Self::PlaceLabelAt { kind, at, facing, team, phase },
            #[cfg(feature = "native")]
            S::PlaceMapTextAt(at) => Self::PlaceMapTextAt(at),
            #[cfg(feature = "native")]
            S::Drop { payload, target } => Self::Drop { payload, target },
            #[cfg(feature = "native")]
            S::Model(action) => Self::Model(action),
            #[cfg(feature = "native")]
            S::Bsp(action) => Self::Bsp(action),
            #[cfg(feature = "native")]
            S::Area(action) => Self::Area(action),
            #[cfg(feature = "native")]
            S::LeaveGeometry => Self::LeaveGeometry,
            #[cfg(feature = "native")]
            S::Encounter(action) => Self::Encounter(action),
            #[cfg(feature = "native")]
            S::Creature(action) => Self::Creature(action),
            #[cfg(feature = "native")]
            S::Event(action) => Self::Event(action),
            #[cfg(feature = "native")]
            S::Cinematic(action) => Self::Cinematic(action),
        }
    }
}

impl App {
    /// Runs one of the viewport's commands at once, so a drag shows in the
    /// frame that made it.
    pub(crate) fn stage_dispatch(&mut self, action: StageAction) {
        self.dispatch(action.into());
    }

    /// [`Self::stage_dispatch`], answering why the command did nothing. It
    /// never drops unsaved edits.
    pub(crate) fn stage_perform(&mut self, action: StageAction) -> Result<(), Refused> {
        self.perform(action.into(), false).map(drop)
    }
}

/// The viewport's commands as the window's, for a queue that holds both.
pub(crate) fn queued(actions: Vec<StageAction>) -> impl Iterator<Item = Action> {
    actions.into_iter().map(Action::from)
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use crate::app::bsp_areas::AreaMode;
    use scenario_edit::volumes::Frame;

    /// Each command is the window's of the same name, with what it carries.
    #[test]
    fn a_stage_action_is_the_action_of_its_name() {
        let at = [1.0, 2.0, 3.0];
        let entry = (BlockKind::Weapons, 4);
        let frame = Frame { origin: at, forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], size: at };
        let label = LabelKind::Base;
        for action in [
            StageAction::Select(Some(entry)),
            StageAction::ToggleSelect(entry),
            StageAction::SelectVolume(Some(5)),
            StageAction::SelectSurface(Some(6)),
            StageAction::SelectNav(Some(NavPick::Spot(7))),
            StageAction::SelectStructure(Some(12)),
            StageAction::SelectLive { object: 10, tag: Some(map::TagId(11)) },
            StageAction::FocusSelected,
            StageAction::GestureSet { position: at, ypr: [0.1, 0.2, 0.3] },
            StageAction::GestureScale(1.5),
            StageAction::VolumeGesture(frame),
            StageAction::EndGesture,
            StageAction::SetArea { index: 8, area: None, merge: Some(9) },
            StageAction::SealEdit,
            StageAction::Undo,
            StageAction::AddVolume { frame: Some(frame), kill: true },
            StageAction::PlaceAt(BlockKind::Weapons, Some(1), at),
            StageAction::PlaceLabelAt { kind: label, at, facing: 0.5, team: 2, phase: 3 },
            StageAction::PlaceMapTextAt(at),
            StageAction::Model(ModelAction::Seal),
            StageAction::Bsp(BspAction::Whole(crate::app::bsp_whole::WholeAction::PaintEnd)),
            StageAction::Area(AreaAction::Mode(AreaMode::Geometry)),
            StageAction::LeaveGeometry,
            StageAction::Encounter(EncounterAction::EndGesture),
            StageAction::Creature(CreatureAction::EndGesture),
            StageAction::Event(EventAction::Here),
            StageAction::Cinematic(CinematicAction::EndGesture),
        ] {
            let said = format!("{action:?}");
            assert_eq!(format!("{:?}", Action::from(action)), said);
        }
    }
}
