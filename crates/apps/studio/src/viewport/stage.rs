//! What each build answers for the viewport its own way
//! (docs/apps/studio-web/viewport-desk.md, "Shape"): `App` over the files
//! and the running game, the browser's shell over what the page has.

use std::cell::RefCell;
use std::sync::Arc;

use agent_proto_render::{PickRecord, WorldPick};
use assets::ResourceFiles;
use scenario_edit::MapSource;
use scenario_edit::geometry::{Camera, Ray, Vec3};

use super::StageAction;
use super::mirror::ModelBounds;
use crate::app::tag_browse::AnyMap;
use crate::app::world_pick::{Picked, Source};
use crate::play::presence::CameraMode;
use crate::play::presence::gizmo::GizmoMark;
use crate::play::presence::placements::Placed;
use crate::play::select::Hit;

/// The maps of the open source.
pub(crate) trait MapFiles {
    /// The map the tags on show are of.
    fn shown_name(&self) -> Option<&str>;
    fn open_shown(&self) -> Result<AnyMap, String>;
    /// The bitmaps' and models' bytes of the map on show, with the shared
    /// maps'.
    fn shown_raw(&self) -> Result<ResourceFiles, String>;
    /// The map named `name`, ignoring case, under the name the source has.
    fn map(&self, name: &str) -> Option<(String, MapSource)>;
}

/// The running game's objects, players and views on this picture.
pub(crate) struct LiveScene<'a> {
    pub(crate) sample: &'a live_mirror::Sample,
    /// The live object picked, while the pick stands.
    pub(crate) selected: Option<u32>,
    /// The object types (a bit each) whose placements still have the index
    /// the game loaded them under.
    pub(crate) linked_kinds: u32,
    /// Draw the game views' frustums.
    pub(crate) frustums: bool,
    /// The interpolator's revision; `None` for a sample with no stamp.
    pub(crate) revision: Option<u64>,
    /// The path a played recording's unit has taken.
    pub(crate) path: &'a [Vec3],
    pub(crate) bounds: &'a RefCell<ModelBounds>,
}

/// A running game beside the level. Its map can be another than the open
/// one: [`Self::scene`] and the picks then answer nothing.
pub(crate) trait Live {
    /// What the game shows now, when it runs the open map.
    fn scene(&self) -> Option<LiveScene<'_>>;
    /// The live object along `ray`, in front of the shown level.
    fn pick(&self, ray: &Ray) -> Option<Hit>;
    /// The action that selects what `hit` is on.
    fn pick_action(&self, hit: Hit, extend: bool) -> StageAction;

    fn camera_mode(&self) -> CameraMode;
    /// The camera is flying out of the player's head.
    fn in_flight(&self) -> bool;
    /// Ends the flight and answers the camera to go on from.
    fn leave_flight(&mut self) -> Option<Camera>;
    /// The ray under the pointer and the world revision it is for.
    fn point_ray(&mut self, at: Option<(Ray, u64)>);

    /// Gives the game the marks to draw.
    fn show_marks(&mut self, marks: &Arc<Placed>);
    /// Gives the game the gizmo to draw.
    fn show_gizmo(&mut self, mark: GizmoMark);

    /// What the game drew under the picture point `uv`, but the sky.
    fn seen_at(&self, uv: [f32; 2]) -> Option<&PickRecord>;
    /// The game's whole answer for `uv`.
    fn answer_at(&self, uv: [f32; 2]) -> Option<&WorldPick>;
    /// Asks the game what it draws at `uv`; `None` stops asking.
    fn hover(&mut self, uv: Option<[f32; 2]>);
    /// Whether the hover is asking.
    fn hovering(&self) -> bool;
    /// Selects what the game answers for `uv` once it does.
    fn click_at(&mut self, uv: [f32; 2]);
    /// What Studio opens for `record`.
    fn source_of(&mut self, record: &PickRecord) -> Source;
    /// The record picked, while the selection is still it.
    fn picked(&self) -> Option<&Picked>;
    fn pick_record(&mut self, record: PickRecord, under: Vec<PickRecord>);
    fn drop_pick(&mut self);
}
